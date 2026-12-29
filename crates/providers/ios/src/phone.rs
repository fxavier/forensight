//! Encontrar o iPhone, ser aceite por ele e saber que telefone é.

use std::{
    fmt,
    future::Future,
    pin::{Pin, pin},
    sync::Arc,
    time::{Duration, Instant},
};

use idevice::{
    Idevice, IdeviceError, IdeviceService as _,
    lockdown::LockdownClient,
    pairing_file::PairingFile,
    provider::IdeviceProvider,
    usbmuxd::{Connection, UsbmuxdAddr},
};
use plist::{Dictionary, Value};
use protocol::{BackupPiece, DeviceFailure, DeviceInfo, IphoneInfo, PasswordChange, ReasonCode};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    runtime::{Builder, Runtime},
    time::{sleep, timeout},
};

use crate::{PairingKey, Stopped, backup};

/// O nome com que nos apresentamos ao telefone e ao serviço da Apple.
const LABEL: &str = "forensight";
/// De quanto em quanto se diz que ainda se espera.
pub(crate) const TICK: Duration = Duration::from_millis(500);
/// Bytes de uma resposta ao emparelhamento.
const MAX_REPLY: u32 = 1024 * 1024;

/// Quanto se espera pelo iPhone. Um backup não tem limite: quem cansa cancela.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// Pela próxima resposta.
    pub answer: Duration,
    /// Por alguém que o desbloqueie e toque em «Confiar».
    pub person: Duration,
    /// Antes de voltar a perguntar.
    pub pause: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(60),
            person: Duration::from_secs(120),
            pause: Duration::from_secs(1),
        }
    }
}

/// Um iPhone ligado por cabo.
pub struct Found {
    /// O que o serviço da Apple diz, antes de se falar com o telefone.
    pub udid: String,
    pub provider: Arc<dyn IdeviceProvider>,
}

impl Found {
    /// Se é este. O serviço da Apple pode dar o nome sem o traço.
    #[must_use]
    pub fn is(&self, udid: &str) -> bool {
        let plain = |udid: &str| udid.replace('-', "").to_ascii_lowercase();
        plain(&self.udid) == plain(udid)
    }
}

/// Os iPhones que o serviço da Apple desta máquina vê por USB. Os que ele alcança pela rede não contam.
///
/// # Errors
/// [`DeviceFailure::AppleServiceMissing`] se ele não atender.
pub fn connected() -> Result<Vec<Found>, DeviceFailure> {
    let runtime = runtime()?;
    // Nunca o endereço de uma variável do ambiente: podia ser outra máquina.
    let address = UsbmuxdAddr::default();
    let listed = async {
        let missing = |_| DeviceFailure::AppleServiceMissing;
        let mut service = address.connect(0).await.map_err(missing)?;
        service.get_devices().await.map_err(missing)
    };
    let listed = runtime.block_on(async { timeout(Duration::from_secs(10), listed).await });
    let found = listed.map_err(|_| DeviceFailure::AppleServiceMissing)??;
    let found = found.into_iter();
    Ok(found
        .filter(|phone| phone.connection_type == Connection::Usb)
        .map(|phone| Found {
            udid: phone.udid.clone(),
            provider: Arc::new(phone.to_provider(address.clone(), LABEL)),
        })
        .collect())
}

fn runtime() -> Result<Runtime, DeviceFailure> {
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.map_err(|_| DeviceFailure::WorkerFailed)
}

/// O telefone, com o que é preciso para abrir uma sessão com ele.
#[derive(Clone)]
struct Paired {
    provider: Arc<dyn IdeviceProvider>,
    record: PairingFile,
}

impl fmt::Debug for Paired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Paired")
    }
}

impl IdeviceProvider for Paired {
    fn connect(
        &self,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Idevice, IdeviceError>> + Send>> {
        self.provider.connect(port)
    }

    fn label(&self) -> &str {
        self.provider.label()
    }

    /// A nossa, e não a que o serviço da Apple guarda.
    fn get_pairing_file(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<PairingFile, IdeviceError>> + Send>> {
        let record = self.record.clone();
        Box::pin(async { Ok(record) })
    }
}

/// Um iPhone que aceitou este computador.
pub struct Iphone {
    runtime: Runtime,
    patience: Patience,
    paired: Paired,
    info: DeviceInfo,
    /// O que ele diz de si, para o ficheiro que descreve o backup.
    values: Dictionary,
}

impl Iphone {
    /// Liga-se, e espera que alguém confie neste computador se for a primeira vez. `alive` é chamada enquanto se
    /// espera, e devolve `false` para desistir.
    ///
    /// # Errors
    /// Porque não se conseguiu.
    pub fn connect(
        found: Found,
        key: &PairingKey,
        patience: Patience,
        alive: &mut dyn FnMut() -> bool,
    ) -> Result<Self, DeviceFailure> {
        let runtime = runtime()?;
        let mut wait = Wait { patience, alive };
        let (record, info, values) = runtime.block_on(async {
            let mut lockdown = wait
                .answer(LockdownClient::connect(&*found.provider))
                .await?;
            let device_key = wait
                .answer(lockdown.get_value(Some("DevicePublicKey"), None))
                .await?;
            let device_key = device_key.as_data().ok_or(DeviceFailure::Lost)?;
            let record = key.record(device_key).map_err(|_| DeviceFailure::Lost)?;
            match wait.next(lockdown.start_session(&record)).await? {
                Ok(_) => {}
                // Ainda não confia neste computador, ou deixou de confiar.
                Err(IdeviceError::InvalidHostID | IdeviceError::UnknownErrorType(_)) => {
                    wait.trusted(&*found.provider, &record, device_key).await?;
                    let again = LockdownClient::connect(&*found.provider);
                    lockdown = wait.answer(again).await?;
                    wait.answer(lockdown.start_session(&record)).await?;
                }
                Err(error) => return Err(lost(&error)),
            }
            let values = wait.answer(lockdown.get_value(None, None)).await?;
            let values = values.into_dictionary().ok_or(DeviceFailure::Lost)?;
            let domain = "com.apple.mobile.backup";
            let encrypts = lockdown.get_value(Some("WillEncrypt"), Some(domain));
            let encrypts = match wait.next(encrypts).await? {
                Ok(value) => value.as_boolean(),
                // Respondeu, e não há valor nenhum: nunca se definiu uma.
                Err(IdeviceError::UnexpectedResponse(why)) if why.starts_with("missing Value") => {
                    Some(false)
                }
                Err(_) => None,
            };
            let disk = lockdown.get_value(None, Some("com.apple.disk_usage"));
            let disk = wait.next(disk).await?.ok().and_then(Value::into_dictionary);
            let info = describe(&values, encrypts, disk.as_ref());
            // Já se disse tudo: só assim se fecha a sessão sem que ele estranhe.
            let _ = wait.next(lockdown.stop_session()).await?;
            Ok::<_, DeviceFailure>((record, info.ok_or(DeviceFailure::Lost)?, values))
        })?;
        Ok(Self {
            runtime,
            patience,
            paired: Paired {
                provider: found.provider,
                record,
            },
            info,
            values,
        })
    }

    #[must_use]
    pub const fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// Põe esta palavra-passe do backup, ou tira-a. Só a põe se o iPhone disse, ao ligar, que não tinha nenhuma.
    pub fn change_password(
        &self,
        password: &str,
        set: bool,
        alive: &mut dyn FnMut() -> bool,
    ) -> PasswordChange {
        let Some(iphone) = &self.info.iphone else {
            return PasswordChange::Refused;
        };
        if set && iphone.encrypts_backup != Some(false) {
            return PasswordChange::Refused;
        }
        let (phone, person) = (&self.paired, self.patience.person);
        let change = backup::change_password(phone, &iphone.udid, password, set, person, alive);
        self.runtime.block_on(change)
    }

    /// Pede um backup completo e entrega cada pedaço a `sink`, que devolve `false` para desistir. `None` se o iPhone
    /// o deu por acabado; senão, porquê.
    ///
    /// # Errors
    /// Se `sink` desistiu.
    pub fn backup(
        &self,
        free_bytes: u64,
        sink: &mut dyn FnMut(BackupPiece<'_>) -> bool,
    ) -> Result<Option<ReasonCode>, Stopped> {
        let Some(iphone) = &self.info.iphone else {
            return Ok(Some(ReasonCode::WorkerFailed));
        };
        let request = backup::Request {
            phone: &self.paired,
            udid: &iphone.udid,
            info: backup::describe(&self.values, &iphone.udid),
            free_bytes,
        };
        self.runtime.block_on(backup::run(request, sink))
    }
}

/// Espera por `work`, e chama `alive` de quando em quando. `None` se ela já não quiser.
pub(crate) async fn watched<T>(
    work: impl Future<Output = T>,
    alive: &mut dyn FnMut() -> bool,
) -> Option<T> {
    let mut work = pin!(work);
    loop {
        // O futuro continua onde estava: só se deixa de esperar por ele um instante.
        if let Ok(done) = timeout(TICK, &mut work).await {
            return Some(done);
        }
        if !alive() {
            return None;
        }
    }
}

struct Wait<'a> {
    patience: Patience,
    alive: &'a mut dyn FnMut() -> bool,
}

impl Wait<'_> {
    /// O que o telefone respondeu, mesmo que seja uma recusa.
    async fn next<T>(&mut self, work: impl Future<Output = T>) -> Result<T, DeviceFailure> {
        let work = timeout(self.patience.answer, work);
        let done = watched(work, self.alive).await;
        done.and_then(Result::ok).ok_or(DeviceFailure::Lost)
    }

    async fn answer<T>(
        &mut self,
        work: impl Future<Output = Result<T, IdeviceError>>,
    ) -> Result<T, DeviceFailure> {
        self.next(work).await?.map_err(|error| lost(&error))
    }

    /// Pede ao telefone que confie neste computador, e espera por quem tem de o desbloquear e aceitar.
    async fn trusted(
        &mut self,
        provider: &dyn IdeviceProvider,
        record: &PairingFile,
        device_key: &[u8],
    ) -> Result<(), DeviceFailure> {
        let request = pair_request(record, device_key).ok_or(DeviceFailure::WorkerFailed)?;
        let started = Instant::now();
        let connected = provider.connect(LockdownClient::LOCKDOWND_PORT);
        let socket = self.answer(connected).await?;
        let mut socket = socket.get_socket().ok_or(DeviceFailure::Lost)?;
        while started.elapsed() < self.patience.person {
            let exchange = async {
                socket.write_all(&request).await.ok()?;
                socket.flush().await.ok()?;
                let size = socket.read_u32().await.ok()?;
                let mut reply = vec![0; usize::try_from(size.min(MAX_REPLY)).ok()?];
                socket.read_exact(&mut reply).await.ok()?;
                plist::from_bytes::<Dictionary>(&reply).ok()
            };
            let reply = self.next(exchange).await?.ok_or(DeviceFailure::Lost)?;
            match reply.get("Error").map(Value::as_string) {
                None => return Ok(()),
                // Está à espera de resposta no ecrã, ou de que o desbloqueiem para a mostrar.
                Some(Some("PairingDialogResponsePending" | "PasswordProtected")) => {
                    let pause = self.patience.pause;
                    let paused = watched(sleep(pause), self.alive).await;
                    paused.ok_or(DeviceFailure::Lost)?;
                }
                Some(Some("UserDeniedPairing")) => return Err(DeviceFailure::NotAuthorised),
                Some(_) => return Err(DeviceFailure::Lost),
            }
        }
        Err(DeviceFailure::NotAuthorised)
    }
}

/// A razão fica no stderr, para o suporte. Não leva conteúdo do telefone.
fn lost(error: &IdeviceError) -> DeviceFailure {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "forensight-runtime: iphone: {error}");
    DeviceFailure::Lost
}

/// O pedido de emparelhamento, com o tamanho antes. As chaves privadas não saem daqui.
fn pair_request(record: &PairingFile, device_key: &[u8]) -> Option<Vec<u8>> {
    let data = |bytes: Vec<u8>| Value::Data(bytes);
    let mut pair = Dictionary::new();
    let host = data(record.host_certificate.to_pem().ok()?);
    let root = data(record.root_certificate.to_pem().ok()?);
    let device = data(record.device_certificate.to_pem().ok()?);
    pair.insert("DevicePublicKey".into(), data(device_key.to_vec()));
    pair.insert("DeviceCertificate".into(), device);
    pair.insert("HostCertificate".into(), host);
    pair.insert("RootCertificate".into(), root);
    pair.insert("HostID".into(), record.host_id.clone().into());
    pair.insert("SystemBUID".into(), record.system_buid.clone().into());
    let mut options = Dictionary::new();
    options.insert("ExtendedPairingErrors".into(), true.into());
    let mut request = Dictionary::new();
    request.insert("Label".into(), LABEL.into());
    request.insert("Request".into(), "Pair".into());
    request.insert("ProtocolVersion".into(), "2".into());
    request.insert("PairRecord".into(), pair.into());
    request.insert("PairingOptions".into(), options.into());
    let mut text = Vec::new();
    Value::from(request).to_writer_xml(&mut text).ok()?;
    let mut message = u32::try_from(text.len()).ok()?.to_be_bytes().to_vec();
    message.append(&mut text);
    Some(message)
}

/// `None` se não disser quem é.
fn describe(
    values: &Dictionary,
    encrypts_backup: Option<bool>,
    disk: Option<&Dictionary>,
) -> Option<DeviceInfo> {
    let text = |name: &str| visible(values.get(name).and_then(Value::as_string)?);
    let udid = text("UniqueDeviceID")?;
    // Dá o nome a uma pasta e entra em caminhos.
    let plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
    if udid.len() > 64 || !udid.chars().all(plain) {
        return None;
    }
    let bytes = |name: &str| disk?.get(name)?.as_unsigned_integer();
    let used = bytes("TotalDataCapacity")
        .zip(bytes("TotalDataAvailable"))
        .and_then(|(all, free)| all.checked_sub(free));
    let clock = values.get("TimeIntervalSince1970").and_then(Value::as_real);
    // Até ao ano 9999.
    let clock = clock.filter(|seconds| (0.0..253_402_300_800.0).contains(seconds));
    Some(DeviceInfo {
        manufacturer: "Apple".to_owned(),
        model: text("ProductType").unwrap_or_default(),
        android_version: String::new(),
        other_users: None,
        bare_folders: None,
        security_patch: String::new(),
        serial: text("SerialNumber").unwrap_or_default(),
        #[allow(clippy::cast_possible_truncation, reason = "os limites estão acima")]
        clock_ms: clock.map(|seconds| (seconds * 1000.0) as i64),
        iphone: Some(IphoneInfo {
            ios_version: text("ProductVersion").unwrap_or_default(),
            udid,
            encrypts_backup,
            used_bytes: used,
        }),
    })
}

/// Um texto do telefone que se pode mostrar. `None` se não sobrar nada.
fn visible(text: &str) -> Option<String> {
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}
