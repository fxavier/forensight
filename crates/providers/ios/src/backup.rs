//! O backup: o iPhone manda, e aqui faz-se o que ele pede a uma pasta que não existe.
//!
//! Cada ficheiro sai logo por `sink`. Só ficam na memória os poucos que descrevem o backup, porque o iPhone os
//! reescreve e volta a ler. A receção é nossa, e não a da `idevice`: ela aceita em silêncio um ficheiro que o telefone diga
//! não ter conseguido enviar.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    future::Future,
    io::Write as _,
    ops::Bound,
    time::{Duration, Instant, SystemTime},
};

use idevice::{
    IdeviceError, IdeviceService as _, mobilebackup2::MobileBackup2Client,
    provider::IdeviceProvider,
};
use plist::{Dictionary, Value};
use protocol::{BACKUP_INFO, BackupPiece, FILE_COST, PasswordChange, ReasonCode};
use tokio::time::timeout;

use crate::{
    Stopped,
    phone::{TICK, watched},
};

/// Bytes de um ficheiro em cada pedaço.
const PART: usize = 256 * 1024;
/// O maior dos ficheiros que descrevem o backup; todos esses ficheiros juntos, e quantos. São três, e
/// pequenos: um telefone que mande mais não enche a memória.
const MAX_KEPT: usize = 16 * 1024 * 1024;
/// A maior mensagem: pode trazer o caminho de todos os ficheiros.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const MAX_ALL_KEPT: usize = 64 * 1024 * 1024;
const MAX_KEPT_FILES: usize = 64;
/// O maior caminho ou aviso.
const MAX_TEXT: usize = 64 * 1024;

/// A lista dos ficheiros do backup.
const MANIFEST: &str = "Manifest.db";

// O que vem antes de cada bloco de um ficheiro.
const DONE: u8 = 0;
const ERROR_LOCAL: u8 = 0x06;
const CONTENT: u8 = 0x0c;
/// O que se responde quando o iPhone pede um ficheiro que não há.
const NO_SUCH_FILE: i64 = -6;
const NOT_SUPPORTED: i64 = -1;
/// Alguns dos ficheiros que ele pediu falharam.
const SOME_FAILED: i64 = -13;

pub(crate) struct Request<'a> {
    pub phone: &'a dyn IdeviceProvider,
    pub udid: &'a str,
    /// O [`BACKUP_INFO`].
    pub info: Vec<u8>,
    pub free_bytes: u64,
}

/// Porque se parou antes do fim.
enum Stop {
    /// Quem ouve desistiu.
    Unwanted,
    Failed(ReasonCode),
}

impl From<IdeviceError> for Stop {
    fn from(error: IdeviceError) -> Self {
        let _ = writeln!(std::io::stderr(), "forensight-runtime: backup: {error}");
        Self::Failed(ReasonCode::DeviceUnavailable)
    }
}

pub(crate) async fn run(
    request: Request<'_>,
    sink: &mut dyn FnMut(BackupPiece<'_>) -> bool,
) -> Result<Option<ReasonCode>, Stopped> {
    let info = format!("{}/{BACKUP_INFO}", request.udid);
    let client = match open(request.phone, sink).await {
        Ok(client) => client,
        Err(Stop::Unwanted) => return Err(Stopped),
        Err(Stop::Failed(reason)) => return Ok(Some(reason)),
    };
    let mut backup = Backup::new(client, sink, request.udid, request.free_bytes);
    backup.kept.insert(info.clone(), request.info);
    let done = match backup.ask().await {
        Ok(()) => backup.serve().await,
        Err(stop) => Err(stop),
    };
    let failure = match done {
        Ok(()) if !backup.is_finished() => Some(ReasonCode::DeviceStopped),
        Ok(()) if !backup.is_listed() => Some(ReasonCode::BackupListMissing),
        Ok(()) => None,
        Err(Stop::Unwanted) => return Err(Stopped),
        Err(Stop::Failed(reason)) => Some(reason),
    };
    backup.send_kept(&info, failure.is_none())?;
    Ok(failure)
}

async fn open(
    phone: &dyn IdeviceProvider,
    sink: &mut dyn FnMut(BackupPiece<'_>) -> bool,
) -> Result<MobileBackup2Client, Stop> {
    let connecting = MobileBackup2Client::connect(phone);
    let connected = watched(connecting, &mut || sink(BackupPiece::Waiting)).await;
    Ok(connected.ok_or(Stop::Unwanted)??)
}

/// Põe esta palavra-passe, ou tira-a. `patience` é o que se espera por quem tem de escrever o código no ecrã. O iPhone
/// só tira a que lá estiver se for esta: uma de outra pessoa nunca sai.
pub(crate) async fn change_password(
    phone: &dyn IdeviceProvider,
    udid: &str,
    password: &str,
    set: bool,
    patience: Duration,
    alive: &mut dyn FnMut() -> bool,
) -> PasswordChange {
    let mut sink = |_: BackupPiece<'_>| alive();
    let change = async {
        let client = open(phone, &mut sink).await?;
        let mut session = Backup::new(client, &mut sink, udid, 0);
        let mut message = Dictionary::new();
        message.insert("MessageName".into(), "ChangePassword".into());
        message.insert("TargetIdentifier".into(), udid.into());
        let which = if set { "NewPassword" } else { "OldPassword" };
        message.insert(which.into(), password.into());
        let message = Value::Array(vec!["DLMessageProcessMessage".into(), message.into()]);
        let mut bytes = Vec::new();
        let written = message.to_writer_binary(&mut bytes);
        written.map_err(|_| broken("message not written"))?;
        session.write(&length(bytes.len())?).await?;
        session.write(&bytes).await?;
        let done = session.serve().await;
        // Bloqueado não é uma recusa: para a tirar, vale a pena voltar a tentar.
        let locked = matches!(done, Err(Stop::Failed(ReasonCode::DeviceLocked)));
        if session.answered && (set || !locked) {
            Ok(done.is_ok())
        } else {
            done.map(|()| true)
        }
    };
    match timeout(patience, change).await {
        Ok(Ok(true)) => PasswordChange::Done,
        Ok(Ok(false)) => PasswordChange::Refused,
        Ok(Err(_)) | Err(_) => PasswordChange::Unknown,
    }
}

struct Backup<'a> {
    client: MobileBackup2Client,
    sink: &'a mut dyn FnMut(BackupPiece<'_>) -> bool,
    udid: &'a str,
    free_bytes: u64,
    /// Os ficheiros que descrevem o backup, pelo caminho que o iPhone lhes dá.
    kept: HashMap<String, Vec<u8>>,
    /// O tamanho de todos os outros que já saíram, para quando ele perguntar o que há.
    files: BTreeMap<String, u64>,
    /// Os nomes, no fim, dos que deviam ter ficado na memória e não vieram inteiros.
    lost: BTreeSet<String>,
    /// Se a lista dos ficheiros, o `Manifest.db`, veio inteira.
    listed: bool,
    /// Quando se deu pela última vez a quem ouve a ocasião de desistir.
    last: Instant,
    /// O iPhone disse como acabou.
    answered: bool,
}

impl<'a> Backup<'a> {
    fn new(
        client: MobileBackup2Client,
        sink: &'a mut dyn FnMut(BackupPiece<'_>) -> bool,
        udid: &'a str,
        free_bytes: u64,
    ) -> Self {
        Self {
            client,
            sink,
            udid,
            free_bytes,
            kept: HashMap::new(),
            files: BTreeMap::new(),
            lost: BTreeSet::new(),
            listed: false,
            last: Instant::now(),
            answered: false,
        }
    }

    /// Espera pelo iPhone sem deixar de dizer que se espera, também se ele responder sempre depressa: senão, um que
    /// nunca acabasse não se podia cancelar.
    async fn wait<T>(
        sink: &mut dyn FnMut(BackupPiece<'_>) -> bool,
        last: &mut Instant,
        work: impl Future<Output = Result<T, IdeviceError>>,
    ) -> Result<T, Stop> {
        let done = watched(work, &mut || sink(BackupPiece::Waiting)).await;
        let done = done.ok_or(Stop::Unwanted)??;
        if last.elapsed() >= TICK {
            *last = Instant::now();
            if !sink(BackupPiece::Waiting) {
                return Err(Stop::Unwanted);
            }
        }
        Ok(done)
    }

    fn say(&mut self, piece: BackupPiece<'_>) -> Result<(), Stop> {
        (self.sink)(piece).then_some(()).ok_or(Stop::Unwanted)
    }

    async fn read(&mut self, size: usize) -> Result<Vec<u8>, Stop> {
        Self::wait(
            self.sink,
            &mut self.last,
            self.client.idevice.read_raw(size),
        )
        .await
    }

    async fn size(&mut self) -> Result<usize, Stop> {
        let bytes = self.read(4).await?;
        let bytes = bytes
            .try_into()
            .map_err(|_| broken("not a size or a text"))?;
        usize::try_from(u32::from_be_bytes(bytes)).map_err(|_| broken("not a size or a text"))
    }

    /// Uma mensagem. A `idevice` reservaria a memória que o telefone dissesse, até 4 GiB.
    async fn message(&mut self) -> Result<Vec<Value>, Stop> {
        let size = self.size().await?;
        if size > MAX_MESSAGE {
            return Err(broken("message too large"));
        }
        let message = plist::from_bytes::<Value>(&self.read(size).await?);
        let message = message.ok().and_then(Value::into_array);
        message.ok_or_else(|| broken("not a message"))
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        Self::wait(
            self.sink,
            &mut self.last,
            self.client.idevice.send_raw(bytes),
        )
        .await
    }

    async fn reply(&mut self, code: i64, value: Option<Value>) -> Result<(), Stop> {
        let sent = self.client.send_status_response(code, None, value);
        Self::wait(self.sink, &mut self.last, sent).await
    }

    async fn ask(&mut self) -> Result<(), Stop> {
        let mut options = Dictionary::new();
        options.insert("ForceFullBackup".into(), true.into());
        let asked =
            self.client
                .send_request("Backup", Some(self.udid), Some(self.udid), Some(options));
        Self::wait(self.sink, &mut self.last, asked).await
    }

    /// Faz o que o iPhone pede até ele dizer que acabou.
    async fn serve(&mut self) -> Result<(), Stop> {
        loop {
            let message = self.message().await?;
            let name = message.first().and_then(Value::as_string);
            let name = name.ok_or_else(|| broken("message without a name"))?;
            let given = message.get(1);
            let progress = if name == "DLMessageUploadFiles" { 2 } else { 3 };
            let progress = message.get(progress).and_then(Value::as_real);
            let nothing = || Some(Value::from(Dictionary::new()));
            match name {
                "DLMessageUploadFiles" => {
                    self.receive().await?;
                    self.reply(0, nothing()).await?;
                }
                "DLMessageDownloadFiles" => self.give_back(given).await?,
                "DLMessageGetFreeDiskSpace" => {
                    let taken = self
                        .files
                        .values()
                        .fold(0, |all: u64, size| all.saturating_add(size + FILE_COST));
                    let free = Value::from(self.free_bytes.saturating_sub(taken));
                    self.reply(0, Some(free)).await?;
                }
                "DLContentsOfDirectory" => {
                    let folder = given.and_then(Value::as_string).unwrap_or_default();
                    let listing = self.contents(folder);
                    self.reply(0, Some(listing)).await?;
                }
                // As pastas não existem: só os caminhos.
                "DLMessageCreateDirectory" => self.reply(0, None).await?,
                "DLMessageMoveFiles" | "DLMessageMoveItems" => {
                    for (from, to) in given.and_then(Value::as_dictionary).into_iter().flatten() {
                        if let Some(to) = to.as_string() {
                            self.rename(from, to);
                        }
                    }
                    self.reply(0, nothing()).await?;
                }
                // O que já saiu, já saiu: num caso não se apaga nada.
                "DLMessageRemoveFiles" | "DLMessageRemoveItems" => {
                    for path in given.and_then(Value::as_array).into_iter().flatten() {
                        if let Some(path) = path.as_string() {
                            for file in self.files_in(path) {
                                self.files.remove(&file);
                            }
                            self.kept.retain(|file, _| below(file, path).is_none());
                        }
                    }
                    self.reply(0, nothing()).await?;
                }
                "DLMessageProcessMessage" => {
                    self.answered = true;
                    return ended(given.and_then(Value::as_dictionary));
                }
                "DLMessageDisconnect" => return Err(Stop::Failed(ReasonCode::DeviceStopped)),
                // Também uma cópia, que só se faz ao restaurar: se se dissesse que sim, faltava um ficheiro.
                other => {
                    let _ = writeln!(std::io::stderr(), "forensight-runtime: backup: {other}?");
                    self.reply(NOT_SUPPORTED, None).await?;
                }
            }
            if let Some(progress) = progress.filter(|done| (0.0..=100.0).contains(done)) {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "os limites estão acima"
                )]
                self.say(BackupPiece::Progress((progress * 100.0) as u16))?;
            }
        }
    }

    /// Recebe um grupo de ficheiros.
    async fn receive(&mut self) -> Result<(), Stop> {
        loop {
            // Primeiro o caminho no telefone, que o `Manifest.db` também tem.
            if self.text().await?.is_none() {
                return Ok(());
            }
            let Some(path) = self.text().await? else {
                return Ok(());
            };
            // Um que tenha começado e não acabe nunca chega inteiro a quem ouve.
            if !self.file(path).await? {
                return Ok(());
            }
        }
    }

    /// `None` se não há mais.
    async fn text(&mut self) -> Result<Option<String>, Stop> {
        let size = self.size().await?;
        if size == 0 {
            return Ok(None);
        }
        if size > MAX_TEXT {
            return Err(broken("text too large"));
        }
        let text = String::from_utf8(self.read(size).await?);
        text.map(Some).map_err(|_| broken("not a size or a text"))
    }

    /// Recebe um ficheiro. `false` se o grupo acabou a meio dele.
    async fn file(&mut self, path: String) -> Result<bool, Stop> {
        let name = self.name(&path);
        let mut kept = is_kept(&name).then(Vec::new);
        if kept.is_none() {
            self.say(BackupPiece::File(&name))?;
        }
        let mut total: u64 = 0;
        let received = self.content(&mut kept, &mut total).await;
        // Mesmo que não se possa continuar, quem ouve tem um ficheiro aberto.
        let whole = match &received {
            Err(Stop::Unwanted) => return Err(Stop::Unwanted),
            Err(Stop::Failed(_)) => false,
            Ok((whole, _)) => *whole,
        };
        if let Some(content) = kept {
            self.keep(path, name, content, whole)?;
        } else {
            self.say(BackupPiece::End(whole))?;
            if name == MANIFEST {
                self.listed = whole;
            }
            self.files.insert(path, total);
        }
        received.map(|(_, more)| more)
    }

    /// Guarda um dos que descrevem o backup. Se não veio inteiro, fica dito, e o anterior já não serve.
    fn keep(
        &mut self,
        path: String,
        name: String,
        content: Vec<u8>,
        whole: bool,
    ) -> Result<(), Stop> {
        if whole {
            self.lost.remove(&name);
            self.kept.insert(path, content);
        } else {
            self.kept.remove(&path);
            self.lost.insert(name);
        }
        let bytes: usize = self.kept.values().map(Vec::len).sum();
        if bytes > MAX_ALL_KEPT || self.kept.len() + self.lost.len() > MAX_KEPT_FILES {
            return Err(broken("too many property lists"));
        }
        Ok(())
    }

    /// O conteúdo de um ficheiro: se veio inteiro, e se há mais no grupo.
    async fn content(
        &mut self,
        kept: &mut Option<Vec<u8>>,
        total: &mut u64,
    ) -> Result<(bool, bool), Stop> {
        loop {
            let size = self.size().await?;
            let Some(mut left) = size.checked_sub(1) else {
                return Ok((false, false));
            };
            let kind = self.read(1).await?;
            if kind != [CONTENT] {
                if left > MAX_TEXT {
                    return Err(broken("text too large"));
                }
                if left > 0 {
                    self.read(left).await?;
                }
                return Ok((kind == [DONE], true));
            }
            while left > 0 {
                let part = self.read(left.min(PART)).await?;
                left = left.saturating_sub(part.len());
                *total = total.saturating_add(part.len() as u64);
                match kept {
                    Some(kept) if kept.len() + part.len() > MAX_KEPT => {
                        return Err(broken("property list too large"));
                    }
                    Some(kept) => kept.extend(part),
                    None => self.say(BackupPiece::Content(&part))?,
                }
            }
        }
    }

    /// Devolve ao iPhone os ficheiros que ele pedir. Só há os que ficaram na memória.
    async fn give_back(&mut self, asked: Option<&Value>) -> Result<(), Stop> {
        let mut missing = Dictionary::new();
        for path in asked.and_then(Value::as_array).into_iter().flatten() {
            let Some(path) = path.as_string().filter(|path| !path.is_empty()) else {
                continue;
            };
            let mut message = length(path.len())?;
            message.extend_from_slice(path.as_bytes());
            if let Some(content) = self.kept.get(path) {
                for part in content.chunks(PART) {
                    message.extend(length(part.len() + 1)?);
                    message.push(CONTENT);
                    message.extend_from_slice(part);
                }
                message.extend(length(1)?);
                message.push(DONE);
            } else {
                let text = "No such file or directory";
                message.extend(length(text.len() + 1)?);
                message.push(ERROR_LOCAL);
                message.extend_from_slice(text.as_bytes());
                let mut error = Dictionary::new();
                error.insert("DLFileErrorString".into(), text.into());
                error.insert("DLFileErrorCode".into(), NO_SUCH_FILE.into());
                missing.insert(path.to_owned(), error.into());
            }
            self.write(&message).await?;
        }
        self.write(&length(0)?).await?;
        let code = if missing.is_empty() { 0 } else { SOME_FAILED };
        self.reply(code, Some(missing.into())).await
    }

    /// O que há numa pasta, sem entrar nas que ela tiver.
    fn contents(&self, folder: &str) -> Value {
        let kept = self.kept.iter();
        let kept = kept.map(|(path, content)| (path, content.len() as u64));
        let files = self.files.iter().map(|(path, size)| (path, *size));
        let mut listing = Dictionary::new();
        for (path, size) in kept.chain(files) {
            let Some(rest) = below(path, folder).filter(|rest| !rest.is_empty()) else {
                continue;
            };
            let (name, kind, size) = match rest.split_once('/') {
                Some((name, _)) => (name, "DLFileTypeDirectory", 0),
                None => (rest, "DLFileTypeRegular", size),
            };
            let mut entry = Dictionary::new();
            entry.insert("DLFileType".into(), kind.into());
            entry.insert("DLFileSize".into(), size.into());
            entry.insert(
                "DLFileModificationDate".into(),
                Value::Date(SystemTime::now().into()),
            );
            listing.insert(name.to_owned(), entry.into());
        }
        listing.into()
    }

    /// Este ficheiro, ou os desta pasta, sem passar pelos outros: o iPhone pode mudar o nome a um de cada vez.
    fn files_in(&self, path: &str) -> Vec<String> {
        let path = path.trim_end_matches('/');
        let from = self
            .files
            .range::<str, _>((Bound::Included(path), Bound::Unbounded));
        from.map(|(file, _)| file)
            .take_while(|file| file.starts_with(path))
            .filter(|file| below(file, path).is_some())
            .cloned()
            .collect()
    }

    /// Muda o nome de um ficheiro, ou o de uma pasta com tudo o que ela tem.
    fn rename(&mut self, from: &str, to: &str) {
        fn moved(path: &str, from: &str, to: &str) -> Option<String> {
            match below(path, from)? {
                "" => Some(to.to_owned()),
                rest => Some(format!("{}/{rest}", to.trim_end_matches('/'))),
            }
        }
        let files = self.files_in(from).into_iter();
        let files: Vec<_> = files
            .filter_map(|path| Some((moved(&path, from, to)?, self.files.remove(&path)?)))
            .collect();
        self.files.extend(files);
        // Os que mudam ficam no lugar dos que lá estavam, pela ordem certa.
        let paths: Vec<_> = self.kept.keys().cloned().collect();
        for path in paths {
            if let Some(new) = moved(&path, from, to)
                && let Some(content) = self.kept.remove(&path)
            {
                self.kept.insert(new, content);
            }
        }
    }

    /// Se o iPhone deixou escrito que acabou, como o programa da Apple também confirma.
    fn is_finished(&self) -> bool {
        let status = self.kept.get(&format!("{}/Status.plist", self.udid));
        let status = status.and_then(|status| plist::from_bytes::<Dictionary>(status).ok());
        status.is_some_and(|status| {
            status.get("SnapshotState").and_then(Value::as_string) == Some("finished")
        })
    }

    /// Se veio inteiro o que diz que ficheiros há e como se abrem. Um iOS antigo tem outra lista, que não se sabe ler.
    fn is_listed(&self) -> bool {
        let keys = format!("{}/Manifest.plist", self.udid);
        self.listed && self.kept.contains_key(&keys)
    }

    /// Envia os que ficaram na memória, e diz quais faltam. O que descreve o backup vai no fim, e só se ele acabou.
    fn send_kept(&mut self, info: &str, finished: bool) -> Result<(), Stopped> {
        for name in &std::mem::take(&mut self.lost) {
            // Este nome é o do nosso, e só o nosso o pode ter.
            let name = if name == BACKUP_INFO {
                "Snapshot/Info.plist"
            } else {
                name
            };
            if !(self.sink)(BackupPiece::File(name)) || !(self.sink)(BackupPiece::End(false)) {
                return Err(Stopped);
            }
        }
        let mut kept: Vec<_> = std::mem::take(&mut self.kept).into_iter().collect();
        kept.sort_by_key(|(path, _)| (path == info, path.clone()));
        for (path, content) in &kept {
            if path == info && !finished {
                continue;
            }
            let name = self.name(path);
            // A meio, há o de antes e o que o ia substituir: não se confundem.
            let same = |(other, _): &&(String, Vec<u8>)| other != path && self.name(other) == name;
            let name = if kept.iter().find(same).is_some() {
                self.inside(path).to_owned()
            } else {
                name
            };
            let sink = &mut *self.sink;
            let sent = sink(BackupPiece::File(&name))
                && content
                    .chunks(PART)
                    .all(|part| sink(BackupPiece::Content(part)))
                && sink(BackupPiece::End(true));
            if !sent {
                return Err(Stopped);
            }
        }
        Ok(())
    }

    fn inside<'p>(&self, path: &'p str) -> &'p str {
        below(path, self.udid).unwrap_or(path)
    }

    /// O nome de um ficheiro dentro da pasta do backup, no fim: o iPhone envia-os para `Snapshot`, e muda-os no fim.
    fn name(&self, path: &str) -> String {
        let inside = self.inside(path);
        below(inside, "Snapshot")
            .filter(|rest| !rest.is_empty())
            .unwrap_or(inside)
            .to_owned()
    }
}

/// O que se guarda na memória: `Info.plist`, `Manifest.plist` e `Status.plist`.
fn is_kept(name: &str) -> bool {
    !name.contains('/') && name.ends_with(".plist")
}

/// O resto do caminho, se `path` for `folder` ou estiver dentro dela.
fn below<'p>(path: &'p str, folder: &str) -> Option<&'p str> {
    let rest = path.strip_prefix(folder.trim_end_matches('/'))?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix('/')
    }
}

fn length(size: usize) -> Result<Vec<u8>, Stop> {
    let size = u32::try_from(size).map_err(|_| broken("not a size or a text"))?;
    Ok(size.to_be_bytes().to_vec())
}

/// O que veio não se percebe, e já não se sabe onde começa o seguinte.
fn broken(why: &str) -> Stop {
    let _ = writeln!(std::io::stderr(), "forensight-runtime: backup: {why}");
    Stop::Failed(ReasonCode::DeviceUnavailable)
}

/// O que o iPhone diz no fim.
fn ended(result: Option<&Dictionary>) -> Result<(), Stop> {
    let code = result.and_then(|result| result.get("ErrorCode"));
    let code = code.and_then(Value::as_signed_integer);
    if code == Some(0) {
        return Ok(());
    }
    let _ = writeln!(std::io::stderr(), "forensight-runtime: backup: {code:?}");
    // Os números são do serviço de backup da Apple.
    Err(Stop::Failed(match code {
        Some(105) => ReasonCode::StorageFull,
        Some(208) => ReasonCode::DeviceLocked,
        _ => ReasonCode::DeviceStopped,
    }))
}

/// O [`BACKUP_INFO`], com os nomes que o programa da Apple lhe dá.
pub(crate) fn describe(values: &Dictionary, udid: &str) -> Vec<u8> {
    let mut info = Dictionary::new();
    for (name, value) in [
        ("Build Version", "BuildVersion"),
        ("Device Name", "DeviceName"),
        ("Display Name", "DeviceName"),
        ("ICCID", "IntegratedCircuitCardIdentity"),
        ("IMEI", "InternationalMobileEquipmentIdentity"),
        ("IMEI 2", "InternationalMobileEquipmentIdentity2"),
        ("MEID", "MobileEquipmentIdentifier"),
        ("Phone Number", "PhoneNumber"),
        ("Product Type", "ProductType"),
        ("Product Version", "ProductVersion"),
        ("Serial Number", "SerialNumber"),
    ] {
        if let Some(value) = values.get(value) {
            info.insert(name.into(), value.clone());
        }
    }
    let now = Value::Date(SystemTime::now().into());
    info.insert("Last Backup Date".into(), now);
    info.insert("Target Identifier".into(), udid.into());
    info.insert("Target Type".into(), "Device".into());
    info.insert("Unique Identifier".into(), udid.to_uppercase().into());
    let mut text = Vec::new();
    // Escrever na memória não falha, e estes valores vieram de uma lista igual.
    let _ = Value::from(info).to_writer_xml(&mut text);
    text
}
