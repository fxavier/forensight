//! O telefone ligado por USB, Android (ADR-016) ou iPhone (ADR-026): o worker que fala com ele, e o que o broker lhe pede.
//!
//! O worker recebe a chave com que o telefone reconhece este computador, e nenhuma do cofre. O broker
//! guarda-o ligado entre a procura e a extração, para que o telefone não pergunte duas vezes.

use std::{
    io::{self, Write},
    process::ExitCode,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use protocol::{
    BACKUP_INFO, BackupPiece, BackupRequest, ChangePasswordRequest, DEVICE_BACKUP, DEVICE_LIST,
    DEVICE_OPEN, DEVICE_PASSWORD, DeviceBackedUp, DeviceFailure, DeviceInfo, DeviceListed,
    DeviceOpened, DeviceRef, ErrorCode, FoundItem, FrameKind, FramingError, ITEM_READ, Id,
    ItemRead, MAX_SCAN, Message, MessageType, OpenDeviceRequest, Outcome, PasswordChange,
    PasswordChanged, Payload, PlanItem, ReasonCode, RemovePassword, Request, SCAN_PART, ScanPart,
    Secret, from_payload, read_frame, to_payload, write_frame,
};
use provider_android::{AdbKey, Fault, ListStop, Phone, Pipe, ReadStop};
use provider_ios::{Found, Iphone, PairingKey};
use serde::Serialize;

use crate::{acquire::requests, ingest::Worker};

/// Bytes da lista em cada frame.
const LIST_PART: usize = 256 * 1024;
/// Quem não pede a parte seguinte neste tempo desistiu.
const ABANDONED: Duration = Duration::from_secs(30);

// ---- Worker ----

/// Procura um Android no USB. Só pode haver um.
///
/// # Errors
/// Porque não se conseguiu abrir.
pub fn usb_phone() -> Result<impl Pipe, DeviceFailure> {
    let phones = platform_usb::phones().map_err(|_| DeviceFailure::NoAccess)?;
    let phone = match phones.as_slice() {
        [] => return Err(DeviceFailure::NotFound),
        [phone] => phone,
        _ => return Err(DeviceFailure::SeveralDevices),
    };
    phone.open().map_err(|error| match error {
        platform_usb::OpenError::Busy => DeviceFailure::Busy,
        platform_usb::OpenError::NoAccess => DeviceFailure::NoAccess,
        platform_usb::OpenError::Gone => DeviceFailure::Lost,
    })
}

/// Atende o broker pelo stdin e pelo stdout, até ele fechar o canal. `android` abre o que estiver ligado e `iphones`
/// diz quais há: nos testes, falsos.
pub fn device<P: Pipe>(
    android: impl FnMut() -> Result<P, DeviceFailure>,
    iphones: impl FnMut() -> Result<Vec<Found>, DeviceFailure>,
) -> ExitCode {
    let Some(requests) = requests(&[
        DEVICE_OPEN,
        DEVICE_LIST,
        DEVICE_BACKUP,
        DEVICE_PASSWORD,
        ITEM_READ,
    ]) else {
        return ExitCode::FAILURE;
    };
    let mut held = Held {
        android,
        iphones,
        seed: None,
        phone: None,
    };
    for request in requests {
        if held.serve(&request).is_none() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// O que está ligado por cabo.
enum Plugged<P> {
    Android(P),
    Iphone(Found),
}

enum Connected<P> {
    Android(Box<Phone<P>>),
    Iphone(Box<Iphone>),
}

struct Held<P, A, I> {
    android: A,
    iphones: I,
    /// A semente, e as chaves que dela já se fizeram: demoram.
    seed: Option<Keys>,
    phone: Option<Connected<P>>,
}

struct Keys {
    seed: Secret,
    adb: Option<AdbKey>,
    pairing: Option<PairingKey>,
}

/// A chave que ainda não se tenha feito desta semente.
fn made<'k, K>(
    key: &'k mut Option<K>,
    seed: &Secret,
    make: fn([u8; 32]) -> Option<K>,
) -> Result<&'k K, DeviceFailure> {
    if key.is_none() {
        let seed = hex::decode(seed.expose()).ok();
        *key = seed.and_then(|seed| seed.try_into().ok()).and_then(make);
    }
    key.as_ref().ok_or(DeviceFailure::WorkerFailed)
}

impl<P, A, I> Held<P, A, I>
where
    P: Pipe,
    A: FnMut() -> Result<P, DeviceFailure>,
    I: FnMut() -> Result<Vec<Found>, DeviceFailure>,
{
    /// `None` se o broker já não ouve ou não cumpriu o contrato.
    fn serve(&mut self, request: &Request) -> Option<()> {
        let payload = request.payload.clone();
        match request.message_type.as_str() {
            DEVICE_OPEN => {
                let opened = match self.open(&from_payload(payload).ok()?) {
                    Ok(device) => DeviceOpened {
                        device: Some(device),
                        failure: None,
                    },
                    Err(failure) => DeviceOpened {
                        device: None,
                        failure: Some(failure),
                    },
                };
                answer(request, &opened)
            }
            DEVICE_LIST => {
                let listed = self.list()?;
                answer(request, &listed)
            }
            DEVICE_BACKUP => {
                let failure = self.backup(&from_payload(payload).ok()?)?;
                answer(request, &DeviceBackedUp { failure })
            }
            DEVICE_PASSWORD => {
                let change = self.password(&from_payload(payload).ok()?);
                answer(request, &PasswordChanged { change })
            }
            _ => {
                let failure = self.read(&from_payload(payload).ok()?)?;
                answer(request, &ItemRead { failure })
            }
        }
    }

    /// Só pode haver um telefone, seja qual for.
    fn find(&mut self) -> Result<Plugged<P>, DeviceFailure> {
        let iphones = (self.iphones)();
        match ((self.android)(), iphones) {
            (Err(DeviceFailure::NotFound), iphones) => {
                let mut iphones = iphones?.into_iter();
                match (iphones.next(), iphones.next()) {
                    (None, _) => Err(DeviceFailure::NotFound),
                    (Some(phone), None) => Ok(Plugged::Iphone(phone)),
                    _ => Err(DeviceFailure::SeveralDevices),
                }
            }
            (_, Ok(iphones)) if !iphones.is_empty() => Err(DeviceFailure::SeveralDevices),
            (android, _) => android.map(Plugged::Android),
        }
    }

    /// Liga-se, ou confirma que ainda está ligado ao mesmo.
    fn open(&mut self, request: &OpenDeviceRequest) -> Result<DeviceInfo, DeviceFailure> {
        let expected = |info: &DeviceInfo| {
            let wanted = request.device_ref.as_ref();
            wanted.is_none_or(|wanted| *wanted == info.reference())
        };
        // A um iPhone volta-se a ligar: a sessão com ele não fica aberta, e ele já confia neste computador.
        if let Some(Connected::Android(mut phone)) = self.phone.take()
            && expected(phone.info())
            && phone.answers()
        {
            let info = phone.info().clone();
            self.phone = Some(Connected::Android(phone));
            return Ok(info);
        }
        let plugged = match &request.udid {
            None => self.find()?,
            Some(udid) => {
                let found = (self.iphones)()?.into_iter().find(|it| it.is(udid));
                Plugged::Iphone(found.ok_or(DeviceFailure::NotFound)?)
            }
        };
        let keys = match self.seed.take() {
            Some(keys) if keys.seed == request.key => keys,
            _ => Keys {
                seed: request.key.clone(),
                adb: None,
                pairing: None,
            },
        };
        let keys = self.seed.insert(keys);
        // Um frame vazio diz ao broker que ainda se espera; se ele já não o aceitar, pára-se.
        let mut alive = || data(&[]).is_ok();
        let (phone, info) = match plugged {
            Plugged::Android(pipe) => {
                let key = made(&mut keys.adb, &keys.seed, AdbKey::from_seed)?;
                let patience = provider_android::Patience::default();
                let phone = Phone::connect(pipe, key, patience, Box::new(alive));
                let phone = phone.map_err(|fault| match fault {
                    Fault::NotAuthorised => DeviceFailure::NotAuthorised,
                    Fault::Lost | Fault::Stopped => DeviceFailure::Lost,
                })?;
                let info = phone.info().clone();
                (Connected::Android(Box::new(phone)), info)
            }
            Plugged::Iphone(found) => {
                let key = made(&mut keys.pairing, &keys.seed, PairingKey::from_seed)?;
                let patience = provider_ios::Patience::default();
                let phone = Iphone::connect(found, key, patience, &mut alive)?;
                let info = phone.info().clone();
                (Connected::Iphone(Box::new(phone)), info)
            }
        };
        // Sem número de série não se sabe se voltou o mesmo.
        let unknown = request.device_ref.is_some() && info.serial.is_empty();
        if unknown || !expected(&info) {
            return Err(DeviceFailure::OtherDevice);
        }
        self.phone = Some(phone);
        Ok(info)
    }

    fn backup(&mut self, request: &BackupRequest) -> Option<Option<ReasonCode>> {
        let Some(Connected::Iphone(phone)) = &self.phone else {
            return Some(Some(ReasonCode::DeviceUnavailable));
        };
        let mut sink = |piece: BackupPiece<'_>| data(&piece.encode()).is_ok();
        phone.backup(request.free_bytes, &mut sink).ok()
    }

    fn password(&self, request: &ChangePasswordRequest) -> PasswordChange {
        let Some(Connected::Iphone(phone)) = &self.phone else {
            return PasswordChange::Unknown;
        };
        let password = request.password.expose();
        phone.change_password(password, request.set, &mut || data(&[]).is_ok())
    }

    fn list(&mut self) -> Option<DeviceListed> {
        let failed = |failure| DeviceListed {
            failure: Some(failure),
            bare_folders: None,
        };
        let mut lines = Vec::new();
        let phone = match &mut self.phone {
            Some(Connected::Android(phone)) => phone,
            // O que há num backup só se sabe ao fazê-lo: confirma-se o backup inteiro.
            Some(Connected::Iphone(phone)) => {
                let item = phone.info().iphone.as_ref().map(|iphone| FoundItem {
                    path: iphone.path(BACKUP_INFO),
                    size_bytes: 0,
                    modified_at_ms: None,
                    rejected: None,
                });
                serde_json::to_writer(&mut lines, &item?).ok()?;
                lines.push(b'\n');
                data(&lines).ok()?;
                return Some(DeviceListed {
                    failure: None,
                    bare_folders: None,
                });
            }
            None => return Some(failed(DeviceFailure::Lost)),
        };
        let mut sink = |item| {
            serde_json::to_writer(&mut lines, &item).map_err(|_| Fault::Stopped)?;
            lines.push(b'\n');
            if lines.len() >= LIST_PART {
                data(&lines).map_err(|_| Fault::Stopped)?;
                lines.clear();
            }
            Ok(())
        };
        let listed = match phone.list(&mut sink) {
            Ok(bare) => DeviceListed {
                failure: None,
                bare_folders: Some(bare),
            },
            Err(ListStop::TooMany) => failed(DeviceFailure::TooManyFiles),
            Err(ListStop::Phone(Fault::Stopped)) => return None,
            Err(ListStop::Phone(_)) => failed(DeviceFailure::Lost),
        };
        data(&lines).ok()?;
        if listed.failure.is_some() {
            self.phone = None;
        }
        Some(listed)
    }

    fn read(&mut self, item: &PlanItem) -> Option<Option<ReasonCode>> {
        let gone = Some(Some(ReasonCode::DeviceUnavailable));
        let Some(Connected::Android(phone)) = &mut self.phone else {
            return gone;
        };
        let mut sink = |bytes: &[u8]| data(bytes).map_err(|_| Fault::Stopped);
        match phone.read(item, &mut sink) {
            Ok(()) => Some(None),
            Err(ReadStop::Item(reason)) => Some(Some(reason)),
            Err(ReadStop::Phone(Fault::Stopped)) => None,
            Err(ReadStop::Phone(_)) => {
                self.phone = None;
                gone
            }
        }
    }
}

fn data(bytes: &[u8]) -> Result<(), FramingError> {
    write_frame(&mut io::stdout().lock(), FrameKind::Data, bytes)
}

fn answer(request: &Request, payload: &impl Serialize) -> Option<()> {
    let payload = to_payload(payload).ok()?;
    let response = serde_json::to_vec(&request.respond(Outcome::Payload(payload))).ok()?;
    write_frame(&mut io::stdout().lock(), FrameKind::Control, &response).ok()
}

// ---- Broker ----

impl Worker {
    /// Faz um pedido e entrega os bytes que vierem antes da resposta. `None` se o worker deixou de
    /// servir, ou se `sink` já não os quer.
    pub(crate) fn ask(
        &mut self,
        message_type: &str,
        payload: Payload,
        sink: &mut dyn FnMut(&[u8]) -> Option<()>,
    ) -> Option<Payload> {
        let message_type = MessageType::try_from(message_type.to_owned()).ok()?;
        let request = Request::new(message_type, Id::random(), payload);
        let bytes = serde_json::to_vec(&request).ok()?;
        write_frame(&mut self.input, FrameKind::Control, &bytes).ok()?;
        loop {
            let frame = read_frame(&mut self.output).ok()??;
            if frame.kind == FrameKind::Data {
                sink(&frame.payload)?;
                continue;
            }
            return match Message::decode(&frame.payload).ok()? {
                Message::Response(response) if response.request_id == request.request_id => {
                    match response.outcome {
                        Outcome::Payload(payload) => Some(payload),
                        Outcome::Error(_) => None,
                    }
                }
                _ => None,
            };
        }
    }

    /// Põe ou tira a palavra-passe do backup. `waiting` como em [`Self::open_phone`].
    pub(crate) fn change_password(
        &mut self,
        password: &Secret,
        set: bool,
        waiting: &mut dyn FnMut() -> Option<()>,
    ) -> PasswordChange {
        let request = ChangePasswordRequest {
            password: password.clone(),
            set,
        };
        let answer = to_payload(&request).ok();
        let answer = answer.and_then(|it| self.ask(DEVICE_PASSWORD, it, &mut |_| waiting()));
        let changed = answer.and_then(|answer| from_payload(answer).ok());
        changed.map_or(PasswordChange::Unknown, |PasswordChanged { change }| change)
    }

    /// Liga-se ao telefone. `waiting` é chamada enquanto se espera, e devolve `None` para desistir.
    fn open_phone(
        &mut self,
        request: &OpenDeviceRequest,
        waiting: &mut dyn FnMut() -> Option<()>,
    ) -> Result<DeviceInfo, DeviceFailure> {
        let failed = DeviceFailure::WorkerFailed;
        let payload = to_payload(request).map_err(|_| failed)?;
        let opened = self
            .ask(DEVICE_OPEN, payload, &mut |_| waiting())
            .ok_or(failed)?;
        match from_payload(opened).map_err(|_| failed)? {
            DeviceOpened {
                device: Some(device),
                failure: None,
            } => Ok(device),
            DeviceOpened { failure, .. } => Err(failure.unwrap_or(failed)),
        }
    }
}

/// O worker ligado ao telefone, enquanto ninguém o usa.
type Slot = Arc<Mutex<Option<Worker>>>;

fn take(slot: &Slot) -> Option<Worker> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// O telefone de uma extração.
pub(crate) struct Source {
    slot: Slot,
    key: Secret,
    reference: DeviceRef,
}

impl Source {
    /// Um worker ligado a este telefone. Com `udid`, não fala com nenhum outro, nem para saber qual é.
    pub(crate) fn connect(
        &self,
        udid: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<Worker, ReasonCode> {
        let mut worker = take(&self.slot).map_or_else(|| Worker::start("device"), Ok)?;
        let request = OpenDeviceRequest {
            key: self.key.clone(),
            device_ref: Some(self.reference.clone()),
            udid: udid.map(str::to_owned),
        };
        let stopped = || cancelled.load(Ordering::Acquire);
        match worker.open_phone(&request, &mut || (!stopped()).then_some(())) {
            Ok(_) => Ok(worker),
            Err(_) if stopped() => Err(ReasonCode::Cancelled),
            Err(failure) => {
                let _ = writeln!(io::stderr(), "forensight-runtime: phone {failure:?}");
                Err(ReasonCode::DeviceUnavailable)
            }
        }
    }
}

/// O que se está a ver num telefone.
struct Scan {
    id: Id,
    state: Mutex<Seen>,
    cancelled: AtomicBool,
}

struct Seen {
    text: String,
    /// `Some` quando acabou, com a falha se houve.
    ended: Option<Option<DeviceFailure>>,
    bare_folders: Option<u64>,
    /// Quando pediram a última parte.
    asked: Instant,
}

impl Scan {
    fn state(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` se já ninguém quer saber.
    fn wanted(&self) -> Option<()> {
        let abandoned = self.state().asked.elapsed() > ABANDONED;
        (!abandoned && !self.cancelled.load(Ordering::Acquire)).then_some(())
    }

    /// Tira a palavra-passe, só ao iPhone dela. Não se insiste: quem pediu vê o que falhou, e volta a pedir.
    fn take_off(
        &self,
        key: Secret,
        slot: &Slot,
        remove: RemovePassword,
    ) -> Result<(), DeviceFailure> {
        let failed = DeviceFailure::WorkerFailed;
        let worker = take(slot).map_or_else(|| Worker::start("device"), Ok);
        let mut worker = worker.map_err(|_| failed)?;
        let request = OpenDeviceRequest {
            key,
            device_ref: Some(remove.device_ref),
            udid: Some(remove.udid),
        };
        worker.open_phone(&request, &mut || self.wanted())?;
        let mut change = worker.change_password(&remove.password, false, &mut || self.wanted());
        if change == PasswordChange::Refused {
            // Podem tê-la tirado no programa da Apple. Só uma ligação nova o diz.
            let again = worker.open_phone(&request, &mut || self.wanted());
            let iphone = again.ok().and_then(|device| device.iphone);
            if iphone.is_some_and(|iphone| iphone.encrypts_backup == Some(false)) {
                change = PasswordChange::Absent;
            }
        }
        let text = serde_json::to_string(&PasswordChanged { change });
        self.state().text = text.map_err(|_| failed)?;
        Ok(())
    }

    fn run(&self, key: Secret, slot: &Slot) -> Result<(), DeviceFailure> {
        let failed = DeviceFailure::WorkerFailed;
        let worker = take(slot).map_or_else(|| Worker::start("device"), Ok);
        let mut worker = worker.map_err(|_| failed)?;
        let request = OpenDeviceRequest {
            key,
            device_ref: None,
            udid: None,
        };
        let device = worker.open_phone(&request, &mut || self.wanted())?;
        let mut line = serde_json::to_string(&device).map_err(|_| failed)?;
        line.push('\n');
        self.state().text = line;
        let mut too_many = false;
        let listed = worker.ask(DEVICE_LIST, Payload::new(), &mut |lines| {
            self.wanted()?;
            let lines = str::from_utf8(lines).ok()?;
            let mut state = self.state();
            too_many = state.text.len() + lines.len() > MAX_SCAN;
            if too_many {
                return None;
            }
            state.text.push_str(lines);
            Some(())
        });
        if too_many {
            return Err(DeviceFailure::TooManyFiles);
        }
        let DeviceListed {
            failure,
            bare_folders,
        } = listed
            .and_then(|payload| from_payload(payload).ok())
            .ok_or(failed)?;
        if let Some(failure) = failure {
            return Err(failure);
        }
        self.state().bare_folders = bare_folders;
        // Com o lugar na mão: quem o esvazia primeiro cancela.
        let mut place = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if self.wanted().is_some() {
            *place = Some(worker);
        }
        Ok(())
    }
}

/// O telefone deste processo. Só se vê um de cada vez.
#[derive(Default)]
pub(crate) struct Devices {
    slot: Slot,
    scan: Option<Arc<Scan>>,
    running: Option<JoinHandle<()>>,
}

impl Devices {
    /// Começa a ver o telefone ligado, ou a tirar-lhe a palavra-passe, e desiste do que estivesse a ver. Não espera
    /// pelo fim.
    pub(crate) fn scan(
        &mut self,
        id: Id,
        key: Secret,
        remove: Option<RemovePassword>,
    ) -> Result<(), ErrorCode> {
        self.stop();
        let earlier = self.running.take();
        let scan = Arc::new(Scan {
            id,
            state: Mutex::new(Seen {
                text: String::new(),
                ended: None,
                bare_folders: None,
                asked: Instant::now(),
            }),
            cancelled: AtomicBool::new(false),
        });
        self.scan = Some(Arc::clone(&scan));
        let slot = Arc::clone(&self.slot);
        let running = thread::Builder::new()
            .name("device".to_owned())
            .spawn(move || {
                // A anterior ainda pode ter o telefone aberto.
                if let Some(earlier) = earlier {
                    let _ = earlier.join();
                }
                let ended = match remove {
                    Some(remove) => scan.take_off(key, &slot, remove),
                    None => scan.run(key, &slot),
                };
                let ended = ended.err();
                scan.state().ended = Some(ended);
            });
        self.running = Some(running.map_err(|_| ErrorCode::InternalError)?);
        Ok(())
    }

    /// O que já se viu, a partir de `offset`.
    pub(crate) fn part(&mut self, id: Id, offset: usize) -> Result<ScanPart, ErrorCode> {
        let violation = ErrorCode::ProtocolViolation;
        let scan = self.scan.as_ref().filter(|scan| scan.id == id);
        let mut state = scan.ok_or(violation)?.state();
        state.asked = Instant::now();
        let rest = state.text.get(offset..).ok_or(violation)?;
        let text = rest.get(..rest.floor_char_boundary(SCAN_PART));
        let text = text.unwrap_or_default().to_owned();
        let failure = state.ended.flatten();
        // Do que falhou não serve nada.
        let done = failure.is_some() || (state.ended.is_some() && text.len() == rest.len());
        let part = ScanPart {
            done,
            text: if failure.is_some() {
                String::new()
            } else {
                text
            },
            failure,
            bare_folders: state.bare_folders.filter(|_| done),
        };
        drop(state);
        if part.done {
            self.scan = None;
        }
        Ok(part)
    }

    /// O telefone de um plano, para o ler.
    pub(crate) fn source(&self, key: Secret, reference: DeviceRef) -> Source {
        Source {
            slot: Arc::clone(&self.slot),
            key,
            reference,
        }
    }

    /// Desiste do que estiver a ver, e larga o telefone.
    pub(crate) fn stop(&mut self) {
        if let Some(scan) = self.scan.take() {
            scan.cancelled.store(true, Ordering::Release);
        }
    }

    /// A sessão acabou: o telefone volta a ficar livre.
    pub(crate) fn release(&mut self) {
        self.stop();
        take(&self.slot);
    }
}
