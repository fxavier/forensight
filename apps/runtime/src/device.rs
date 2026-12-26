//! O telefone ligado por USB (ADR-016): o worker que fala com ele, e o que o broker lhe pede.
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
    DEVICE_LIST, DEVICE_OPEN, DeviceFailure, DeviceInfo, DeviceListed, DeviceOpened, DeviceRef,
    ErrorCode, FrameKind, FramingError, ITEM_READ, Id, ItemRead, MAX_SCAN, Message, MessageType,
    OpenDeviceRequest, Outcome, Payload, PlanItem, ReasonCode, Request, SCAN_PART, ScanPart,
    Secret, from_payload, read_frame, to_payload, write_frame,
};
use provider_android::{AdbKey, Fault, ListStop, Patience, Phone, Pipe, ReadStop};
use serde::Serialize;

use crate::{acquire::requests, ingest::Worker};

/// Bytes da lista em cada frame.
const LIST_PART: usize = 256 * 1024;
/// Quem não pede a parte seguinte neste tempo desistiu.
const ABANDONED: Duration = Duration::from_secs(30);

// ---- Worker ----

/// Procura o telefone no USB. Só pode haver um.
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

/// Atende o broker pelo stdin e pelo stdout, até ele fechar o canal. `find` abre o telefone: nos testes,
/// um falso.
pub fn device<P: Pipe>(find: impl FnMut() -> Result<P, DeviceFailure>) -> ExitCode {
    let Some(requests) = requests(&[DEVICE_OPEN, DEVICE_LIST, ITEM_READ]) else {
        return ExitCode::FAILURE;
    };
    let mut held = Held {
        find,
        key: None,
        phone: None,
    };
    for request in requests {
        if held.serve(&request).is_none() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

struct Held<P, F> {
    find: F,
    key: Option<(Secret, AdbKey)>,
    phone: Option<Phone<P>>,
}

impl<P: Pipe, F: FnMut() -> Result<P, DeviceFailure>> Held<P, F> {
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
                let failure = self.list()?;
                answer(request, &DeviceListed { failure })
            }
            _ => {
                let failure = self.read(&from_payload(payload).ok()?)?;
                answer(request, &ItemRead { failure })
            }
        }
    }

    /// Liga-se, ou confirma que ainda está ligado ao mesmo.
    fn open(&mut self, request: &OpenDeviceRequest) -> Result<DeviceInfo, DeviceFailure> {
        let expected = |info: &DeviceInfo| {
            let wanted = request.device_ref.as_ref();
            wanted.is_none_or(|wanted| *wanted == info.reference())
        };
        if let Some(mut phone) = self.phone.take()
            && expected(phone.info())
            && phone.answers()
        {
            return Ok(self.phone.insert(phone).info().clone());
        }
        if self.key.as_ref().is_none_or(|(of, _)| *of != request.key) {
            let seed = hex::decode(request.key.expose()).ok();
            let key = seed
                .and_then(|seed| seed.try_into().ok())
                .and_then(AdbKey::from_seed)
                .ok_or(DeviceFailure::WorkerFailed)?;
            self.key = Some((request.key.clone(), key));
        }
        let (_, key) = self.key.as_ref().ok_or(DeviceFailure::WorkerFailed)?;
        let pipe = (self.find)()?;
        // Um frame vazio diz ao broker que ainda se espera; se ele já não o aceitar, pára-se.
        let alive = Box::new(|| data(&[]).is_ok());
        let phone =
            Phone::connect(pipe, key, Patience::default(), alive).map_err(|fault| match fault {
                Fault::NotAuthorised => DeviceFailure::NotAuthorised,
                Fault::Lost | Fault::Stopped => DeviceFailure::Lost,
            })?;
        // Sem número de série não se sabe se voltou o mesmo.
        let unknown = request.device_ref.is_some() && phone.info().serial.is_empty();
        if unknown || !expected(phone.info()) {
            return Err(DeviceFailure::OtherDevice);
        }
        Ok(self.phone.insert(phone).info().clone())
    }

    fn list(&mut self) -> Option<Option<DeviceFailure>> {
        let Some(phone) = &mut self.phone else {
            return Some(Some(DeviceFailure::Lost));
        };
        let mut lines = Vec::new();
        let mut sink = |item| {
            serde_json::to_writer(&mut lines, &item).map_err(|_| Fault::Stopped)?;
            lines.push(b'\n');
            if lines.len() >= LIST_PART {
                data(&lines).map_err(|_| Fault::Stopped)?;
                lines.clear();
            }
            Ok(())
        };
        let failure = match phone.list(&mut sink) {
            Ok(()) => None,
            Err(ListStop::TooMany) => Some(DeviceFailure::TooManyFiles),
            Err(ListStop::Phone(Fault::Stopped)) => return None,
            Err(ListStop::Phone(_)) => Some(DeviceFailure::Lost),
        };
        data(&lines).ok()?;
        if failure.is_some() {
            self.phone = None;
        }
        Some(failure)
    }

    fn read(&mut self, item: &PlanItem) -> Option<Option<ReasonCode>> {
        let gone = Some(Some(ReasonCode::DeviceUnavailable));
        let Some(phone) = &mut self.phone else {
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
    fn ask(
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
    /// Um worker ligado a este telefone.
    pub(crate) fn connect(&self, cancelled: &AtomicBool) -> Result<Worker, ReasonCode> {
        let mut worker = take(&self.slot).map_or_else(|| Worker::start("device"), Ok)?;
        let request = OpenDeviceRequest {
            key: self.key.clone(),
            device_ref: Some(self.reference.clone()),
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

    fn run(&self, key: Secret, slot: &Slot) -> Result<(), DeviceFailure> {
        let failed = DeviceFailure::WorkerFailed;
        let worker = take(slot).map_or_else(|| Worker::start("device"), Ok);
        let mut worker = worker.map_err(|_| failed)?;
        let request = OpenDeviceRequest {
            key,
            device_ref: None,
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
        let DeviceListed { failure } = listed
            .and_then(|payload| from_payload(payload).ok())
            .ok_or(failed)?;
        if let Some(failure) = failure {
            return Err(failure);
        }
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
    /// Começa a ver o telefone ligado, e desiste do que estivesse a ver. Não espera pelo fim.
    pub(crate) fn scan(&mut self, id: Id, key: Secret) -> Result<(), ErrorCode> {
        self.stop();
        let earlier = self.running.take();
        let scan = Arc::new(Scan {
            id,
            state: Mutex::new(Seen {
                text: String::new(),
                ended: None,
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
                let ended = scan.run(key, &slot).err();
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
        let part = ScanPart {
            // Do que falhou não serve nada.
            done: failure.is_some() || (state.ended.is_some() && text.len() == rest.len()),
            text: if failure.is_some() {
                String::new()
            } else {
                text
            },
            failure,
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
