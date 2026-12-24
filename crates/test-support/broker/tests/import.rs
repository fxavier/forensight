//! Importar um ficheiro com a aplicação, o broker e o worker em processos verdadeiros.

#![forbid(unsafe_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use app_services::{
    BootstrapInput, Broker, CaseInput, Command, CommandErrorCode, CreateCaseInput, CreateUserInput,
    CustodyInput, CustodyView, Dispatcher, ImportPlanView, ImportStatus, ImportView, LoginInput,
    PrepareImportInput, Reply, Role, SetPasswordInput, StartImportInput, StorageState,
    TestRecoveryKeyInput, Timeouts, VerifyUserKeyInput,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const MARK: &[u8] = b"conteudo marcado da origem";

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Uma instalação com um caso aberto pela `eva`, operadora, e pelo `rui`, responsável.
struct Lab {
    app: Dispatcher,
    case_id: String,
    // Por último: a pasta só se apaga depois de a aplicação fechar.
    folder: TempDir,
}

impl Lab {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("keystore")).unwrap();
        fs::create_dir(folder.path().join("origem")).unwrap();
        let program = Self::program(&folder);
        fs::copy(env!("CARGO_BIN_EXE_test-broker"), program).unwrap();
        let app = Self::open(&folder, StorageState::SetupRequired);
        let mut lab = Self {
            app,
            case_id: String::new(),
            folder,
        };
        lab.prepare();
        lab
    }

    fn program(folder: &TempDir) -> PathBuf {
        let name = format!("test-broker{}", std::env::consts::EXE_SUFFIX);
        folder.path().join(name)
    }

    fn open(folder: &TempDir, expected: StorageState) -> Dispatcher {
        let data = folder.path().join("data");
        let broker = Broker::start(Self::program(folder), &data, Timeouts::default()).unwrap();
        let app = Dispatcher::new(broker, data).unwrap();
        wait_until("storage", || match app.dispatch(Command::GetAppStatus) {
            Ok(Reply::AppStatus(status)) => status.storage == expected,
            other => panic!("unexpected {other:?}"),
        });
        app
    }

    fn prepare(&mut self) {
        self.run(Command::Bootstrap(BootstrapInput {
            username: "ana".to_owned(),
            display_name: "ana".to_owned(),
            password: phrase("ana").into(),
        }))
        .unwrap();
        self.enter("ana", &phrase("ana"));
        for (username, role) in [("rui", Role::LabManager), ("eva", Role::Operator)] {
            let create = Command::CreateUser(CreateUserInput {
                username: username.to_owned(),
                display_name: username.to_owned(),
                role,
            });
            let Reply::PasswordIssued(issued) = self.app.dispatch(create).unwrap() else {
                panic!("no password");
            };
            self.enter(username, issued.temporary_password.expose());
            let password = phrase(username).into();
            self.run(Command::SetPassword(SetPasswordInput { password }))
                .unwrap();
            self.enter("ana", &phrase("ana"));
        }
        for (owner, other) in [("rui", "eva"), ("eva", "rui")] {
            self.enter(owner, &phrase(owner));
            let verify = VerifyUserKeyInput {
                username: other.to_owned(),
                password: phrase(other).into(),
            };
            self.run(Command::VerifyUserKey(verify)).unwrap();
        }
        self.enter("rui", &phrase("rui"));
        let created = self.app.dispatch(Command::CreateRecoveryKey).unwrap();
        let Reply::RecoveryKeyCreated(created) = created else {
            panic!("no recovery key");
        };
        let code = created.code;
        self.run(Command::TestRecoveryKey(TestRecoveryKeyInput { code }))
            .unwrap();
        let Reply::Users(users) = self.app.dispatch(Command::ListUsers).unwrap() else {
            panic!("no users");
        };
        let eva = users.into_iter().find(|user| user.username == "eva");
        let create = Command::CreateCase(CreateCaseInput {
            reference: "Referência".to_owned(),
            title: "Título".to_owned(),
            classification: "Interno".to_owned(),
            process_number: String::new(),
            second_member_id: eva.unwrap().id,
        });
        let Reply::CaseCreated(created) = self.app.dispatch(create).unwrap() else {
            panic!("no case");
        };
        self.case_id = created.id;
        self.enter("eva", &phrase("eva"));
    }

    fn run(&self, command: Command) -> Result<(), CommandErrorCode> {
        match self.app.dispatch(command) {
            Ok(Reply::Done) => Ok(()),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    fn enter(&self, username: &str, password: &str) {
        let _ = self.app.dispatch(Command::Logout);
        self.run(Command::Login(LoginInput {
            username: username.to_owned(),
            password: password.to_owned().into(),
        }))
        .unwrap();
    }

    fn source(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.folder.path().join("origem").join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn plan(&self, path: &Path) -> ImportPlanView {
        let select = Command::SelectImportSource(path.to_owned());
        let Reply::ImportSource(source) = self.app.dispatch(select).unwrap() else {
            panic!("no selection");
        };
        let prepare = Command::PrepareImport(PrepareImportInput {
            case_id: self.case_id.clone(),
            selection_id: source.selection_id,
            source_description: "Telemóvel apreendido".to_owned(),
            purpose: String::new(),
            authorization_reference: "?? texto livre".to_owned(),
        });
        match self.app.dispatch(prepare).unwrap() {
            Reply::ImportPlan(plan) => plan,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn start(&self, plan: &ImportPlanView) -> Result<(), CommandErrorCode> {
        self.run(Command::StartImport(StartImportInput {
            case_id: self.case_id.clone(),
            plan_hash: plan.plan_hash.clone(),
        }))
    }

    fn wait(&self) {
        wait_until("the import", || !self.importing());
    }

    fn importing(&self) -> bool {
        match self.app.dispatch(Command::GetAppStatus) {
            Ok(Reply::AppStatus(status)) => status.importing.is_some(),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn input(&self) -> CaseInput {
        let case_id = self.case_id.clone();
        CaseInput { case_id }
    }

    fn evidence(&self) -> Vec<ImportView> {
        match self.app.dispatch(Command::ListEvidence(self.input())) {
            Ok(Reply::Evidence(imports)) => imports,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn custody(&self) -> CustodyView {
        let input = CustodyInput {
            case_id: self.case_id.clone(),
            before: None,
        };
        match self.app.dispatch(Command::ListCustody(input)) {
            Ok(Reply::Custody(custody)) => custody,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn actions(&self) -> Vec<String> {
        let custody = self.custody();
        assert_eq!(custody.broken, None);
        let events = custody.events.into_iter();
        events.filter_map(|event| event.action).collect()
    }

    fn case_folder(&self) -> PathBuf {
        self.folder.path().join("data/cases").join(&self.case_id)
    }
}

fn phrase(username: &str) -> String {
    format!("frase comprida de {username}")
}

/// Todos os ficheiros abaixo de `folder`.
fn files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return found;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// EVD-001, com um ficheiro de vários segmentos.
#[test]
fn a_file_becomes_sealed_evidence_and_the_source_is_untouched() {
    let lab = Lab::new();
    let content: Vec<u8> = MARK.iter().copied().cycle().take(3_500_000).collect();
    let path = lab.source("chat.db", &content);
    let before = fs::metadata(&path).unwrap();

    let plan = lab.plan(&path);
    assert_eq!(plan.size_bytes, 3_500_000);
    assert_eq!(plan.purpose, None);
    lab.start(&plan).unwrap();
    // O plano foi gasto com a confirmação.
    let again = lab.start(&plan).unwrap_err();
    assert!(
        matches!(
            again,
            CommandErrorCode::PlanChanged | CommandErrorCode::ImportRunning
        ),
        "{again:?}"
    );
    lab.wait();

    let imports = lab.evidence();
    let [import] = &imports[..] else {
        panic!("one import expected");
    };
    assert_eq!(import.status, ImportStatus::Completed);
    assert_eq!(import.plan_hash, plan.plan_hash);
    assert_eq!(
        import.authorization_reference.as_deref(),
        Some("?? texto livre")
    );
    let evidence = import.items[0].evidence.as_ref().unwrap();
    assert!(!evidence.quarantined);
    let hash: String = Sha256::digest(&content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(evidence.sha256.as_ref(), Some(&hash));

    let expected = [
        "CASE_CREATED",
        "IMPORT_CONFIRMED",
        "IMPORT_STARTED",
        "EVIDENCE_SEALED",
        "IMPORT_FINISHED",
    ];
    assert_eq!(lab.actions(), expected);

    // Só ficou o objeto, no seu sítio, e o journal fechou.
    let id = &evidence.object_id;
    let object = lab.case_folder().join("objects").join(&id[..2]).join(id);
    assert!(object.is_file());
    assert!(files(&lab.case_folder().join("journal")).is_empty());
    assert!(files(&lab.case_folder().join("staging")).is_empty());

    // Nada do conteúdo nem do nome fica em claro.
    for file in files(&lab.folder.path().join("data")) {
        if file.ends_with("app.lock") {
            continue;
        }
        let bytes = fs::read(&file).unwrap();
        for text in [&MARK[..10], b"chat.db"] {
            let found = bytes.windows(text.len()).any(|window| window == text);
            assert!(!found, "{}", file.display());
        }
    }

    let after = fs::metadata(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), content);
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    assert_eq!(after.permissions(), before.permissions());
}

#[test]
fn a_source_that_changed_after_the_confirmation_is_not_imported() {
    let lab = Lab::new();
    let path = lab.source("a.bin", b"primeiro");
    let plan = lab.plan(&path);
    fs::write(&path, b"outro tamanho").unwrap();
    lab.start(&plan).unwrap();
    lab.wait();
    let missing = lab.source("b.bin", b"segundo");
    let plan = lab.plan(&missing);
    fs::remove_file(&missing).unwrap();
    lab.start(&plan).unwrap();
    lab.wait();

    let imports = lab.evidence();
    let found: Vec<_> = imports
        .iter()
        .map(|import| {
            let item = &import.items[0];
            assert_eq!(import.status, ImportStatus::Failed);
            assert_eq!(item.evidence, None);
            (item.outcome.as_str(), item.reason_code.as_deref())
        })
        .collect();
    let expected = [
        ("NOT_AVAILABLE", Some("SOURCE_NOT_FOUND")),
        ("FAILED", Some("SOURCE_CHANGED")),
    ];
    assert_eq!(found, expected);
    // Um item sem objeto não deixa nada no cofre.
    for folder in ["objects", "journal", "staging"] {
        assert!(
            files(&lab.case_folder().join(folder)).is_empty(),
            "{folder}"
        );
    }
    assert!(lab.actions().contains(&"IMPORT_ITEM_FAILED".to_owned()));
}

/// A sessão da pessoa não segura a importação que ela já confirmou.
#[test]
fn an_import_goes_on_after_the_operator_leaves() {
    let lab = Lab::new();
    let content = vec![7; 20 << 20];
    let plan = lab.plan(&lab.source("grande.bin", &content));
    lab.start(&plan).unwrap();
    lab.run(Command::Logout).unwrap();
    lab.wait();
    lab.enter("rui", &phrase("rui"));
    let imports = lab.evidence();
    assert_eq!(imports[0].status, ImportStatus::Completed);
    assert_eq!(imports[0].operator, "eva (eva)");
}

/// IMP-001, com processos verdadeiros: cada ficheiro da pasta tem um resultado.
#[test]
fn a_folder_with_an_unreadable_file_is_partial_and_nothing_is_omitted() {
    let lab = Lab::new();
    for name in ["a.db", "a.db-wal", "vazio", "z"] {
        lab.source(
            name,
            if name == "vazio" {
                b""
            } else {
                name.as_bytes()
            },
        );
    }
    let changed = lab.source("muda", b"antes");
    let plan = lab.plan(changed.parent().unwrap());
    assert_eq!((plan.files, plan.groups, plan.rejected), (5, 1, 0));
    fs::write(&changed, b"depois da escolha").unwrap();
    lab.start(&plan).unwrap();
    lab.wait();

    let import = lab.evidence().remove(0);
    assert_eq!(import.status, ImportStatus::Partial);
    assert_eq!((import.total, import.acquired, import.failed), (5, 4, 1));
    assert_eq!(import.items.len(), 5);
    let failed = &import.items[0];
    assert!(failed.path.ends_with("muda"));
    assert_eq!(failed.reason_code.as_deref(), Some("SOURCE_CHANGED"));
    assert_eq!(files(&lab.case_folder().join("objects")).len(), 4);
    assert!(files(&lab.case_folder().join("staging")).is_empty());
}

/// Cancelar a meio: o que está selado fica, o que se estava a ler não, e o resto nem se tenta.
#[test]
fn cancelling_keeps_the_sealed_files_and_discards_the_one_being_read() {
    let lab = Lab::new();
    lab.source("1", b"pequeno");
    lab.source("2", &vec![7; 300 << 20]);
    let last = lab.source("3", b"nunca");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&last, last.with_file_name("4")).unwrap();
    let plan = lab.plan(last.parent().unwrap());
    lab.start(&plan).unwrap();
    let staging = lab.case_folder().join("staging");
    wait_until("the second file", || {
        files(&staging)
            .iter()
            .any(|file| fs::metadata(file).is_ok_and(|found| found.len() > 1 << 20))
    });
    lab.run(Command::CancelImport(lab.input())).unwrap();
    lab.wait();

    let import = lab.evidence().remove(0);
    assert_eq!(import.status, ImportStatus::Cancelled);
    let outcomes: Vec<_> = import.items.iter().map(|item| &*item.outcome).collect();
    if cfg!(unix) {
        // O link, que nem se tenta ler, mantém o seu motivo.
        let expected = ["CANCELLED", "FAILED", "NOT_ATTEMPTED", "ACQUIRED"];
        assert_eq!(outcomes, expected);
        let reason = import.items[1].reason_code.as_deref();
        assert_eq!(reason, Some("SOURCE_NOT_A_FILE"));
    } else {
        assert_eq!(outcomes, ["CANCELLED", "NOT_ATTEMPTED", "ACQUIRED"]);
    }
    assert_eq!(files(&lab.case_folder().join("objects")).len(), 1);
    for folder in ["staging", "journal"] {
        let left = files(&lab.case_folder().join(folder));
        assert!(left.is_empty(), "{folder}");
    }
    let actions = lab.actions();
    assert_eq!(actions.last().unwrap(), "IMPORT_FINISHED");
    assert!(actions.contains(&"IMPORT_CANCEL_REQUESTED".to_owned()));
    // O broker aceita logo outra.
    let plan = lab.plan(&last);
    lab.start(&plan).unwrap();
    lab.wait();
    assert_eq!(lab.evidence()[0].status, ImportStatus::Completed);
}

/// O resultado de uma importação cortada nunca é um sucesso falso. Apurá-la é a #14.
#[test]
fn a_dead_broker_leaves_the_import_interrupted() {
    let lab = Lab::new();
    let content = vec![7; 200 << 20];
    let plan = lab.plan(&lab.source("grande.bin", &content));
    lab.start(&plan).unwrap();
    let staging = lab.case_folder().join("staging");
    wait_until("the first bytes", || {
        files(&staging)
            .first()
            .is_some_and(|file| fs::metadata(file).is_ok_and(|found| found.len() > 1 << 20))
    });
    let pid = lab.app.broker().pid().unwrap().to_string();
    // Em Windows prova-o o teste de `platform-process`.
    #[cfg(unix)]
    let worker = {
        let mut children = std::process::Command::new("pgrep");
        let found = children.args(["-P", &pid]).output().unwrap().stdout;
        String::from_utf8(found).unwrap().trim().to_owned()
    };
    let killed = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid])
            .output()
    } else {
        std::process::Command::new("kill")
            .args(["-KILL", &pid])
            .output()
    };
    assert!(killed.unwrap().status.success());
    #[cfg(unix)]
    wait_until("orphan worker gone", || {
        worker.parse::<u32>().unwrap();
        let mut probe = std::process::Command::new("kill");
        !probe
            .args(["-0", &worker])
            .output()
            .unwrap()
            .status
            .success()
    });
    lab.wait();
    wait_until("another broker", || {
        lab.app.broker().state() == app_services::BrokerState::Active
    });
    lab.enter("eva", &phrase("eva"));
    let imports = lab.evidence();
    assert_eq!(imports[0].status, ImportStatus::Interrupted);
    assert_eq!(imports[0].items[0].outcome, "NOT_ATTEMPTED");
    assert_eq!(lab.actions().last().unwrap(), "IMPORT_INTERRUPTED");
    assert!(files(&lab.case_folder().join("objects")).is_empty());
    assert_eq!(files(&lab.case_folder().join("journal")).len(), 1);
}

/// Medição, e não verificação: `FORENSIGHT_LARGE_FILE` é o caminho de um ficheiro grande ou de uma
/// pasta.
#[test]
#[ignore = "precisa de um ficheiro grande e demora"]
fn measure_a_large_file() {
    let lab = Lab::new();
    let path = std::env::var_os("FORENSIGHT_LARGE_FILE").unwrap();
    let started = Instant::now();
    let plan = lab.plan(Path::new(&path));
    println!(
        "{} ficheiros planeados em {:?}",
        plan.files,
        started.elapsed()
    );
    let started = Instant::now();
    lab.start(&plan).unwrap();
    println!("começou em {:?}", started.elapsed());
    while lab.importing() {
        thread::sleep(Duration::from_millis(100));
    }
    println!("{} bytes em {:?}", plan.size_bytes, started.elapsed());
    // Ao fim de dez minutos a sessão bloqueou-se, e a importação continuou.
    lab.enter("eva", &phrase("eva"));
    let started = Instant::now();
    assert_eq!(lab.evidence()[0].status, ImportStatus::Completed);
    println!("evidência em {:?}", started.elapsed());
    let started = Instant::now();
    assert_eq!(lab.custody().broken, None);
    println!("custódia em {:?}", started.elapsed());
}
