//! Importações no broker: valida a autorização, recebe os bytes do worker e sela cada objeto.
//!
//! Uma de cada vez, numa thread própria: o broker continua a responder à aplicação e a dar sinais
//! de vida. Se o processo acabar a meio, o journal do cofre diz onde ficou.

use std::{
    collections::{HashMap, HashSet},
    env,
    io::{self, BufRead, BufReader, ErrorKind, Write},
    num::NonZeroU64,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use protocol::{
    ANDROID_PROVIDER, Ack, BackupPassword, BackupPasswordChanged, BeginPackageRequest, ErrorCode,
    Event, EventKind, EventWindow, ExpectedObject, FrameKind, IMPORT_PROVIDER, INGEST_FINISHED,
    INGEST_ITEM_FINISHED, INGEST_OBJECTS_READY, INGEST_PASSWORD, INGEST_PROGRESS, IOS_PROVIDER,
    ITEM_READ, Id, ImportPlan, IngestFinished, IngestProgress, ItemFinished, ItemRead, MAX_ANSWER,
    MAX_PLAN, MediaPart, MediaReadRequest, MediaReadResponse, Message, MessageType,
    OBJECT_VERIFIED, ObjectReady, ObjectVerified, ObjectsReady, OpenedBackup, OpenedCopy, Outcome,
    PACKAGE_FINISHED, PARSE_FINISHED, PARSE_OUTPUT, PackageFailure, PackageFinished,
    PackagePartRequest, ParseFinished, ParseOutput, ParseSource, ParseStop, Parser, PendingObject,
    PendingObjects, PlanItem, PlanPartRequest, ProtocolVersion, ReasonCode, Request, ResumeRequest,
    SEGMENT, Secret, Sha256, Sha256Hex, StartIngestRequest, StartParseRequest, StartParseResponse,
    Timestamp, VerifyFailure, VerifyRequest, from_payload, is_query, read_frame, to_payload,
    write_frame,
};
use serde::Serialize;
use vault::{Batch, Digest, Entry, Pending, State, Vault, VaultError};
use zeroize::Zeroizing;

use crate::{
    backup::{CaseVault, Input},
    broker::{Output, send},
    device::{Devices, Source},
    iphone,
    package::{Draft, Package},
    parse,
    preview::{Order, Previews},
};

/// Intervalo mínimo entre dois sinais de progresso.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// O que se sela de cada vez: até tantos ficheiros, ou tantos bytes. Um ficheiro maior vai sozinho. É também o que se
/// pode ter de ler outra vez depois de uma interrupção.
pub(crate) const BATCH_ITEMS: usize = 64;
pub(crate) const BATCH_BYTES: u64 = 16 * 1024 * 1024;
/// Objetos por apurar em cada resposta, para que ela caiba numa mensagem.
const PENDING_PAGE: usize = 1000;

pub(crate) type VaultKey = Zeroizing<[u8; 32]>;
/// Recebe os bytes já relidos de um objeto; um erro pára a leitura.
type Read<'a> = dyn FnMut(u64) -> Result<(), VaultError> + 'a;

/// As importações deste processo.
pub(crate) struct Ingests<W> {
    output: Output<W>,
    vault: Vault,
    /// Autorizações já usadas.
    // ponytail: só em memória. Um broker novo aceitaria uma repetida até ela expirar, mas só a
    // aplicação lhe fala, e ela nunca a repete. Guardar no cofre se isso mudar.
    used: HashSet<Id>,
    /// Uma janela por importação. São poucas e pequenas: ficam até o processo acabar.
    windows: HashMap<Id, Arc<EventWindow>>,
    busy: Arc<AtomicBool>,
    /// Um plano a chegar em partes, e a sessão a que pertence.
    plan: Option<(Id, String)>,
    /// A última sessão começada, e como a parar.
    current: Option<(Id, Arc<AtomicBool>)>,
    /// Se a aplicação recusou os ficheiros que a última sessão achou.
    refused: Arc<AtomicBool>,
    /// Um pacote à espera dos objetos.
    package: Option<Draft>,
    /// A sessão do último pacote a que se acrescentaram objetos.
    writing: Option<Id>,
    previews: Option<Previews>,
    pub(crate) devices: Devices,
}

/// Quanto se espera, ao acabar o processo, para que um pacote a meio se apague. Menos do que a
/// aplicação espera antes de o matar.
const ABANDON: Duration = Duration::from_secs(3);

/// A aplicação já não está: um pacote a meio não pode ficar no destino, porque pode ter evidência em
/// claro.
impl<W> Drop for Ingests<W> {
    fn drop(&mut self) {
        let Some((session_id, cancelled)) = &self.current else {
            return;
        };
        if self.writing != Some(*session_id) {
            return;
        }
        cancelled.store(true, Ordering::Release);
        let started = Instant::now();
        while self.busy.load(Ordering::Acquire) && started.elapsed() < ABANDON {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl<W: Write + Send + 'static> Ingests<W> {
    pub(crate) fn new(output: Output<W>, vault: Vault) -> Self {
        Self {
            output,
            vault,
            used: HashSet::new(),
            windows: HashMap::new(),
            busy: Arc::new(AtomicBool::new(false)),
            plan: None,
            current: None,
            refused: Arc::default(),
            package: None,
            writing: None,
            previews: None,
            devices: Devices::default(),
        }
    }

    /// Converte uma imagem selada, a par do que estiver a correr. A resposta vai mais tarde.
    pub(crate) fn preview(&mut self, order: Order) -> Result<(), ErrorCode> {
        let previews = match self.previews.take() {
            Some(previews) => previews,
            None => Previews::start(Arc::clone(&self.output), self.vault.clone())?,
        };
        previews.convert(order)?;
        self.previews = Some(previews);
        Ok(())
    }

    /// A sessão mudou: pára o que estiver a meio, e não fica nenhum processo que tenha visto conteúdo dela.
    pub(crate) fn close_previews(&mut self) {
        self.previews = None;
    }

    /// Um pedaço de um ficheiro selado, decifrado. É curto: não precisa de esperar noutra thread.
    pub(crate) fn read(&self, request: &MediaReadRequest, key: &VaultKey) -> MediaReadResponse {
        let vault = CaseVault {
            vault: &self.vault,
            case_id: request.file.case_id,
            key,
        };
        match read_part(&vault, &request.file.source, request.offset) {
            Ok(part) => MediaReadResponse {
                part: Some(part),
                failure: None,
            },
            Err(stop) => MediaReadResponse {
                part: None,
                failure: Some(stop.into()),
            },
        }
    }

    /// Os ficheiros dos casos.
    pub(crate) const fn vault(&self) -> &Vault {
        &self.vault
    }

    /// Junta uma parte ao plano. Uma parte fora do sítio deita-o fora.
    pub(crate) fn add_plan_part(&mut self, part: &PlanPartRequest) -> Result<(), ErrorCode> {
        let so_far = match self.plan.take() {
            _ if part.offset == 0 => String::new(),
            Some((session_id, text))
                if session_id == part.session_id && text.len() == part.offset =>
            {
                text
            }
            _ => return Err(ErrorCode::ProtocolViolation),
        };
        if so_far.len().saturating_add(part.text.len()) > MAX_PLAN {
            return Err(ErrorCode::ProtocolViolation);
        }
        self.plan = Some((part.session_id, so_far + &part.text));
        Ok(())
    }

    /// Pára o trabalho com este identificador, ou deita fora o pacote que ainda não tinha objetos.
    /// Se já acabou, não há nada a fazer.
    pub(crate) fn cancel(&mut self, session_id: Id) {
        self.package.take_if(|draft| draft.id == session_id);
        if let Some((current, cancelled)) = &self.current
            && *current == session_id
        {
            cancelled.store(true, Ordering::Release);
        }
    }

    /// A aplicação não conseguiu registar os ficheiros que esta sessão achou.
    pub(crate) fn refuse(&self, session_id: Id) {
        if self
            .current
            .as_ref()
            .is_some_and(|(id, _)| *id == session_id)
        {
            self.refused.store(true, Ordering::Release);
        }
    }

    /// Confirma que a autorização é para este plano e que ainda serve, sem a gastar.
    pub(crate) fn check(&self, request: &StartIngestRequest) -> Result<ImportPlan, ErrorCode> {
        let grant = &request.grant;
        if self.used.contains(&grant.grant_id) {
            return Err(ErrorCode::GrantConsumed);
        }
        if grant.expires_at.has_passed() {
            return Err(ErrorCode::GrantInvalid);
        }
        let Some((_, text)) = self
            .plan
            .as_ref()
            .filter(|(session_id, _)| *session_id == grant.session_id)
        else {
            return Err(ErrorCode::PlanChanged);
        };
        if Sha256::of(text.as_bytes()) != grant.plan_hash {
            return Err(ErrorCode::PlanChanged);
        }
        let plan: ImportPlan =
            serde_json::from_str(text).map_err(|_| ErrorCode::ProtocolViolation)?;
        if grant.case_id != plan.case_id
            || grant.session_id != plan.session_id
            || grant.provider_id != plan.provider_id
        {
            return Err(ErrorCode::GrantInvalid);
        }
        // Ficheiros deste computador, ou um telefone, que tem de ser o do plano.
        let phone = plan.device.as_ref().map(|plan| &plan.device);
        let device = phone.map(protocol::DeviceInfo::reference);
        let provider = match phone {
            Some(phone) if phone.iphone.is_some() => IOS_PROVIDER,
            Some(_) => ANDROID_PROVIDER,
            None => IMPORT_PROVIDER,
        };
        if plan.provider_id.as_str() != provider {
            return Err(ErrorCode::UnsupportedMethod);
        }
        if grant.device_ref != device {
            return Err(ErrorCode::GrantInvalid);
        }
        // De um iPhone confirma-se o backup inteiro, e nada mais.
        if provider == IOS_PROVIDER && plan.items.len() != 1 {
            return Err(ErrorCode::ProtocolViolation);
        }
        // A palavra-passe vem se o plano a pede, e só então.
        let asked = plan
            .device
            .as_ref()
            .is_some_and(|plan| plan.temporary_password);
        if asked != request.backup_password.is_some() || asked && provider != IOS_PROVIDER {
            return Err(ErrorCode::ProtocolViolation);
        }
        // A aplicação só começa uma de cada vez.
        if self.busy.load(Ordering::Acquire) {
            return Err(ErrorCode::ProtocolViolation);
        }
        Ok(plan)
    }

    /// Gasta a autorização e começa. Não espera pelo fim.
    pub(crate) fn start(
        &mut self,
        correlation_id: Id,
        grant_id: Id,
        plan: ImportPlan,
        phone: Option<Source>,
        password: Option<Secret>,
        vault_key: VaultKey,
    ) -> Result<(), ErrorCode> {
        self.used.insert(grant_id);
        self.plan = None;
        let vault = self.vault.clone();
        self.run(correlation_id, plan.session_id, move |events, cancelled| {
            // `None` se a aplicação já não ouve: o processo está a acabar.
            let _ = import(
                &plan,
                phone.as_ref(),
                password.as_ref(),
                &vault,
                &vault_key,
                events,
                cancelled,
            );
        })
    }

    /// O que ficou por confirmar no cofre de um caso.
    pub(crate) fn pending(&self, case_id: Id) -> Result<PendingObjects, ErrorCode> {
        let (entries, unreadable) = self.vault.open_entries(case_id).map_err(|error| {
            report(&error);
            ErrorCode::StorageUnavailable
        })?;
        Ok(PendingObjects {
            more: entries.len() > PENDING_PAGE,
            objects: entries
                .into_iter()
                .take(PENDING_PAGE)
                .map(|(entry, state)| PendingObject {
                    session_id: entry.session_id,
                    plan_item_id: entry.plan_item_id,
                    object_id: entry.object_id,
                    complete: state != State::Staging,
                })
                .collect(),
            unreadable: u32::try_from(unreadable).unwrap_or(u32::MAX),
        })
    }

    /// Acaba e confirma estes objetos, já completos. Não espera pelo fim.
    pub(crate) fn resume(
        &mut self,
        correlation_id: Id,
        request: ResumeRequest,
        vault_key: VaultKey,
    ) -> Result<(), ErrorCode> {
        if self.busy.load(Ordering::Acquire) {
            return Err(ErrorCode::ProtocolViolation);
        }
        let vault = self.vault.clone();
        self.run(correlation_id, request.resume_id, move |events, _| {
            let _ = resume(&request, &vault, &vault_key, events);
        })
    }

    /// A lista que veio em partes com este identificador.
    pub(crate) fn expected(&mut self, verify_id: Id) -> Result<Vec<ExpectedObject>, ErrorCode> {
        if self.busy.load(Ordering::Acquire) {
            return Err(ErrorCode::ProtocolViolation);
        }
        self.plan
            .take_if(|(id, _)| *id == verify_id)
            .and_then(|(_, text)| serde_json::from_str(&text).ok())
            .ok_or(ErrorCode::ProtocolViolation)
    }

    /// Relê estes objetos e compara-os com o que se esperava. Não espera pelo fim.
    pub(crate) fn verify(
        &mut self,
        correlation_id: Id,
        request: &VerifyRequest,
        expected: Vec<ExpectedObject>,
        vault_key: VaultKey,
    ) -> Result<(), ErrorCode> {
        let vault = self.vault.clone();
        let (id, case_id) = (request.verify_id, request.case_id);
        self.run(correlation_id, id, move |events, cancelled| {
            let read =
                |object, read: &mut Read<'_>| vault.verify(case_id, object, &vault_key, read);
            let _ = verify(id, &expected, &read, events, cancelled);
        })
    }

    /// Analisa um objeto. Devolve o que o vai fazer, sem esperar pelo fim.
    pub(crate) fn parse(
        &mut self,
        correlation_id: Id,
        request: StartParseRequest,
        vault_key: VaultKey,
    ) -> Result<StartParseResponse, ErrorCode> {
        if self.busy.load(Ordering::Acquire) || !is_known(&request) {
            return Err(ErrorCode::ProtocolViolation);
        }
        let started = StartParseResponse {
            parser_version: env!("CARGO_PKG_VERSION").to_owned(),
            module_sha256: parse::module_hash(request.parser),
        };
        let vault = self.vault.clone();
        self.run(correlation_id, request.job_id, move |events, cancelled| {
            let mut opened = Opened::default();
            let stop = analyse(&request, &vault, &vault_key, events, cancelled, &mut opened);
            let finished = ParseFinished {
                job_id: request.job_id,
                stop,
                backup: opened.backup,
                copy: opened.copy,
            };
            let _ = events.emit(PARSE_FINISHED, &finished);
        })?;
        Ok(started)
    }

    /// Cria o ficheiro de um pacote. Devolve o código que o abre, se for cifrado.
    pub(crate) fn begin_package(
        &mut self,
        request: BeginPackageRequest,
        vault_key: VaultKey,
    ) -> Result<Option<Zeroizing<String>>, ErrorCode> {
        // Um que tenha ficado por acabar já não interessa a ninguém.
        self.package = None;
        let (package, code) = Package::create(request.path.into(), request.sealed, request.files)
            .map_err(|error| {
            report(&error.into());
            ErrorCode::StorageUnavailable
        })?;
        self.package = Some(Draft {
            id: request.package_id,
            case_id: request.case_id,
            vault_key,
            package,
        });
        Ok(code)
    }

    /// Uma parte que não se consiga juntar deita fora o pacote.
    pub(crate) fn add_to_package(&mut self, part: &PackagePartRequest) -> Result<(), ErrorCode> {
        let draft = self.package.take();
        let mut draft = draft
            .filter(|draft| draft.id == part.package_id)
            .ok_or(ErrorCode::ProtocolViolation)?;
        draft
            .package
            .add(part.text.as_bytes())
            .map_err(|error| match error.kind() {
                ErrorKind::InvalidInput => ErrorCode::ProtocolViolation,
                _ => {
                    report(&error.into());
                    ErrorCode::StorageUnavailable
                }
            })?;
        self.package = Some(draft);
        Ok(())
    }

    /// Acrescenta os objetos ao pacote. Não espera pelo fim.
    pub(crate) fn write_package(
        &mut self,
        correlation_id: Id,
        package_id: Id,
    ) -> Result<(), ErrorCode> {
        let draft = self.package.take();
        let expected = self.expected(package_id)?;
        let draft = draft
            .filter(|draft| draft.id == package_id && draft.package.is_ready())
            .ok_or(ErrorCode::ProtocolViolation)?;
        let vault = self.vault.clone();
        self.writing = Some(package_id);
        self.run(correlation_id, package_id, move |events, cancelled| {
            let finished = fill_package(draft, &expected, &vault, events, cancelled);
            let _ = events.emit(PACKAGE_FINISHED, &finished);
        })
    }

    /// Faz `work` numa thread própria e diz quando acabou.
    fn run(
        &mut self,
        correlation_id: Id,
        session_id: Id,
        work: impl FnOnce(&Events<W>, &AtomicBool) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.current = Some((session_id, Arc::clone(&cancelled)));
        self.refused = Arc::default();
        let window = Arc::new(EventWindow::default());
        self.windows.insert(correlation_id, Arc::clone(&window));
        let events = Events {
            output: Arc::clone(&self.output),
            window,
            correlation_id,
            refused: Arc::clone(&self.refused),
        };
        let busy = Arc::clone(&self.busy);
        busy.store(true, Ordering::Release);
        thread::Builder::new()
            .name("ingest".to_owned())
            .spawn(move || {
                work(&events, &cancelled);
                // Antes do evento: ao recebê-lo, a aplicação pode começar outra.
                busy.store(false, Ordering::Release);
                let _ = events.emit(INGEST_FINISHED, &IngestFinished { session_id });
            })
            .map_err(|_| {
                self.busy.store(false, Ordering::Release);
                ErrorCode::InternalError
            })?;
        Ok(())
    }

    pub(crate) fn commit(&self, case_id: Id, objects: &[Id]) -> Result<(), ErrorCode> {
        self.vault.commit(case_id, objects).map_err(|error| {
            report(&error);
            ErrorCode::StorageUnavailable
        })
    }

    /// `false` se a confirmação não corresponder a nada que se tenha enviado.
    pub(crate) fn acknowledge(&self, ack: &Ack) -> bool {
        self.windows
            .get(&ack.correlation_id)
            .is_some_and(|window| window.acknowledge(ack.sequence).is_ok())
    }
}

fn read_part(
    vault: &CaseVault<'_>,
    source: &ParseSource,
    offset: u64,
) -> Result<MediaPart, ParseStop> {
    let mut input = vault.open(source)?;
    let size = input.size();
    if offset >= size {
        return Ok(MediaPart::new(size, &[]));
    }
    let index = u32::try_from(offset / SEGMENT).map_err(|_| ParseStop::Altered)?;
    let segment = input.segment(index).map_err(parse::lost)?;
    let from = usize::try_from(offset % SEGMENT).map_err(|_| ParseStop::Altered)?;
    // Vazio aqui, quem lê pensava que tinha chegado ao fim.
    let part = segment.get(from..).filter(|part| !part.is_empty());
    let part = part.ok_or(ParseStop::Altered)?;
    let part = part.get(..MediaPart::MAX).unwrap_or(part);
    Ok(MediaPart::new(size, part))
}

/// Eventos de uma importação, numerados e com contrapressão.
pub(crate) struct Events<W> {
    output: Output<W>,
    window: Arc<EventWindow>,
    correlation_id: Id,
    refused: Arc<AtomicBool>,
}

impl<W: Write> Events<W> {
    /// `None` se o canal fechou.
    fn emit(&self, message_type: &str, payload: &impl Serialize) -> Option<()> {
        self.send(message_type, payload).map(drop)
    }

    /// Só devolve depois de a aplicação ter feito o que o evento pede: `false` se ela não conseguiu. `None` se o canal
    /// fechou.
    pub(crate) fn emit_and_wait(
        &self,
        message_type: &str,
        payload: &impl Serialize,
    ) -> Option<bool> {
        self.window.wait_for(self.send(message_type, payload)?)?;
        Some(!self.refused.load(Ordering::Acquire))
    }

    fn send(&self, message_type: &str, payload: &impl Serialize) -> Option<NonZeroU64> {
        let sequence = self.window.reserve()?;
        let event = Event {
            protocol_version: ProtocolVersion::current(),
            kind: EventKind::Event,
            message_type: MessageType::try_from(message_type.to_owned()).ok()?,
            correlation_id: self.correlation_id,
            sequence,
            occurred_at: Timestamp::now().ok()?,
            payload: to_payload(payload).ok()?,
        };
        send(&self.output, &event).ok()?;
        Some(sequence)
    }

    fn objects_ready(&self, sealed: &[(Entry, Digest)]) -> Option<()> {
        let objects = sealed.iter().map(|(entry, digest)| ObjectReady {
            session_id: entry.session_id,
            plan_item_id: entry.plan_item_id,
            object_id: entry.object_id,
            sha256: Sha256Hex::from_digest(&digest.sha256),
            size_bytes: digest.size,
        });
        let objects = objects.collect();
        self.emit(INGEST_OBJECTS_READY, &ObjectsReady { objects })
    }

    pub(crate) fn password(&self, session_id: Id, state: BackupPassword) -> Option<()> {
        let changed = BackupPasswordChanged { session_id, state };
        self.emit(INGEST_PASSWORD, &changed)
    }

    pub(crate) fn item_failed(&self, entry: &Entry, reason_code: ReasonCode) -> Option<()> {
        self.emit(
            INGEST_ITEM_FINISHED,
            &ItemFinished {
                session_id: entry.session_id,
                plan_item_id: entry.plan_item_id,
                reason_code,
                quarantined_object_id: (reason_code == ReasonCode::IntegrityCheckFailed)
                    .then_some(entry.object_id),
            },
        )
    }
}

/// Quanto já se fez, dito à aplicação sem a inundar.
pub(crate) struct Meter<'a, W> {
    pub(crate) events: &'a Events<W>,
    progress: IngestProgress,
    last: Instant,
}

#[cfg(test)]
impl Events<Vec<u8>> {
    /// Uma aplicação que confirma o primeiro evento, e que recusa ou não o que ele pede.
    pub(crate) fn answering(refused: bool) -> Self {
        let events = Self {
            output: Arc::default(),
            window: Arc::default(),
            correlation_id: Id::random(),
            refused: Arc::new(AtomicBool::new(refused)),
        };
        let window = Arc::clone(&events.window);
        thread::spawn(move || {
            while window.acknowledge(NonZeroU64::MIN).is_err() {
                thread::yield_now();
            }
        });
        events
    }
}

impl<'a, W: Write> Meter<'a, W> {
    pub(crate) fn of(events: &'a Events<W>, session_id: Id) -> Self {
        Self {
            events,
            progress: IngestProgress {
                session_id,
                done_bytes: 0,
                total_bytes: 0,
            },
            last: Instant::now(),
        }
    }
}

impl<W: Write> Meter<'_, W> {
    pub(crate) fn set(&mut self, done_bytes: u64) {
        self.progress.done_bytes = done_bytes;
        if self.last.elapsed() >= PROGRESS_INTERVAL && self.events.window.has_room() {
            self.last = Instant::now();
            // Se o canal fechou, dá-se por isso no próximo resultado.
            let _ = self.events.emit(INGEST_PROGRESS, &self.progress);
        }
    }

    fn add(&mut self, bytes: u64) {
        self.set(self.progress.done_bytes.saturating_add(bytes));
    }
}

/// O trabalho de um item: lê-lo e confirmá-lo.
fn work(item: &PlanItem) -> u64 {
    if item.rejected.is_some() {
        0
    } else {
        item.size_bytes.saturating_mul(2)
    }
}

fn import(
    plan: &ImportPlan,
    phone: Option<&Source>,
    password: Option<&Secret>,
    vault: &Vault,
    vault_key: &VaultKey,
    events: &Events<impl Write>,
    cancelled: &AtomicBool,
) -> Option<()> {
    let mut worker = None;
    let mut meter = Meter::of(events, plan.session_id);
    meter.progress.total_bytes = plan.items.iter().map(work).fold(0, u64::saturating_add);
    if let Some((iphone, phone)) = plan
        .device
        .as_ref()
        .and_then(|it| it.device.iphone.as_ref())
        .zip(phone)
    {
        meter.progress.total_bytes = iphone::WHOLE;
        return iphone::import(
            plan, iphone, phone, password, vault, vault_key, &mut meter, cancelled,
        );
    }
    let mut before: u64 = 0;
    // Primeiro o que o plano já recusa: assim o motivo fica no caso, mesmo que se pare a seguir.
    let (rejected, readable): (Vec<_>, Vec<_>) =
        plan.items.iter().partition(|item| item.rejected.is_some());
    for item in rejected {
        if let Some(reason_code) = item.rejected {
            events.item_failed(&new_entry(plan, item), reason_code)?;
        }
    }
    let mut left = readable.as_slice();
    // O que falta fica por tentar, e é assim que a aplicação o tem.
    while !left.is_empty() && !cancelled.load(Ordering::Acquire) {
        let (batch, rest) = left.split_at(batch_length(left));
        left = rest;
        let items = batch.iter().map(|item| (*item, new_entry(plan, item)));
        let mut job = Job {
            vault,
            vault_key,
            cancelled,
            meter: &mut meter,
            phone,
            lost: false,
        };
        job.import_batch(&items.collect::<Vec<_>>(), &mut worker)?;
        if job.lost {
            break;
        }
        let done = batch.iter().map(|item| work(item));
        before = done.fold(before, u64::saturating_add);
        meter.set(before);
    }
    Some(())
}

pub(crate) fn new_entry(plan: &ImportPlan, item: &PlanItem) -> Entry {
    Entry {
        case_id: plan.case_id,
        session_id: plan.session_id,
        plan_item_id: item.plan_item_id,
        object_id: Id::random(),
    }
}

/// Quantos destes itens se selam de uma vez. Pelo menos um.
fn batch_length(items: &[&PlanItem]) -> usize {
    let mut bytes: u64 = 0;
    let fits = |item: &&&PlanItem| {
        bytes = bytes.saturating_add(item.size_bytes);
        bytes <= BATCH_BYTES
    };
    let count = items.iter().take(BATCH_ITEMS).take_while(fits).count();
    count.max(1).min(items.len())
}

/// Um objeto que não se consiga ler agora fica como está, para outra vez.
fn resume(
    request: &ResumeRequest,
    vault: &Vault,
    vault_key: &VaultKey,
    events: &Events<impl Write>,
) -> Option<()> {
    let wanted: HashSet<Id> = request.object_ids.iter().copied().collect();
    let (mut entries, _) = vault
        .open_entries(request.case_id)
        .inspect_err(report)
        .ok()?;
    entries.retain(|(entry, _)| wanted.contains(&entry.object_id));
    let sizes = entries.iter().map(|(entry, _)| vault.stored_size(entry));
    let mut meter = Meter {
        events,
        progress: IngestProgress {
            session_id: request.resume_id,
            done_bytes: 0,
            total_bytes: sizes.fold(0, u64::saturating_add),
        },
        last: Instant::now(),
    };
    // Um a um: um que a aplicação não consiga registar não prende os outros.
    for (entry, state) in entries {
        match vault.resume((entry, state), vault_key, &mut |bytes| meter.add(bytes)) {
            Ok(Pending::Ready(digest)) => events.objects_ready(&[(entry, digest)])?,
            Ok(Pending::Quarantined) => {
                events.item_failed(&entry, ReasonCode::IntegrityCheckFailed)?;
            }
            // Só se pedem os completos.
            Ok(Pending::Interrupted) => {}
            Err(error) => report(&error),
        }
    }
    Some(())
}

/// Só se diz de um objeto o que se viu: ao parar, aquele em que se ia fica por verificar.
fn verify(
    verify_id: Id,
    expected: &[ExpectedObject],
    read: &dyn Fn(Id, &mut Read<'_>) -> Result<Digest, VaultError>,
    events: &Events<impl Write>,
    cancelled: &AtomicBool,
) -> Option<()> {
    let sizes = expected.iter().map(|object| object.size_bytes);
    let mut meter = Meter {
        events,
        progress: IngestProgress {
            session_id: verify_id,
            done_bytes: 0,
            total_bytes: sizes.fold(0, u64::saturating_add),
        },
        last: Instant::now(),
    };
    let mut before: u64 = 0;
    for object in expected {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let found = read(object.object_id, &mut |bytes| {
            if cancelled.load(Ordering::Acquire) {
                return Err(VaultError::Stopped);
            }
            meter.add(bytes);
            Ok(())
        });
        let Ok(failure) = compare(found, object) else {
            break;
        };
        before = before.saturating_add(object.size_bytes);
        meter.set(before);
        events.emit(
            OBJECT_VERIFIED,
            &ObjectVerified {
                verify_id,
                object_id: object.object_id,
                failure,
            },
        )?;
    }
    Some(())
}

/// O que se abriu antes de analisar.
#[derive(Default)]
struct Opened {
    backup: Option<OpenedBackup>,
    copy: Option<OpenedCopy>,
}

/// Dá ao parser os objetos já autenticados, e à aplicação o que ele disser deles. Devolve porque
/// parou antes do fim.
fn analyse(
    request: &StartParseRequest,
    vault: &Vault,
    vault_key: &VaultKey,
    events: &Events<impl Write>,
    cancelled: &AtomicBool,
    opened: &mut Opened,
) -> Option<ParseStop> {
    let vault = CaseVault {
        vault,
        case_id: request.case_id,
        key: vault_key,
    };
    let mut output = |more, data: &[u8]| {
        events.emit(
            PARSE_OUTPUT,
            &ParseOutput {
                job_id: request.job_id,
                more,
                data: data.to_vec(),
            },
        )
    };
    let meter = |total_bytes| Meter {
        events,
        progress: IngestProgress {
            session_id: request.job_id,
            done_bytes: 0,
            total_bytes,
        },
        last: Instant::now(),
    };
    if reads_many(request.parser) {
        let files = with_keys(&request.sources);
        let mut meter = meter(files.len() as u64);
        let mut progress = |done| meter.set(done);
        return read_many(
            request.parser,
            &files,
            &vault,
            cancelled,
            &mut output,
            &mut progress,
        );
    }
    let mut open = || -> Result<Vec<Option<Input>>, ParseStop> {
        let mut sources = request.sources.iter().map(Option::as_ref);
        let mut inputs = Vec::new();
        if let Some(backup) = &request.backup {
            let database = sources.next().flatten().ok_or(ParseStop::NotABackup)?;
            let input;
            (input, opened.backup) = vault.open_backup(database, backup, cancelled)?;
            inputs.push(Some(input));
        }
        if let Some(request) = &request.copy {
            let copy = sources.next().flatten().ok_or(ParseStop::NotACopy)?;
            let (input, copy) = vault.open_copy(copy, request, cancelled)?;
            opened.copy = Some(copy);
            inputs.push(Some(input));
        }
        for source in sources {
            inputs.push(source.map(|source| vault.open(source)).transpose()?);
        }
        Ok(inputs)
    };
    let mut sources = match open() {
        Ok(sources) => sources,
        // Também se pára a meio de abrir as chaves.
        Err(_) if cancelled.load(Ordering::Acquire) => return Some(ParseStop::Cancelled),
        Err(stop) => return Some(stop),
    };
    let sizes = sources.iter().flatten().map(Input::size);
    let mut meter = meter(sizes.fold(0, u64::saturating_add));
    parse::analyse(
        request.parser,
        &mut sources,
        cancelled,
        &mut output,
        &mut |bytes| meter.add(bytes),
    )
}

/// As fontes, cada uma com as chaves do seu backup.
fn with_keys(sources: &[Option<ParseSource>]) -> Vec<ParseSource> {
    let mut last: Option<String> = None;
    let sources = sources.iter().flatten().cloned();
    sources
        .map(|mut source| {
            if let Some(cipher) = &mut source.cipher {
                last = cipher.keys.take().or(last.take());
                cipher.keys.clone_from(&last);
            }
            source
        })
        .collect()
}

/// Se o parser sabe o que fazer com o que se lhe dá: uma base com o seu WAL e o seu `-journal`, uma cópia, um
/// ficheiro de texto, ou muitos ficheiros. Só há backup numa base.
fn is_known(request: &StartParseRequest) -> bool {
    let sources = request.sources.as_slice();
    match (request.parser, sources, &request.backup, &request.copy) {
        (Parser::Sqlite, [Some(_), _, _], _, None)
        | (Parser::Sqlite, [Some(_), None, None], None, Some(_))
        | (Parser::Plist | Parser::Json | Parser::Xml | Parser::Content, [Some(_)], None, None) => {
            true
        }
        (parser, [Some(_), ..], None, None) => {
            reads_many(parser) && sources.iter().all(Option::is_some)
        }
        _ => false,
    }
}

/// Se o parser lê muitos ficheiros de uma vez, e um que não se consiga ler não pára os outros.
const fn reads_many(parser: Parser) -> bool {
    matches!(
        parser,
        Parser::Exif | Parser::Signature | Parser::Documents | Parser::Likeness
    )
}

/// Dá muitos ficheiros a um parser. Abre-se um de cada vez, porque podem ser milhares; o que não se
/// conseguir ler chega ao parser vazio, e ele di-lo. `progress` recebe quantos já passaram.
fn read_many(
    parser: Parser,
    files: &[ParseSource],
    vault: &CaseVault<'_>,
    cancelled: &AtomicBool,
    output: &mut dyn FnMut(bool, &[u8]) -> Option<()>,
    progress: &mut dyn FnMut(u64),
) -> Option<ParseStop> {
    // `None` é um cifrado que não se abriu: não se volta a tentar, e o parser nunca o vê por decifrar.
    let mut known = Vec::with_capacity(files.len());
    for file in files {
        if cancelled.load(Ordering::Acquire) {
            return Some(ParseStop::Cancelled);
        }
        // Só abrindo um cifrado se sabe onde ele acaba: o parser não pode ver o enchimento como falta.
        known.push(match file.cipher {
            None => Some(file.size_bytes),
            // Uma imagem cortada assim já se diz que não se percebe, e não se volta a pedir.
            Some(_) if parser == Parser::Exif => vault.open(file).ok().map(|input| input.size()),
            Some(_) => vault.plain_size(file),
        });
    }
    let sizes = files.iter().zip(&known);
    let sizes = sizes.map(|(file, known)| Some(known.unwrap_or(file.size_bytes)));
    let sizes: Vec<_> = sizes.collect();
    let mut current: Option<(usize, Option<Input>)> = None;
    let mut segment = |source: usize, index| {
        if current.as_ref().is_none_or(|(open, _)| *open != source) {
            progress(source as u64);
            let file = files.get(source).ok_or(ParseStop::WorkerFailed)?;
            let size = known.get(source).copied().flatten();
            let input = size.and_then(|size| vault.reopen(file, size).ok());
            current = Some((source, input));
        }
        let input = current.as_mut().and_then(|(_, input)| input.as_mut());
        let segment = input.and_then(|input| input.segment(index).ok());
        Ok(segment.unwrap_or_default())
    };
    parse::analyse_with(parser, &sizes, cancelled, output, &mut segment)
}

/// Só sai um pacote com todos os objetos, tal como o caso os registou.
fn fill_package(
    mut draft: Draft,
    expected: &[ExpectedObject],
    vault: &Vault,
    events: &Events<impl Write>,
    cancelled: &AtomicBool,
) -> PackageFinished {
    let written = write_objects(&mut draft, expected, vault, events, cancelled);
    let (failure, object_id, size_bytes) = match written {
        Ok(size_bytes) => (None, None, size_bytes),
        Err((failure, object_id)) => (Some(failure), object_id, 0),
    };
    PackageFinished {
        package_id: draft.id,
        failure,
        object_id,
        size_bytes,
        // Um pacote acabado já não é seu para apagar.
        file_left: draft.package.discard(),
    }
}

/// Acrescenta os objetos, acaba o pacote e devolve o tamanho dele. Senão, diz porquê e em que objeto.
fn write_objects(
    draft: &mut Draft,
    expected: &[ExpectedObject],
    vault: &Vault,
    events: &Events<impl Write>,
    cancelled: &AtomicBool,
) -> Result<u64, (PackageFailure, Option<Id>)> {
    let package = &mut draft.package;
    let not_written = |error: io::Error| {
        report(&error.into());
        (PackageFailure::NotWritten, None)
    };
    let sizes = expected.iter().map(|object| object.size_bytes);
    let mut meter = Meter {
        events,
        progress: IngestProgress {
            session_id: draft.id,
            done_bytes: 0,
            total_bytes: sizes.fold(0, u64::saturating_add),
        },
        last: Instant::now(),
    };
    for object in expected {
        if cancelled.load(Ordering::Acquire) {
            return Err((PackageFailure::Cancelled, None));
        }
        package.start(object).map_err(not_written)?;
        let mut left = object.size_bytes;
        let mut written = Ok(());
        let found = vault.read(draft.case_id, object.object_id, &draft.vault_key, |piece| {
            if cancelled.load(Ordering::Acquire) {
                return Err(VaultError::Stopped);
            }
            // Um objeto maior do que o registado não é um erro de escrita.
            left = left
                .checked_sub(piece.len() as u64)
                .ok_or(VaultError::Integrity)?;
            written = package.write(piece);
            if written.is_err() {
                return Err(VaultError::Stopped);
            }
            meter.add(piece.len() as u64);
            Ok(())
        });
        written.map_err(not_written)?;
        match compare(found, object) {
            Ok(None) => {}
            Ok(Some(failure)) => {
                let failure = match failure {
                    VerifyFailure::Altered => PackageFailure::Altered,
                    VerifyFailure::Missing => PackageFailure::Missing,
                    VerifyFailure::Unreadable => PackageFailure::Unreadable,
                };
                return Err((failure, Some(object.object_id)));
            }
            Err(Stopped) => return Err((PackageFailure::Cancelled, None)),
        }
    }
    package.finish().map_err(not_written)
}

/// Pediu-se para parar a meio.
struct Stopped;

/// Se o que se leu é o que o caso registou.
fn compare(
    found: Result<Digest, VaultError>,
    object: &ExpectedObject,
) -> Result<Option<VerifyFailure>, Stopped> {
    Ok(match found {
        Ok(digest)
            if Sha256Hex::from_digest(&digest.sha256) == object.sha256
                && digest.size == object.size_bytes =>
        {
            None
        }
        Ok(_) | Err(VaultError::Integrity) => Some(VerifyFailure::Altered),
        Err(VaultError::Stopped) => return Err(Stopped),
        Err(VaultError::Io(error)) if error.kind() == ErrorKind::NotFound => {
            Some(VerifyFailure::Missing)
        }
        Err(error) => {
            report(&error);
            Some(VerifyFailure::Unreadable)
        }
    })
}

fn failed(events: &Events<impl Write>, entries: &[Entry], error: VaultError) -> Option<()> {
    let reason_code = storage(error);
    let mut entries = entries.iter();
    entries.try_for_each(|entry| events.item_failed(entry, reason_code))
}

/// Sela o que se guardou num lote, e diz à aplicação como ficou cada um. `None` se ela já não ouve.
pub(crate) fn seal_batch(
    batch: Batch,
    kept: &[Entry],
    vault_key: &VaultKey,
    events: &Events<impl Write>,
    read: &mut dyn FnMut(u64),
) -> Option<()> {
    let sealed = match batch.seal(vault_key, read) {
        Ok(sealed) => sealed,
        Err(error) => return failed(events, kept, error),
    };
    let mut ready = Vec::with_capacity(sealed.len());
    for (entry, result) in sealed {
        match result {
            Ok(digest) => ready.push((entry, digest)),
            Err(error) => failed(events, &[entry], error)?,
        }
    }
    if ready.is_empty() {
        return Some(());
    }
    events.objects_ready(&ready)
}

struct Job<'a, 'b, W> {
    vault: &'a Vault,
    vault_key: &'a VaultKey,
    cancelled: &'a AtomicBool,
    meter: &'a mut Meter<'b, W>,
    /// De onde se lê, se não for deste computador.
    phone: Option<&'a Source>,
    /// O telefone desligou-se: o que falta fica por tentar.
    lost: bool,
}

impl<W: Write> Job<'_, '_, W> {
    /// Lê e sela estes itens de uma vez. `None` se a aplicação já não ouve.
    fn import_batch(
        &mut self,
        items: &[(&PlanItem, Entry)],
        slot: &mut Option<Worker>,
    ) -> Option<()> {
        let events = self.meter.events;
        let entries: Vec<_> = items.iter().map(|(_, entry)| *entry).collect();
        let mut batch = match self.vault.begin(entries.clone()) {
            Ok(batch) => batch,
            Err(error) => return failed(events, &entries, error),
        };
        let mut kept = Vec::with_capacity(items.len());
        for (item, entry) in items {
            if self.lost || self.cancelled.load(Ordering::Acquire) {
                break;
            }
            match self.read_item(&mut batch, item, *entry, slot) {
                Ok(()) => kept.push(*entry),
                Err(reason_code) => {
                    self.lost = reason_code == ReasonCode::DeviceUnavailable;
                    events.item_failed(entry, reason_code)?;
                }
            }
        }
        // Estes estão completos: acaba-se de os selar, mesmo que alguém cancele.
        let mut read = |bytes| self.meter.add(bytes);
        seal_batch(batch, &kept, self.vault_key, events, &mut read)
    }

    /// Lê um ficheiro para o cofre. Se falhar, não fica nada dele no lote.
    fn read_item(
        &mut self,
        batch: &mut Batch,
        item: &PlanItem,
        entry: Entry,
        slot: &mut Option<Worker>,
    ) -> Result<(), ReasonCode> {
        let mut staged = batch.stage(entry, self.vault_key).map_err(storage)?;
        // Só volta ao seu lugar se responder como deve: depois de uma falha, os bytes que ainda
        // viessem pertenceriam a este ficheiro.
        let received = slot
            .take()
            .map_or_else(
                || match self.phone {
                    Some(phone) => phone.connect(None, self.cancelled),
                    None => Worker::start("acquire"),
                },
                Ok,
            )
            .and_then(|mut worker| {
                // ponytail: só se dá por isso ao receber um bloco. Um disco que deixe de responder
                // prende o cancelamento; matar o worker de outra thread resolveria.
                let failure = worker.read(item, &mut |bytes| {
                    if self.cancelled.load(Ordering::Acquire) {
                        return Err(ReasonCode::Cancelled);
                    }
                    self.meter.add(bytes.len() as u64);
                    staged.write(bytes).map_err(storage)
                })?;
                *slot = Some(worker);
                failure.map_or(Ok(()), Err)
            });
        if let Err(reason) = received {
            if let Err(error) = batch.discard(staged) {
                report(&error);
            }
            return Err(reason);
        }
        batch.keep(staged).map_err(storage)
    }
}

/// Um processo que lê ficheiros ou os analisa. Morre ao ser largado, e também se este processo morrer, porque
/// o canal se fecha.
pub(crate) struct Worker {
    pub(crate) child: Child,
    pub(crate) input: ChildStdin,
    pub(crate) output: BufReader<ChildStdout>,
}

impl Worker {
    /// `mode` é o do executável: `acquire`, `device` ou `parse`.
    pub(crate) fn start(mode: &str) -> Result<Self, ReasonCode> {
        let start = || -> io::Result<Option<Self>> {
            let mut command = Command::new(env::current_exe()?);
            command
                .arg(mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                command.creation_flags(CREATE_NO_WINDOW);
            }
            let mut child = command.spawn()?;
            // Se falhar, larga-se o stdin e o worker acaba sozinho.
            platform_process::end_with_this_process(&child)?;
            Ok(child
                .stdin
                .take()
                .zip(child.stdout.take())
                .map(|(input, output)| Self {
                    child,
                    input,
                    output: BufReader::new(output),
                }))
        };
        start().ok().flatten().ok_or(ReasonCode::WorkerFailed)
    }

    /// Entrega o conteúdo de um ficheiro a `sink`. O resultado interior é o que o worker diz do
    /// ficheiro; o exterior, uma falha depois da qual ele já não serve.
    fn read(
        &mut self,
        item: &PlanItem,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ReasonCode>,
    ) -> Result<Option<ReasonCode>, ReasonCode> {
        let failed = ReasonCode::WorkerFailed;
        let request = Request::new(
            MessageType::try_from(ITEM_READ.to_owned()).map_err(|_| failed)?,
            Id::random(),
            to_payload(item).map_err(|_| failed)?,
        );
        let bytes = serde_json::to_vec(&request).map_err(|_| failed)?;
        write_frame(&mut self.input, FrameKind::Control, &bytes).map_err(|_| failed)?;
        // O tamanho de uma resposta do telefone só se sabe no fim.
        let size = (!is_query(&item.path)).then_some(item.size_bytes);
        receive(&mut self.output, request.request_id, size, sink)
    }
}

/// O que o worker responde a um pedido. Não é de confiança: lê ficheiros hostis.
fn receive(
    output: &mut impl BufRead,
    request_id: Id,
    size_bytes: Option<u64>,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ReasonCode>,
) -> Result<Option<ReasonCode>, ReasonCode> {
    let failed = ReasonCode::WorkerFailed;
    let mut received: u64 = 0;
    loop {
        let frame = read_frame(output).map_err(|_| failed)?.ok_or(failed)?;
        if frame.kind == FrameKind::Data {
            received = received.saturating_add(frame.payload.len() as u64);
            // Um worker comprometido não enche o disco com mais do que se confirmou.
            if received > size_bytes.unwrap_or(MAX_ANSWER) {
                return Err(failed);
            }
            sink(&frame.payload)?;
            continue;
        }
        let Ok(Message::Response(response)) = Message::decode(&frame.payload) else {
            return Err(failed);
        };
        let Outcome::Payload(payload) = response.outcome else {
            return Err(failed);
        };
        if response.request_id != request_id {
            return Err(failed);
        }
        let ItemRead { failure } = from_payload(payload).map_err(|_| failed)?;
        return match failure {
            None if size_bytes.is_none_or(|size| received == size) => Ok(None),
            // Só pode falar do ficheiro: do cofre e da integridade sabe o broker.
            Some(
                ReasonCode::SourceNotFound
                | ReasonCode::SourceNotAFile
                | ReasonCode::SourceChanged
                | ReasonCode::SourceUnreadable
                | ReasonCode::PermissionDenied
                | ReasonCode::DeviceUnavailable,
            ) => Ok(failure),
            _ => Err(failed),
        };
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// O que se diz de uma falha do cofre. A razão do sistema fica no stderr, para o suporte.
pub(crate) fn storage(error: VaultError) -> ReasonCode {
    report(&error);
    match error {
        VaultError::Integrity => ReasonCode::IntegrityCheckFailed,
        VaultError::Io(error)
            if matches!(
                error.kind(),
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge
            ) =>
        {
            ReasonCode::StorageFull
        }
        VaultError::Io(_) | VaultError::TooLarge | VaultError::Stopped | VaultError::Internal => {
            ReasonCode::StorageUnavailable
        }
    }
}

pub(crate) fn report(error: &VaultError) {
    // Sem `eprintln!`, que entra em pânico se o stderr estiver fechado.
    let _ = writeln!(io::stderr(), "forensight-runtime: {error}");
}

#[cfg(test)]
mod tests {
    use protocol::{PackageFile, Response};

    use super::*;

    fn source(cipher: Option<(Option<&str>, &str)>) -> ParseSource {
        ParseSource {
            object_id: Id::random(),
            size_bytes: 40_000_000_000,
            cipher: cipher.map(|(keys, file_key)| protocol::BackupCipher {
                keys: keys.map(str::to_owned),
                file_key: file_key.to_owned(),
            }),
        }
    }

    fn parse_request(parser: Parser, sources: Vec<Option<ParseSource>>) -> StartParseRequest {
        StartParseRequest {
            job_id: Id::random(),
            case_id: Id::random(),
            case_key_version: 1,
            wrapped_key: "0".repeat(400),
            parser,
            sources,
            backup: None,
            copy: None,
        }
    }

    /// FILE-001: um lugar vazio trocava os números dos ficheiros seguintes.
    #[test]
    fn many_files_come_without_gaps_and_without_anything_to_open() {
        let some = || Some(source(None));
        for parser in [
            Parser::Exif,
            Parser::Signature,
            Parser::Documents,
            Parser::Likeness,
        ] {
            let known = |sources| is_known(&parse_request(parser, sources));
            assert!(known(vec![some()]) && known(vec![some(), some(), some()]));
            assert!(!known(vec![]) && !known(vec![None]));
            assert!(!known(vec![some(), None]) && !known(vec![some(), None, some()]));
            let mut request = parse_request(parser, vec![some()]);
            request.backup = Some(protocol::OpenBackupRequest {
                manifest: source(None),
                password: None,
            });
            assert!(!is_known(&request));
            request.backup = None;
            request.copy = Some(protocol::OpenCopyRequest {
                key: None,
                key_file: None,
            });
            assert!(!is_known(&request));
        }
        for parser in [Parser::Json, Parser::Image] {
            assert!(!is_known(&parse_request(parser, vec![some(), some()])));
        }
    }

    /// Os que cabem em `REQUEST` (`app-services`), a 160 bytes cada um mais a chave, cabem numa mensagem.
    #[test]
    fn a_full_list_of_files_fits_in_a_message() {
        const REQUEST: usize = 800_000;
        let key = "0".repeat(88);
        let length = |count: usize, cipher| {
            let sources = (0..count).map(|_| Some(source(cipher))).collect();
            let request = parse_request(Parser::Signature, sources);
            serde_json::to_vec(&request).unwrap().len()
        };
        let plain = length(REQUEST / 160, None);
        let sealed = length(REQUEST / (160 + key.len()), Some((None, &key)));
        println!("{plain} e {sealed} bytes");
        for size in [plain, sealed] {
            assert!(size < protocol::MAX_MESSAGE - 50_000, "{size}");
        }
    }

    fn events() -> Events<Vec<u8>> {
        Events {
            output: Arc::default(),
            window: Arc::default(),
            correlation_id: Id::random(),
            refused: Arc::default(),
        }
    }

    fn written(events: &Events<Vec<u8>>) -> String {
        String::from_utf8(events.output.lock().unwrap().clone()).unwrap()
    }

    /// IMP-001: no máximo quatro por segundo, por muitos blocos que cheguem.
    #[test]
    fn progress_is_never_sent_more_than_four_times_a_second() {
        let events = events();
        let started = Instant::now();
        let mut meter = Meter {
            events: &events,
            progress: IngestProgress {
                session_id: Id::random(),
                done_bytes: 0,
                total_bytes: 9,
            },
            last: started,
        };
        while started.elapsed() < PROGRESS_INTERVAL * 3 {
            meter.add(1);
        }
        let sent = written(&events).matches(INGEST_PROGRESS).count();
        let most = started.elapsed().as_millis() / PROGRESS_INTERVAL.as_millis();
        assert!(sent >= 1 && sent as u128 <= most, "{sent} de {most}");
    }

    #[test]
    fn a_batch_is_limited_by_files_and_by_bytes_and_never_empty() {
        let item = |size_bytes| {
            serde_json::from_value::<PlanItem>(serde_json::json!({
                "planItemId": Id::random(), "path": "/a", "sizeBytes": size_bytes,
                "modifiedAtMs": null, "groupId": null, "rejected": null}))
            .unwrap()
        };
        let length = |sizes: &[u64]| {
            let items: Vec<_> = sizes.iter().map(|size| item(*size)).collect();
            batch_length(&items.iter().collect::<Vec<_>>())
        };
        assert_eq!(length(&[0; 200]), BATCH_ITEMS);
        assert_eq!(length(&[1, 2, 3]), 3);
        assert_eq!(length(&[BATCH_BYTES - 1, 1, 1]), 2);
        assert_eq!(length(&[u64::MAX, u64::MAX]), 1);
        assert_eq!(length(&[1, BATCH_BYTES, 1]), 1);
    }

    /// Um plano pode dizer que não lê um ficheiro que existe: o seu nome não o identifica. O motivo
    /// chega à aplicação mesmo que se cancele antes de tudo.
    #[test]
    fn a_rejected_item_is_reported_and_never_opened() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        std::fs::write(&path, "x").unwrap();
        let plan = serde_json::json!({
            "planVersion": "1.0", "caseId": Id::random(), "sessionId": Id::random(),
            "providerId": IMPORT_PROVIDER, "providerVersion": "0.1.0", "sourcePath": path,
            "sourceDescription": "x", "purpose": null, "authorizationReference": null,
            "items": [
                {"planItemId": Id::random(), "path": path, "sizeBytes": 1,
                    "modifiedAtMs": null, "groupId": null, "rejected": null},
                {"planItemId": Id::random(), "path": path, "sizeBytes": 1,
                    "modifiedAtMs": null, "groupId": null, "rejected": "INVALID_PATH"}]});
        let plan: ImportPlan = serde_json::from_value(plan).unwrap();
        let vault = Vault::new(folder.path().join("cases"));
        let key = Zeroizing::new([0; 32]);
        let events = events();
        import(
            &plan,
            None,
            None,
            &vault,
            &key,
            &events,
            &AtomicBool::new(true),
        )
        .unwrap();
        let written = written(&events);
        assert_eq!(
            written.matches(INGEST_ITEM_FINISHED).count(),
            1,
            "{written}"
        );
        assert!(written.contains("INVALID_PATH"), "{written}");
        assert!(!folder.path().join("cases").exists());
    }

    /// Cada motivo é dito como é, um objeto não esconde o seguinte, e o que ficou a meio de uma
    /// paragem não é dado como verificado.
    #[test]
    fn a_verification_only_says_what_it_saw() {
        let digest = Digest {
            sha256: [7; 32],
            size: 5,
        };
        let expected = |size_bytes| ExpectedObject {
            object_id: Id::random(),
            sha256: Sha256Hex::from_digest(&digest.sha256),
            size_bytes,
        };
        let objects: Vec<_> = [5, 6, 5, 5, 5, 5, 5, 5].map(expected).to_vec();
        let stop = AtomicBool::new(false);
        let read = |object, read: &mut Read<'_>| {
            let index = objects.iter().position(|other| other.object_id == object);
            match index.unwrap() {
                2 => Err(VaultError::Integrity),
                3 => Err(VaultError::Io(ErrorKind::NotFound.into())),
                4 => Err(VaultError::Io(ErrorKind::PermissionDenied.into())),
                5 => Ok(Digest {
                    sha256: [8; 32],
                    size: 5,
                }),
                6 => {
                    stop.store(true, Ordering::Release);
                    read(5).map(|()| digest)
                }
                _ => read(5).map(|()| digest),
            }
        };
        let events = events();
        verify(Id::random(), &objects, &read, &events, &stop).unwrap();
        let written = written(&events);
        let failures: Vec<_> = written
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|event| event["type"] == OBJECT_VERIFIED)
            .map(|event| event["payload"]["failure"].as_str().map(str::to_owned))
            .collect();
        let expected = [
            None,
            Some("ALTERED"),
            Some("ALTERED"),
            Some("MISSING"),
            Some("UNREADABLE"),
            Some("ALTERED"),
        ];
        assert_eq!(failures, expected.map(|text| text.map(str::to_owned)));
    }

    /// Dois objetos selados, e a pasta para onde se exporta.
    struct Sealed {
        folder: tempfile::TempDir,
        vault: Vault,
        case_id: Id,
        objects: Vec<ExpectedObject>,
    }

    impl Sealed {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let vault = Vault::new(folder.path().join("cases"));
            let case_id = Id::random();
            let objects = ["primeiro", "segundo"].map(|content| {
                let entry = Entry {
                    case_id,
                    session_id: Id::random(),
                    plan_item_id: Id::random(),
                    object_id: Id::random(),
                };
                let mut batch = vault.begin(vec![entry]).unwrap();
                let mut staged = batch.stage(entry, &[7; 32]).unwrap();
                staged.write(content.as_bytes()).unwrap();
                batch.keep(staged).unwrap();
                let mut sealed = batch.seal(&[7; 32], &mut |_| {}).unwrap();
                let digest = sealed.remove(0).1.unwrap();
                ExpectedObject {
                    object_id: entry.object_id,
                    sha256: Sha256Hex::from_digest(&digest.sha256),
                    size_bytes: digest.size,
                }
            });
            Self {
                folder,
                vault,
                case_id,
                objects: objects.to_vec(),
            }
        }

        fn path(&self) -> std::path::PathBuf {
            self.folder.path().join("pacote.zip")
        }

        fn draft(&self) -> Draft {
            let files = vec![PackageFile {
                name: "manifest.json".to_owned(),
                size_bytes: 4,
            }];
            let (mut package, code) = Package::create(self.path(), false, files).unwrap();
            assert!(code.is_none() && !package.is_ready());
            // Em pedaços que não coincidem com os ficheiros.
            package.add(b"ab").unwrap();
            assert!(!package.is_ready());
            package.add(b"cd").unwrap();
            assert!(package.is_ready());
            Draft {
                id: Id::random(),
                case_id: self.case_id,
                vault_key: Zeroizing::new([7; 32]),
                package,
            }
        }

        fn fill(&self, cancelled: bool) -> PackageFinished {
            let cancelled = AtomicBool::new(cancelled);
            fill_package(
                self.draft(),
                &self.objects,
                &self.vault,
                &events(),
                &cancelled,
            )
        }
    }

    /// EXPORT-001: ou o pacote sai com tudo, ou não fica nenhum ficheiro.
    #[test]
    fn a_package_has_every_object_or_leaves_nothing() {
        let mut sealed = Sealed::new();
        let done = sealed.fill(false);
        assert_eq!(done.failure, None);
        let content = std::fs::read(sealed.path()).unwrap();
        assert_eq!(content.len() as u64, done.size_bytes);
        for text in ["abcd", "primeiro", "segundo"] {
            assert!(
                content
                    .windows(text.len())
                    .any(|part| part == text.as_bytes())
            );
        }
        std::fs::remove_file(sealed.path()).unwrap();

        let refused = |sealed: &Sealed, cancelled, failure, object: Option<usize>| {
            let done = sealed.fill(cancelled);
            assert_eq!(done.failure, Some(failure));
            assert_eq!(
                done.object_id,
                object.map(|index| sealed.objects[index].object_id)
            );
            assert_eq!((done.size_bytes, done.file_left), (0, false));
            assert!(!sealed.path().exists(), "{failure:?}");
        };
        refused(&sealed, true, PackageFailure::Cancelled, None);
        let good = sealed.objects.clone();
        // O que está no cofre está inteiro, mas não é o que o caso registou.
        sealed.objects[1].sha256 = sealed.objects[0].sha256.clone();
        refused(&sealed, false, PackageFailure::Altered, Some(1));
        for size in [1, 100] {
            sealed.objects = good.clone();
            sealed.objects[0].size_bytes = size;
            refused(&sealed, false, PackageFailure::Altered, Some(0));
        }
        sealed.objects = good;
        sealed.objects[1].object_id = Id::random();
        refused(&sealed, false, PackageFailure::Missing, Some(1));
    }

    /// Quando não se consegue apagar o que já saiu, diz-se.
    #[cfg(unix)]
    #[test]
    fn a_file_that_could_not_be_deleted_is_reported() {
        use std::os::unix::fs::PermissionsExt;

        let mut sealed = Sealed::new();
        sealed.objects[1].object_id = Id::random();
        let folder = sealed.path().parent().unwrap().to_owned();
        let allow = |mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&folder, mode).unwrap();
        };
        let draft = sealed.draft();
        allow(0o500);
        let stop = AtomicBool::new(false);
        let done = fill_package(draft, &sealed.objects, &sealed.vault, &events(), &stop);
        allow(0o700);
        // O administrador apaga na mesma.
        assert_eq!(done.file_left, sealed.path().exists());
        assert_eq!(done.failure, Some(PackageFailure::Missing));
    }

    #[test]
    fn a_package_that_is_abandoned_leaves_no_file_and_never_replaces_one() {
        let sealed = Sealed::new();
        let draft = sealed.draft();
        // Mais conteúdo do que o declarado.
        let mut package = draft.package;
        assert!(package.add(b"x").is_err());
        drop(package);
        assert!(!sealed.path().exists());

        std::fs::write(sealed.path(), "de outra pessoa").unwrap();
        assert!(Package::create(sealed.path(), true, Vec::new()).is_err());
        let kept = std::fs::read(sealed.path()).unwrap();
        assert_eq!(kept, b"de outra pessoa");
    }

    /// Cada pedido só serve o pacote que começou, e só com tudo o que ele declarou.
    #[test]
    fn a_package_is_only_written_when_it_is_ready() {
        let sealed = Sealed::new();
        let output: Output<Vec<u8>> = Arc::default();
        let mut ingests = Ingests::new(output, sealed.vault.clone());
        let id = Id::random();
        let begin = |ingests: &mut Ingests<Vec<u8>>| {
            let request = BeginPackageRequest {
                package_id: id,
                case_id: sealed.case_id,
                case_key_version: 1,
                wrapped_key: String::new(),
                path: sealed.path().to_str().unwrap().to_owned(),
                sealed: false,
                files: vec![PackageFile {
                    name: "a".to_owned(),
                    size_bytes: 2,
                }],
            };
            ingests
                .begin_package(request, Zeroizing::new([7; 32]))
                .unwrap();
            let objects = serde_json::to_string(&sealed.objects).unwrap();
            let part = PlanPartRequest {
                session_id: id,
                offset: 0,
                text: objects,
            };
            ingests.add_plan_part(&part).unwrap();
        };
        let part = |package_id, text: &str| PackagePartRequest {
            package_id,
            text: text.to_owned(),
        };
        let refused = Err(ErrorCode::ProtocolViolation);
        begin(&mut ingests);
        assert_eq!(ingests.add_to_package(&part(id, "a")), Ok(()));
        assert_eq!(ingests.write_package(Id::random(), id), refused);
        assert!(!sealed.path().exists());

        begin(&mut ingests);
        assert_eq!(ingests.add_to_package(&part(Id::random(), "ab")), refused);
        assert!(!sealed.path().exists());

        begin(&mut ingests);
        ingests.cancel(Id::random());
        assert!(sealed.path().exists());
        ingests.cancel(id);
        assert!(!sealed.path().exists());

        begin(&mut ingests);
        assert_eq!(ingests.add_to_package(&part(id, "ab")), Ok(()));
        assert_eq!(ingests.write_package(Id::random(), id), Ok(()));
        while ingests.busy.load(Ordering::Acquire) {
            thread::yield_now();
        }
        assert!(sealed.path().exists());
    }

    /// Uma recusa só serve a sessão de que fala.
    #[test]
    fn a_refusal_only_reaches_its_own_session() {
        let folder = tempfile::tempdir().unwrap();
        let vault = Vault::new(folder.path().to_owned());
        let mut ingests = Ingests::new(Output::<Vec<u8>>::default(), vault);
        let id = Id::random();
        ingests.current = Some((id, Arc::default()));
        for (session, refused) in [(Id::random(), false), (id, true)] {
            ingests.refuse(session);
            assert_eq!(ingests.refused.load(Ordering::Acquire), refused);
        }
    }

    /// A aplicação morreu: manda-se parar o pacote e espera-se que o seu ficheiro se apague. Uma
    /// importação não se cancela: o journal retoma-a.
    #[test]
    fn a_package_being_written_is_stopped_when_the_app_is_gone() {
        for package in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let vault = Vault::new(folder.path().to_owned());
            let mut ingests = Ingests::new(Output::<Vec<u8>>::default(), vault);
            let id = Id::random();
            let cancelled = Arc::new(AtomicBool::new(false));
            let busy = Arc::clone(&ingests.busy);
            ingests.current = Some((id, Arc::clone(&cancelled)));
            ingests.writing = package.then_some(id);
            busy.store(true, Ordering::Release);
            let writer = package.then(|| {
                let (busy, cancelled) = (Arc::clone(&busy), Arc::clone(&cancelled));
                thread::spawn(move || {
                    let started = Instant::now();
                    while !cancelled.load(Ordering::Acquire) && started.elapsed() < ABANDON {
                        thread::yield_now();
                    }
                    thread::sleep(Duration::from_millis(50));
                    busy.store(false, Ordering::Release);
                })
            });
            drop(ingests);
            assert_eq!(cancelled.load(Ordering::Acquire), package);
            assert_eq!(busy.load(Ordering::Acquire), !package);
            if let Some(writer) = writer {
                writer.join().unwrap();
            }
        }
    }

    #[test]
    fn a_plan_has_a_maximum_size() {
        let folder = tempfile::tempdir().unwrap();
        let output: Output<Vec<u8>> = Arc::default();
        let mut ingests = Ingests::new(output, Vault::new(folder.path().to_owned()));
        let mut part = PlanPartRequest {
            session_id: Id::random(),
            offset: 0,
            text: "x".repeat(MAX_PLAN / 4),
        };
        for _ in 0..4 {
            assert_eq!(ingests.add_plan_part(&part), Ok(()));
            part.offset += part.text.len();
        }
        part.text = "x".to_owned();
        let refused = ingests.add_plan_part(&part);
        assert_eq!(refused, Err(ErrorCode::ProtocolViolation));
    }

    /// O que o broker conclui destes bytes e desta resposta, para um ficheiro de 4 bytes.
    fn hear(
        blocks: &[&[u8]],
        failure: &str,
        same_request: bool,
    ) -> Result<Option<ReasonCode>, ReasonCode> {
        let kind = MessageType::try_from(ITEM_READ.to_owned()).unwrap();
        let request = Request::new(kind, Id::random(), protocol::Payload::new());
        let payload = serde_json::from_str(&format!(r#"{{"failure":{failure}}}"#)).unwrap();
        let response: Response = request.respond(Outcome::Payload(payload));
        let mut output = Vec::new();
        for block in blocks {
            write_frame(&mut output, FrameKind::Data, block).unwrap();
        }
        let response = serde_json::to_vec(&response).unwrap();
        write_frame(&mut output, FrameKind::Control, &response).unwrap();
        let id = if same_request {
            request.request_id
        } else {
            Id::random()
        };
        let mut stored = Vec::new();
        let result = receive(&mut &output[..], id, Some(4), &mut |bytes| {
            stored.extend_from_slice(bytes);
            Ok(())
        });
        assert!(stored.len() <= 4, "more than was confirmed");
        result
    }

    #[test]
    fn a_worker_is_only_believed_about_the_file() {
        let failed = Err(ReasonCode::WorkerFailed);
        assert_eq!(hear(&[b"ab", b"cd"], "null", true), Ok(None));
        assert_eq!(hear(&[b"ab", b"cd", b"e"], "null", true), failed);
        assert_eq!(hear(&[b"abc"], "null", true), failed);
        assert_eq!(hear(&[b"abcd"], "null", false), failed);
        assert_eq!(hear(&[], r#""OUTRA""#, true), failed);
        for (reason, believed) in [
            (ReasonCode::SourceNotFound, true),
            (ReasonCode::SourceNotAFile, true),
            (ReasonCode::SourceChanged, true),
            (ReasonCode::SourceUnreadable, true),
            (ReasonCode::PermissionDenied, true),
            (ReasonCode::InvalidPath, false),
            (ReasonCode::Cancelled, false),
            (ReasonCode::Interrupted, false),
            (ReasonCode::StorageFull, false),
            (ReasonCode::StorageUnavailable, false),
            (ReasonCode::IntegrityCheckFailed, false),
            (ReasonCode::WorkerFailed, false),
        ] {
            let heard = hear(&[b"ab"], &format!("{:?}", reason.as_str()), true);
            assert_eq!(heard, if believed { Ok(Some(reason)) } else { failed });
        }
    }
}
