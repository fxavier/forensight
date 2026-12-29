//! O telefone ligado por USB: ver o que há nele, e escolher o que se extrai.
//!
//! O resto é uma importação como as outras. Um telefone é só outra origem.

use std::{
    collections::BTreeMap,
    sync::{MutexGuard, TryLockError},
    thread,
    time::Duration,
};

use protocol::{
    BackupPassword, DEVICE_PART, DEVICE_SCAN, DeviceArea, DeviceFailure, DeviceInfo, DevicePlan,
    FoundItem, Id, ImportPlan, MAX_SCAN, OmittedArea, PasswordChange, PasswordChanged, Payload,
    PlanItem, RemovePassword, ScanPart, ScanPartRequest, ScanRequest,
};
use serde_json::{Value, json};
use storage_sqlite::ImportChange;

use super::{
    Core, Work, action,
    cases::{change_error, custody_event},
    imports::{internal, new_id},
    lock,
    scan::{Source, group},
};
use crate::{
    command::{
        BareFoldersView, Command, CommandError, CommandErrorCode, DeviceAreaView, DeviceView,
        ImportInput, IphoneView,
    },
    keys::ask,
};

/// De quanto em quanto se pergunta por mais.
const POLL: Duration = Duration::from_millis(200);
/// Pastas sem nada que o ecrã mostra. Todas ficam no plano e saem no relatório.
const PATHS_SHOWN: usize = 500;

#[derive(Clone)]
pub(super) struct Device {
    pub info: DeviceInfo,
    /// O relógio deste computador, quando se viu o do telefone.
    pub workstation_clock_ms: Option<i64>,
    /// As pastas de um Android que se abriram e vieram sem nada.
    pub bare: Vec<String>,
}

/// O que o iPhone respondeu, a quem o pediu. Enquanto existir, ninguém mais fala com um telefone.
pub(super) struct TakenOff<'a> {
    pub user_id: String,
    pub change: PasswordChange,
    pub _phone: MutexGuard<'a, ()>,
}

impl Core {
    /// O telefone, se ninguém lhe está a tirar uma palavra-passe.
    pub(super) fn phone(&self) -> Result<MutexGuard<'_, ()>, CommandError> {
        match self.phone.try_lock() {
            Ok(phone) => Ok(phone),
            Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => Err(CommandErrorCode::ImportRunning.into()),
        }
    }

    /// Vê o que há no telefone ligado. Demora, e pode esperar por quem tem de aceitar no ecrã dele: não
    /// ocupa a vez dos outros comandos.
    pub(super) fn scan_device(&self) -> Result<(String, Source), CommandError> {
        self.check(&Command::SelectDevice)?;
        // Outra procura acabava com o que está a ser tirado.
        drop(self.phone()?);
        let (user_id, text, workstation_clock_ms) = self.look(&Command::SelectDevice, None)?;
        Ok((user_id, source(&text, workstation_clock_ms)?))
    }

    /// Volta a tirar do iPhone a palavra-passe temporária de uma importação. Espera por quem escreve o código no ecrã
    /// dele, também sem ocupar a vez dos outros comandos.
    pub(super) fn take_password_off(
        &self,
        command: &Command,
        input: &ImportInput,
    ) -> Result<TakenOff<'_>, CommandError> {
        self.check(command)?;
        let phone = self.phone()?;
        let remove = {
            let mut work = lock(&self.work);
            // A extração que corre ainda a há de tirar, e só há um telefone.
            if work.running.is_some() {
                return Err(CommandErrorCode::ImportRunning.into());
            }
            let db = self.db(&mut work.db)?;
            let case = self.open_case(db, &input.case_id)?;
            let stored = case.file.backup_password(&input.session_id);
            let stored = stored.map_err(change_error)?;
            // Já se tirou, ou nunca lá esteve.
            let stored = stored.filter(|(_, state)| !matches!(&**state, "REMOVED" | "NOT_SET"));
            let (password, _) = stored.ok_or(CommandErrorCode::CaseChanged)?;
            let plan = case.file.plan(&input.session_id).map_err(change_error)?;
            let plan = plan.ok_or(CommandErrorCode::CaseChanged)?;
            let plan: ImportPlan = serde_json::from_str(&plan).map_err(internal)?;
            let device = plan.device.ok_or(CommandErrorCode::InternalError)?.device;
            RemovePassword {
                device_ref: device.reference(),
                udid: device.iphone.ok_or(CommandErrorCode::InternalError)?.udid,
                password: password.into(),
            }
        };
        let looked = self.look(command, Some(remove));
        let (user_id, text, _) = looked.map_err(|error| match error.code {
            CommandErrorCode::DeviceNotFound => CommandErrorCode::IphoneNotFound.into(),
            _ => error,
        })?;
        let changed: PasswordChanged =
            serde_json::from_str(&text).map_err(|_| CommandErrorCode::DeviceLost)?;
        Ok(TakenOff {
            user_id,
            change: changed.change,
            _phone: phone,
        })
    }

    /// Regista o que se conseguiu. Se já não puder, continua a dizer que pode ter ficado.
    pub(super) fn password_taken_off(
        &self,
        work: &mut Work,
        input: &ImportInput,
        taken: &TakenOff<'_>,
    ) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        // Entretanto pode ter entrado outra pessoa, que não pediu nada.
        if user_id != taken.user_id {
            return Err(CommandErrorCode::NotAuthenticated.into());
        }
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, &input.case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let (state, action) = match taken.change {
            PasswordChange::Done => (BackupPassword::Removed, action::BACKUP_PASSWORD_REMOVED),
            // Não foi o programa que a tirou, e a custódia di-lo.
            PasswordChange::Absent => (BackupPassword::Removed, action::BACKUP_PASSWORD_ABSENT),
            PasswordChange::Refused | PasswordChange::Unknown => {
                (BackupPassword::Left, action::BACKUP_PASSWORD_LEFT)
            }
        };
        let event = self.event(None, action, None, Value::Null)?;
        let event = custody_event(user, &event, json!({"sessionId": input.session_id}));
        let recorded = ImportChange::BackupPassword {
            session_id: &input.session_id,
            state: state.as_str(),
        };
        let changed = case.file.change_import(&recorded, &event);
        changed.map_err(change_error)?;
        if state == BackupPassword::Left {
            return Err(CommandErrorCode::PasswordNotRemoved.into());
        }
        Ok(())
    }

    /// Fala com o telefone e espera pelo fim: quem pediu, o que veio e quando começou a vir.
    fn look(
        &self,
        command: &Command,
        remove: Option<RemovePassword>,
    ) -> Result<(String, String, Option<i64>), CommandError> {
        self.check(command)?;
        let user_id = self.session()?.user_id;
        let scan_id = Id::random();
        let request = ScanRequest { scan_id, remove };
        let _: Payload = ask(&*self.broker, DEVICE_SCAN, &request)?;
        let mut text = String::new();
        let mut workstation_clock_ms = None;
        loop {
            // Quem pediu pode ter saído ou bloqueado a sessão.
            self.check(command)?;
            if self.session()?.user_id != user_id {
                return Err(CommandErrorCode::NotAuthenticated.into());
            }
            let offset = text.len();
            let request = ScanPartRequest { scan_id, offset };
            let part: ScanPart = ask(&*self.broker, DEVICE_PART, &request)?;
            if let Some(failure) = part.failure {
                return Err(refusal(failure).into());
            }
            if text.is_empty() && !part.text.is_empty() {
                workstation_clock_ms = protocol::unix_ms(self.clock.now().wall.into());
            }
            text.push_str(&part.text);
            if text.len() > MAX_SCAN {
                return Err(CommandErrorCode::TooManyFiles.into());
            }
            if part.done {
                break;
            }
            if part.text.is_empty() {
                thread::sleep(POLL);
            }
        }
        Ok((user_id, text, workstation_clock_ms))
    }
}

const fn refusal(failure: DeviceFailure) -> CommandErrorCode {
    match failure {
        DeviceFailure::NotFound => CommandErrorCode::DeviceNotFound,
        DeviceFailure::AppleServiceMissing => CommandErrorCode::AppleServiceMissing,
        DeviceFailure::SeveralDevices => CommandErrorCode::SeveralDevices,
        DeviceFailure::NotAuthorised => CommandErrorCode::DeviceNotAuthorised,
        DeviceFailure::Busy => CommandErrorCode::DeviceBusy,
        DeviceFailure::NoAccess => CommandErrorCode::DeviceNoAccess,
        DeviceFailure::TooManyFiles => CommandErrorCode::TooManyFiles,
        DeviceFailure::Lost | DeviceFailure::OtherDevice | DeviceFailure::WorkerFailed => {
            CommandErrorCode::DeviceLost
        }
    }
}

pub(super) fn source(
    text: &str,
    workstation_clock_ms: Option<i64>,
) -> Result<Source, CommandError> {
    let lost = CommandErrorCode::DeviceLost;
    let mut lines = text.lines();
    let info = lines.next().ok_or(lost)?;
    let mut info: DeviceInfo = serde_json::from_str(info).map_err(|_| lost)?;
    let (mut items, mut bare) = (Vec::new(), Vec::new());
    for line in lines {
        let found: FoundItem = serde_json::from_str(line).map_err(|_| lost)?;
        if found.bare {
            bare.push(found.path);
            continue;
        }
        items.push(PlanItem {
            plan_item_id: new_id()?,
            path: found.path,
            size_bytes: found.size_bytes,
            modified_at_ms: found.modified_at_ms,
            group_id: None,
            rejected: found.rejected,
        });
    }
    group(&mut items)?;
    info.bare_folders = info.iphone.is_none().then_some(bare.len() as u64);
    let name = format!("{} {}", info.manufacturer, info.model);
    let path = match &info.iphone {
        Some(iphone) => iphone.path(""),
        None => format!("android://{}", info.serial),
    };
    Ok(Source {
        path,
        name: name.trim().to_owned(),
        items,
        device: Some(Device {
            info,
            workstation_clock_ms,
            bare,
        }),
    })
}

/// Se entra no plano. Uma pasta que não se conseguiu abrir podia ter de tudo: entra sempre que se escolhe
/// alguma parte com ficheiros.
fn is_chosen(item: &PlanItem, areas: &[DeviceArea]) -> bool {
    areas.contains(&DeviceArea::of(&item.path))
        || item.rejected.is_some() && item.path.ends_with('/') && has_files(areas)
}

fn has_files(areas: &[DeviceArea]) -> bool {
    areas.iter().any(|area| *area != DeviceArea::Records)
}

/// As pastas sem nada, para o ecrã: só as primeiras. `None` se não há nenhuma.
pub(super) fn bare_folders(count: u64, paths: &[String]) -> Option<BareFoldersView> {
    (count > 0).then(|| BareFoldersView {
        count,
        paths: paths.iter().take(PATHS_SHOWN).cloned().collect(),
    })
}

/// O que se escolheu, e o que fica no telefone.
pub(super) fn choose(
    device: &Device,
    items: &[PlanItem],
    areas: &[DeviceArea],
) -> (Vec<PlanItem>, DevicePlan) {
    // De um iPhone vai tudo, ou nada.
    let whole = device.info.iphone.is_some();
    let (chosen, left): (Vec<_>, Vec<_>) = items
        .iter()
        .partition(|item| whole || is_chosen(item, areas));
    let omitted = totals(left)
        .into_iter()
        .filter(|(_, found)| found.files + found.rejected > 0)
        .map(|(area, found)| OmittedArea {
            area,
            files: found.files,
            size_bytes: found.size_bytes,
            rejected: found.rejected,
        });
    let plan = DevicePlan {
        device: device.info.clone(),
        workstation_clock_ms: device.workstation_clock_ms,
        omitted: omitted.collect(),
        temporary_password: false,
        // Também uma destas podia ter de tudo.
        bare_folder_paths: if has_files(areas) {
            device.bare.clone()
        } else {
            Vec::new()
        },
    };
    (chosen.into_iter().cloned().collect(), plan)
}

#[derive(Default)]
struct Total {
    /// Os que se podem ler, e quantos bytes têm.
    files: u64,
    size_bytes: u64,
    rejected: u64,
}

/// O que há em cada parte.
fn totals<'a>(items: impl IntoIterator<Item = &'a PlanItem>) -> BTreeMap<DeviceArea, Total> {
    let mut totals: BTreeMap<_, Total> =
        DeviceArea::ALL.map(|area| (area, Total::default())).into();
    for item in items {
        let total = totals.entry(DeviceArea::of(&item.path)).or_default();
        if item.rejected.is_some() {
            total.rejected += 1;
        } else {
            total.files += 1;
            total.size_bytes = total.size_bytes.saturating_add(item.size_bytes);
        }
    }
    totals
}

/// O telefone, para o ecrã. `areas` são as partes escolhidas.
pub(super) fn view(device: &Device, items: &[PlanItem], areas: &[DeviceArea]) -> DeviceView {
    let info = device.info.clone();
    // O que entra no plano com outra parte não fica no telefone.
    let shown = items
        .iter()
        .filter(|item| areas.contains(&DeviceArea::of(&item.path)) || !is_chosen(item, areas));
    let totals = totals(shown).into_iter();
    // Um iPhone não se escolhe por partes.
    let totals = totals.filter(|_| info.iphone.is_none());
    DeviceView {
        manufacturer: info.manufacturer,
        model: info.model,
        android_version: info.android_version,
        security_patch: info.security_patch,
        serial: info.serial,
        clock_ms: info.clock_ms,
        workstation_clock_ms: device.workstation_clock_ms,
        other_users: info.other_users,
        bare_folders: bare_folders(
            info.bare_folders.unwrap_or_default(),
            if has_files(areas) { &device.bare } else { &[] },
        ),
        areas: totals
            .map(|(area, found)| DeviceAreaView {
                area,
                files: found.files,
                size_bytes: found.size_bytes,
                rejected: found.rejected,
                chosen: areas.contains(&area),
            })
            .collect(),
        iphone: info.iphone.map(|iphone| IphoneView {
            ios_version: iphone.ios_version,
            encrypts_backup: iphone.encrypts_backup,
            used_bytes: iphone.used_bytes,
        }),
    }
}
