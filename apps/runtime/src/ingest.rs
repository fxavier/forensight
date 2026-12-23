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
};

use protocol::{
    Ack, ErrorCode, Event, EventKind, EventWindow, FrameKind, IMPORT_PROVIDER, INGEST_FINISHED,
    INGEST_ITEM_FINISHED, INGEST_OBJECT_READY, ITEM_READ, Id, ImportPlan, IngestFinished,
    ItemFinished, ItemRead, Message, MessageType, ObjectReady, Outcome, PlanItem, ProtocolVersion,
    ReasonCode, Request, Sha256, Sha256Hex, StartIngestRequest, Timestamp, from_payload,
    read_frame, to_payload, write_frame,
};
use serde::Serialize;
use vault::{Digest, Entry, Vault, VaultError};
use zeroize::Zeroizing;

use crate::broker::{Output, send};

type VaultKey = Zeroizing<[u8; 32]>;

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
}

impl<W: Write + Send + 'static> Ingests<W> {
    pub(crate) fn new(output: Output<W>, vault: Vault) -> Self {
        Self {
            output,
            vault,
            used: HashSet::new(),
            windows: HashMap::new(),
            busy: Arc::new(AtomicBool::new(false)),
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
        if Sha256::of(request.plan.as_bytes()) != grant.plan_hash {
            return Err(ErrorCode::PlanChanged);
        }
        let plan: ImportPlan =
            serde_json::from_str(&request.plan).map_err(|_| ErrorCode::ProtocolViolation)?;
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
        let window = Arc::new(EventWindow::default());
        self.windows.insert(correlation_id, Arc::clone(&window));
        let events = Events {
            output: Arc::clone(&self.output),
            window,
            correlation_id,
        };
        let vault = self.vault.clone();
        let busy = Arc::clone(&self.busy);
        busy.store(true, Ordering::Release);
        thread::Builder::new()
            .name("ingest".to_owned())
            .spawn(move || {
                let session_id = plan.session_id;
                // `None` se a aplicação já não ouve: o processo está a acabar.
                let _ = import(&plan, &vault, &vault_key, &events);
                drop(vault_key);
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
}

fn import(
    plan: &ImportPlan,
    vault: &Vault,
    vault_key: &VaultKey,
    events: &Events<impl Write>,
) -> Option<()> {
    let mut worker = None;
    for item in &plan.items {
        let entry = Entry {
            case_id: plan.case_id,
            session_id: plan.session_id,
            plan_item_id: item.plan_item_id,
            object_id: Id::random(),
        };
        match import_item(item, entry, vault, vault_key, &mut worker) {
            Ok(digest) => events.emit(
                INGEST_OBJECT_READY,
                &ObjectReady {
                    session_id: entry.session_id,
                    plan_item_id: entry.plan_item_id,
                    object_id: entry.object_id,
                    sha256: Sha256Hex::from_digest(&digest.sha256),
                    size_bytes: digest.size,
                },
            )?,
            Err(reason_code) => events.emit(
                INGEST_ITEM_FINISHED,
                &ItemFinished {
                    session_id: entry.session_id,
                    plan_item_id: entry.plan_item_id,
                    reason_code,
                    quarantined_object_id: (reason_code == ReasonCode::IntegrityCheckFailed)
                        .then_some(entry.object_id),
                },
            )?,
        }
    }
    Some(())
}

fn import_item(
    item: &PlanItem,
    entry: Entry,
    vault: &Vault,
    vault_key: &VaultKey,
    slot: &mut Option<Worker>,
) -> Result<Digest, ReasonCode> {
    let mut staged = vault.stage(entry, vault_key).map_err(storage)?;
    // Só volta ao seu lugar se responder como deve: depois de uma falha, os bytes que ainda
    // viessem pertenceriam a este ficheiro.
    let received = slot
        .take()
        .map_or_else(Worker::start, Ok)
        .and_then(|mut worker| {
            let failure = worker.read(item, &mut |bytes| staged.write(bytes))?;
            *slot = Some(worker);
            failure.map_or(Ok(()), Err)
        });
    if let Err(reason) = received {
        if let Err(error) = staged.discard() {
            report(&error);
        }
        return Err(reason);
    }
    staged.seal(vault_key, &mut |_| {}).map_err(storage)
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
        sink: &mut dyn FnMut(&[u8]) -> Result<(), VaultError>,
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
    sink: &mut dyn FnMut(&[u8]) -> Result<(), VaultError>,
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
            sink(&frame.payload).map_err(storage)?;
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
        VaultError::Io(_) | VaultError::TooLarge | VaultError::Internal => {
            ReasonCode::StorageUnavailable
        }
    }
}

fn report(error: &VaultError) {
    // Sem `eprintln!`, que entra em pânico se o stderr estiver fechado.
    let _ = writeln!(io::stderr(), "forensight-runtime: {error}");
}

#[cfg(test)]
mod tests {
    use protocol::Response;

    use super::*;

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
