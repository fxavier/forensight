//! A aplicação sem Tauri, com o broker do produto num processo verdadeiro e um keystore falso.

#![forbid(unsafe_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
    thread,
    time::{Duration, Instant},
};

use app_services::{
    AppStatus, BootstrapInput, Broker, BrokerState, CaseInput, Command, CommandErrorCode,
    CreateCaseInput, CreateUserInput, CustodyInput, Dispatcher, LoginInput, ReauthenticateInput,
    Reply, RestoreCaseMemberInput, Role, SetCaseMemberInput, SetPasswordInput, StorageState,
    TestRecoveryKeyInput, Timeouts, UserInput, VerifyUserKeyInput,
};
use protocol::Secret;
use tempfile::TempDir;

const USERNAME: &str = "utilizadora.marcada";
const NAME: &str = "Nome Marcado";
const PASSWORD: &str = "palavra-passe marcada";

/// Uma instalação: o broker, o keystore e a pasta de dados.
struct Machine(TempDir);

impl Machine {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("keystore")).unwrap();
        let machine = Self(folder);
        fs::copy(env!("CARGO_BIN_EXE_test-broker"), machine.program()).unwrap();
        machine
    }

    fn installed() -> Self {
        let machine = Self::new();
        let app = machine.open(StorageState::SetupRequired);
        run(&app, bootstrap()).unwrap();
        machine
    }

    fn program(&self) -> PathBuf {
        let name = format!("test-broker{}", std::env::consts::EXE_SUFFIX);
        self.0.path().join(name)
    }

    fn keystore(&self) -> PathBuf {
        self.0.path().join("keystore")
    }

    fn data(&self) -> PathBuf {
        self.0.path().join("data")
    }

    /// Abre a aplicação e espera pelo estado da base.
    fn open(&self, expected: StorageState) -> Dispatcher {
        let broker = Broker::start(self.program(), &self.data(), Timeouts::default()).unwrap();
        let app = Dispatcher::new(broker, self.data()).unwrap();
        wait_until("storage state", || status(&app).storage == expected);
        app
    }
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn status(app: &Dispatcher) -> AppStatus {
    match app.dispatch(Command::GetAppStatus) {
        Ok(Reply::AppStatus(status)) => status,
        other => panic!("unexpected {other:?}"),
    }
}

fn run(app: &Dispatcher, command: Command) -> Result<(), CommandErrorCode> {
    match app.dispatch(command) {
        Ok(Reply::Done) => Ok(()),
        Ok(other) => panic!("unexpected {other:?}"),
        Err(error) => Err(error.code),
    }
}

fn bootstrap() -> Command {
    Command::Bootstrap(BootstrapInput {
        username: USERNAME.to_owned(),
        display_name: NAME.to_owned(),
        password: PASSWORD.to_owned().into(),
    })
}

fn login(password: &str) -> Command {
    Command::Login(LoginInput {
        username: USERNAME.to_owned(),
        password: password.to_owned().into(),
    })
}

fn reauthenticate(password: &str) -> Command {
    Command::Reauthenticate(ReauthenticateInput {
        password: password.to_owned().into(),
    })
}

/// `None` sem sessão; `Some(true)` se está bloqueada.
fn locked(app: &Dispatcher) -> Option<bool> {
    status(app).session.map(|session| session.locked)
}

fn files(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

#[test]
fn from_the_first_start_to_a_session() {
    let machine = Machine::new();
    let app = machine.open(StorageState::SetupRequired);
    assert_eq!(status(&app).version, env!("CARGO_PKG_VERSION"));
    assert_eq!(status(&app).broker, BrokerState::Active);
    let wrong = Err(CommandErrorCode::InvalidCredentials);
    assert_eq!(run(&app, login(PASSWORD)), wrong, "no default account");

    run(&app, bootstrap()).unwrap();
    assert_eq!(
        run(&app, bootstrap()),
        Err(CommandErrorCode::AlreadyInitialised)
    );
    assert_eq!(locked(&app), None);

    assert_eq!(run(&app, login("outra palavra-passe")), wrong);
    run(&app, login(PASSWORD)).unwrap();
    assert_eq!(locked(&app), Some(false));

    run(&app, Command::Lock).unwrap();
    assert_eq!(locked(&app), Some(true));
    assert_eq!(run(&app, reauthenticate("outra palavra-passe")), wrong);
    assert_eq!(locked(&app), Some(true));
    run(&app, reauthenticate(PASSWORD)).unwrap();
    assert_eq!(locked(&app), Some(false));

    // Uma falha durante a sessão não a fecha.
    assert_eq!(run(&app, reauthenticate("outra palavra-passe")), wrong);
    assert_eq!(locked(&app), Some(false));

    run(&app, Command::Logout).unwrap();
    assert_eq!(locked(&app), None);

    // Fechar a aplicação também acaba a sessão.
    run(&app, login(PASSWORD)).unwrap();
    app.shutdown();
    assert_eq!(locked(&app), None);
}

#[test]
fn accounts_and_throttling_survive_a_restart() {
    let machine = Machine::installed();
    let app = machine.open(StorageState::Ready);
    for _ in 0..5 {
        let wrong = run(&app, login("outra palavra-passe"));
        assert_eq!(wrong, Err(CommandErrorCode::InvalidCredentials));
    }
    assert_eq!(run(&app, login(PASSWORD)), Err(CommandErrorCode::Throttled));
    drop(app);

    let app = machine.open(StorageState::Ready);
    assert_eq!(run(&app, login(PASSWORD)), Err(CommandErrorCode::Throttled));
}

/// KEY-006 e KEY-007 com o Argon2id e as chaves verdadeiras.
#[test]
fn a_new_user_sets_a_password_and_a_third_person_verifies_the_key() {
    let machine = Machine::installed();
    let app = machine.open(StorageState::Ready);
    run(&app, login(PASSWORD)).unwrap();
    let enter = |username: &str, password: &str| {
        run(
            &app,
            Command::Login(LoginInput {
                username: username.to_owned(),
                password: password.to_owned().into(),
            }),
        )
    };
    let set = |password: &str| {
        let password = password.to_owned().into();
        run(&app, Command::SetPassword(SetPasswordInput { password }))
    };
    let people = [
        ("rui", Role::LabManager),
        ("eva", Role::Operator),
        ("ivo", Role::Examiner),
    ];
    let temporary = people.map(|(username, role)| {
        let created = app.dispatch(Command::CreateUser(CreateUserInput {
            username: username.to_owned(),
            display_name: username.to_owned(),
            role,
        }));
        match created {
            Ok(Reply::PasswordIssued(created)) => created.temporary_password.expose().to_owned(),
            other => panic!("unexpected {other:?}"),
        }
    });
    run(&app, Command::Logout).unwrap();

    let wrong = Err(CommandErrorCode::InvalidCredentials);
    assert_eq!(enter("rui", &temporary[1]), wrong, "it is for one person");
    for ((username, _), temporary) in people.into_iter().zip(&temporary) {
        enter(username, temporary).unwrap();
        assert_eq!(set(temporary), Err(CommandErrorCode::PasswordReused));
        set(&format!("frase comprida de {username}")).unwrap();
        run(&app, Command::Logout).unwrap();
        assert_eq!(enter(username, temporary), wrong, "it works once");
    }

    enter("rui", "frase comprida de rui").unwrap();
    let verify = |username: &str, password: &str| {
        run(
            &app,
            Command::VerifyUserKey(VerifyUserKeyInput {
                username: username.to_owned(),
                password: password.to_owned().into(),
            }),
        )
    };
    let refused = Err(CommandErrorCode::VerifierNotAllowed);
    assert_eq!(verify(USERNAME, PASSWORD), refused, "created the account");
    verify("eva", "frase comprida de eva").unwrap();
    // A chave aberta continua a ser a do dono da sessão.
    run(&app, reauthenticate("frase comprida de rui")).unwrap();
    assert!(status(&app).session.unwrap().key.unwrap().verified);

    // KEY-004: a chave de recuperação sai da máquina, e só o código guardado prova que funciona.
    let secrets = files(&machine.keystore());
    let code = match app.dispatch(Command::CreateRecoveryKey) {
        Ok(Reply::RecoveryKeyCreated(created)) => created.code.expose().to_owned(),
        other => panic!("unexpected {other:?}"),
    };
    drop(app);
    assert_eq!(files(&machine.keystore()), secrets, "nothing new is stored");
    let app = machine.open(StorageState::Ready);
    let username = "rui".to_owned();
    let password = "frase comprida de rui".to_owned().into();
    run(&app, Command::Login(LoginInput { username, password })).unwrap();
    let test = |code: String| {
        let code = code.into();
        run(
            &app,
            Command::TestRecoveryKey(TestRecoveryKeyInput { code }),
        )
    };
    let other = code.replace(|letter| letter != '-', "0");
    assert_eq!(test(other), Err(CommandErrorCode::RecoveryCodeWrong));
    test(code.to_uppercase().replace('-', " ")).unwrap();

    // A `eva` ainda precisa da chave verificada; a do `rui` já está, e não lhe criou a conta.
    let enter = |username: &str| {
        let password = format!("frase comprida de {username}").into();
        let username = username.to_owned();
        run(&app, Command::Login(LoginInput { username, password })).unwrap();
    };
    run(&app, Command::Logout).unwrap();
    enter("eva");
    let password = "frase comprida de rui".to_owned().into();
    let username = "rui".to_owned();
    let verify = VerifyUserKeyInput { username, password };
    run(&app, Command::VerifyUserKey(verify)).unwrap();
    let id_of = |username: &str| match app.dispatch(Command::ListUsers) {
        Ok(Reply::Users(users)) => users
            .into_iter()
            .find(|user| user.username == username)
            .map(|user| user.id)
            .unwrap(),
        other => panic!("unexpected {other:?}"),
    };
    let id = match app.dispatch(Command::CreateCase(CreateCaseInput {
        reference: "Referência marcada".to_owned(),
        title: "Título marcado".to_owned(),
        classification: "Classificação marcada".to_owned(),
        process_number: "Processo marcado".to_owned(),
        second_member_id: id_of("rui"),
    })) {
        Ok(Reply::CaseCreated(created)) => created.id,
        other => panic!("unexpected {other:?}"),
    };
    let open = |app: &Dispatcher| {
        let case_id = id.clone();
        match app.dispatch(Command::GetCase(CaseInput { case_id })) {
            Ok(Reply::Case(case)) => Ok(case.reference),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    };
    assert_eq!(open(&app).as_deref(), Ok("Referência marcada"));
    run(&app, Command::Logout).unwrap();
    enter("rui");
    assert_eq!(open(&app).as_deref(), Ok("Referência marcada"));
    let case_id = id.clone();
    match app.dispatch(Command::ListCustody(CustodyInput {
        case_id,
        before: None,
    })) {
        Ok(Reply::Custody(custody)) => {
            assert_eq!((custody.events.len(), custody.broken), (1, None));
        }
        other => panic!("unexpected {other:?}"),
    }

    // CASE-001 e CASE-002: quem entra passa a abrir o caso com a sua chave; quem sai deixa de o abrir.
    let set_member = |username: &str, member| {
        run(
            &app,
            Command::SetCaseMember(SetCaseMemberInput {
                case_id: id.clone(),
                user_id: id_of(username),
                member,
            }),
        )
    };
    let unverified = Err(CommandErrorCode::MemberNotVerified);
    assert_eq!(set_member("ivo", true), unverified);
    run(&app, Command::Logout).unwrap();
    enter("ivo");
    let password = "frase comprida de rui".to_owned().into();
    let username = "rui".to_owned();
    let verify = VerifyUserKeyInput { username, password };
    run(&app, Command::VerifyUserKey(verify)).unwrap();
    assert_eq!(open(&app), Err(CommandErrorCode::CaseNotFound));
    run(&app, Command::Logout).unwrap();
    enter("rui");
    set_member("ivo", true).unwrap();
    set_member("eva", false).unwrap();
    run(&app, Command::Logout).unwrap();
    enter("eva");
    assert_eq!(open(&app), Err(CommandErrorCode::CaseNotFound));
    run(&app, Command::Logout).unwrap();
    enter("ivo");
    assert_eq!(open(&app).as_deref(), Ok("Referência marcada"));

    // KEY-001 e DB-001: nada do caso está em claro, com a aplicação aberta ou fechada.
    let folder = machine.data().join("cases").join(&id);
    let in_clear = || {
        let bytes: Vec<_> = files(&folder)
            .iter()
            .flat_map(|file| fs::read(file).unwrap())
            .collect();
        assert!(!bytes.is_empty());
        ["marcad", "CASE_CREATED", "SQLite format"].map(|text| {
            let text = text.as_bytes();
            bytes.windows(text.len()).any(|window| window == text)
        })
    };
    assert_eq!(in_clear(), [false; 3]);
    drop(app);
    assert_eq!(in_clear(), [false; 3]);

    // KEY-001: quem tem o disco e a chave da `app.db`, mas não é membro, não abre o caso.
    let app = machine.open(StorageState::Ready);
    run(&app, login(PASSWORD)).unwrap();
    assert_eq!(open(&app), Err(CommandErrorCode::Forbidden));

    // KEY-005: a chave nova do `ivo` só abre o caso depois de verificada e de um colega o restaurar.
    let id_of = |username: &str| match app.dispatch(Command::ListUsers) {
        Ok(Reply::Users(users)) => users
            .into_iter()
            .find(|user| user.username == username)
            .map(|user| user.id)
            .unwrap(),
        other => panic!("unexpected {other:?}"),
    };
    let ivo = id_of("ivo");
    let user_id = ivo.clone();
    let temporary = match app.dispatch(Command::ResetUser(UserInput { user_id })) {
        Ok(Reply::PasswordIssued(issued)) => issued.temporary_password,
        other => panic!("unexpected {other:?}"),
    };
    let sign_in = |username: &str, password: Secret| {
        run(&app, Command::Logout).unwrap();
        let username = username.to_owned();
        run(&app, Command::Login(LoginInput { username, password }))
    };
    let phrase = |username: &str| Secret::from(format!("frase comprida de {username}"));
    let revoked = Err(CommandErrorCode::InvalidCredentials);
    assert_eq!(sign_in("ivo", phrase("ivo")), revoked);
    let username = "ivo".to_owned();
    let password = temporary;
    run(&app, Command::Login(LoginInput { username, password })).unwrap();
    let password = phrase("ivo, outra vez");
    run(&app, Command::SetPassword(SetPasswordInput { password })).unwrap();
    let verify = VerifyUserKeyInput {
        username: "rui".to_owned(),
        password: phrase("rui"),
    };
    run(&app, Command::VerifyUserKey(verify)).unwrap();
    assert_eq!(open(&app), Err(CommandErrorCode::CaseNotFound));
    sign_in("rui", phrase("rui")).unwrap();
    let restore = RestoreCaseMemberInput {
        case_id: id.clone(),
        user_id: ivo,
    };
    run(&app, Command::RestoreCaseMember(restore)).unwrap();
    sign_in("ivo", phrase("ivo, outra vez")).unwrap();
    assert_eq!(open(&app).as_deref(), Ok("Referência marcada"));
}

#[test]
fn a_dead_broker_locks_the_session_and_the_password_reopens_it() {
    let machine = Machine::installed();
    let app = machine.open(StorageState::Ready);
    run(&app, login(PASSWORD)).unwrap();

    let first = app.broker().pid().unwrap();
    let pid = first.to_string();
    let killed = if cfg!(windows) {
        Process::new("taskkill").args(["/F", "/PID", &pid]).output()
    } else {
        Process::new("kill").args(["-KILL", &pid]).output()
    };
    assert!(killed.unwrap().status.success());

    wait_until("locked session", || locked(&app) == Some(true));
    wait_until("new broker", || {
        app.broker().state() == BrokerState::Active
            && app.broker().pid().is_some_and(|pid| pid != first)
    });
    run(&app, reauthenticate(PASSWORD)).unwrap();
    assert_eq!(locked(&app), Some(false));
}

#[test]
fn an_unavailable_key_store_stops_the_app_without_changing_anything() {
    let machine = Machine::new();
    let switch = machine.keystore().join("unavailable");
    fs::write(&switch, "").unwrap();
    let app = machine.open(StorageState::KeyUnavailable);
    assert_eq!(
        run(&app, bootstrap()),
        Err(CommandErrorCode::KeyUnavailable)
    );
    assert_eq!(
        run(&app, login(PASSWORD)),
        Err(CommandErrorCode::KeyUnavailable)
    );
    drop(app);
    assert_eq!(files(&machine.keystore()), std::slice::from_ref(&switch));
    assert!(!machine.data().join("app.db").exists());

    fs::remove_file(switch).unwrap();
    machine.open(StorageState::SetupRequired);
}

#[test]
fn a_lost_key_never_leads_to_a_new_installation() {
    let machine = Machine::installed();
    let before = fs::read(machine.data().join("app.db")).unwrap();
    let secrets = files(&machine.keystore());
    assert_eq!(secrets.len(), 2);
    for secret in secrets {
        let kept = fs::read(&secret).unwrap();
        fs::remove_file(&secret).unwrap();
        let app = machine.open(StorageState::KeyUnavailable);
        assert_eq!(
            run(&app, bootstrap()),
            Err(CommandErrorCode::KeyUnavailable)
        );
        drop(app);
        assert!(!secret.exists(), "the secret was created again");
        assert_eq!(fs::read(machine.data().join("app.db")).unwrap(), before);
        fs::write(&secret, kept).unwrap();
    }
    let app = machine.open(StorageState::Ready);
    run(&app, login(PASSWORD)).unwrap();
}

/// DB-001, com a aplicação aberta e depois de fechada.
#[test]
fn nothing_known_is_in_clear_on_disk() {
    let machine = Machine::installed();
    let app = machine.open(StorageState::Ready);
    run(&app, login(PASSWORD)).unwrap();
    let database_key = fs::read(machine.keystore().join("app-db-key")).unwrap();
    let mut secrets: Vec<_> = [USERNAME, NAME, PASSWORD, "LOGIN_SUCCEEDED"]
        .map(|text| text.as_bytes().to_vec())
        .into();
    secrets.push(database_key);

    let check = || {
        let mut read = 0;
        for file in files(&machine.data()) {
            // O trinco de `app.lock` impede a leitura em Windows; o ficheiro está sempre vazio.
            if file.file_name().is_some_and(|name| name == "app.lock") {
                assert_eq!(fs::metadata(&file).unwrap().len(), 0);
                continue;
            }
            let bytes = fs::read(&file).unwrap();
            read += bytes.len();
            for secret in &secrets {
                let found = bytes.windows(secret.len()).any(|window| window == secret);
                assert!(
                    !found,
                    "{} in {}",
                    String::from_utf8_lossy(secret),
                    file.display()
                );
            }
        }
        assert!(read > 0, "no database to check");
    };
    check();
    drop(app);
    check();
}

#[test]
fn a_second_instance_waits_for_the_first() {
    let machine = Machine::installed();
    let first = machine.open(StorageState::Ready);
    let second = machine.open(StorageState::InUse);
    assert_eq!(
        run(&second, login(PASSWORD)),
        Err(CommandErrorCode::AppInUse)
    );
    drop(first);
    wait_until("the folder is free", || {
        status(&second).storage == StorageState::Ready
    });
    run(&second, login(PASSWORD)).unwrap();
}
