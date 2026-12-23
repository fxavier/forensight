//! Lado do broker no canal com a aplicação.
//!
//! O fim do stdin significa que a aplicação terminou ou fechou o canal: `serve` devolve e o
//! processo acaba. Uma mensagem inválida fecha o canal, porque depois dela nada é de confiança.

use std::{
    error::Error,
    fmt,
    io::{BufRead, Write},
    num::NonZeroU64,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

use protocol::{
    ErrorCode, Event, EventKind, FramingError, HEARTBEAT, HELLO, HelloRequest, HelloResponse, Id,
    Lookup, Message, MessageType, Outcome, Payload, ProtocolVersion, Request, Response,
    ResponseCache, Timestamp, from_payload, read_line, to_payload, write_message,
};

/// Intervalo entre sinais de vida (`docs/06-INTEGRATION-CONTRACTS.md`, secção 3).
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

const REMEMBERED_RESPONSES: usize = 256;

/// Porque o broker fechou o canal. Nunca inclui o conteúdo recebido.
#[derive(Debug)]
pub struct Fault(Box<dyn Error + Send + Sync>);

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

type Output<W> = Arc<Mutex<W>>;

/// Atende a aplicação até ela fechar o canal.
///
/// # Errors
/// Se a aplicação violar o protocolo ou se o canal falhar.
pub fn serve(
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
    heartbeat: Duration,
) -> Result<(), Fault> {
    let output = Arc::new(Mutex::new(output));
    let mut responses = ResponseCache::new(REMEMBERED_RESPONSES);

    let Some(request) = next_request(&mut input)? else {
        return Ok(());
    };
    let response = greet(&request)?;
    let refused = matches!(response.outcome, Outcome::Error(_));
    send(&output, &response)?;
    if refused {
        return Err("hello refused: different product version".into());
    }
    start_heartbeat(Arc::clone(&output), request.correlation_id, heartbeat)?;
    responses.store(&request, response);

    while let Some(request) = next_request(&mut input)? {
        let response = match responses.lookup(&request) {
            Lookup::Repeated(response) => response,
            Lookup::Conflict => request.fail(ErrorCode::ProtocolViolation),
            Lookup::New => {
                // Nenhum pedido além do `hello` existe ainda.
                let response = request.fail(ErrorCode::ProtocolViolation);
                responses.store(&request, response.clone());
                response
            }
        };
        send(&output, &response)?;
    }
    Ok(())
}

fn next_request(input: &mut impl BufRead) -> Result<Option<Request>, Fault> {
    let Some(line) = read_line(input)? else {
        return Ok(None);
    };
    match Message::decode(&line)? {
        Message::Request(request) => Ok(Some(request)),
        // Sem eventos enviados que peçam confirmação, um `ack` também é uma violação.
        _ => Err("unexpected message kind".into()),
    }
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

fn send(output: &Output<impl Write>, message: &impl serde::Serialize) -> Result<(), FramingError> {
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
