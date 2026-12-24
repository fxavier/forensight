//! Importações no broker: valida a autorização, recebe os bytes do worker e sela cada objeto.
//!
//! Uma de cada vez, numa thread própria: o broker continua a responder à aplicação e a dar sinais
//! de vida. Se o processo acabar a meio, o journal do cofre diz onde ficou.

use std::{
    collections::{HashMap, HashSet},
    env,
    io::{self, BufRead, BufReader, ErrorKind, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use protocol::{
    Ack, ErrorCode, Event, EventKind, EventWindow, ExpectedObject, FrameKind, IMPORT_PROVIDER,
    INGEST_FINISHED, INGEST_ITEM_FINISHED, INGEST_OBJECT_READY, INGEST_PROGRESS, ITEM_READ, Id,
    ImportPlan, IngestFinished, IngestProgress, ItemFinished, ItemRead, MAX_PLAN, Message,
    MessageType, OBJECT_VERIFIED, ObjectReady, ObjectVerified, Outcome, PendingObject,
    PendingObjects, PlanItem, PlanPartRequest, ProtocolVersion, ReasonCode, Request, ResumeRequest,
    Sha256, Sha256Hex, StartIngestRequest, Timestamp, VerifyFailure, VerifyRequest, from_payload,
    read_frame, to_payload, write_frame,
};
use serde::Serialize;
use vault::{Digest, Entry, Pending, State, Vault, VaultError};
use zeroize::Zeroizing;

use crate::broker::{Output, send};

/// Intervalo mínimo entre dois sinais de progresso.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// Objetos por apurar em cada resposta, para que ela caiba numa mensagem.
const PENDING_PAGE: usize = 1000;

type VaultKey = Zeroizing<[u8; 32]>;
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

    /// Pára a importação desta sessão. Se já acabou, não há nada a fazer.
    pub(crate) fn cancel(&self, session_id: Id) {
        if let Some((current, cancelled)) = &self.current
            && *current == session_id
        {
            cancelled.store(true, Ordering::Release);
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
        if plan.provider_id.as_str() != IMPORT_PROVIDER || grant.device_ref.is_some() {
            return Err(ErrorCode::UnsupportedMethod);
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
        vault_key: VaultKey,
    ) -> Result<(), ErrorCode> {
        self.used.insert(grant_id);
        self.plan = None;
        let vault = self.vault.clone();
        self.run(correlation_id, plan.session_id, move |events, cancelled| {
            // `None` se a aplicação já não ouve: o processo está a acabar.
            let _ = import(&plan, &vault, &vault_key, events, cancelled);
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

    /// Faz `work` numa thread própria e diz quando acabou.
    fn run(
        &mut self,
        correlation_id: Id,
        session_id: Id,
        work: impl FnOnce(&Events<W>, &AtomicBool) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.current = Some((session_id, Arc::clone(&cancelled)));
        let window = Arc::new(EventWindow::default());
        self.windows.insert(correlation_id, Arc::clone(&window));
        let events = Events {
            output: Arc::clone(&self.output),
            window,
            correlation_id,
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

    pub(crate) fn commit(&self, case_id: Id, object_id: Id) -> Result<(), ErrorCode> {
        self.vault.commit(case_id, object_id).map_err(|error| {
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

/// Eventos de uma importação, numerados e com contrapressão.
struct Events<W> {
    output: Output<W>,
    window: Arc<EventWindow>,
    correlation_id: Id,
}

impl<W: Write> Events<W> {
    /// `None` se o canal fechou.
    fn emit(&self, message_type: &str, payload: &impl Serialize) -> Option<()> {
        let event = Event {
            protocol_version: ProtocolVersion::current(),
            kind: EventKind::Event,
            message_type: MessageType::try_from(message_type.to_owned()).ok()?,
            correlation_id: self.correlation_id,
            sequence: self.window.reserve()?,
            occurred_at: Timestamp::now().ok()?,
            payload: to_payload(payload).ok()?,
        };
        send(&self.output, &event).ok()
    }

    fn object_ready(&self, entry: &Entry, digest: &Digest) -> Option<()> {
        self.emit(
            INGEST_OBJECT_READY,
            &ObjectReady {
                session_id: entry.session_id,
                plan_item_id: entry.plan_item_id,
                object_id: entry.object_id,
                sha256: Sha256Hex::from_digest(&digest.sha256),
                size_bytes: digest.size,
            },
        )
    }

    fn item_failed(&self, entry: &Entry, reason_code: ReasonCode) -> Option<()> {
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
struct Meter<'a, W> {
    events: &'a Events<W>,
    progress: IngestProgress,
    last: Instant,
}

impl<W: Write> Meter<'_, W> {
    fn set(&mut self, done_bytes: u64) {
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
    vault: &Vault,
    vault_key: &VaultKey,
    events: &Events<impl Write>,
    cancelled: &AtomicBool,
) -> Option<()> {
    let mut worker = None;
    let mut meter = Meter {
        events,
        progress: IngestProgress {
            session_id: plan.session_id,
            done_bytes: 0,
            total_bytes: plan.items.iter().map(work).fold(0, u64::saturating_add),
        },
        last: Instant::now(),
    };
    let mut before: u64 = 0;
    // Primeiro o que o plano já recusa: assim o motivo fica no caso, mesmo que se pare a seguir.
    let (rejected, readable): (Vec<_>, Vec<_>) =
        plan.items.iter().partition(|item| item.rejected.is_some());
    for item in rejected.into_iter().chain(readable) {
        // O que falta fica por tentar, e é assim que a aplicação o tem.
        if item.rejected.is_none() && cancelled.load(Ordering::Acquire) {
            break;
        }
        let entry = Entry {
            case_id: plan.case_id,
            session_id: plan.session_id,
            plan_item_id: item.plan_item_id,
            object_id: Id::random(),
        };
        let mut job = Job {
            vault,
            vault_key,
            cancelled,
            meter: &mut meter,
        };
        let result = item
            .rejected
            .map_or_else(|| job.import_item(item, entry, &mut worker), Err);
        before = before.saturating_add(work(item));
        meter.set(before);
        match result {
            Ok(digest) => events.object_ready(&entry, &digest)?,
            Err(reason_code) => events.item_failed(&entry, reason_code)?,
        }
    }
    Some(())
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
    for (entry, state) in entries {
        match vault.resume((entry, state), vault_key, &mut |bytes| meter.add(bytes)) {
            Ok(Pending::Ready(digest)) => events.object_ready(&entry, &digest)?,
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
        let failure = match found {
            Ok(digest)
                if Sha256Hex::from_digest(&digest.sha256) == object.sha256
                    && digest.size == object.size_bytes =>
            {
                None
            }
            Ok(_) | Err(VaultError::Integrity) => Some(VerifyFailure::Altered),
            Err(VaultError::Stopped) => break,
            Err(VaultError::Io(error)) if error.kind() == ErrorKind::NotFound => {
                Some(VerifyFailure::Missing)
            }
            Err(error) => {
                report(&error);
                Some(VerifyFailure::Unreadable)
            }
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

struct Job<'a, 'b, W> {
    vault: &'a Vault,
    vault_key: &'a VaultKey,
    cancelled: &'a AtomicBool,
    meter: &'a mut Meter<'b, W>,
}

impl<W: Write> Job<'_, '_, W> {
    fn import_item(
        &mut self,
        item: &PlanItem,
        entry: Entry,
        slot: &mut Option<Worker>,
    ) -> Result<Digest, ReasonCode> {
        let Self {
            vault,
            vault_key,
            cancelled,
            meter,
        } = self;
        let mut staged = vault.stage(entry, vault_key).map_err(storage)?;
        // Só volta ao seu lugar se responder como deve: depois de uma falha, os bytes que ainda
        // viessem pertenceriam a este ficheiro.
        let received = slot
            .take()
            .map_or_else(Worker::start, Ok)
            .and_then(|mut worker| {
                // ponytail: só se dá por isso ao receber um bloco. Um disco que deixe de responder
                // prende o cancelamento; matar o worker de outra thread resolveria.
                let failure = worker.read(item, &mut |bytes| {
                    if cancelled.load(Ordering::Acquire) {
                        return Err(ReasonCode::Cancelled);
                    }
                    meter.add(bytes.len() as u64);
                    staged.write(bytes).map_err(storage)
                })?;
                *slot = Some(worker);
                failure.map_or(Ok(()), Err)
            });
        if let Err(reason) = received {
            if let Err(error) = staged.discard() {
                report(&error);
            }
            return Err(reason);
        }
        // A partir daqui o ficheiro está completo: acaba-se de o selar, mesmo que alguém cancele.
        let sealed = staged.seal(vault_key, &mut |bytes| {
            meter.add(bytes);
        });
        sealed.map_err(storage)
    }
}

/// O processo que lê os ficheiros. Morre ao ser largado, e também se este processo morrer, porque
/// o canal se fecha.
struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Worker {
    fn start() -> Result<Self, ReasonCode> {
        let start = || -> io::Result<Option<Self>> {
            let mut command = Command::new(env::current_exe()?);
            command
                .arg("acquire")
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
        receive(&mut self.output, request.request_id, item.size_bytes, sink)
    }
}

/// O que o worker responde a um pedido. Não é de confiança: lê ficheiros hostis.
fn receive(
    output: &mut impl BufRead,
    request_id: Id,
    size_bytes: u64,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ReasonCode>,
) -> Result<Option<ReasonCode>, ReasonCode> {
    let failed = ReasonCode::WorkerFailed;
    let mut received: u64 = 0;
    loop {
        let frame = read_frame(output).map_err(|_| failed)?.ok_or(failed)?;
        if frame.kind == FrameKind::Data {
            received = received.saturating_add(frame.payload.len() as u64);
            // Um worker comprometido não enche o disco com mais do que se confirmou.
            if received > size_bytes {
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
            None if received == size_bytes => Ok(None),
            // Só pode falar do ficheiro: do cofre e da integridade sabe o broker.
            Some(
                ReasonCode::SourceNotFound
                | ReasonCode::SourceNotAFile
                | ReasonCode::SourceChanged
                | ReasonCode::SourceUnreadable
                | ReasonCode::PermissionDenied,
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
fn storage(error: VaultError) -> ReasonCode {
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
    use protocol::Response;

    use super::*;

    fn events() -> Events<Vec<u8>> {
        Events {
            output: Arc::default(),
            window: Arc::default(),
            correlation_id: Id::random(),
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
        import(&plan, &vault, &key, &events, &AtomicBool::new(true)).unwrap();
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
        let result = receive(&mut &output[..], id, 4, &mut |bytes| {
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
