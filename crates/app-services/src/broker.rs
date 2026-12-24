//! Arranca o broker, vigia-o, volta a arrancá-lo quando morre e leva-lhe os pedidos.

use std::{
    collections::{HashMap, VecDeque},
    error::Error,
    ffi::OsString,
    fmt,
    fs::File,
    io::{self, BufReader, Read, Write},
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use protocol::{
    Ack, AckKind, ErrorCode, Event, HEARTBEAT, HELLO, HelloRequest, HelloResponse, Id,
    InboundSequences, Message, MessageType, Outcome, Payload, ProtocolVersion, Request, Response,
    from_payload, read_line, to_payload, write_message,
};
use serde::Serialize;

/// Reinícios permitidos em cada [`RESTART_PERIOD`]: um broker que morre logo não fica em ciclo.
const RESTART_LIMIT: usize = 3;
const RESTART_PERIOD: Duration = Duration::from_secs(60);

/// Quanto esperar por o broker acabar o passo em curso, ao fechar.
const EXIT_GRACE: Duration = Duration::from_secs(5);

type Failure = Box<dyn Error + Send + Sync>;

/// Estado do broker, como a interface o mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum BrokerState {
    /// A arrancar, pela primeira vez ou depois de morrer.
    Starting,
    /// Respondeu ao `hello` e dá sinais de vida.
    Active,
    /// Morreu vezes de mais; a próxima tentativa espera.
    Unavailable,
    /// O programa não é o que foi publicado: não se arranca. Só reinstalar o resolve.
    Altered,
}

/// Prazos da vigilância.
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub hello: Duration,
    /// Três sinais de vida perdidos, a 5 segundos cada.
    pub heartbeat: Duration,
    /// Resposta a um pedido.
    pub request: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(15),
            heartbeat: Duration::from_secs(15),
            request: Duration::from_secs(30),
        }
    }
}

/// Porque um pedido não teve o resultado esperado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestError {
    /// Não há broker ativo, ou morreu antes de responder.
    Unavailable,
    /// Não respondeu a tempo; o pedido pode ainda vir a ser executado.
    TimedOut,
    /// O broker recusou o pedido.
    Refused(ErrorCode),
    /// O pedido ou a resposta não cumprem o contrato.
    Malformed,
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("broker unavailable"),
            Self::TimedOut => f.write_str("broker did not answer in time"),
            Self::Refused(code) => write!(f, "broker refused the request: {code:?}"),
            Self::Malformed => f.write_str("message does not match the contract"),
        }
    }
}

impl Error for RequestError {}

/// O que os casos de uso precisam do broker. Nos testes é uma imitação em memória.
pub(crate) trait Channel: Send + Sync {
    fn state(&self) -> BrokerState;

    /// Envia um pedido e espera pela resposta.
    fn request(&self, message_type: &str, payload: Payload) -> Result<Payload, RequestError>;

    /// Mata o processo e arranca outro. É a garantia de que não ficam chaves abertas.
    fn replace(&self);
}

/// Chamada quando o broker morre, antes de o arrancar outra vez. `true` se ficou registado.
type OnLost = Box<dyn Fn(&str) -> bool + Send + Sync>;

struct Pending {
    message_type: MessageType,
    correlation_id: Id,
    /// `None` se quem pediu já desistiu de esperar: a resposta tardia não é uma violação.
    reply: Option<SyncSender<Outcome>>,
}

struct Status {
    state: BrokerState,
    pid: Option<u32>,
    stopping: bool,
    /// O processo atual tem de ser substituído.
    condemned: bool,
    /// Mensagens para a thread que escreve. Largá-lo fecha o stdin e pede ao broker para terminar.
    outgoing: Option<Sender<Message>>,
    pending: HashMap<Id, Pending>,
}

impl Status {
    /// Fecha o canal e faz falhar quem espera por uma resposta.
    fn disconnect(&mut self) {
        self.state = BrokerState::Starting;
        self.outgoing = None;
        self.pending.clear();
    }
}

struct Shared {
    status: Mutex<Status>,
    changed: Condvar,
    on_lost: OnceLock<OnLost>,
    /// Eventos para quem os regista, com o processo de onde vieram.
    events: OnceLock<Sender<(u32, Event)>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            status: Mutex::new(Status {
                state: BrokerState::Starting,
                pid: None,
                stopping: false,
                condemned: false,
                outgoing: None,
                pending: HashMap::new(),
            }),
            changed: Condvar::new(),
            on_lost: OnceLock::new(),
            events: OnceLock::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record_lost(&self, error: &Failure) {
        let record = self.on_lost.get();
        if !record.is_some_and(|record| record(&error.to_string())) {
            // Sem `eprintln!`, que entra em pânico se o stderr estiver fechado.
            let _ = writeln!(io::stderr(), "forensight: broker lost: {error}");
        }
    }

    fn request(
        &self,
        message_type: &str,
        payload: Payload,
        timeout: Duration,
    ) -> Result<Payload, RequestError> {
        let message_type =
            MessageType::try_from(message_type.to_owned()).map_err(|_| RequestError::Malformed)?;
        let request = Request::new(message_type.clone(), Id::random(), payload);
        let id = request.request_id;
        let (reply, answer) = mpsc::sync_channel(1);
        {
            let mut status = self.lock();
            if status.state != BrokerState::Active || status.condemned {
                return Err(RequestError::Unavailable);
            }
            let pending = Pending {
                message_type,
                correlation_id: request.correlation_id,
                reply: Some(reply),
            };
            // Só entra na fila: um broker que não lê não pode prender quem tem este mutex.
            match &status.outgoing {
                Some(outgoing) if outgoing.send(Message::Request(request)).is_ok() => {}
                _ => return Err(RequestError::Unavailable),
            }
            status.pending.insert(id, pending);
        }
        match answer.recv_timeout(timeout) {
            Ok(Outcome::Payload(payload)) => Ok(payload),
            Ok(Outcome::Error(failure)) => Err(RequestError::Refused(failure.code)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(RequestError::Unavailable),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(pending) = self.lock().pending.get_mut(&id) {
                    pending.reply = None;
                }
                Err(RequestError::TimedOut)
            }
        }
    }

    /// Entrega uma resposta a quem a espera.
    fn deliver(&self, response: Response) -> Result<(), Failure> {
        let pending = self.lock().pending.remove(&response.request_id);
        let Some(pending) = pending else {
            return Err("broker answered a request that was not made".into());
        };
        if response.message_type != pending.message_type
            || response
                .correlation_id
                .is_some_and(|id| id != pending.correlation_id)
        {
            return Err("broker answered another request".into());
        }
        if let Some(reply) = pending.reply {
            // Falha se quem pediu desistiu neste instante.
            let _ = reply.send(response.outcome);
        }
        Ok(())
    }

    fn replace(&self) {
        let mut status = self.lock();
        if status.state == BrokerState::Active {
            status.condemned = true;
            status.disconnect();
        }
    }
}

/// Processo do broker, mantido vivo por uma thread. Largá-lo termina o processo.
pub struct Broker {
    shared: Arc<Shared>,
    timeouts: Timeouts,
    supervisor: Mutex<Option<JoinHandle<()>>>,
}

impl Broker {
    /// Começa a vigiar o broker em `program`, que guarda os objetos dos casos em `folder`, a pasta de
    /// dados da aplicação. Não espera que ele fique ativo.
    ///
    /// # Errors
    /// Se um dos caminhos não for absoluto ou se não for possível criar a thread.
    pub fn start(program: PathBuf, folder: &Path, timeouts: Timeouts) -> io::Result<Self> {
        Self::start_checked(program, folder, timeouts, || Ok(None))
    }

    /// O mesmo, mas confirma o programa antes de cada arranque. `check` devolve o ficheiro aberto,
    /// que assim fica até o processo existir. Um [`io::Error`] é passageiro e tenta-se de novo;
    /// qualquer outro erro é uma recusa, e o broker não volta a arrancar.
    ///
    /// # Errors
    /// Os de [`Self::start`].
    pub fn start_checked(
        program: PathBuf,
        folder: &Path,
        timeouts: Timeouts,
        check: impl Fn() -> Result<Option<File>, Failure> + Send + 'static,
    ) -> io::Result<Self> {
        if !program.is_absolute() || !folder.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "broker or data folder path is not absolute",
            ));
        }
        let shared = Arc::new(Shared::new());
        let supervisor = {
            let shared = Arc::clone(&shared);
            let arguments = [OsString::from("broker"), folder.into()];
            thread::Builder::new()
                .name("broker-supervisor".to_owned())
                .spawn(move || supervise(&shared, &program, &arguments, timeouts, &check))?
        };
        Ok(Self {
            shared,
            timeouts,
            supervisor: Mutex::new(Some(supervisor)),
        })
    }

    /// Define quem regista a morte do broker. Só a primeira chamada conta.
    pub(crate) fn on_lost(&self, record: impl Fn(&str) -> bool + Send + Sync + 'static) {
        let _ = self.shared.on_lost.set(Box::new(record));
    }

    /// Os eventos do broker, a partir de agora. Só o primeiro a chamar os recebe.
    pub(crate) fn events(&self) -> Receiver<(u32, Event)> {
        let (sender, receiver) = mpsc::channel();
        let _ = self.shared.events.set(sender);
        receiver
    }

    /// Confirma um evento ao processo que o enviou. Se já for outro, não há a quem confirmar.
    pub(crate) fn acknowledge(&self, pid: u32, correlation_id: Id, sequence: NonZeroU64) {
        let status = self.shared.lock();
        if status.pid == Some(pid)
            && let Some(outgoing) = &status.outgoing
        {
            let _ = outgoing.send(Message::Ack(Ack {
                protocol_version: ProtocolVersion::current(),
                kind: AckKind::Ack,
                correlation_id,
                sequence,
            }));
        }
    }

    #[must_use]
    pub fn state(&self) -> BrokerState {
        self.shared.lock().state
    }

    /// Processo atual, para diagnóstico.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.shared.lock().pid
    }

    /// Fecha o canal e espera que o broker termine; se ele não terminar a tempo, mata-o.
    pub fn shutdown(&self) {
        {
            let mut status = self.shared.lock();
            status.stopping = true;
            status.disconnect();
        }
        self.shared.changed.notify_all();
        let mut supervisor = self
            .supervisor
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(supervisor) = supervisor.take() {
            let _ = supervisor.join();
        }
    }
}

impl Channel for Broker {
    fn state(&self) -> BrokerState {
        self.state()
    }

    fn request(&self, message_type: &str, payload: Payload) -> Result<Payload, RequestError> {
        self.shared
            .request(message_type, payload, self.timeouts.request)
    }

    fn replace(&self) {
        self.shared.replace();
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn supervise(
    shared: &Shared,
    program: &Path,
    arguments: &[OsString],
    timeouts: Timeouts,
    check: &dyn Fn() -> Result<Option<File>, Failure>,
) {
    let mut restarts = VecDeque::new();
    loop {
        let result = match check() {
            Ok(confirmed) => run_once(shared, program, arguments, timeouts, confirmed),
            Err(error) if error.is::<io::Error>() => {
                // Quem tem o ficheiro ocupado costuma largá-lo logo: não gastar as tentativas.
                if !pause(shared, Duration::from_secs(1)) {
                    return;
                }
                Err(error)
            }
            Err(error) => {
                shared.record_lost(&error);
                let mut status = shared.lock();
                status.state = BrokerState::Altered;
                let stopping = shared.changed.wait_while(status, |status| !status.stopping);
                drop(stopping);
                return;
            }
        };
        {
            let mut status = shared.lock();
            status.disconnect();
            status.pid = None;
            if status.stopping {
                return;
            }
        }
        // Sem base de dados aberta, o registo fica no stderr.
        if let Err(error) = result {
            shared.record_lost(&error);
        }
        if !pause(shared, restart_delay(&mut restarts, Instant::now())) {
            return;
        }
    }
}

/// Quanto esperar para que nenhum período tenha mais de [`RESTART_LIMIT`] reinícios.
fn restart_delay(restarts: &mut VecDeque<Instant>, now: Instant) -> Duration {
    let mut at = now;
    if restarts.len() >= RESTART_LIMIT
        && let Some(oldest) = restarts.pop_front()
    {
        at = now.max(oldest + RESTART_PERIOD);
    }
    restarts.push_back(at);
    at - now
}

/// Mostra o broker como indisponível durante `wait`. `false` se entretanto a aplicação fechar.
fn pause(shared: &Shared, wait: Duration) -> bool {
    if wait.is_zero() {
        return true;
    }
    let mut status = shared.lock();
    status.state = BrokerState::Unavailable;
    let (mut status, _) = shared
        .changed
        .wait_timeout_while(status, wait, |status| !status.stopping)
        .unwrap_or_else(PoisonError::into_inner);
    status.state = BrokerState::Starting;
    !status.stopping
}

/// Arranca o broker e vigia-o até ele morrer. Quando devolve, o processo já não existe.
fn run_once(
    shared: &Shared,
    program: &Path,
    arguments: &[OsString],
    timeouts: Timeouts,
    confirmed: Option<File>,
) -> Result<(), Failure> {
    let mut child = command(program, arguments).spawn()?;
    drop(confirmed);
    let result = watch(shared, &mut child, timeouts);
    let stopping = {
        let mut status = shared.lock();
        // Já aqui: quem espera por uma resposta não tem de esperar pelo fim do processo.
        status.disconnect();
        status.stopping
    };
    // Só um fecho pedido merece espera: o broker pode estar a meio de um passo do journal.
    if stopping {
        wait_for_exit(&mut child, EXIT_GRACE);
    }
    let _ = child.kill();
    child.wait()?;
    result
}

fn command(program: &Path, arguments: &[OsString]) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn wait_for_exit(child: &mut Child, limit: Duration) {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
        thread::sleep(Duration::from_millis(20));
    }
}

fn watch(shared: &Shared, child: &mut Child, timeouts: Timeouts) -> Result<(), Failure> {
    let stdin = child.stdin.take().ok_or("broker has no stdin")?;
    let stdout = child.stdout.take().ok_or("broker has no stdout")?;
    converse(shared, stdin, stdout, child.id(), timeouts)
}

/// Conversa com o broker até ele falhar ou a aplicação fechar.
fn converse(
    shared: &Shared,
    mut stdin: impl Write + Send + 'static,
    stdout: impl Read + Send + 'static,
    pid: u32,
    timeouts: Timeouts,
) -> Result<(), Failure> {
    let messages = read_in_background(stdout)?;
    let hello = hello()?;
    write_message(&mut stdin, &hello)?;
    {
        let mut status = shared.lock();
        if status.stopping {
            return Ok(());
        }
        status.pid = Some(pid);
        status.condemned = false;
        status.outgoing = Some(write_in_background(stdin)?);
    }
    check_hello(&hello, next(shared, &messages, timeouts.hello)?)?;
    {
        let mut status = shared.lock();
        // Se a aplicação começou a fechar, o canal já não existe.
        if status.outgoing.is_some() {
            status.state = BrokerState::Active;
        }
    }

    let mut sequences = InboundSequences::default();
    loop {
        match next(shared, &messages, timeouts.heartbeat)? {
            Message::Event(event)
                if event.message_type.as_str() == HEARTBEAT
                    && event.correlation_id == hello.correlation_id =>
            {
                sequences.accept(&event)?;
            }
            // Só em fila: a janela do contrato limita quantos podem estar por registar.
            Message::Event(event) if event.message_type.as_str() != HEARTBEAT => {
                sequences.accept(&event)?;
                let listener = shared.events.get().ok_or("nobody handles broker events")?;
                listener.send((pid, event))?;
            }
            Message::Response(response) => shared.deliver(response)?,
            _ => return Err("unexpected message from the broker".into()),
        }
    }
}

fn hello() -> Result<Request, Failure> {
    let payload = to_payload(&HelloRequest {
        product_version: env!("CARGO_PKG_VERSION").to_owned(),
        nonce: Id::random(),
    })?;
    Ok(Request::new(
        MessageType::try_from(HELLO.to_owned())?,
        Id::random(),
        payload,
    ))
}

fn check_hello(request: &Request, message: Message) -> Result<(), Failure> {
    let Message::Response(response) = message else {
        return Err("broker did not answer hello".into());
    };
    if response.request_id != request.request_id || response.message_type != request.message_type {
        return Err("broker answered another request".into());
    }
    let answer: HelloResponse = match response.outcome {
        Outcome::Payload(payload) => from_payload(payload)?,
        Outcome::Error(failure) => {
            return Err(format!("broker refused hello: {:?}", failure.code).into());
        }
    };
    let sent: HelloRequest = from_payload(request.payload.clone())?;
    if answer.peer_nonce != sent.nonce || answer.product_version != sent.product_version {
        return Err("broker hello does not match".into());
    }
    Ok(())
}

/// Escreve as mensagens numa thread, que fecha o stdin quando o canal é largado.
fn write_in_background(mut stdin: impl Write + Send + 'static) -> io::Result<Sender<Message>> {
    let (sender, messages) = mpsc::channel::<Message>();
    thread::Builder::new()
        .name("broker-writer".to_owned())
        .spawn(move || {
            for message in messages {
                if write_message(&mut stdin, &message).is_err() {
                    return;
                }
            }
        })?;
    Ok(sender)
}

/// Lê mensagens numa thread, que acaba quando o processo morre ou o recetor desaparece.
fn read_in_background(
    stdout: impl Read + Send + 'static,
) -> io::Result<Receiver<Result<Message, Failure>>> {
    // Fila curta: se a aplicação se atrasar, o pipe enche e o broker espera.
    let (sender, receiver) = mpsc::sync_channel(16);
    thread::Builder::new()
        .name("broker-reader".to_owned())
        .spawn(move || read_messages(stdout, &sender))?;
    Ok(receiver)
}

fn read_messages(stdout: impl Read, sender: &SyncSender<Result<Message, Failure>>) {
    let mut input = BufReader::new(stdout);
    loop {
        let message = match read_line(&mut input) {
            Ok(Some(line)) => Message::decode(&line).map_err(Failure::from),
            Ok(None) => return,
            Err(error) => Err(error.into()),
        };
        let last = message.is_err();
        if sender.send(message).is_err() || last {
            return;
        }
    }
}

/// Próxima mensagem. Desiste logo que a aplicação esteja a fechar, mesmo que cheguem mensagens.
// ponytail: consulta `stopping` a cada fatia; um canal próprio só se a demora se notar.
fn next(
    shared: &Shared,
    messages: &Receiver<Result<Message, Failure>>,
    timeout: Duration,
) -> Result<Message, Failure> {
    const SLICE: Duration = Duration::from_millis(100);
    let deadline = Instant::now() + timeout;
    loop {
        {
            let status = shared.lock();
            if status.stopping {
                return Err("the app is closing".into());
            }
            if status.condemned {
                return Err("broker replaced to discard its keys".into());
            }
        }
        match messages.recv_timeout(SLICE) {
            Ok(message) => return message,
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("broker stopped responding".into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("broker closed the channel".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_most_three_restarts_in_any_minute() {
        let start = Instant::now();
        let mut restarts = VecDeque::new();
        let mut now = start;
        // Um broker que morre no instante em que arranca.
        let times: Vec<_> = (0..7)
            .map(|_| {
                now += restart_delay(&mut restarts, now);
                (now - start).as_secs()
            })
            .collect();
        assert_eq!(times, [0, 0, 0, 60, 60, 60, 120]);

        now += Duration::from_secs(300);
        assert_eq!(restart_delay(&mut restarts, now), Duration::ZERO);
    }

    /// Um broker preso pode continuar a dar sinais de vida; isso não impede o fecho.
    #[test]
    fn closing_wins_over_messages_still_arriving() {
        let shared = Shared::new();
        shared.lock().stopping = true;
        let (sender, receiver) = mpsc::sync_channel(1);
        sender.send(Ok(Message::Request(hello().unwrap()))).unwrap();
        assert!(next(&shared, &receiver, Duration::from_secs(60)).is_err());
    }

    /// O que o broker a fingir faz com cada pedido, depois do `hello`.
    type Behaviour = fn(&mut dyn Write, &Request);

    /// Canal com um broker a fingir numa thread. `None` se ele nunca chegar a ficar ativo.
    fn connect(behaviour: Behaviour) -> (Arc<Shared>, JoinHandle<Result<(), String>>) {
        let (broker_input, app_output) = io::pipe().unwrap();
        let (app_input, mut broker_output) = io::pipe().unwrap();
        thread::spawn(move || {
            let mut input = BufReader::new(broker_input);
            while let Ok(Some(line)) = read_line(&mut input) {
                let Message::Request(request) = Message::decode(&line).unwrap() else {
                    panic!("the app only sends requests");
                };
                if request.message_type.as_str() == HELLO {
                    let hello: HelloRequest = from_payload(request.payload.clone()).unwrap();
                    let answer = to_payload(&HelloResponse {
                        product_version: hello.product_version,
                        nonce: Id::random(),
                        peer_nonce: hello.nonce,
                    });
                    answer_with(&mut broker_output, &request, answer.unwrap());
                } else {
                    behaviour(&mut broker_output, &request);
                }
            }
        });
        let shared = Arc::new(Shared::new());
        let conversation = {
            let shared = Arc::clone(&shared);
            thread::spawn(move || {
                let result = converse(&shared, app_output, app_input, 1, Timeouts::default());
                shared.lock().disconnect();
                result.map_err(|error| error.to_string())
            })
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while shared.lock().state != BrokerState::Active {
            assert!(Instant::now() < deadline, "never active");
            thread::yield_now();
        }
        (shared, conversation)
    }

    fn answer_with(output: &mut dyn Write, request: &Request, payload: Payload) {
        let mut output = output;
        write_message(&mut output, &request.respond(Outcome::Payload(payload))).unwrap();
    }

    fn echo(output: &mut dyn Write, request: &Request) {
        answer_with(output, request, request.payload.clone());
    }

    fn payload(value: i64) -> Payload {
        Payload::from_iter([("value".to_owned(), value.into())])
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn each_request_gets_its_own_answer() {
        let (shared, _) = connect(echo);
        thread::scope(|scope| {
            for value in 0..16 {
                let shared = &shared;
                scope.spawn(move || {
                    let answer = shared.request("test.echo", payload(value), LONG);
                    assert_eq!(answer, Ok(payload(value)));
                });
            }
        });
        assert!(shared.lock().pending.is_empty());
    }

    #[test]
    fn a_refusal_keeps_its_code() {
        let (shared, _) = connect(|output, request| {
            let mut output = output;
            write_message(&mut output, &request.fail(ErrorCode::KeyUnavailable)).unwrap();
        });
        assert_eq!(
            shared.request("test.echo", payload(1), LONG),
            Err(RequestError::Refused(ErrorCode::KeyUnavailable))
        );
    }

    /// O primeiro pedido só tem resposta quando chega o segundo.
    #[test]
    fn a_late_answer_is_ignored_and_the_channel_goes_on() {
        let (shared, conversation) = connect(|output, request| {
            thread_local!(static HELD: std::cell::RefCell<Option<Request>> = const { std::cell::RefCell::new(None) });
            match HELD.take() {
                None => HELD.set(Some(request.clone())),
                Some(held) => {
                    echo(output, &held);
                    echo(output, request);
                }
            }
        });
        let timeout = Duration::from_millis(1);
        assert_eq!(
            shared.request("test.echo", payload(1), timeout),
            Err(RequestError::TimedOut)
        );
        assert_eq!(
            shared.request("test.echo", payload(2), LONG),
            Ok(payload(2))
        );
        assert!(shared.lock().pending.is_empty());
        assert!(!conversation.is_finished());
    }

    #[test]
    fn unknown_repeated_and_mismatched_answers_close_the_channel() {
        let cases: [(&str, Behaviour, bool); 3] = [
            (
                "not made",
                |output, request| {
                    let mut other = request.clone();
                    other.request_id = Id::random();
                    echo(output, &other);
                },
                false,
            ),
            (
                "not made",
                |output, request| {
                    echo(output, request);
                    echo(output, request);
                },
                true,
            ),
            (
                "another request",
                |output, request| {
                    let mut other = request.clone();
                    other.message_type = MessageType::try_from("test.other".to_owned()).unwrap();
                    echo(output, &other);
                },
                false,
            ),
        ];
        for (reason, behaviour, answered) in cases {
            let (shared, conversation) = connect(behaviour);
            let answer = shared.request("test.echo", payload(1), LONG);
            let expected = if answered {
                Ok(payload(1))
            } else {
                Err(RequestError::Unavailable)
            };
            assert_eq!(answer, expected, "{reason}");
            let error = conversation.join().unwrap().unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    }

    #[test]
    fn a_broker_that_dies_fails_the_pending_request() {
        // Entrar em pânico larga os dois lados do canal, como a morte do processo.
        let (shared, conversation) = connect(|_, _| std::panic::resume_unwind(Box::new(())));
        assert_eq!(
            shared.request("test.echo", payload(1), LONG),
            Err(RequestError::Unavailable)
        );
        assert!(conversation.join().unwrap().is_err());
        assert_eq!(
            shared.request("test.echo", payload(1), LONG),
            Err(RequestError::Unavailable)
        );
    }

    /// `replace` e o fecho da aplicação libertam quem espera, sem esperar pelo broker.
    #[test]
    fn replacing_or_closing_fails_the_pending_request() {
        for close in [false, true] {
            let (shared, conversation) = connect(|_, _| {});
            thread::scope(|scope| {
                let waiting = scope.spawn(|| shared.request("test.echo", payload(1), LONG));
                while shared.lock().pending.is_empty() {
                    thread::yield_now();
                }
                if close {
                    let mut status = shared.lock();
                    status.stopping = true;
                    status.disconnect();
                } else {
                    shared.replace();
                }
                assert_eq!(waiting.join().unwrap(), Err(RequestError::Unavailable));
            });
            assert!(conversation.join().unwrap().is_err());
        }
    }
}
