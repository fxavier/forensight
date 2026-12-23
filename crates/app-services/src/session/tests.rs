use std::{sync::mpsc, thread};

use protocol::{
    CreateKeyRequest, ErrorCode, Payload, STORAGE_UNLOCK, StorageUnlockRequest,
    StorageUnlockResponse, USER_CREATE_KEY, UserKey, VAULT_LOCK, VAULT_UNLOCK, VaultUnlockRequest,
    from_payload, to_payload,
};
use tempfile::TempDir;
use time::OffsetDateTime;

use super::*;

const PASSWORD: &str = "uma frase bem comprida";
const DATABASE_KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

type Hook = Box<dyn Fn() + Send>;

/// Broker em memória, com o mesmo contrato do verdadeiro.
#[derive(Default)]
struct FakeBroker {
    down: bool,
    /// Chave da `app.db` no keystore do SO.
    database_key: Option<String>,
    /// Chave pública, utilizador e palavra-passe de cada par criado.
    users: Vec<(String, Id, Secret)>,
    vault_open: bool,
    /// Falha de todos os pedidos deste tipo.
    failure: Option<(&'static str, RequestError)>,
    /// Corre durante cada pedido, com o broker ocupado.
    during: Option<Hook>,
    requests: Vec<String>,
    replaced: u32,
}

type Shared = Arc<Mutex<FakeBroker>>;

impl Channel for Mutex<FakeBroker> {
    fn state(&self) -> BrokerState {
        if lock(self).down {
            BrokerState::Starting
        } else {
            BrokerState::Active
        }
    }

    fn request(&self, message_type: &str, payload: Payload) -> Result<Payload, RequestError> {
        let mut fake = lock(self);
        if fake.down {
            return Err(RequestError::Unavailable);
        }
        fake.requests.push(message_type.to_owned());
        if let Some(during) = &fake.during {
            during();
        }
        match fake.failure {
            Some((kind, error)) if kind == message_type => return Err(error),
            _ => {}
        }
        let refused = |code| Err(RequestError::Refused(code));
        match message_type {
            STORAGE_UNLOCK => {
                let request: StorageUnlockRequest = from_payload(payload).unwrap();
                if request.create_if_missing && fake.database_key.is_none() {
                    fake.database_key = Some(DATABASE_KEY.to_owned());
                }
                let Some(key) = fake.database_key.clone() else {
                    return refused(ErrorCode::KeyUnavailable);
                };
                let database_key = Secret::from(key);
                Ok(to_payload(&StorageUnlockResponse { database_key }).unwrap())
            }
            USER_CREATE_KEY => {
                let request: CreateKeyRequest = from_payload(payload).unwrap();
                let public_key = String::from(Id::random());
                fake.users
                    .push((public_key.clone(), request.user_id, request.password));
                Ok(to_payload(&UserKey {
                    public_key,
                    wrapped_private_key: "00".to_owned(),
                    kdf_params: "{}".to_owned(),
                })
                .unwrap())
            }
            VAULT_UNLOCK => {
                let request: VaultUnlockRequest = from_payload(payload).unwrap();
                let opened = (request.key.public_key, request.user_id, request.password);
                if !fake.users.contains(&opened) {
                    return refused(ErrorCode::NotAuthenticated);
                }
                fake.vault_open = true;
                Ok(Payload::new())
            }
            VAULT_LOCK => {
                assert!(payload.is_empty());
                fake.vault_open = false;
                Ok(Payload::new())
            }
            other => panic!("unexpected request {other}"),
        }
    }

    fn replace(&self) {
        let mut fake = lock(self);
        fake.replaced += 1;
        fake.vault_open = false;
    }
}

struct TestClock(Mutex<Moment>);

impl Clock for Arc<TestClock> {
    fn now(&self) -> Moment {
        *lock(&self.0)
    }
}

/// Aplicação com broker e relógio a fingir, e uma pasta verdadeira.
struct App {
    core: Core,
    broker: Shared,
    clock: Arc<TestClock>,
    folder: TempDir,
}

impl App {
    /// Por instalar.
    fn new() -> Self {
        Self::start(tempfile::tempdir().unwrap(), Shared::default())
    }

    fn start(folder: TempDir, broker: Shared) -> Self {
        let wall = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let clock = Arc::new(TestClock(Mutex::new(Moment {
            monotonic: Duration::from_secs(1000),
            wall,
        })));
        let core = Core::new(
            Arc::clone(&broker) as _,
            Box::new(Arc::clone(&clock)),
            folder.path().join("data"),
        );
        core.tick();
        Self {
            core,
            broker,
            clock,
            folder,
        }
    }

    /// Com a conta `ana`.
    fn installed() -> Self {
        let app = Self::new();
        app.core.dispatch(bootstrap("ana")).unwrap();
        app
    }

    /// Com `ana` lá dentro.
    fn logged_in() -> Self {
        let app = Self::installed();
        app.core.dispatch(login("ana", PASSWORD)).unwrap();
        app
    }

    /// Fecha e volta a abrir, à mesma hora.
    fn restart(self) -> Self {
        let now = self.clock.now();
        let Self {
            core,
            broker,
            folder,
            ..
        } = self;
        drop(core);
        let app = Self::start(folder, broker);
        *lock(&app.clock.0) = now;
        app
    }

    fn advance(&self, time: Duration) {
        let mut now = lock(&self.clock.0);
        now.monotonic += time;
        now.wall += time;
    }

    fn code(&self, command: Command) -> Option<CommandErrorCode> {
        self.core.dispatch(command).err().map(|error| error.code)
    }

    fn storage(&self) -> StorageState {
        self.core.status().storage
    }

    /// Ação e conteúdo de cada evento, com a cadeia confirmada.
    fn audit(&self) -> Vec<(String, Value)> {
        let work = lock(&self.core.work);
        let db = work.db.as_ref().unwrap();
        assert_eq!(db.verify_audit().unwrap(), Ok(()));
        let events = db.audit_events().unwrap().into_iter();
        events
            .map(|event| {
                let action = event.payload["action"].as_str().unwrap().to_owned();
                (action, event.payload)
            })
            .collect()
    }

    fn actions(&self) -> Vec<String> {
        self.audit().into_iter().map(|(action, _)| action).collect()
    }

    fn vault_open(&self) -> bool {
        lock(&self.broker).vault_open
    }
}

fn bootstrap(username: &str) -> Command {
    Command::Bootstrap(BootstrapInput {
        username: username.to_owned(),
        display_name: "Ana Sitoe".to_owned(),
        password: PASSWORD.to_owned().into(),
    })
}

fn login(username: &str, password: &str) -> Command {
    Command::Login(LoginInput {
        username: username.to_owned(),
        password: password.to_owned().into(),
    })
}

fn reauthenticate(password: &str) -> Command {
    Command::Reauthenticate(ReauthenticateInput {
        password: password.to_owned().into(),
    })
}

/// Todos os comandos, um a seguir ao outro. Um comando novo não compila sem entrar aqui.
fn every_command() -> Vec<Command> {
    let after = |command: &Command| match command {
        Command::GetAppStatus => Some(bootstrap("rui")),
        Command::Bootstrap(_) => Some(login("ana", PASSWORD)),
        Command::Login(_) => Some(Command::Logout),
        Command::Logout => Some(Command::Lock),
        Command::Lock => Some(reauthenticate(PASSWORD)),
        Command::Reauthenticate(_) => None,
    };
    let mut commands = vec![Command::GetAppStatus];
    while let Some(next) = after(commands.last().unwrap()) {
        commands.push(next);
    }
    commands
}

/// AUTH-001, com a sessão ausente, bloqueada e ativa.
#[test]
fn each_state_only_runs_its_commands() {
    use CommandErrorCode::{NotAuthenticated, SessionActive, SessionLocked};

    let run = |prepare: fn() -> App| -> Vec<_> {
        let commands = every_command().into_iter();
        commands.map(|command| prepare().code(command)).collect()
    };
    let locked = || {
        let app = App::logged_in();
        app.core.dispatch(Command::Lock).unwrap();
        app
    };
    // Pela ordem: get_app_status, bootstrap, login, logout, lock, reauthenticate.
    let no = Some(NotAuthenticated);
    assert_eq!(run(App::new)[1..2], [None]);
    assert_eq!(
        run(App::installed),
        [
            None,
            Some(CommandErrorCode::AlreadyInitialised),
            None,
            no,
            no,
            no
        ]
    );
    let no = Some(SessionLocked);
    assert_eq!(run(locked), [None, no, None, None, no, None]);
    let no = Some(SessionActive);
    assert_eq!(run(App::logged_in), [None, no, no, None, None, None]);
}

#[test]
fn a_new_installation_has_no_accounts() {
    let app = App::new();
    assert_eq!(app.storage(), StorageState::SetupRequired);
    for (username, password) in [("admin", "admin"), ("ana", PASSWORD), ("", "")] {
        assert_eq!(
            app.code(login(username, password)),
            Some(CommandErrorCode::InvalidCredentials)
        );
    }
}

#[test]
fn the_first_administrator_can_enter() {
    let app = App::new();
    app.core.dispatch(bootstrap(" Ana ")).unwrap();
    assert_eq!(app.storage(), StorageState::Ready);
    assert_eq!(app.core.status().session, None);

    app.core.dispatch(login("ANA", PASSWORD)).unwrap();
    let session = app.core.status().session.unwrap();
    assert_eq!(session.display_name, "Ana Sitoe");
    assert!(!session.locked);
    assert!(app.vault_open());
    assert_eq!(app.actions(), ["BOOTSTRAP", "LOGIN_SUCCEEDED"]);
}

#[test]
fn invalid_accounts_are_refused_before_creating_a_key() {
    let app = App::new();
    let refused = |username: &str, display_name: &str, password: &str| {
        app.code(Command::Bootstrap(BootstrapInput {
            username: username.to_owned(),
            display_name: display_name.to_owned(),
            password: password.to_owned().into(),
        }))
    };
    let username = Some(CommandErrorCode::InvalidUsername);
    let display_name = Some(CommandErrorCode::InvalidDisplayName);
    let password = Some(CommandErrorCode::InvalidPassword);
    assert_eq!(refused("a b", "Ana", PASSWORD), username);
    assert_eq!(refused("ana", " ", PASSWORD), display_name);
    assert_eq!(refused("ana", "Ana", ""), password);
    assert_eq!(refused("ana", "Ana", "onze letras"), password);
    assert_eq!(refused("ana", "Ana", &"a".repeat(257)), password);
    assert!(lock(&app.broker).users.is_empty());
    assert_eq!(app.storage(), StorageState::SetupRequired);
}

#[test]
fn only_one_of_two_concurrent_bootstraps_succeeds() {
    let app = App::new();
    let results: Vec<_> = thread::scope(|scope| {
        let attempts = ["ana", "rui"].map(|name| {
            let app = &app;
            scope.spawn(move || app.code(bootstrap(name)))
        });
        attempts.map(|attempt| attempt.join().unwrap()).into()
    });
    assert!(results.contains(&None), "{results:?}");
    assert!(
        results.contains(&Some(CommandErrorCode::AlreadyInitialised)),
        "{results:?}"
    );
    assert_eq!(app.actions(), ["BOOTSTRAP"]);
}

#[test]
fn a_wrong_password_and_an_unknown_name_look_the_same() {
    let app = App::installed();
    let typed = "palavra-passe-no-campo-errado";
    let mut answers = Vec::new();
    for username in ["ana", typed] {
        lock(&app.broker).requests.clear();
        // Seis tentativas: a última já encontra a espera.
        let results: Vec<_> = (0..6)
            .map(|_| app.core.dispatch(login(username, "errada")).unwrap_err())
            .collect();
        answers.push((results, lock(&app.broker).requests.clone()));
    }
    assert_eq!(answers[0], answers[1]);
    let (results, requests) = &answers[0];
    assert_eq!(results[4], CommandErrorCode::InvalidCredentials.into());
    assert_eq!(results[5].code, CommandErrorCode::Throttled);
    assert_eq!(results[5].retry_after_seconds, Some(30));
    assert_eq!(requests, &vec![VAULT_UNLOCK; 5]);

    let audit = app.audit();
    assert_eq!(audit.len(), 1 + 5 + 5);
    let text = format!("{audit:?}");
    assert!(!text.contains(typed) && !text.contains("errada"));
    // Quem falhou não está identificado; a conta visada está, se existir.
    assert_eq!(audit[1].1["actorId"], Value::Null);
    assert!(audit[1].1["targetId"].is_string());
    assert_eq!(audit[6].1["targetId"], Value::Null);
}

#[test]
fn unknown_names_are_counted_in_bounded_memory() {
    let app = App::installed();
    lock(&app.core.work)
        .unknown
        .extend((0..=UNKNOWN_NAMES as u64).map(|name| (name, Throttle::default())));
    app.core.dispatch(login("rui", "errada")).unwrap_err();
    assert_eq!(lock(&app.core.work).unknown.len(), 1);
}

#[test]
fn the_wait_doubles_and_survives_a_restart() {
    let mut app = App::installed();
    let wrong = || login("ana", "errada");
    for _ in 0..5 {
        app.core.dispatch(wrong()).unwrap_err();
    }
    app = app.restart();
    // Nem a palavra-passe certa passa durante a espera.
    let error = app.core.dispatch(login("ana", PASSWORD)).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(30));

    app.advance(Duration::from_secs(30));
    assert_eq!(
        app.code(wrong()),
        Some(CommandErrorCode::InvalidCredentials)
    );
    let error = app.core.dispatch(wrong()).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(60));

    app.advance(Duration::from_secs(60));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    app.core.dispatch(Command::Logout).unwrap();
    // Entrar limpa a contagem.
    for _ in 0..5 {
        assert_eq!(
            app.code(wrong()),
            Some(CommandErrorCode::InvalidCredentials)
        );
    }
}

#[test]
fn setting_the_clock_back_restarts_the_wait_once() {
    let app = App::installed();
    for _ in 0..5 {
        app.core.dispatch(login("ana", "errada")).unwrap_err();
    }
    lock(&app.clock.0).wall -= Duration::from_secs(365 * 24 * 3600);
    let app = app.restart();
    let error = app.core.dispatch(login("ana", PASSWORD)).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(30));
    app.advance(Duration::from_secs(30));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
}

#[test]
fn broker_problems_do_not_count_as_wrong_passwords() {
    let app = App::installed();
    for (error, code) in [
        (
            RequestError::Refused(ErrorCode::KeyUnavailable),
            CommandErrorCode::KeyUnavailable,
        ),
        (
            RequestError::Refused(ErrorCode::ProtocolViolation),
            CommandErrorCode::InternalError,
        ),
        (
            RequestError::Unavailable,
            CommandErrorCode::BrokerUnavailable,
        ),
        (RequestError::TimedOut, CommandErrorCode::BrokerUnavailable),
    ] {
        lock(&app.broker).failure = Some((VAULT_UNLOCK, error));
        for _ in 0..6 {
            assert_eq!(app.code(login("ana", PASSWORD)), Some(code));
        }
    }
    // Um pedido sem resposta pode ainda abrir chaves: só substituir o broker o impede.
    assert_eq!(lock(&app.broker).replaced, 6);
    lock(&app.broker).failure = None;
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert_eq!(app.actions(), ["BOOTSTRAP", "LOGIN_SUCCEEDED"]);
}

#[test]
fn locking_and_leaving_discard_the_keys() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    assert!(!app.vault_open());
    assert!(app.core.status().session.unwrap().locked);

    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert!(app.vault_open());
    assert!(!app.core.status().session.unwrap().locked);

    app.core.dispatch(Command::Logout).unwrap();
    assert!(!app.vault_open());
    assert_eq!(app.core.status().session, None);

    let audit = app.audit();
    let actions: Vec<_> = audit.iter().map(|(action, _)| action.as_str()).collect();
    let expected = ["SESSION_LOCKED", "REAUTHENTICATED", "LOGOUT"];
    assert_eq!(actions[2..], expected);
    assert_eq!(audit[2].1["payload"]["reason"], "MANUAL");
    assert_eq!(audit[2].1["actorId"], audit[2].1["targetId"]);
    assert_eq!(audit[3].1["payload"]["unlocked"], true);
}

/// Sair não pede palavra-passe: com a sessão bloqueada, não se sabe quem saiu.
#[test]
fn leaving_a_locked_session_is_not_attributed_to_its_owner() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    app.core.dispatch(Command::Logout).unwrap();
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    app.core.dispatch(Command::Logout).unwrap();

    let audit = app.audit();
    let exits: Vec<_> = audit
        .iter()
        .filter(|(action, _)| action == "LOGOUT")
        .map(|(_, content)| content)
        .collect();
    assert_eq!(exits.len(), 2);
    assert_eq!(exits[0]["actorId"], Value::Null);
    assert!(exits[0]["targetId"].is_string());
    assert_eq!(exits[0]["payload"]["locked"], true);
    assert_eq!(exits[1]["actorId"], exits[0]["targetId"]);
    assert_eq!(exits[1]["payload"]["locked"], false);
}

#[test]
fn closing_the_app_ends_the_session_once() {
    for lock_first in [false, true] {
        let app = App::logged_in();
        if lock_first {
            app.core.dispatch(Command::Lock).unwrap();
        }
        app.core.close();
        app.core.close();
        assert_eq!(app.core.status().session, None);
        let mut audit = app.audit();
        let (action, content) = audit.pop().unwrap();
        assert_eq!(action, "LOGOUT");
        assert_eq!(content["payload"]["reason"], "APP_CLOSED");
        assert_eq!(content["payload"]["locked"], lock_first);
        assert_eq!(content["actorId"], Value::Null);
        assert!(content["targetId"].is_string());
        assert_ne!(audit.last().unwrap().0, "LOGOUT");
    }
    // Sem sessão não há nada a registar.
    let app = App::installed();
    app.core.close();
    assert_eq!(app.actions(), ["BOOTSTRAP"]);
}

/// Uma entrada que não fica na auditoria não pode deixar sessão nem chaves abertas.
#[test]
fn an_entry_that_cannot_be_recorded_leaves_nothing_open() {
    for active in [false, true] {
        let app = if active {
            App::logged_in()
        } else {
            App::installed()
        };
        let path = app.folder.path().join("data/app.db");
        let other = rusqlite::Connection::open(path).unwrap();
        other
            .execute_batch(&format!(
                "PRAGMA key = \"x'{DATABASE_KEY}'\";
                 CREATE TRIGGER broken BEFORE INSERT ON audit_event
                 BEGIN SELECT RAISE(ABORT, 'broken'); END;"
            ))
            .unwrap();

        let command = if active {
            reauthenticate(PASSWORD)
        } else {
            login("ana", PASSWORD)
        };
        assert_eq!(
            app.code(command),
            Some(CommandErrorCode::StorageUnavailable)
        );
        assert_eq!(
            lock(&app.broker).requests.last().unwrap(),
            VAULT_LOCK,
            "the password was right, so the keys had been opened"
        );
        assert!(!app.vault_open());
        let session = app.core.status().session;
        assert_eq!(
            session.map(|session| session.locked),
            active.then_some(true)
        );
    }
}

#[test]
fn a_broker_that_does_not_lock_is_replaced() {
    let app = App::logged_in();
    lock(&app.broker).failure = Some((VAULT_LOCK, RequestError::TimedOut));
    app.core.dispatch(Command::Lock).unwrap();
    assert!(app.core.status().session.unwrap().locked);
    assert_eq!(lock(&app.broker).replaced, 1);
    assert!(!app.vault_open());
}

#[test]
fn a_wrong_password_does_not_unlock() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(
        app.code(reauthenticate("errada")),
        Some(CommandErrorCode::InvalidCredentials)
    );
    assert!(app.core.status().session.unwrap().locked);
    assert_eq!(app.actions().last().unwrap(), "REAUTHENTICATION_FAILED");
    // As falhas contam em conjunto com as de entrada.
    for _ in 0..4 {
        app.core.dispatch(login("ana", "errada")).unwrap_err();
    }
    assert_eq!(
        app.code(reauthenticate(PASSWORD)),
        Some(CommandErrorCode::Throttled)
    );
}

#[test]
fn entering_over_a_locked_session_ends_it() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert!(!app.core.status().session.unwrap().locked);
    let audit = app.audit();
    let (action, content) = &audit[audit.len() - 2];
    assert_eq!(action, "LOGOUT");
    assert_eq!(content["payload"]["reason"], "REPLACED");
    assert_eq!(audit.last().unwrap().0, "LOGIN_SUCCEEDED");
}

#[test]
fn ten_minutes_without_commands_lock_the_session() {
    let app = App::logged_in();
    app.advance(INACTIVITY.checked_sub(Duration::from_secs(1)).unwrap());
    app.core.tick();
    assert!(app.vault_open());
    // Um comando recusado também é atividade.
    app.core.dispatch(bootstrap("rui")).unwrap_err();
    app.advance(INACTIVITY.checked_sub(Duration::from_secs(1)).unwrap());
    app.core.dispatch(Command::GetAppStatus).unwrap();
    app.core.tick();
    assert!(!app.core.status().session.unwrap().locked);

    // Consultar o estado não é.
    app.advance(Duration::from_secs(1));
    app.core.tick();
    assert!(app.core.status().session.unwrap().locked);
    assert!(!app.vault_open());
    let (action, content) = app.audit().pop().unwrap();
    assert_eq!(action, "SESSION_LOCKED");
    assert_eq!(content["payload"]["reason"], "INACTIVITY");
    assert_eq!(content["actorId"], Value::Null);

    app.core.tick();
    assert_eq!(app.actions().last().unwrap(), "SESSION_LOCKED");
    assert_eq!(app.actions().len(), 3);
}

#[test]
fn a_command_after_the_limit_finds_the_session_locked() {
    let app = App::logged_in();
    app.advance(INACTIVITY);
    assert_eq!(
        app.code(Command::Lock),
        Some(CommandErrorCode::SessionLocked)
    );
}

#[test]
fn time_asleep_counts_as_inactivity() {
    let app = App::logged_in();
    lock(&app.clock.0).wall += INACTIVITY;
    app.core.tick();
    assert!(app.core.status().session.unwrap().locked);

    // E atrasar as horas não prolonga a sessão.
    let app = App::logged_in();
    app.advance(INACTIVITY);
    lock(&app.clock.0).wall -= Duration::from_secs(3600);
    app.core.tick();
    assert!(app.core.status().session.unwrap().locked);
}

#[test]
fn a_password_check_is_recent_for_five_minutes() {
    let app = App::installed();
    let check = || {
        let result = app.core.require_recent_authentication();
        result.err().map(|error| error.code)
    };
    let required = Some(CommandErrorCode::ReauthenticationRequired);
    assert_eq!(check(), Some(CommandErrorCode::NotAuthenticated));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert_eq!(check(), None);
    app.advance(RECENT_AUTHENTICATION);
    assert_eq!(check(), required);

    app.core.dispatch(reauthenticate("errada")).unwrap_err();
    assert_eq!(check(), required);
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    app.advance(
        RECENT_AUTHENTICATION
            .checked_sub(Duration::from_secs(1))
            .unwrap(),
    );
    assert_eq!(check(), None);
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(check(), Some(CommandErrorCode::SessionLocked));
}

#[test]
fn losing_the_broker_locks_the_session() {
    let app = App::new();
    app.core.dispatch(bootstrap("ana")).unwrap();
    assert!(app.core.broker_lost("sem sessão"));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert!(app.core.broker_lost("broker closed the channel"));
    assert!(app.core.status().session.unwrap().locked);

    let audit = app.audit();
    let actions: Vec<_> = audit.iter().map(|(action, _)| action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "BOOTSTRAP",
            "BROKER_LOST",
            "LOGIN_SUCCEEDED",
            "BROKER_LOST",
            "SESSION_LOCKED"
        ]
    );
    let detail = &audit[3].1["payload"]["detail"];
    assert_eq!(detail, "broker closed the channel");
    assert_eq!(audit[4].1["payload"]["reason"], "BROKER_LOST");
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
}

/// O broker morre depois de aceitar a palavra-passe e antes de a sessão existir.
#[test]
fn losing_the_broker_during_a_login_leaves_the_session_locked() {
    let app = App::installed();
    let (entered, waiting) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    lock(&app.broker).during = Some(Box::new(move || {
        entered.send(()).unwrap();
        released.recv().unwrap();
    }));
    thread::scope(|scope| {
        let login = scope.spawn(|| app.core.dispatch(login("ana", PASSWORD)));
        waiting.recv().unwrap();
        let lost = scope.spawn(|| app.core.broker_lost("x"));
        // Tempo para a morte ser notada com a entrada ainda a meio.
        thread::sleep(Duration::from_millis(100));
        release.send(()).unwrap();
        login.join().unwrap().unwrap();
        assert!(lost.join().unwrap());
    });
    assert!(app.core.status().session.unwrap().locked);
}

#[test]
fn losing_the_broker_before_there_is_a_database_is_not_audited() {
    let broker = Shared::default();
    lock(&broker).down = true;
    let app = App::start(tempfile::tempdir().unwrap(), Arc::clone(&broker));
    assert!(!app.core.broker_lost("x"));
    assert_eq!(app.storage(), StorageState::Starting);
    assert_eq!(
        app.code(login("ana", PASSWORD)),
        Some(CommandErrorCode::BrokerUnavailable)
    );
    // Fica pronta sozinha quando houver broker.
    lock(&broker).down = false;
    app.core.tick();
    assert_eq!(app.storage(), StorageState::SetupRequired);
}

/// Sem keystore, nem instalada nem por instalar se consegue entrar, e nada muda no disco.
#[test]
fn without_a_key_there_is_no_session_and_no_reset() {
    for installed in [false, true] {
        let app = if installed {
            App::installed()
        } else {
            App::new()
        };
        let App {
            core,
            broker,
            folder,
            ..
        } = app;
        drop(core);
        let database = folder.path().join("data/app.db");
        if installed {
            // A chave perdeu-se: o broker recusa-se a criar outra.
            lock(&broker).database_key = None;
        } else {
            fs::remove_file(&database).unwrap();
            let refused = RequestError::Refused(ErrorCode::KeyUnavailable);
            lock(&broker).failure = Some((STORAGE_UNLOCK, refused));
        }
        let before = fs::read(&database).ok();
        let key = lock(&broker).database_key.clone();

        let app = App::start(folder, broker);
        assert_eq!(app.storage(), StorageState::KeyUnavailable);
        for command in [bootstrap("rui"), login("ana", PASSWORD)] {
            assert_eq!(app.code(command), Some(CommandErrorCode::KeyUnavailable));
        }
        assert_eq!(fs::read(&database).ok(), before);
        assert_eq!(lock(&app.broker).database_key, key);
    }
}

#[test]
fn another_key_does_not_open_the_database() {
    let app = App::installed();
    lock(&app.broker).database_key = Some("f".repeat(64));
    let app = app.restart();
    assert_eq!(app.storage(), StorageState::Unreadable);
    assert_eq!(
        app.code(bootstrap("rui")),
        Some(CommandErrorCode::DatabaseUnreadable)
    );
}

/// A chave ficou criada, mas a instalação parou antes do ficheiro ou a meio dele.
#[test]
fn an_interrupted_installation_continues() {
    for partial in [None, Some("")] {
        let folder = tempfile::tempdir().unwrap();
        if let Some(content) = partial {
            fs::create_dir(folder.path().join("data")).unwrap();
            fs::write(folder.path().join("data/app.db"), content).unwrap();
        }
        let broker = Shared::default();
        lock(&broker).database_key = Some(DATABASE_KEY.to_owned());
        let app = App::start(folder, broker);
        assert_eq!(app.storage(), StorageState::SetupRequired);
        app.core.dispatch(bootstrap("ana")).unwrap();
        assert_eq!(app.restart().storage(), StorageState::Ready);
    }
}

#[test]
fn a_second_instance_waits_without_asking_for_the_key() {
    let first = App::installed();
    let broker = Shared::default();
    let second = Core::new(
        Arc::clone(&broker) as _,
        Box::new(Arc::clone(&first.clock)),
        first.folder.path().join("data"),
    );
    second.tick();
    assert_eq!(second.status().storage, StorageState::InUse);
    let error = second.dispatch(bootstrap("rui")).unwrap_err();
    assert_eq!(error.code, CommandErrorCode::AppInUse);
    assert!(lock(&broker).requests.is_empty());

    lock(&broker).database_key = Some(DATABASE_KEY.to_owned());
    let App { core, folder, .. } = first;
    drop(core);
    second.tick();
    assert_eq!(second.status().storage, StorageState::Ready);
    drop(folder);
}

/// O estado continua a responder enquanto um comando espera pelo broker.
#[test]
fn the_status_does_not_wait_for_other_commands() {
    let app = App::installed();
    let (entered, waiting) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    lock(&app.broker).during = Some(Box::new(move || {
        entered.send(()).unwrap();
        released.recv().unwrap();
    }));
    thread::scope(|scope| {
        let login = scope.spawn(|| app.core.dispatch(login("ana", PASSWORD)));
        waiting.recv().unwrap();
        // O broker a fingir está preso no seu próprio mutex: só se consulta o resto.
        assert!(app.core.view.try_lock().is_ok());
        assert!(app.core.work.try_lock().is_err());
        release.send(()).unwrap();
        login.join().unwrap().unwrap();
    });
}

/// DB-001: nada do que foi escrito aparece em claro na pasta de dados.
#[test]
fn nothing_in_the_data_folder_is_in_clear() {
    let app = App::new();
    app.core.dispatch(bootstrap("marcador-nome")).unwrap();
    app.core
        .dispatch(login("marcador-desconhecido", "marcador-senha"))
        .unwrap_err();
    app.core.dispatch(login("marcador-nome", PASSWORD)).unwrap();

    let mut names = Vec::new();
    for entry in fs::read_dir(app.folder.path().join("data")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        // Em Windows, o trinco não deixa ler o seu próprio ficheiro, que está vazio.
        if name == "app.lock" {
            assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        } else {
            let bytes = fs::read(&path).unwrap();
            for marker in ["marcador", "Ana Sitoe", PASSWORD, "LOGIN", DATABASE_KEY] {
                let marker = marker.as_bytes();
                assert!(
                    !bytes.windows(marker.len()).any(|part| part == marker),
                    "{name}"
                );
            }
        }
        names.push(name);
    }
    names.sort();
    assert_eq!(names, ["app.db", "app.db-shm", "app.db-wal", "app.lock"]);
}
