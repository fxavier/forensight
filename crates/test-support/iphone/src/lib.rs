//! Um iPhone falso, do outro lado do serviço da Apple. **Só para testes, nunca distribuído.**
//!
//! Vive numa pasta, para que um processo novo encontre o mesmo telefone:
//! - `files/`: o que o backup tem, já com os nomes que o iPhone lhes dá no disco;
//! - `trusted`: o certificado e o nome do computador em que confia, escrito por ele;
//! - `ask`: quantas vezes ainda responde que espera por quem o tem na mão;
//! - `deny`, `encrypted`, `serial`, `udid`: recusa o computador; já tem palavra-passe; outro número de série; outro UDID;
//! - `encrypted` tem a palavra-passe, e só com ela se tira. `keep`: não a deixa tirar; `never`: não a deixa pôr; `mute`:
//!   põe-na, mas desliga-se sem responder, ou, com `wait`, fica calado;
//! - `locks`: quantas vezes, depois do backup, diz que está bloqueado antes de alguém o desbloquear, ora ao abrir o serviço,
//!   ora ao tirar a palavra-passe;
//! - `history`: o que lhe pediram, uma coisa por linha: `set`, `backup` ou `off`;
//! - `unplug`: bytes que ainda saem até alguém tirar o cabo;
//! - `cut`: o caminho de um ficheiro que não consegue enviar inteiro; `unchecked`: não confirma o que chegou;
//! - `chatty`: segundos em que não faz senão perguntar, e depressa;
//! - `end`: o código com que acaba, em vez de zero; `unfinished`: diz que acabou sem ter acabado.

#![forbid(unsafe_code)]

use std::{
    fs::{self, OpenOptions},
    future::Future,
    io::{self, Write as _},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use idevice::{
    Idevice, IdeviceError, ReadWrite, pairing_file::PairingFile, provider::IdeviceProvider,
};
use openssl::{
    pkey::PKey,
    rsa::Rsa,
    ssl::{Ssl, SslContext, SslMethod, SslVerifyMode},
    x509::X509,
};
use plist::{Dictionary, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_openssl::SslStream;

pub const UDID: &str = "00008030-000A1B2C3D4E5F60";
const LOCKDOWN: u16 = 62078;
const BACKUP: u16 = 50_000;

#[derive(Debug, Clone)]
pub struct FakeIphone {
    folder: PathBuf,
    left: Arc<AtomicUsize>,
}

type Done<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

impl FakeIphone {
    /// `None` se a pasta não existir: não há iPhone ligado.
    ///
    /// # Errors
    /// Se a pasta não se puder usar.
    pub fn from_folder(folder: &Path) -> io::Result<Option<Self>> {
        if !folder.is_dir() {
            return Ok(None);
        }
        let key = folder.join("key");
        if !key.exists() {
            let made = Rsa::generate(2048)?.private_key_to_pem()?;
            // Fazer a chave demora: entretanto, um teste pode ter posto aqui outro telefone, que já tem a sua.
            match OpenOptions::new().write(true).create_new(true).open(key) {
                Ok(mut file) => file.write_all(&made)?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let unplug = fs::read_to_string(folder.join("unplug"));
        let left = unplug.ok().and_then(|bytes| bytes.trim().parse().ok());
        Ok(Some(Self {
            folder: folder.to_owned(),
            left: Arc::new(AtomicUsize::new(left.unwrap_or(usize::MAX))),
        }))
    }

    #[must_use]
    pub fn udid(&self) -> String {
        self.text("udid").unwrap_or_else(|| UDID.into())
    }

    fn has(&self, name: &str) -> bool {
        self.folder.join(name).exists()
    }

    fn text(&self, name: &str) -> Option<String> {
        let text = fs::read_to_string(self.folder.join(name)).ok()?;
        Some(text.trim().to_owned())
    }

    fn key(&self) -> Done<Rsa<openssl::pkey::Private>> {
        Ok(Rsa::private_key_from_pem(&fs::read(
            self.folder.join("key"),
        )?)?)
    }

    async fn lockdown(self, socket: Box<dyn ReadWrite>) -> Done<()> {
        let mut line = self.line(socket);
        let mut trusted = false;
        loop {
            let request: Dictionary = plist::from_bytes(&line.read().await?)?;
            let text = |name: &str| request.get(name).and_then(Value::as_string);
            let kind = text("Request").ok_or("no request")?.to_owned();
            let mut reply = Dictionary::new();
            reply.insert("Request".into(), kind.clone().into());
            let mut secure = false;
            match kind.as_str() {
                "GetValue" => match self.value(text("Domain"), text("Key"), trusted)? {
                    Some(value) => {
                        reply.insert("Value".into(), value);
                    }
                    None if trusted => {}
                    None => {
                        reply.insert("Error".into(), "GetProhibited".into());
                    }
                },
                "Pair" => {
                    if let Some(error) = self.pair(&request)? {
                        reply.insert("Error".into(), error.into());
                    }
                }
                "StartSession" if self.trusts(text("HostID")) => {
                    reply.insert("EnableSessionSSL".into(), true.into());
                    reply.insert("SessionID".into(), "1".into());
                    secure = true;
                }
                "StartSession" => {
                    reply.insert("Error".into(), "InvalidHostID".into());
                }
                "StopSession" => {}
                "StartService" if self.is_locked(0)? => {
                    reply.insert("Error".into(), "PasswordProtected".into());
                }
                "StartService" if trusted => {
                    if text("Service") != Some("com.apple.mobilebackup2") {
                        return Err("another service".into());
                    }
                    reply.insert("Port".into(), BACKUP.into());
                    reply.insert("EnableServiceSSL".into(), true.into());
                }
                other => return Err(format!("unexpected {other}").into()),
            }
            line.write_xml(reply.into()).await?;
            if secure {
                line = self.secure(line).await?;
                trusted = true;
            }
        }
    }

    /// Só o que se pode saber antes de confiar, ou tudo depois.
    fn value(&self, domain: Option<&str>, key: Option<&str>, trusted: bool) -> Done<Option<Value>> {
        let public = self.key()?.public_key_to_pem_pkcs1()?;
        if key == Some("DevicePublicKey") {
            return Ok(Some(Value::Data(public)));
        }
        if key == Some("ProductVersion") {
            return Ok(Some("17.5.1".into()));
        }
        if !trusted {
            return Ok(None);
        }
        let mut values = Dictionary::new();
        match (domain, key) {
            (None, None) => {
                let serial = self.text("serial").unwrap_or_else(|| "F2LX1234".into());
                for (name, value) in [
                    ("DeviceName", "Telefone de teste"),
                    ("ProductType", "iPhone12,1"),
                    ("ProductVersion", "17.5.1"),
                    ("PhoneNumber", "+258 84 123 4567"),
                    ("SerialNumber", &serial),
                    ("UniqueDeviceID", &self.udid()),
                ] {
                    values.insert(name.into(), value.into());
                }
                let clock = Value::Real(1_700_000_000.5);
                values.insert("TimeIntervalSince1970".into(), clock);
            }
            (None, Some("UniqueDeviceID")) => return Ok(Some(self.udid().into())),
            (Some("com.apple.mobile.backup"), Some("WillEncrypt")) => {
                return Ok(self.has("encrypted").then(|| true.into()));
            }
            (Some("com.apple.disk_usage"), None) => {
                values.insert("TotalDataCapacity".into(), 64_000_000_000_u64.into());
                values.insert("TotalDataAvailable".into(), 44_000_000_000_u64.into());
            }
            _ => return Ok(None),
        }
        Ok(Some(values.into()))
    }

    fn trusts(&self, host: Option<&str>) -> bool {
        let trusted = self.text("trusted").unwrap_or_default();
        host.is_some_and(|host| trusted.lines().next() == Some(host))
    }

    /// Devolve o erro, se ainda não confia.
    fn pair(&self, request: &Dictionary) -> Done<Option<&'static str>> {
        if self.has("deny") {
            return Ok(Some("UserDeniedPairing"));
        }
        if let Some(times) = self.text("ask").and_then(|times| times.parse::<u32>().ok())
            && times > 0
        {
            fs::write(self.folder.join("ask"), (times - 1).to_string())?;
            // Primeiro está bloqueado, e só depois mostra a pergunta.
            return Ok(Some(if times % 2 == 0 {
                "PasswordProtected"
            } else {
                "PairingDialogResponsePending"
            }));
        }
        let record = request.get("PairRecord").and_then(Value::as_dictionary);
        let record = record.ok_or("no record")?;
        if record.keys().any(|key| key.contains("PrivateKey")) {
            return Err("a private key left the computer".into());
        }
        let data = |name: &str| -> Done<&str> {
            let data = record.get(name).and_then(Value::as_data);
            Ok(str::from_utf8(data.ok_or("no certificate")?)?)
        };
        let host = record.get("HostID").and_then(Value::as_string);
        let host = host.ok_or("no host")?;
        // O do telefone tem de ser para a chave dele, e assinado por este computador.
        let root = X509::from_pem(data("RootCertificate")?.as_bytes())?;
        let device = X509::from_pem(data("DeviceCertificate")?.as_bytes())?;
        let key = PKey::from_rsa(self.key()?)?;
        if !device.public_key()?.public_eq(&key) || !device.verify(&*root.public_key()?)? {
            return Err("another device certificate".into());
        }
        let [host_certificate, device] = [data("HostCertificate")?, data("DeviceCertificate")?];
        let trusted = format!("{host}\n{host_certificate}\n{device}");
        fs::write(self.folder.join("trusted"), trusted)?;
        Ok(None)
    }

    /// Passa a falar cifrado, e só com quem tem a chave do certificado em que confia.
    async fn secure(&self, line: Line) -> Done<Line> {
        let trusted = self.text("trusted").ok_or("nobody trusted")?;
        let (_, certificates) = trusted.split_once('\n').ok_or("no certificates")?;
        let certificates = X509::stack_from_pem(certificates.as_bytes())?;
        let [host, device] = certificates.as_slice() else {
            return Err("not two certificates".into());
        };
        let mut context = SslContext::builder(SslMethod::tls_server())?;
        context.set_certificate(device)?;
        context.set_private_key(&*PKey::from_rsa(self.key()?)?)?;
        let must = SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT;
        context.set_verify_callback(must, |_, _| true);
        let mut stream = SslStream::new(Ssl::new(&context.build())?, line.socket)?;
        Pin::new(&mut stream).accept().await?;
        let peer = stream.ssl().peer_certificate().ok_or("no certificate")?;
        if peer.to_der()? != host.to_der()? {
            return Err("another computer".into());
        }
        Ok(self.line(Box::new(stream)))
    }

    fn line(&self, socket: Box<dyn ReadWrite>) -> Line {
        Line {
            socket,
            left: Arc::clone(&self.left),
        }
    }

    /// `turn` é o resto por dois da contagem em que cabe a quem pergunta.
    fn is_locked(&self, turn: u32) -> Done<bool> {
        let done = self
            .text("history")
            .is_some_and(|text| text.ends_with("backup"));
        let times = self
            .text("locks")
            .and_then(|times| times.parse::<u32>().ok());
        let Some(left) = times
            .filter(|times| done && times % 2 == turn)
            .and_then(|times| times.checked_sub(1))
        else {
            return Ok(false);
        };
        fs::write(self.folder.join("locks"), left.to_string())?;
        Ok(true)
    }

    fn note(&self, what: &str) -> Done<()> {
        let before = self.text("history").unwrap_or_default();
        let history = format!("{before}\n{what}");
        Ok(fs::write(self.folder.join("history"), history.trim())?)
    }

    /// O código da resposta. `None` se não responde.
    fn change_password(&self, asked: &Dictionary) -> Done<Option<i64>> {
        let text = |name: &str| asked.get(name).and_then(Value::as_string);
        if text("TargetIdentifier") != Some(UDID) {
            return Err("another phone".into());
        }
        let path = self.folder.join("encrypted");
        match (text("OldPassword"), text("NewPassword")) {
            (None, Some(_)) if self.has("encrypted") => Err("it already had a password".into()),
            (None, Some(_)) if self.has("never") => Ok(Some(-1)),
            (None, Some(new)) => {
                fs::write(path, new)?;
                self.note("set")?;
                Ok((!self.has("mute")).then_some(0))
            }
            (Some(old), None) if self.text("encrypted").as_deref() == Some(old) => {
                if self.is_locked(1)? {
                    return Ok(Some(208));
                }
                if self.has("keep") {
                    return Ok(Some(-1));
                }
                fs::remove_file(path)?;
                self.note("off")?;
                Ok(Some(0))
            }
            (Some(_), None) => Ok(Some(207)),
            _ => Err("not a change".into()),
        }
    }

    async fn backup(self, socket: Box<dyn ReadWrite>) -> Done<()> {
        let mut line = self.secure(self.line(socket)).await?;
        let version = vec!["DLMessageVersionExchange".into(), 300.into(), 0.into()];
        line.write(version.into()).await?;
        line.expect("DLMessageVersionExchange").await?;
        line.write(vec!["DLMessageDeviceReady".into()].into())
            .await?;
        line.expect_request("Hello").await?;
        let mut hello = Dictionary::new();
        hello.insert("MessageName".into(), "Response".into());
        hello.insert("ErrorCode".into(), 0.into());
        hello.insert("ProtocolVersion".into(), 2.1.into());
        line.process(hello).await?;

        let asked = line.request().await?;
        if asked.get("MessageName").and_then(Value::as_string) == Some("ChangePassword") {
            let Some(code) = self.change_password(&asked)? else {
                if self.text("mute").as_deref() == Some("wait") {
                    // Até quem espera desistir.
                    line.read().await?;
                }
                return Ok(());
            };
            let mut result = Dictionary::new();
            result.insert("ErrorCode".into(), code.into());
            return line.process(result).await;
        }
        self.note("backup")?;
        let options = asked.get("Options").and_then(Value::as_dictionary);
        let full = options.and_then(|options| options.get("ForceFullBackup"));
        let target = asked.get("TargetIdentifier").and_then(Value::as_string);
        if target != Some(UDID) || full.and_then(Value::as_boolean) != Some(true) {
            return Err("not a full backup of this phone".into());
        }

        // Vê se já havia um backup: só há a descrição.
        let status = format!("{UDID}/Status.plist");
        let info = format!("{UDID}/Info.plist");
        let have = line.download(&[&status, &info]).await?;
        if have.first() != Some(&None) || have.get(1).is_none_or(Option::is_none) {
            return Err("an earlier backup".into());
        }
        let free = line.ask(vec!["DLMessageGetFreeDiskSpace".into()]).await?;
        let free = free.get(3).and_then(Value::as_unsigned_integer);
        if free.is_none_or(|free| free == 0) {
            return Err("no space".into());
        }
        let chatty = self.text("chatty").and_then(|text| text.parse().ok());
        if let Some(chatty) = chatty.map(Duration::from_secs) {
            let started = Instant::now();
            while started.elapsed() < chatty {
                line.ask(vec!["DLMessageGetFreeDiskSpace".into()]).await?;
            }
        }
        let snapshot = format!("{UDID}/Snapshot");
        let create = vec!["DLMessageCreateDirectory".into(), snapshot.clone().into()];
        line.ask(create).await?;

        let mut files = Vec::new();
        list(&self.folder.join("files"), "", &mut files)?;
        // O que descreve o backup vai no fim.
        files.sort_by_key(|name| (!name.contains('/'), name.clone()));
        line.upload(
            &[(
                format!("{snapshot}/Status.plist"),
                status_of("uploading"),
                false,
            )],
            1.0,
        )
        .await?;
        let cut = self.text("cut");
        for (at, group) in files.chunks(7).enumerate() {
            let mut sent = Vec::new();
            for name in group {
                let content = fs::read(self.folder.join("files").join(name))?;
                let cut = cut.as_ref() == Some(name);
                sent.push((format!("{snapshot}/{name}"), content, cut));
            }
            let done = (at * 7) as f64 / files.len() as f64 * 100.0;
            line.upload(&sent, done).await?;
        }
        if let Some(code) = self.text("end").and_then(|code| code.parse::<i64>().ok()) {
            let mut result = Dictionary::new();
            result.insert("ErrorCode".into(), code.into());
            result.insert("ErrorDescription".into(), "simulated".into());
            return line.process(result).await;
        }

        // Confirma o que enviou, e dá-lhe os nomes definitivos.
        let list = vec!["DLContentsOfDirectory".into(), snapshot.clone().into()];
        let there = line.ask(list).await?;
        let there = there.get(3).and_then(Value::as_dictionary);
        let there = there.ok_or("no listing")?;
        let mut names: Vec<_> = files
            .iter()
            .filter_map(|name| name.split('/').next())
            .collect();
        names.push("Status.plist");
        names.sort_unstable();
        names.dedup();
        let mut found: Vec<_> = there.keys().map(String::as_str).collect();
        found.sort_unstable();
        if found != names && !self.has("unchecked") {
            return Err(format!("not what was sent: {found:?}").into());
        }
        let mut moves = Dictionary::new();
        for name in names {
            let (from, to) = (format!("{snapshot}/{name}"), format!("{UDID}/{name}"));
            moves.insert(from, to.into());
        }
        line.ask(vec!["DLMessageMoveItems".into(), moves.into()])
            .await?;
        let remove = Value::Array(vec![snapshot.into()]);
        line.ask(vec!["DLMessageRemoveItems".into(), remove])
            .await?;
        let back = line.download(&[&status]).await?;
        if back != [Some(status_of("uploading"))] {
            return Err("the status did not move".into());
        }
        if !self.has("unfinished") {
            line.upload(&[(status, status_of("finished"), false)], 100.0)
                .await?;
        }
        let mut result = Dictionary::new();
        result.insert("ErrorCode".into(), 0.into());
        line.process(result).await
    }
}

impl IdeviceProvider for FakeIphone {
    fn connect(
        &self,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Idevice, IdeviceError>> + Send>> {
        let phone = self.clone();
        Box::pin(async move {
            if phone.left.load(Ordering::Acquire) == 0 {
                return Err(io::Error::from(io::ErrorKind::ConnectionRefused).into());
            }
            let (ours, theirs) = tokio::io::duplex(64 * 1024);
            tokio::spawn(async move {
                let served = match port {
                    LOCKDOWN => phone.lockdown(Box::new(ours)).await,
                    BACKUP => phone.backup(Box::new(ours)).await,
                    _ => Err("no such port".into()),
                };
                // Quem liga fecha quando quer: só interessa a quem estiver a ver um teste falhar.
                if let Err(error) = served {
                    eprintln!("test-iphone: {port}: {error}");
                }
            });
            Ok(Idevice::new(Box::new(theirs), "test"))
        })
    }

    fn label(&self) -> &'static str {
        "test"
    }

    fn get_pairing_file(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<PairingFile, IdeviceError>> + Send>> {
        Box::pin(async { Err(IdeviceError::InvalidHostID) })
    }
}

/// O que o iPhone deixa escrito sobre o andamento do backup.
fn status_of(state: &str) -> Vec<u8> {
    let mut status = Dictionary::new();
    status.insert("SnapshotState".into(), state.into());
    status.insert("IsFullBackup".into(), true.into());
    let mut bytes = Vec::new();
    let written = Value::from(status).to_writer_binary(&mut bytes);
    written.map(|()| bytes).unwrap_or_default()
}

fn list(folder: &Path, before: &str, files: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{before}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            list(&entry.path(), &format!("{name}/"), files)?;
        } else {
            files.push(name);
        }
    }
    Ok(())
}

/// Uma ligação, até alguém tirar o cabo.
struct Line {
    socket: Box<dyn ReadWrite>,
    left: Arc<AtomicUsize>,
}

impl Line {
    async fn raw(&mut self, bytes: &[u8]) -> Done<()> {
        for part in bytes.chunks(4096) {
            let take = |left: usize| Some(left.saturating_sub(part.len()));
            let left = self
                .left
                .try_update(Ordering::AcqRel, Ordering::Acquire, take);
            let left = left.unwrap_or_default();
            let sent = part.get(..left.min(part.len())).unwrap_or_default();
            self.socket.write_all(sent).await?;
            if sent.len() < part.len() {
                return Err("unplugged".into());
            }
        }
        Ok(self.socket.flush().await?)
    }

    async fn sized(&mut self, bytes: &[u8]) -> Done<()> {
        let size = u32::try_from(bytes.len())?.to_be_bytes();
        self.raw(&[&size, bytes].concat()).await
    }

    async fn read(&mut self) -> Done<Vec<u8>> {
        let size = self.socket.read_u32().await?;
        let mut bytes = vec![0; usize::try_from(size)?];
        self.socket.read_exact(&mut bytes).await?;
        Ok(bytes)
    }

    async fn write_xml(&mut self, value: Value) -> Done<()> {
        let mut bytes = Vec::new();
        value.to_writer_xml(&mut bytes)?;
        self.sized(&bytes).await
    }

    async fn write(&mut self, value: Value) -> Done<()> {
        let mut bytes = Vec::new();
        value.to_writer_binary(&mut bytes)?;
        self.sized(&bytes).await
    }

    async fn expect(&mut self, name: &str) -> Done<Vec<Value>> {
        let message: Value = plist::from_bytes(&self.read().await?)?;
        let message = message.into_array().ok_or("not a list")?;
        if message.first().and_then(Value::as_string) != Some(name) {
            return Err(format!("not {name}").into());
        }
        Ok(message)
    }

    async fn expect_request(&mut self, name: &str) -> Done<Dictionary> {
        let request = self.request().await?;
        if request.get("MessageName").and_then(Value::as_string) != Some(name) {
            return Err(format!("not {name}").into());
        }
        Ok(request)
    }

    async fn request(&mut self) -> Done<Dictionary> {
        let message = self.expect("DLMessageProcessMessage").await?;
        let request = message.into_iter().nth(1).and_then(Value::into_dictionary);
        Ok(request.ok_or("no request")?)
    }

    async fn process(&mut self, message: Dictionary) -> Done<()> {
        self.write(vec!["DLMessageProcessMessage".into(), message.into()].into())
            .await
    }

    /// Pede e espera pela resposta, que tem de ser boa.
    async fn ask(&mut self, message: Vec<Value>) -> Done<Vec<Value>> {
        self.write(message.into()).await?;
        let answer = self.expect("DLMessageStatusResponse").await?;
        if answer.get(1).and_then(Value::as_signed_integer) != Some(0) {
            return Err("refused".into());
        }
        Ok(answer)
    }

    /// Envia ficheiros. O que tem `true` pára a meio, com um erro.
    async fn upload(&mut self, files: &[(String, Vec<u8>, bool)], done: f64) -> Done<()> {
        let total: usize = files.iter().map(|(_, content, _)| content.len()).sum();
        let message = vec![
            "DLMessageUploadFiles".into(),
            Value::Array(Vec::new()),
            Value::Real(done),
            (total as u64).into(),
        ];
        self.write(message.into()).await?;
        for (path, content, cut) in files {
            self.sized(b"/private/var/mobile/original").await?;
            self.sized(path.as_bytes()).await?;
            let sent = if *cut {
                content.len() / 2
            } else {
                content.len()
            };
            for part in content[..sent].chunks(100_000) {
                self.sized(&[&[0x0c], part].concat()).await?;
            }
            let last: &[u8] = if *cut {
                b"\x0bInput/output error"
            } else {
                &[0]
            };
            self.sized(last).await?;
        }
        self.sized(&[]).await?;
        let answer = self.expect("DLMessageStatusResponse").await?;
        if answer.get(1).and_then(Value::as_signed_integer) != Some(0) {
            return Err("upload refused".into());
        }
        Ok(())
    }

    /// Pede ficheiros ao computador. `None` nos que ele não tem.
    async fn download(&mut self, paths: &[&str]) -> Done<Vec<Option<Vec<u8>>>> {
        let asked: Vec<Value> = paths.iter().map(|path| (*path).into()).collect();
        let message = vec![
            "DLMessageDownloadFiles".into(),
            asked.into(),
            Dictionary::new().into(),
            Value::Real(0.0),
        ];
        self.write(message.into()).await?;
        let mut found = Vec::new();
        loop {
            let path = self.read().await?;
            if path.is_empty() {
                break;
            }
            if paths.get(found.len()).map(|path| path.as_bytes()) != Some(&path) {
                return Err("another file".into());
            }
            let mut content = Vec::new();
            found.push(loop {
                let block = self.read().await?;
                match block.split_first() {
                    Some((0x0c, part)) => content.extend_from_slice(part),
                    Some((0, [])) => break Some(content),
                    Some((0x06, _)) => break None,
                    _ => return Err("not a block".into()),
                }
            });
        }
        let answer = self.expect("DLMessageStatusResponse").await?;
        let code = answer.get(1).and_then(Value::as_signed_integer);
        let expected = if found.iter().all(Option::is_some) {
            0
        } else {
            -13
        };
        if code != Some(expected) || found.len() != paths.len() {
            return Err("not every file".into());
        }
        Ok(found)
    }
}
