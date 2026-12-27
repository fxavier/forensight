//! Lado do broker no canal com a aplicação.
//!
//! O fim do stdin significa que a aplicação terminou ou fechou o canal: `serve` devolve e o
//! processo acaba. Uma mensagem inválida fecha o canal, porque depois dela nada é de confiança.

use std::{
    error::Error,
    fmt,
    io::{self, BufRead, Write},
    mem,
    num::NonZeroU64,
    process::ExitCode,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use platform_keystore::KeyStore;
use protocol::{
    BeginPackageRequest, BeginPackageResponse, CHECKPOINT_LAST, CHECKPOINT_SIGN,
    CancelIngestRequest, CommitObjectRequest, DEVICE_PART, DEVICE_SCAN, ErrorCode, Event,
    EventKind, FramingError, HEARTBEAT, HELLO, HelloRequest, HelloResponse, INGEST_CANCEL,
    INGEST_PLAN_PART, INGEST_REFUSE, INGEST_START, Id, JOURNAL_PENDING, JOURNAL_RESUME,
    LastCheckpointRequest, LastCheckpointResponse, Lookup, MEDIA_PREVIEW, MEDIA_READ,
    MediaReadRequest, Message, MessageType, OBJECT_COMMIT, OBJECT_VERIFY, Outcome, PACKAGE_BEGIN,
    PACKAGE_PART, PACKAGE_WRITE, PARSE_START, Payload, PendingRequest, PreviewRequest,
    ProtocolVersion, Request, Response, ResponseCache, ResumeRequest, ScanPartRequest, ScanRequest,
    SignCheckpointResponse, SignedPosition, StartIngestRequest, StartParseRequest, Timestamp,
    VAULT_LOCK, VerifyRequest, WritePackageRequest, carries_secrets, from_payload, read_line,
    to_payload, write_message,
};
use vault::Vault;

use crate::{
    checkpoint,
    identity::{Identities, parse, reply},
    ingest::Ingests,
    preview::Order,
};

/// Intervalo entre sinais de vida (`docs/06-INTEGRATION-CONTRACTS.md`, secção 3).
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

const REMEMBERED_RESPONSES: usize = 256;

/// Porque o broker fechou o canal. Nunca inclui o conteúdo recebido.
#[derive(Debug)]
struct Fault(Box<dyn Error + Send + Sync>);

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<E: Into<Box<dyn Error + Send + Sync>>> From<E> for Fault {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

pub(crate) type Output<W> = Arc<Mutex<W>>;

/// Atende a aplicação pelo stdin e pelo stdout, com as chaves em `store` e a evidência em
/// `vault`.
pub fn run(store: impl KeyStore, vault: Vault) -> ExitCode {
    // Antes de haver workers: nenhum pode ficar com o canal para a aplicação.
    if let Err(error) = platform_process::keep_channels_private() {
        let _ = writeln!(io::stderr(), "forensight-runtime: {error}");
        return ExitCode::FAILURE;
    }
    match serve(
        io::stdin().lock(),
        io::stdout(),
        HEARTBEAT_INTERVAL,
        Identities::new(store),
        vault,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(fault) => {
            eprintln!("forensight-runtime: {fault}");
            ExitCode::FAILURE
        }
    }
}

/// Atende a aplicação até ela fechar o canal. As chaves abertas desaparecem com `identities`.
///
/// # Errors
/// Se a aplicação violar o protocolo ou se o canal falhar.
fn serve(
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
    heartbeat: Duration,
    mut identities: Identities<impl KeyStore>,
    vault: Vault,
) -> Result<(), Fault> {
    let output = Arc::new(Mutex::new(output));
    let mut ingests = Ingests::new(Arc::clone(&output), vault);
    let mut responses = ResponseCache::new(REMEMBERED_RESPONSES);

    let request = match next_message(&mut input)? {
        None => return Ok(()),
        Some(Message::Request(request)) => request,
        Some(_) => return Err("first message is not a request".into()),
    };
    let response = greet(&request)?;
    let refused = matches!(response.outcome, Outcome::Error(_));
    send(&output, &response)?;
    if refused {
        return Err("hello refused: different product version".into());
    }
    start_heartbeat(Arc::clone(&output), request.correlation_id, heartbeat)?;
    responses.store(&request, response);

    while let Some(message) = next_message(&mut input)? {
        let mut request = match message {
            Message::Request(request) => request,
            Message::Ack(ack) if ingests.acknowledge(&ack) => continue,
            _ => return Err("unexpected message".into()),
        };
        let response = match responses.lookup(&request) {
            Lookup::Repeated(response) => response,
            Lookup::Conflict => request.fail(ErrorCode::ProtocolViolation),
            Lookup::New if carries_secrets(request.message_type.as_str()) => {
                // Uma repetição volta a ser executada: nem o pedido nem a resposta ficam guardados.
                let payload = mem::take(&mut request.payload);
                if request.message_type.as_str() == MEDIA_PREVIEW {
                    // Demora: responde-se mais tarde, e entretanto atende-se o resto.
                    match preview(&identities, &mut ingests, &request, payload) {
                        Ok(()) => continue,
                        Err(code) => request.fail(code),
                    }
                } else {
                    answer(&mut identities, &mut ingests, &request, payload)
                }
            }
            Lookup::New => {
                let response = answer(
                    &mut identities,
                    &mut ingests,
                    &request,
                    request.payload.clone(),
                );
                responses.store(&request, response.clone());
                response
            }
        };
        send(&output, &response)?;
    }
    Ok(())
}

fn answer(
    identities: &mut Identities<impl KeyStore>,
    ingests: &mut Ingests<impl Write + Send + 'static>,
    request: &Request,
    payload: Payload,
) -> Response {
    let answer = match request.message_type.as_str() {
        INGEST_START => start_ingest(identities, ingests, request.correlation_id, payload),
        INGEST_PLAN_PART => parse(payload)
            .and_then(|part| ingests.add_plan_part(&part))
            .map(|()| Payload::new()),
        INGEST_CANCEL => parse(payload).map(|CancelIngestRequest { session_id }| {
            ingests.cancel(session_id);
            Payload::new()
        }),
        INGEST_REFUSE => parse(payload).map(|CancelIngestRequest { session_id }| {
            ingests.refuse(session_id);
            Payload::new()
        }),
        OBJECT_COMMIT => parse(payload)
            .and_then(|commit: CommitObjectRequest| {
                ingests.commit(commit.case_id, &commit.object_ids)
            })
            .map(|()| Payload::new()),
        OBJECT_VERIFY => parse(payload)
            .and_then(|verify: VerifyRequest| {
                let expected = ingests.expected(verify.verify_id)?;
                let version = verify.case_key_version;
                let key = identities.vault_key(verify.case_id, version, &verify.wrapped_key)?;
                ingests.verify(request.correlation_id, &verify, expected, key)
            })
            .map(|()| Payload::new()),
        PARSE_START => parse(payload)
            .and_then(|start: StartParseRequest| {
                let version = start.case_key_version;
                let key = identities.vault_key(start.case_id, version, &start.wrapped_key)?;
                ingests.parse(request.correlation_id, start, key)
            })
            .and_then(|started| reply(&started)),
        // Sem sessão: também se assina o fim de uma importação que acabou com ela bloqueada.
        CHECKPOINT_SIGN => parse(payload)
            .and_then(|position| {
                let key = identities.signing_key()?;
                checkpoint::sign(ingests.vault(), &key, &position)
            })
            .and_then(|signed| {
                reply(&SignCheckpointResponse {
                    public_key: signed.public_key,
                    signature: signed.signature,
                })
            }),
        CHECKPOINT_LAST => parse(payload)
            .and_then(|LastCheckpointRequest { case_id }| last_position(ingests.vault(), case_id)),
        JOURNAL_PENDING => parse(payload)
            .and_then(|PendingRequest { case_id }| ingests.pending(case_id))
            .and_then(|pending| reply(&pending)),
        JOURNAL_RESUME => parse(payload)
            .and_then(|resume: ResumeRequest| {
                let version = resume.case_key_version;
                let key = identities.vault_key(resume.case_id, version, &resume.wrapped_key)?;
                ingests.resume(request.correlation_id, resume, key)
            })
            .map(|()| Payload::new()),
        PACKAGE_BEGIN => parse(payload)
            .and_then(|begin: BeginPackageRequest| {
                let version = begin.case_key_version;
                let key = identities.vault_key(begin.case_id, version, &begin.wrapped_key)?;
                ingests.begin_package(begin, key)
            })
            .and_then(|code| {
                reply(&BeginPackageResponse {
                    code: code.map(|code| code.to_string().into()),
                })
            }),
        PACKAGE_PART => parse(payload)
            .and_then(|part| ingests.add_to_package(&part))
            .map(|()| Payload::new()),
        PACKAGE_WRITE => parse(payload)
            .and_then(|WritePackageRequest { package_id }| {
                ingests.write_package(request.correlation_id, package_id)
            })
            .map(|()| Payload::new()),
        DEVICE_SCAN => parse(payload)
            .and_then(|ScanRequest { scan_id, remove }| {
                let key = identities.adb_key()?;
                ingests.devices.scan(scan_id, key, remove)
            })
            .map(|()| Payload::new()),
        DEVICE_PART => parse(payload)
            .and_then(|ScanPartRequest { scan_id, offset }| ingests.devices.part(scan_id, offset))
            .and_then(|part| reply(&part)),
        MEDIA_READ => parse(payload)
            .and_then(|read: MediaReadRequest| {
                let version = read.file.case_key_version;
                let wrapped = &read.file.wrapped_key;
                let key = identities.vault_key(read.file.case_id, version, wrapped)?;
                Ok(ingests.read(&read, &key))
            })
            .and_then(|response| reply(&response)),
        other => {
            // `vault.unlock` não: é também como se volta a autenticar a mesma sessão, com imagens a carregar.
            if other == VAULT_LOCK {
                ingests.close_previews();
                ingests.devices.release();
            }
            identities.answer(other, payload)
        }
    };
    match answer {
        Ok(payload) => request.respond(Outcome::Payload(payload)),
        Err(code) => request.fail(code),
    }
}

/// Põe uma imagem na fila. Quem responde é ela.
fn preview(
    identities: &Identities<impl KeyStore>,
    ingests: &mut Ingests<impl Write + Send + 'static>,
    request: &Request,
    payload: Payload,
) -> Result<(), ErrorCode> {
    let preview: PreviewRequest = parse(payload)?;
    let version = preview.case_key_version;
    let key = identities.vault_key(preview.case_id, version, &preview.wrapped_key)?;
    ingests.preview(Order {
        request: request.clone(),
        preview,
        key,
        received: Instant::now(),
    })
}

fn last_position(vault: &Vault, case_id: Id) -> Result<Payload, ErrorCode> {
    let last = checkpoint::last(vault, case_id)?.map(|last| {
        let event_hash = last.event_hash.try_into();
        event_hash
            .map(|event_hash| SignedPosition {
                seq: last.seq,
                event_hash,
            })
            .map_err(|_| ErrorCode::IntegrityCheckFailed)
    });
    reply(&LastCheckpointResponse {
        last: last.transpose()?,
    })
}

fn start_ingest(
    identities: &Identities<impl KeyStore>,
    ingests: &mut Ingests<impl Write + Send + 'static>,
    correlation_id: Id,
    payload: Payload,
) -> Result<Payload, ErrorCode> {
    let request: StartIngestRequest = parse(payload)?;
    let plan = ingests.check(&request)?;
    // Só quem abre o caso pode selar nele. A autorização só se gasta depois disso.
    let key = identities.vault_key(plan.case_id, request.case_key_version, &request.wrapped_key)?;
    let phone = request.grant.device_ref.map(|reference| {
        let key = identities.adb_key()?;
        Ok(ingests.devices.source(key, reference))
    });
    let phone = phone.transpose()?;
    let grant_id = request.grant.grant_id;
    let password = request.backup_password;
    ingests.start(correlation_id, grant_id, plan, phone, password, key)?;
    Ok(Payload::new())
}

fn next_message(input: &mut impl BufRead) -> Result<Option<Message>, Fault> {
    let Some(line) = read_line(input)? else {
        return Ok(None);
    };
    Ok(Some(Message::decode(&line)?))
}

fn greet(request: &Request) -> Result<Response, Fault> {
    if request.message_type.as_str() != HELLO {
        return Err("first message is not hello".into());
    }
    let hello: HelloRequest = from_payload(request.payload.clone())?;
    if hello.product_version != env!("CARGO_PKG_VERSION") {
        return Ok(request.fail(ErrorCode::ProtocolVersionMismatch));
    }
    let answer = to_payload(&HelloResponse {
        product_version: env!("CARGO_PKG_VERSION").to_owned(),
        nonce: Id::random(),
        peer_nonce: hello.nonce,
    })?;
    Ok(request.respond(Outcome::Payload(answer)))
}

pub(crate) fn send(
    output: &Output<impl Write>,
    message: &impl serde::Serialize,
) -> Result<(), FramingError> {
    let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
    write_message(&mut *output, message)
}

/// Emite sinais de vida até o canal fechar. Não contam para a janela de contrapressão.
fn start_heartbeat(
    output: Output<impl Write + Send + 'static>,
    correlation_id: Id,
    interval: Duration,
) -> Result<(), Fault> {
    let message_type = MessageType::try_from(HEARTBEAT.to_owned())?;
    thread::Builder::new()
        .name("heartbeat".to_owned())
        .spawn(move || {
            let mut sequence = NonZeroU64::MIN;
            loop {
                thread::sleep(interval);
                let Ok(occurred_at) = Timestamp::now() else {
                    return;
                };
                let event = Event {
                    protocol_version: ProtocolVersion::current(),
                    kind: EventKind::Event,
                    message_type: message_type.clone(),
                    correlation_id,
                    sequence,
                    occurred_at,
                    payload: Payload::new(),
                };
                if send(&output, &event).is_err() {
                    return;
                }
                sequence = sequence.saturating_add(1);
            }
        })?;
    Ok(())
}
