//! Arranca o broker, vigia-o e volta a arrancá-lo quando morre.

use std::{
    collections::VecDeque,
    error::Error,
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use protocol::{
    HEARTBEAT, HELLO, HelloRequest, HelloResponse, Id, InboundSequences, Message, MessageType,
    Outcome, Request, from_payload, read_line, to_payload, write_message,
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
}

/// Prazos da vigilância.
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub hello: Duration,
    /// Três sinais de vida perdidos, a 5 segundos cada.
    pub heartbeat: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(15),
            heartbeat: Duration::from_secs(15),
        }
    }
}

#[derive(Debug)]
struct Status {
    state: BrokerState,
    pid: Option<u32>,
    stopping: bool,
    /// Fechá-lo é o pedido para o broker terminar.
    stdin: Option<ChildStdin>,
}

#[derive(Debug)]
struct Shared {
    status: Mutex<Status>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Processo do broker, mantido vivo por uma thread. Largá-lo termina o processo.
#[derive(Debug)]
pub struct Broker {
    shared: Arc<Shared>,
    supervisor: Option<JoinHandle<()>>,
}

impl Broker {
    /// Começa a vigiar o broker em `program`. Não espera que ele fique ativo.
    ///
    /// # Errors
    /// Se `program` não for um caminho absoluto ou se não for possível criar a thread.
    pub fn start(program: PathBuf, timeouts: Timeouts) -> std::io::Result<Self> {
        if !program.is_absolute() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "broker path is not absolute",
            ));
        }
        let shared = Arc::new(Shared {
            status: Mutex::new(Status {
                state: BrokerState::Starting,
                pid: None,
                stopping: false,
                stdin: None,
            }),
            changed: Condvar::new(),
        });
        let supervisor = {
            let shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("broker-supervisor".to_owned())
                .spawn(move || supervise(&shared, &program, timeouts))?
        };
        Ok(Self {
            shared,
            supervisor: Some(supervisor),
        })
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
}

impl Drop for Broker {
    fn drop(&mut self) {
        {
            let mut status = self.shared.lock();
            status.stopping = true;
            status.stdin = None;
        }
        self.shared.changed.notify_all();
        if let Some(supervisor) = self.supervisor.take() {
            let _ = supervisor.join();
        }
    }
}

fn supervise(shared: &Shared, program: &Path, timeouts: Timeouts) {
    let mut starts: VecDeque<Instant> = VecDeque::new();
    loop {
        starts.push_back(Instant::now());
        let result = run_once(shared, program, timeouts);
        {
            let mut status = shared.lock();
            status.stdin = None;
            status.pid = None;
            if status.stopping {
                return;
            }
            status.state = BrokerState::Starting;
        }
        // Fica no app.db quando ele existir (DF-005.1).
        if let Err(error) = result {
            eprintln!("forensight: broker lost: {error}");
        }
        if !wait_for_a_turn(shared, &mut starts) {
            return;
        }
    }
}

/// Espera até haver direito a outro arranque. `false` se entretanto a aplicação fechar.
fn wait_for_a_turn(shared: &Shared, starts: &mut VecDeque<Instant>) -> bool {
    // O primeiro arranque não é um reinício.
    if starts.len() <= RESTART_LIMIT {
        return true;
    }
    let Some(oldest) = starts.pop_front() else {
        return true;
    };
    let wait = RESTART_PERIOD.saturating_sub(oldest.elapsed());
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
fn run_once(shared: &Shared, program: &Path, timeouts: Timeouts) -> Result<(), Failure> {
    let mut child = command(program).spawn()?;
    let result = watch(shared, &mut child, timeouts);
    let stopping = {
        let mut status = shared.lock();
        status.stdin = None;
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

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .arg("broker")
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
    let mut stdin = child.stdin.take().ok_or("broker has no stdin")?;
    let stdout = child.stdout.take().ok_or("broker has no stdout")?;

    let messages = read_in_background(stdout)?;
    let hello = hello()?;
    write_message(&mut stdin, &hello)?;
    {
        let mut status = shared.lock();
        if status.stopping {
            return Ok(());
        }
        status.pid = Some(child.id());
        status.stdin = Some(stdin);
    }
    check_hello(&hello, next(&messages, timeouts.hello)?)?;
    shared.lock().state = BrokerState::Active;

    let mut sequences = InboundSequences::default();
    loop {
        match next(&messages, timeouts.heartbeat)? {
            Message::Event(event) if event.message_type.as_str() == HEARTBEAT => {
                sequences.accept(&event)?;
            }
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

/// Lê mensagens numa thread, que acaba quando o processo morre ou o recetor desaparece.
fn read_in_background(stdout: ChildStdout) -> std::io::Result<Receiver<Result<Message, Failure>>> {
    // Fila curta: se a aplicação se atrasar, o pipe enche e o broker espera.
    let (sender, receiver) = mpsc::sync_channel(16);
    thread::Builder::new()
        .name("broker-reader".to_owned())
        .spawn(move || read_messages(stdout, &sender))?;
    Ok(receiver)
}

fn read_messages(stdout: ChildStdout, sender: &SyncSender<Result<Message, Failure>>) {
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

fn next(
    messages: &Receiver<Result<Message, Failure>>,
    timeout: Duration,
) -> Result<Message, Failure> {
    match messages.recv_timeout(timeout) {
        Ok(message) => message,
        Err(mpsc::RecvTimeoutError::Timeout) => Err("broker stopped responding".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("broker closed the channel".into()),
    }
}
