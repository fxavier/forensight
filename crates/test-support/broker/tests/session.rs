//! Pedidos de chaves e sessão contra um broker verdadeiro, com um keystore falso.

#![forbid(unsafe_code)]

use std::{
    env, fs,
    io::{BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use protocol::{Id, Message, Outcome, Sha256, read_line};
use serde_json::{Value, json};

const ANA: &str = "0194f2c0-7a8a-7b00-a000-000000000001";
const PASSWORD: &str = "palavra-passe-muito-secreta";

/// Pasta própria de cada teste, apagada no fim.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = env::temp_dir().join(format!("forensight-{}", String::from(Id::random())));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn secret(&self, name: &str) -> String {
        fs::read(self.0.join(name))
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Broker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Broker {
    fn start(folder: &Folder) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_test-broker"))
            .arg("broker")
            .arg(&folder.0)
            .env("FORENSIGHT_TEST_KEYSTORE", &folder.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut broker = Self {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        let hello = json!({"productVersion": env!("CARGO_PKG_VERSION"), "nonce": ANA});
        broker.ask("hello", hello).unwrap();
        broker
    }

    fn ask(&mut self, kind: &str, payload: Value) -> Result<Value, String> {
        self.ask_as(&String::from(Id::random()), kind, payload)
    }

    /// Resposta ao pedido, ou o código do erro. Ignora os sinais de vida.
    fn ask_as(&mut self, id: &str, kind: &str, payload: Value) -> Result<Value, String> {
        let request = json!({"protocolVersion": "1.0", "kind": "request", "type": kind,
            "requestId": id, "correlationId": ANA, "payload": payload});
        writeln!(self.stdin, "{request}").unwrap();
        loop {
            let line = read_line(&mut self.stdout).unwrap().unwrap();
            if let Message::Response(response) = Message::decode(&line).unwrap() {
                assert_eq!(String::from(response.request_id), id);
                return match response.outcome {
                    Outcome::Payload(payload) => Ok(Value::Object(payload)),
                    Outcome::Error(failure) => Err(format!("{:?}", failure.code)),
                };
            }
        }
    }

    fn wait_for(&mut self, kind: &str) {
        loop {
            let line = read_line(&mut self.stdout).unwrap().unwrap();
            if let Message::Event(event) = Message::decode(&line).unwrap()
                && event.message_type.as_str() == kind
            {
                return;
            }
        }
    }

    fn storage(&mut self, create: bool) -> Result<Value, String> {
        self.ask("storage.unlock", json!({"createIfMissing": create}))
    }

    /// Fecha o canal e devolve o stderr.
    fn close(mut self) -> String {
        drop(self.stdin);
        let mut errors = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut errors)
            .unwrap();
        assert!(self.child.wait().unwrap().success(), "{errors}");
        errors
    }
}

fn create_key(password: &str) -> Value {
    json!({"userId": ANA, "keyVersion": 1, "password": password})
}

fn unlock(password: &str, key: &Value) -> Value {
    json!({"userId": ANA, "keyVersion": 1, "password": password, "key": key})
}

fn failure(code: &str) -> Result<Value, String> {
    Err(code.to_owned())
}

#[test]
fn a_session_survives_a_restart_and_leaves_no_secret_on_stderr() {
    let folder = Folder::new();
    let mut broker = Broker::start(&folder);
    assert_eq!(broker.storage(false), failure("KeyUnavailable"));
    let storage = broker.storage(true).unwrap();
    let key = broker.ask("user.create_key", create_key(PASSWORD)).unwrap();
    let mut errors = broker.close();

    let mut broker = Broker::start(&folder);
    assert_eq!(broker.storage(false), Ok(storage.clone()));
    assert_eq!(
        broker.ask("vault.unlock", unlock("wrong-password", &key)),
        failure("NotAuthenticated")
    );
    assert_eq!(
        broker.ask("vault.unlock", unlock(PASSWORD, &key)),
        Ok(json!({}))
    );
    assert_eq!(broker.ask("vault.lock", json!({})), Ok(json!({})));

    // Pedidos inválidos com segredos, e um keystore que falha: tudo o que escreve no stderr.
    let mut invalid = unlock(PASSWORD, &key);
    invalid["other"] = json!(PASSWORD);
    assert_eq!(
        broker.ask("vault.unlock", invalid),
        failure("ProtocolViolation")
    );
    fs::write(folder.0.join("unavailable"), "").unwrap();
    assert_eq!(
        broker.ask("vault.unlock", unlock(PASSWORD, &key)),
        failure("KeyUnavailable")
    );
    errors += &broker.close();

    assert!(errors.contains("key store unavailable"), "{errors}");
    let database_key = folder.secret("app-db-key");
    assert_eq!(storage["databaseKey"], json!(database_key));
    for secret in [
        PASSWORD,
        "wrong-password",
        &database_key,
        &folder.secret("user-kek-salt"),
        key["wrappedPrivateKey"].as_str().unwrap(),
    ] {
        assert!(!errors.contains(secret), "secret on stderr");
    }
}

/// Se a resposta viesse da memória, repetir o pedido daria o mesmo resultado que da primeira vez.
#[test]
fn repeated_requests_with_secrets_are_executed_again() {
    let folder = Folder::new();
    let mut broker = Broker::start(&folder);
    let storage = String::from(Id::random());
    let create = String::from(Id::random());
    let open = String::from(Id::random());

    let request = json!({"createIfMissing": true});
    broker
        .ask_as(&storage, "storage.unlock", request.clone())
        .unwrap();
    let first = broker
        .ask_as(&create, "user.create_key", create_key(PASSWORD))
        .unwrap();
    let second = broker
        .ask_as(&create, "user.create_key", create_key(PASSWORD))
        .unwrap();
    assert_ne!(first["publicKey"], second["publicKey"]);
    broker
        .ask_as(&open, "vault.unlock", unlock(PASSWORD, &first))
        .unwrap();

    fs::write(folder.0.join("unavailable"), "").unwrap();
    assert_eq!(
        broker.ask_as(&storage, "storage.unlock", request.clone()),
        failure("KeyUnavailable")
    );
    assert_eq!(
        broker.ask_as(&open, "vault.unlock", unlock(PASSWORD, &first)),
        failure("KeyUnavailable")
    );

    for (kind, request) in [
        ("user.issue_password", json!({"userId": ANA})),
        (
            "user.check_password",
            json!({"userId": ANA, "password": "x", "verifier": "y"}),
        ),
        ("vault.check", unlock(PASSWORD, &first)),
    ] {
        let id = String::from(Id::random());
        let unavailable = failure("KeyUnavailable");
        assert_eq!(broker.ask_as(&id, kind, request.clone()), unavailable);
        fs::remove_file(folder.0.join("unavailable")).unwrap();
        assert_ne!(broker.ask_as(&id, kind, request), unavailable, "{kind}");
        fs::write(folder.0.join("unavailable"), "").unwrap();
    }

    // Sem isto, a chave de recuperação ficaria na memória do broker.
    let id = String::from(Id::random());
    let one = broker
        .ask_as(&id, "recovery.create_key", json!({}))
        .unwrap();
    let other = broker
        .ask_as(&id, "recovery.create_key", json!({}))
        .unwrap();
    assert_ne!(one["code"], other["code"]);
    // Se o primeiro teste ficasse em memória, repetir o pedido com outro código violava o protocolo.
    let id = String::from(Id::random());
    for code in [&one["code"], &other["code"]] {
        let request = json!({"publicKey": "00".repeat(32), "code": code});
        let answer = broker.ask_as(&id, "recovery.check_key", request);
        assert_eq!(answer, failure("NotAuthenticated"));
    }

    // A falha também não fica guardada.
    fs::remove_file(folder.0.join("unavailable")).unwrap();
    assert!(broker.ask_as(&storage, "storage.unlock", request).is_ok());
    broker.close();
}

/// A chave da base sem o sal só pode ser uma perda; o sal sem a chave, uma instalação interrompida.
#[test]
fn an_interrupted_installation_is_completed() {
    let folder = Folder::new();
    fs::write(folder.0.join("user-kek-salt"), [7; 32]).unwrap();
    let mut broker = Broker::start(&folder);
    assert_eq!(broker.storage(false), failure("KeyUnavailable"));
    assert!(broker.storage(true).is_ok());
    assert_eq!(folder.secret("user-kek-salt"), "07".repeat(32));

    fs::remove_file(folder.0.join("user-kek-salt")).unwrap();
    assert_eq!(broker.storage(true), failure("KeyUnavailable"));
    assert!(!folder.0.join("user-kek-salt").exists());
    broker.close();
}

/// Uma autorização serve uma vez, até à sua hora, e só para o plano que a pessoa confirmou.
#[test]
fn an_expired_repeated_or_altered_grant_is_refused() {
    const CASE: &str = "0194f2c0-7a8a-7b00-a000-000000000002";
    const OTHER: &str = "0194f2c0-7a8a-7b00-a000-000000000003";
    let folder = Folder::new();
    let mut broker = Broker::start(&folder);
    broker.storage(true).unwrap();
    let key = broker.ask("user.create_key", create_key(PASSWORD)).unwrap();
    let recipient = json!({"id": ANA, "keyVersion": 1, "publicKey": key["publicKey"]});
    let case = json!({"caseId": CASE, "recipients": [recipient]});
    let case = broker.ask("case.create_key", case).unwrap();

    let source = folder.0.join("nada");
    let plan = json!({"planVersion": "1.0", "caseId": CASE, "sessionId": ANA,
        "providerId": "import.local", "providerVersion": "0.1.0", "sourcePath": source, "sourceDescription": "x",
        "purpose": null, "authorizationReference": null,
        "items": [{"planItemId": ANA, "path": source, "sizeBytes": 1, "modifiedAtMs": null,
            "groupId": null, "rejected": null}]})
    .to_string();
    let request = json!({
        "grant": {"grantId": OTHER, "sessionId": ANA, "caseId": CASE,
            "planHash": String::from(Sha256::of(plan.as_bytes())), "providerId": "import.local",
            "expiresAt": "2999-01-01T00:00:00Z"},
        "caseKeyVersion": 1, "wrappedKey": case["wrappedKeys"][0]});
    let with = |pointer: &str, value: Value| {
        let mut changed = request.clone();
        let (parent, field) = pointer.rsplit_once('/').unwrap();
        changed.pointer_mut(parent).unwrap()[field] = value;
        changed
    };

    let part =
        |offset: usize, text: &str| json!({"sessionId": ANA, "offset": offset, "text": text});
    // Sem plano não há o que autorizar; uma parte fora do sítio deita fora as anteriores.
    let (start, end) = plan.split_at(9);
    let without = broker.ask("ingest.start", request.clone());
    assert_eq!(without, failure("PlanChanged"));
    assert!(broker.ask("ingest.plan_part", part(0, start)).is_ok());
    let misplaced = broker.ask("ingest.plan_part", part(8, end));
    assert_eq!(misplaced, failure("ProtocolViolation"));
    let missing = broker.ask("ingest.plan_part", part(9, end));
    assert_eq!(missing, failure("ProtocolViolation"));
    let mut stranger = part(9, end);
    stranger["sessionId"] = json!(OTHER);
    assert!(broker.ask("ingest.plan_part", part(0, start)).is_ok());
    let stranger = broker.ask("ingest.plan_part", stranger);
    assert_eq!(stranger, failure("ProtocolViolation"));
    let send = |broker: &mut Broker, plan: &str| {
        let (start, end) = plan.split_at(9);
        assert!(broker.ask("ingest.plan_part", part(0, start)).is_ok());
        assert!(broker.ask("ingest.plan_part", part(9, end)).is_ok());
    };
    send(&mut broker, &plan);

    // Sem sessão no cofre ninguém importa, e a autorização não se gasta.
    let closed = broker.ask("ingest.start", request.clone());
    assert_eq!(closed, failure("NotAuthenticated"));
    broker.ask("vault.unlock", unlock(PASSWORD, &key)).unwrap();
    let altered = plan.replace(r#""sizeBytes":1"#, r#""sizeBytes":2"#);
    assert_ne!(altered, plan);
    for (changed, code) in [
        (
            with("/grant/expiresAt", json!("2020-01-01T00:00:00Z")),
            "GrantInvalid",
        ),
        (with("/grant/caseId", json!(OTHER)), "GrantInvalid"),
        (with("/grant/sessionId", json!(OTHER)), "PlanChanged"),
        (with("/grant/deviceRef", json!("x")), "UnsupportedMethod"),
        (with("/wrappedKey", json!("00")), "IntegrityCheckFailed"),
    ] {
        assert_eq!(broker.ask("ingest.start", changed), failure(code));
    }
    send(&mut broker, &altered);
    let changed = broker.ask("ingest.start", request.clone());
    assert_eq!(changed, failure("PlanChanged"));
    // Grande o bastante para ainda estar a correr quando chega o pedido seguinte.
    let mut second = request.clone();
    let large = folder.0.join("grande.bin");
    fs::write(&large, vec![7; 64 << 20]).unwrap();
    let metadata = fs::metadata(&large).unwrap();
    let mut other: Value = serde_json::from_str(&plan).unwrap();
    other["items"][0]["path"] = json!(large);
    other["items"][0]["sizeBytes"] = json!(metadata.len());
    other["items"][0]["modifiedAtMs"] = json!(protocol::unix_ms(metadata.modified().unwrap()));
    let other = other.to_string();
    second["grant"]["grantId"] = json!(CASE);
    second["grant"]["planHash"] = json!(String::from(Sha256::of(other.as_bytes())));
    send(&mut broker, &other);
    assert_eq!(broker.ask("ingest.start", second), Ok(json!({})));
    send(&mut broker, &plan);
    let busy = broker.ask("ingest.start", request.clone());
    assert_eq!(busy, failure("ProtocolViolation"));
    broker.wait_for("ingest.finished");

    assert_eq!(broker.ask("ingest.start", request.clone()), Ok(json!({})));
    let repeated = broker.ask("ingest.start", request);
    assert_eq!(repeated, failure("GrantConsumed"));
    broker.close();
}
