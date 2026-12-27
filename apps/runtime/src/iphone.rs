//! O backup de um iPhone, do lado do broker (ADR-026): sela cada ficheiro à medida que chega.
//!
//! Só ao recebê-los se sabe que ficheiros há. Antes de selar um lote, diz-se à aplicação o que há nele e espera-se que
//! ela o tenha no caso: assim nunca há no cofre um objeto completo de que o caso não saiba. O item que o plano
//! confirmou é o ficheiro que descreve o backup, e só se sela se o iPhone disse que o acabou.

use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use protocol::{
    BACKUP_INFO, BackupPassword, BackupPiece, BackupRequest, DEVICE_BACKUP, DeviceBackedUp,
    FILE_COST, FoundFile, INGEST_ITEMS_FOUND, Id, ImportPlan, IphoneInfo, ItemsFound,
    PasswordChange, ReasonCode, Secret, from_payload, to_payload,
};
use vault::{Batch, Entry, Staged};

use crate::{
    device::Source,
    ingest::{BATCH_BYTES, BATCH_ITEMS, Meter, VaultKey, new_entry, report, seal_batch, storage},
};

/// O que o iPhone diz de quanto já fez, no fim.
pub(crate) const WHOLE: u64 = 10_000;
/// Espaço que fica para o resto: o caso cresce com o que entra nele.
const RESERVED: u64 = 1024 * 1024 * 1024;
/// Um iPhone cheio tem à volta de cem mil.
const MAX_FILES: u32 = 500_000;
/// Quanto se insiste em tirar a palavra-passe temporária, e de quanto em quanto.
const INSIST: Duration = Duration::from_secs(120);
const PAUSE: Duration = Duration::from_secs(1);
/// Um nome dentro da pasta de um backup.
const MAX_NAME: usize = 255;

/// Porque se deixa de ouvir o worker.
enum Stop {
    /// A aplicação já não ouve.
    Gone,
    Because(ReasonCode),
}

impl From<ReasonCode> for Stop {
    fn from(reason: ReasonCode) -> Self {
        Self::Because(reason)
    }
}

/// `None` se a aplicação já não ouve.
#[allow(
    clippy::too_many_arguments,
    reason = "é tudo o que uma extração precisa"
)]
pub(crate) fn import<W: Write>(
    plan: &ImportPlan,
    iphone: &IphoneInfo,
    source: &Source,
    password: Option<&Secret>,
    vault: &vault::Vault,
    vault_key: &VaultKey,
    meter: &mut Meter<'_, W>,
    cancelled: &AtomicBool,
) -> Option<()> {
    let item = plan.items.first()?;
    let parent = new_entry(plan, item);
    let events = meter.events;
    let failed = |reason| events.item_failed(&parent, reason);
    // Antes de se ter pedido alguma coisa ao telefone.
    let untouched = |reason| {
        failed(reason)?;
        let told = password.map(|_| events.password(plan.session_id, BackupPassword::NotSet));
        told.unwrap_or(Some(()))
    };
    let mut worker = match source.connect(Some(&iphone.udid), cancelled) {
        Ok(worker) => worker,
        Err(reason) => return untouched(reason),
    };
    let free_bytes = match vault.free_space(plan.case_id) {
        Ok(free) => free.saturating_sub(RESERVED),
        Err(error) => return untouched(storage(error)),
    };
    let request = to_payload(&BackupRequest { free_bytes }).ok()?;
    if let Some(password) = password {
        let stopped = || cancelled.load(Ordering::Acquire);
        let change = if stopped() {
            PasswordChange::Refused
        } else {
            worker.change_password(password, true, &mut || (!stopped()).then_some(()))
        };
        let state = match change {
            PasswordChange::Done => BackupPassword::Set,
            PasswordChange::Refused | PasswordChange::Absent => BackupPassword::NotSet,
            // Pode tê-la posto.
            PasswordChange::Unknown => {
                drop(worker);
                let state = take_off(source, &iphone.udid, password);
                failed(not_set(&stopped))?;
                return events.password(plan.session_id, state);
            }
        };
        let told = events.password(plan.session_id, state);
        if state == BackupPassword::NotSet {
            told?;
            return failed(not_set(&stopped));
        }
    }
    let mut backup = Backup {
        iphone,
        parent,
        vault,
        vault_key,
        meter,
        cancelled,
        left: free_bytes,
        files: 0,
        group: None,
        file: None,
        info: None,
        described: None,
    };
    let mut stop = None;
    let answer = worker.ask(DEVICE_BACKUP, request, &mut |piece| {
        let taken = backup.take(piece);
        taken.map_err(|why| stop = Some(why)).ok()
    });
    // O que já veio inteiro aproveita-se, também quando se pára.
    let answer = answer.and_then(|answer| from_payload(answer).ok());
    let reason = match (stop, answer) {
        (Some(Stop::Gone), _) => Err(()),
        (Some(Stop::Because(reason)), _) => Ok(Some(reason)),
        (None, Some(DeviceBackedUp { failure })) => Ok(failure.map(told)),
        (None, None) => Ok(Some(ReasonCode::WorkerFailed)),
    };
    let sealed = reason.ok().and_then(|reason| backup.finish(reason));
    let Some(password) = password else {
        return sealed;
    };
    // Aconteça o que acontecer ao backup, também se foi cancelado. Se a aplicação se fechar, este processo acaba com ela,
    // e o caso diz que pode ter ficado.
    drop(worker);
    let state = take_off(source, &iphone.udid, password);
    sealed?;
    events.password(plan.session_id, state)
}

fn not_set(stopped: &dyn Fn() -> bool) -> ReasonCode {
    if stopped() {
        ReasonCode::Cancelled
    } else {
        ReasonCode::PasswordNotSet
    }
}

/// Tira a palavra-passe temporária, com uma ligação nova: a outra pode ter ficado a meio. O iPhone pode estar bloqueado, ou
/// sem cabo: insiste, para que alguém o desbloqueie ou volte a ligar. Entretanto podem ter
/// ligado outro telefone, a que não se pede nada. Um cancelamento já não pára isto.
fn take_off(source: &Source, udid: &str, password: &Secret) -> BackupPassword {
    let started = Instant::now();
    loop {
        let worker = source.connect(Some(udid), &AtomicBool::new(false)).ok();
        let change = worker.map(|mut it| it.change_password(password, false, &mut || Some(())));
        match change {
            Some(PasswordChange::Done) => return BackupPassword::Removed,
            Some(PasswordChange::Refused) => return BackupPassword::Left,
            _ if started.elapsed() >= INSIST => return BackupPassword::Left,
            _ => thread::sleep(PAUSE),
        }
    }
}

/// Só pode falar do telefone: do cofre e da integridade sabe o broker.
const fn told(reason: ReasonCode) -> ReasonCode {
    match reason {
        ReasonCode::DeviceUnavailable
        | ReasonCode::DeviceStopped
        | ReasonCode::DeviceLocked
        | ReasonCode::BackupListMissing
        | ReasonCode::StorageFull => reason,
        _ => ReasonCode::WorkerFailed,
    }
}

/// Um lote a encher.
struct Group {
    batch: Batch,
    /// Os lugares do journal que ainda não têm ficheiro.
    free: Vec<Entry>,
    found: Vec<FoundFile>,
    kept: Vec<Entry>,
    /// Os que não vieram inteiros.
    broken: Vec<Entry>,
    bytes: u64,
}

/// Um ficheiro a chegar.
struct File {
    staged: Staged,
    entry: Entry,
    path: String,
    bytes: u64,
}

struct Backup<'a, 'b, W> {
    iphone: &'a IphoneInfo,
    parent: Entry,
    vault: &'a vault::Vault,
    vault_key: &'a VaultKey,
    meter: &'a mut Meter<'b, W>,
    cancelled: &'a AtomicBool,
    /// O que ainda pode chegar: um worker comprometido não enche o disco.
    left: u64,
    files: u32,
    group: Option<Group>,
    file: Option<File>,
    /// Onde fica o que descreve o backup, e ele, que só se guarda quando o iPhone disser que acabou.
    info: Option<Batch>,
    described: Option<Staged>,
}

impl<W: Write> Backup<'_, '_, W> {
    fn take(&mut self, piece: &[u8]) -> Result<(), Stop> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(ReasonCode::Cancelled.into());
        }
        match (BackupPiece::decode(piece), &mut self.file) {
            (Some(BackupPiece::Waiting), _) => Ok(()),
            (Some(BackupPiece::Progress(done)), None) => {
                self.meter.set(u64::from(done).min(WHOLE));
                Ok(())
            }
            // Depois do que descreve o backup não vem mais nada.
            (Some(BackupPiece::File(path)), None) if self.info.is_none() && is_name(path) => {
                self.start(path)
            }
            (Some(BackupPiece::Content(bytes)), Some(file)) => {
                let size = bytes.len() as u64;
                let left = self.left.checked_sub(size);
                self.left = left.ok_or(ReasonCode::StorageFull)?;
                file.bytes = file.bytes.saturating_add(size);
                file.staged.write(bytes).map_err(storage)?;
                Ok(())
            }
            (Some(BackupPiece::End(whole)), Some(_)) => self.end(whole),
            _ => Err(ReasonCode::WorkerFailed.into()),
        }
    }

    fn start(&mut self, path: &str) -> Result<(), Stop> {
        if self.files == MAX_FILES {
            return Err(ReasonCode::TooManyFiles.into());
        }
        self.files += 1;
        let left = self.left.checked_sub(FILE_COST);
        self.left = left.ok_or(ReasonCode::StorageFull)?;
        let vault = self.vault;
        let begin = |entries| vault.begin(entries).map_err(storage);
        let (batch, entry) = if path == BACKUP_INFO {
            self.seal()?;
            (self.info.insert(begin(vec![self.parent])?), self.parent)
        } else {
            let group = match self.group.take() {
                Some(group) => group,
                None => {
                    let new = |_| Entry {
                        plan_item_id: Id::random(),
                        object_id: Id::random(),
                        ..self.parent
                    };
                    let free: Vec<_> = (0..BATCH_ITEMS).map(new).collect();
                    Group {
                        batch: begin(free.clone())?,
                        free,
                        found: Vec::new(),
                        kept: Vec::new(),
                        broken: Vec::new(),
                        bytes: 0,
                    }
                }
            };
            let group = self.group.insert(group);
            // Um lote cheio sela-se antes de começar outro ficheiro.
            let entry = group.free.pop().ok_or(ReasonCode::WorkerFailed)?;
            (&mut group.batch, entry)
        };
        let staged = batch.stage(entry, self.vault_key).map_err(storage)?;
        self.file = Some(File {
            staged,
            entry,
            path: path.to_owned(),
            bytes: 0,
        });
        Ok(())
    }

    fn end(&mut self, whole: bool) -> Result<(), Stop> {
        let file = self.file.take().ok_or(ReasonCode::WorkerFailed)?;
        if self.info.is_some() {
            self.described = Some(file.staged);
            // Escreveu-o o worker: não pode vir a meio.
            return whole.then_some(()).ok_or(ReasonCode::WorkerFailed.into());
        }
        let group = self.group.as_mut().ok_or(ReasonCode::WorkerFailed)?;
        if whole {
            group.batch.keep(file.staged).map_err(storage)?;
            group.kept.push(file.entry);
        } else {
            group.batch.discard(file.staged).map_err(storage)?;
            group.broken.push(file.entry);
        }
        group.bytes = group.bytes.saturating_add(file.bytes);
        group.found.push(FoundFile {
            plan_item_id: file.entry.plan_item_id,
            path: self.iphone.path(&file.path),
            size_bytes: file.bytes,
        });
        if group.free.is_empty() || group.bytes >= BATCH_BYTES {
            self.seal()?;
        }
        Ok(())
    }

    /// Põe no caso os ficheiros do lote, e depois sela-os.
    fn seal(&mut self) -> Result<(), Stop> {
        let Some(group) = self.group.take() else {
            return Ok(());
        };
        let events = self.meter.events;
        if !group.found.is_empty() {
            let found = ItemsFound {
                session_id: self.parent.session_id,
                plan_item_id: self.parent.plan_item_id,
                items: group.found,
            };
            let known = events.emit_and_wait(INGEST_ITEMS_FOUND, &found);
            if !known.ok_or(Stop::Gone)? {
                group.batch.give_up().map_err(storage)?;
                return Err(ReasonCode::StorageUnavailable.into());
            }
        }
        for entry in &group.broken {
            let told = events.item_failed(entry, ReasonCode::SourceUnreadable);
            told.ok_or(Stop::Gone)?;
        }
        // O progresso é o do telefone.
        seal_batch(
            group.batch,
            &group.kept,
            self.vault_key,
            events,
            &mut |_| {},
        )
        .ok_or(Stop::Gone)
    }

    /// Sela o que já estava inteiro e diz como acabou. `None` se a aplicação já não ouve.
    fn finish(mut self, reason: Option<ReasonCode>) -> Option<()> {
        let open = self.file.take().map(|file| file.staged);
        // Só acabou bem se o que o descreve chegou inteiro, e nada ficou aberto.
        let mut reason = reason.or(open.is_some().then_some(ReasonCode::WorkerFailed));
        let mut info = self.info.take();
        if let Some(staged) = open {
            let batch = info.as_mut();
            let batch = batch.or(self.group.as_mut().map(|group| &mut group.batch));
            if let Some(Err(error)) = batch.map(|batch| batch.discard(staged)) {
                report(&error);
            }
        }
        match self.seal() {
            Ok(()) => {}
            Err(Stop::Gone) => return None,
            Err(Stop::Because(why)) => reason = reason.or(Some(why)),
        }
        let events = self.meter.events;
        let mut kept = Vec::new();
        if let (Some(info), Some(staged)) = (&mut info, self.described.take()) {
            let done = if reason.is_none() {
                kept.push(self.parent);
                info.keep(staged)
            } else {
                info.discard(staged)
            };
            if let Err(error) = done {
                kept.clear();
                reason = reason.or(Some(storage(error)));
            }
        }
        if kept.is_empty() {
            let reason = reason.unwrap_or(ReasonCode::WorkerFailed);
            events.item_failed(&self.parent, reason)?;
        }
        self.meter.set(WHOLE);
        info.map_or(Some(()), |info| {
            seal_batch(info, &kept, self.vault_key, events, &mut |_| {})
        })
    }
}

/// Um nome de ficheiro dentro da pasta de um backup: dá o caminho dele no caso.
fn is_name(path: &str) -> bool {
    let part = |part: &str| {
        !matches!(part, "" | "." | "..") && !part.chars().any(|c| c.is_control() || c == '\\')
    };
    path.len() <= MAX_NAME && path.split('/').all(part)
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroizing;

    use super::*;
    use crate::ingest::Events;

    fn file<W: Write>(backup: &mut Backup<'_, '_, W>, path: &str) -> Result<(), Stop> {
        let end = BackupPiece::End(true);
        for piece in [BackupPiece::File(path), BackupPiece::Content(b"abc"), end] {
            backup.take(&piece.encode())?;
        }
        Ok(())
    }

    /// Um lote que a aplicação não pôs no caso não se sela, e dele não fica nada. E um iPhone não envia ficheiros sem
    /// fim, mesmo vazios.
    #[test]
    fn what_the_case_could_not_take_is_not_sealed() {
        for refused in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let vault = vault::Vault::new(folder.path().to_owned());
            let [case_id, session_id, plan_item_id, object_id] = [(); 4].map(|()| Id::random());
            let parent = Entry {
                case_id,
                session_id,
                plan_item_id,
                object_id,
            };
            let events = Events::answering(refused);
            let mut backup = Backup {
                iphone: &IphoneInfo {
                    ios_version: String::new(),
                    udid: "0000-1".to_owned(),
                    encrypts_backup: None,
                    used_bytes: None,
                },
                parent,
                vault: &vault,
                vault_key: &Zeroizing::new([7; 32]),
                meter: &mut Meter::of(&events, session_id),
                cancelled: &AtomicBool::new(false),
                left: 1 << 20,
                files: 0,
                group: None,
                file: None,
                info: None,
                described: None,
            };
            assert!(file(&mut backup, "ab/ab01").is_ok());
            let because = |done| match done {
                Err(Stop::Because(reason)) => Some(reason),
                _ => None,
            };
            let sealed = because(backup.seal());
            assert_eq!(sealed, refused.then_some(ReasonCode::StorageUnavailable));
            let (open, unreadable) = vault.open_entries(case_id).unwrap();
            // Selado, falta só a aplicação confirmar que o registou.
            assert_eq!((open.len(), unreadable), (usize::from(!refused), 0));

            backup.left = FILE_COST - 1;
            let full = because(file(&mut backup, "ab/ab02"));
            assert_eq!(full, Some(ReasonCode::StorageFull));
            (backup.left, backup.files) = (1 << 20, MAX_FILES);
            let many = because(file(&mut backup, "ab/ab02"));
            assert_eq!(many, Some(ReasonCode::TooManyFiles));
        }
    }

    #[test]
    fn only_a_plain_name_inside_the_backup_is_a_name() {
        for name in ["Manifest.db", "3d/3d0d7e5f", "Snapshot/Manifest.plist"] {
            assert!(is_name(name), "{name}");
        }
        let long = "a".repeat(256);
        for name in [
            "", "/a", "a/", "a//b", "../a", "a/./b", "a\nb", "a\\b", &long,
        ] {
            assert!(!is_name(name), "{name:?}");
        }
    }
}
