//! Broker do produto, em processos verdadeiros. Nada aqui pode pedir chaves: seriam as do keystore
//! desta conta. Esses testes estão em `crates/test-support/broker`.
//!
//! Cobre PROC-003, IPC-001 e OFFLINE-001 para esta parte.

#![forbid(unsafe_code)]

use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{self, Child, Command, Output, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use app_services::{Broker, BrokerState, Timeouts};
use protocol::{HEARTBEAT, Message, Outcome};
use serde_json::{Value, json};

const RUNTIME: &str = env!("CARGO_BIN_EXE_forensight-runtime");
const ID: &str = "0194f2c0-7a8a-7b00-a000-000000000001";
const WAIT: Duration = Duration::from_secs(30);

fn start() -> Broker {
    Broker::start(
        PathBuf::from(RUNTIME),
        &env::temp_dir(),
        Timeouts::default(),
    )
    .unwrap()
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn active_pid(broker: &Broker) -> u32 {
    wait_until("broker active", || broker.state() == BrokerState::Active);
    broker.pid().unwrap()
}

fn run(program: &str, arguments: &[&str]) -> Output {
    Command::new(program).args(arguments).output().unwrap()
}

fn is_running(pid: u32) -> bool {
    let pid = pid.to_string();
    if cfg!(windows) {
        let output = run(
            "tasklist",
            &["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"],
        );
        String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
    } else {
        run("kill", &["-0", &pid]).status.success()
    }
}

fn kill(pid: u32) {
    let pid = pid.to_string();
    let output = if cfg!(windows) {
        run("taskkill", &["/F", "/PID", &pid])
    } else {
        run("kill", &["-KILL", &pid])
    };
    assert!(output.status.success(), "{output:?}");
}

/// Portas TCP em escuta que pertencem a `pid`.
fn listening_ports(pid: u32) -> Vec<String> {
    let pid = pid.to_string();
    let (program, arguments, owner): (_, &[&str], _) = if cfg!(windows) {
        ("netstat", &["-ano"], format!(" {pid}"))
    } else if cfg!(target_os = "macos") {
        (
            "lsof",
            &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fp"],
            format!("p{pid}"),
        )
    } else {
        ("ss", &["-Hltnp"], format!("pid={pid},"))
    };
    let output = run(program, arguments);
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| {
            if cfg!(windows) {
                line.contains("LISTENING") && line.trim_end().ends_with(&owner)
            } else if cfg!(target_os = "macos") {
                *line == owner
            } else {
                line.contains(&owner)
            }
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_dead_broker_is_noticed_and_replaced() {
    let broker = start();
    let first = active_pid(&broker);
    kill(first);
    wait_until("replacement", || {
        broker.state() == BrokerState::Active && broker.pid().is_some_and(|pid| pid != first)
    });
    assert!(!is_running(first));
}

#[test]
fn closing_the_app_ends_the_broker() {
    let broker = start();
    let pid = active_pid(&broker);
    assert!(is_running(pid));
    drop(broker);
    assert!(!is_running(pid));
}

/// Não é um teste: faz de aplicação para o teste seguinte, que corre este executável.
#[test]
#[ignore = "helper process"]
fn helper_app() {
    let broker = start();
    println!("\nbroker={}", active_pid(&broker));
    thread::sleep(WAIT * 4);
}

#[test]
fn killing_the_app_leaves_no_orphan() {
    let mut app = Command::new(env::current_exe().unwrap())
        .args(["--exact", "helper_app", "--ignored", "--nocapture"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = BufReader::new(app.stdout.take().unwrap())
        .lines()
        .find_map(|line| line.unwrap().strip_prefix("broker=")?.parse().ok())
        .expect("helper did not report the broker");
    assert!(is_running(pid));

    app.kill().unwrap();
    app.wait().unwrap();
    wait_until("orphan broker gone", || !is_running(pid));
}

#[test]
fn a_broker_that_keeps_dying_is_reported_as_unavailable() {
    // Um programa do sistema que recusa o argumento "broker" e sai logo.
    let program = if cfg!(windows) {
        PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32\\whoami.exe")
    } else {
        PathBuf::from("/usr/bin/false")
    };
    let broker = Broker::start(program, &env::temp_dir(), Timeouts::default()).unwrap();
    wait_until("unavailable", || broker.state() == BrokerState::Unavailable);
    let closing = Instant::now();
    drop(broker);
    assert!(
        closing.elapsed() < Duration::from_secs(5),
        "closing waited for the next attempt"
    );
}

/// SIGSTOP não existe em Windows; lá, o prazo é o mesmo código.
#[cfg(unix)]
#[test]
fn a_frozen_broker_is_replaced() {
    let timeouts = Timeouts {
        heartbeat: Duration::from_secs(10),
        ..Timeouts::default()
    };
    let broker = Broker::start(PathBuf::from(RUNTIME), &env::temp_dir(), timeouts).unwrap();
    let first = active_pid(&broker);
    // Mais do que o prazo: os sinais de vida mantêm-no.
    thread::sleep(Duration::from_secs(12));
    assert_eq!(broker.pid(), Some(first));

    assert!(run("kill", &["-STOP", &first.to_string()]).status.success());
    wait_until("replacement", || {
        broker.state() == BrokerState::Active && broker.pid().is_some_and(|pid| pid != first)
    });
    assert!(!is_running(first));
}

/// Fechar a aplicação não espera pelo prazo dos sinais de vida, só pela tolerância de saída.
#[cfg(unix)]
#[test]
fn closing_the_app_ends_a_frozen_broker() {
    let broker = start();
    let pid = active_pid(&broker);
    assert!(run("kill", &["-STOP", &pid.to_string()]).status.success());
    let closing = Instant::now();
    broker.shutdown();
    assert!(!is_running(pid));
    assert!(
        closing.elapsed() < Duration::from_secs(9),
        "{:?}",
        closing.elapsed()
    );
}

#[test]
fn no_process_listens_on_a_tcp_port() {
    // Primeiro, a prova de que a verificação vê uma porta aberta.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    assert!(
        !listening_ports(process::id()).is_empty(),
        "the check cannot see ports"
    );
    drop(listener);

    let broker = start();
    let pid = active_pid(&broker);
    assert_eq!(listening_ports(pid), Vec::<String>::new());
    assert_eq!(listening_ports(process::id()), Vec::<String>::new());
}

fn raw_broker() -> Child {
    Command::new(RUNTIME)
        .arg("broker")
        .arg(env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn request(kind: &str, id: &str, payload: Value) -> Vec<u8> {
    let message = json!({"protocolVersion": "1.0", "kind": "request", "type": kind,
        "requestId": id, "correlationId": ID, "payload": payload});
    line(&message)
}

fn line(message: &Value) -> Vec<u8> {
    let mut line = serde_json::to_vec(message).unwrap();
    line.push(b'\n');
    line
}

fn hello(version: &str) -> Vec<u8> {
    request("hello", ID, json!({"productVersion": version, "nonce": ID}))
}

/// Envia tudo, fecha o canal e devolve o sucesso do processo, as mensagens e o stderr.
fn converse(input: &[u8]) -> (bool, Vec<Message>, String) {
    let mut child = raw_broker();
    // O broker pode fechar o canal antes de ler tudo.
    let _ = child.stdin.take().unwrap().write_all(input);
    let output = child.wait_with_output().unwrap();
    let messages = output
        .stdout
        .split_inclusive(|byte| *byte == b'\n')
        .map(|line| Message::decode(line).expect("stdout carries only protocol"))
        .collect();
    let errors = String::from_utf8(output.stderr).unwrap();
    (output.status.success(), messages, errors)
}

fn outcomes(messages: &[Message]) -> Vec<Result<(), String>> {
    messages
        .iter()
        // Numa máquina lenta pode sair um heartbeat entre as respostas.
        .filter(|message| !matches!(message, Message::Event(event) if event.message_type.as_str() == "heartbeat"))
        .map(|message| match message {
            Message::Response(response) => match &response.outcome {
                Outcome::Payload(_) => Ok(()),
                Outcome::Error(failure) => Err(format!("{:?}", failure.code)),
            },
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

#[test]
fn hostile_messages_close_the_channel() {
    let current = hello(env!("CARGO_PKG_VERSION"));
    let after_hello = |bytes: &[u8]| [current.as_slice(), bytes].concat();
    let ack =
        line(&json!({"protocolVersion": "1.0", "kind": "ack", "correlationId": ID, "sequence": 1}));
    let old = line(&json!({"protocolVersion": "2.0", "kind": "request"}));
    let huge = [vec![b'a'; protocol::MAX_MESSAGE + 1], b"\n".to_vec()].concat();

    let cases = [
        (
            "anything before hello",
            request("vault.lock", ID, json!({})),
            0,
        ),
        ("malformed", after_hello(b"{\n"), 1),
        ("too large", after_hello(&huge), 1),
        ("wrong version", after_hello(&old), 1),
        ("out of order", after_hello(&ack), 1),
        ("cut short", after_hello(b"{"), 1),
    ];
    for (name, input, answered) in cases {
        let (success, messages, errors) = converse(&input);
        assert!(!success, "{name}: accepted");
        assert_eq!(messages.len(), answered, "{name}");
        assert!(
            errors.starts_with("forensight-runtime: "),
            "{name}: {errors}"
        );
    }
}

#[test]
fn another_product_version_is_refused() {
    let (success, messages, _) = converse(&hello("0.0.9"));
    assert!(!success);
    assert_eq!(
        outcomes(&messages),
        [Err("ProtocolVersionMismatch".to_owned())]
    );
}

#[test]
fn a_repeated_request_returns_the_same_response() {
    let current = hello(env!("CARGO_PKG_VERSION"));
    let conflicting = request("vault.lock", ID, json!({}));
    let (success, messages, _) = converse(&[current.clone(), current, conflicting].concat());
    assert!(success);
    // O broker cria um nonce novo por resposta: só a original pode ser igual.
    assert_eq!(messages[0], messages[1]);
    let refused = Err("ProtocolViolation".to_owned());
    assert_eq!(outcomes(&messages), [Ok(()), Ok(()), refused]);
}

#[test]
fn the_broker_sends_numbered_heartbeats() {
    let mut child = raw_broker();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(&hello(env!("CARGO_PKG_VERSION"))).unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap())
        .split(b'\n')
        .skip(1);
    for expected in 1..=2 {
        match Message::decode(&lines.next().unwrap().unwrap()) {
            Ok(Message::Event(event)) => {
                assert_eq!(event.message_type.as_str(), HEARTBEAT);
                assert_eq!(event.sequence.get(), expected);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn wrong_arguments_do_nothing() {
    for arguments in [
        &["acquire", "extra"][..],
        &["parse", "extra"],
        &[],
        &["broker"],
        &["broker", "pasta", "extra"],
    ] {
        let output = run(RUNTIME, arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
    }
    let mut errors = String::new();
    let mut child = raw_broker();
    drop(child.stdin.take());
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut errors)
        .unwrap();
    assert!(
        child.wait().unwrap().success(),
        "closing before hello is not an error: {errors}"
    );
}

/// O keystore falso vive noutra crate; no executável distribuído não há como o escolher.
#[test]
fn the_shipped_runtime_has_no_test_key_store() {
    let program = fs::read(RUNTIME).unwrap();
    let contains = |text: &str| {
        program
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    };
    assert!(contains("mz.forensight.desktop"), "the check finds nothing");
    assert!(!contains("FORENSIGHT_TEST_KEYSTORE"));
}

/// Um worker preso a meio de um ficheiro também acaba quando o broker desaparece.
#[test]
fn a_busy_worker_ends_when_its_channel_closes() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("grande.bin");
    fs::write(&path, vec![7; 8 << 20]).unwrap();
    let metadata = fs::metadata(&path).unwrap();
    let modified = protocol::unix_ms(metadata.modified().unwrap());
    let item = json!({"planItemId": ID, "path": path, "sizeBytes": metadata.len(),
        "modifiedAtMs": modified});

    let mut worker = Command::new(RUNTIME)
        .arg("acquire")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let bytes = request("item.read", ID, item);
    protocol::write_frame(&mut input, protocol::FrameKind::Control, bytes.trim_ascii()).unwrap();
    // Um só bloco: depois ninguém lê, e o worker fica preso a escrever.
    let mut output = BufReader::new(worker.stdout.take().unwrap());
    let frame = protocol::read_frame(&mut output).unwrap().unwrap();
    assert_eq!(frame.kind, protocol::FrameKind::Data);
    thread::sleep(Duration::from_millis(300));
    assert!(worker.try_wait().unwrap().is_none());

    drop(input);
    let deadline = Instant::now() + WAIT;
    while worker.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            worker.kill().unwrap();
            panic!("orphan worker");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// INST-001: confirma-se antes de cada arranque, e um programa que não confere nunca corre.
#[test]
fn a_program_that_is_not_the_signed_one_is_never_started() {
    let checks = Arc::new(AtomicUsize::new(0));
    let broker = {
        let checks = Arc::clone(&checks);
        let program = PathBuf::from(RUNTIME);
        Broker::start_checked(program, &env::temp_dir(), Timeouts::default(), move || {
            // Trocado depois do primeiro arranque.
            match checks.fetch_add(1, Ordering::Relaxed) {
                // Ocupado, por exemplo por um antivírus: tenta-se de novo.
                0 => Err(std::io::Error::other("ocupado").into()),
                1 => Ok(Some(fs::File::open(RUNTIME)?)),
                _ => Err("trocado".into()),
            }
        })
        .unwrap()
    };
    let pid = active_pid(&broker);
    kill(pid);
    wait_until("the refusal", || broker.state() == BrokerState::Altered);
    assert_eq!(broker.pid(), None);
    // Não volta a tentar, e a aplicação fecha na mesma.
    thread::sleep(Duration::from_millis(200));
    assert_eq!(checks.load(Ordering::Relaxed), 3);
    broker.shutdown();
}
