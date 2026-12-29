//! Importar um ficheiro com a aplicação, o broker e o worker em processos verdadeiros.

#![forbid(unsafe_code)]

#[path = "import/analysis.rs"]
mod analysis;
#[path = "import/backup.rs"]
mod backup;
mod common;
#[path = "import/copy.rs"]
mod copy;
#[path = "import/documents.rs"]
mod documents;
#[path = "import/files.rs"]
mod files;
#[path = "import/images.rs"]
mod images;
#[path = "import/iphone.rs"]
mod iphone;
#[path = "import/likeness.rs"]
mod likeness;
#[path = "import/phone.rs"]
mod phone;

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use app_services::{
    BootstrapInput, Broker, CaseInput, CheckpointInput, Command, CommandErrorCode,
    ComparisonResult, CreateCaseInput, CreateUserInput, CustodyInput, CustodyView, Dispatcher,
    ExportKind, ExportPackageInput, ImportPlanView, ImportStatus, ImportView, LoginInput,
    PrepareImportInput, PreviewExportInput, RecoverCaseInput, Reply, Role, SetPasswordInput,
    SignedStanding, StartImportInput, StorageState, TestRecoveryKeyInput, Timeouts,
    VerificationResult, VerificationView, VerifyEvidenceInput, VerifyUserKeyInput,
};
use forensight_verify::{Options, Refusal, verify};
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
    /// O que está em papel.
    recovery_code: String,
    folder: PathBuf,
    // Por último: a pasta só se apaga depois de a aplicação fechar.
    temporary: Option<TempDir>,
}

impl Lab {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let folder = temporary.path().to_owned();
        fs::create_dir(folder.join("keystore")).unwrap();
        fs::create_dir(folder.join("origem")).unwrap();
        let program = Self::program(&folder);
        common::copy_program(&program);
        let app = Self::open(&folder, StorageState::SetupRequired);
        let mut lab = Self {
            app,
            case_id: String::new(),
            recovery_code: String::new(),
            folder,
            temporary: Some(temporary),
        };
        lab.prepare();
        lab
    }

    /// Fecha a aplicação, faz `work` e volta a abri-la, com a `eva`.
    fn reopened_after(self, work: impl FnOnce(&Closed)) -> Self {
        let Self {
            app,
            case_id,
            recovery_code,
            folder,
            temporary,
        } = self;
        drop(app);
        let closed = Closed { case_id, folder };
        work(&closed);
        let Closed { case_id, folder } = closed;
        let lab = Self {
            app: Self::open(&folder, StorageState::Ready),
            case_id,
            recovery_code,
            folder,
            temporary,
        };
        lab.enter("eva", &phrase("eva"));
        lab
    }

    /// Abre o caso, espera que se apure o que ficou no cofre e diz o que não se conseguiu apurar.
    fn settle(&self) -> Option<u32> {
        let open = || match self.app.dispatch(Command::GetCase(self.input())) {
            Ok(Reply::Case(case)) => case.unresolved,
            other => panic!("unexpected {other:?}"),
        };
        open();
        self.wait();
        open()
    }

    fn program(folder: &Path) -> PathBuf {
        let name = format!("test-broker{}", std::env::consts::EXE_SUFFIX);
        folder.join(name)
    }

    fn open(folder: &Path, expected: StorageState) -> Dispatcher {
        let data = folder.join("data");
        let broker = Broker::start(Self::program(folder), &data, Timeouts::default()).unwrap();
        let app = Dispatcher::new(broker, data, None).unwrap();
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
        code.expose().clone_into(&mut self.recovery_code);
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
        let path = self.folder.join("origem").join(name);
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
            areas: Vec::new(),
            temporary_password: false,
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
            Ok(Reply::AppStatus(status)) => status.activity.is_some(),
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
        self.folder.join("data/cases").join(&self.case_id)
    }

    /// Onde está um objeto.
    fn object(&self, id: &str) -> PathBuf {
        self.case_folder().join("objects").join(&id[..2]).join(id)
    }

    fn verify(&self, object_id: Option<String>) {
        self.run(Command::VerifyEvidence(VerifyEvidenceInput {
            case_id: self.case_id.clone(),
            object_id,
        }))
        .unwrap();
    }

    fn last_verification(&self) -> (VerificationView, u32) {
        match self.app.dispatch(Command::GetCase(self.input())) {
            Ok(Reply::Case(mut case)) => (case.verifications.remove(0), case.incidents),
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// Uma instalação com a aplicação fechada.
struct Closed {
    case_id: String,
    folder: PathBuf,
}

impl Closed {
    /// Abre a aplicação noutro processo e importa a pasta, ou só abre o caso, até ser morto em
    /// `stop`: `<quem> <passo>`.
    fn kill_at(&self, stop: &str, settle: bool) -> std::process::Output {
        let mut helper = std::process::Command::new(std::env::current_exe().unwrap());
        helper
            .args(["--exact", "helper_import", "--ignored"])
            .env("HELPER_FOLDER", &self.folder)
            .env("HELPER_CASE", &self.case_id)
            .env("HELPER_STOP", stop);
        if settle {
            helper.env("HELPER_SETTLE", "1");
        }
        let output = helper.output().unwrap();
        assert!(
            !self.folder.join("stop-at").exists(),
            "{stop}: never reached, {output:?}"
        );
        output
    }

    fn case_folder(&self) -> PathBuf {
        self.folder.join("data/cases").join(&self.case_id)
    }
}

fn sha256(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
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

/// EVD-003: cada maneira de mexer num objeto do cofre é encontrada, e só nos que foram mexidos.
#[test]
fn verification_finds_every_object_that_was_touched() {
    const HEADER: usize = 40;
    const SEGMENT: usize = 1024 * 1024 + 16;
    type Damage = fn(&Path, &Path);
    fn rewrite(path: &Path, change: impl FnOnce(&mut Vec<u8>)) {
        let mut bytes = fs::read(path).unwrap();
        change(&mut bytes);
        fs::write(path, bytes).unwrap();
    }
    let damages: [(&str, Option<&str>, Damage); 8] = [
        ("0-intacto", None, |_, _| {}),
        ("1-alterado", Some("ALTERED"), |path, _| {
            rewrite(path, |bytes| bytes[HEADER + SEGMENT + 9] ^= 1);
        }),
        ("2-truncado", Some("ALTERED"), |path, _| {
            rewrite(path, |bytes| bytes.truncate(HEADER + 2 * SEGMENT));
        }),
        ("3-acrescentado", Some("ALTERED"), |path, _| {
            rewrite(path, |bytes| bytes.push(0));
        }),
        ("4-reordenado", Some("ALTERED"), |path, _| {
            rewrite(path, |bytes| {
                let (first, second) = bytes[HEADER..].split_at_mut(SEGMENT);
                first.swap_with_slice(&mut second[..SEGMENT]);
            });
        }),
        ("5-segmento de outro", Some("ALTERED"), |path, intact| {
            let other = fs::read(intact).unwrap();
            rewrite(path, |bytes| {
                bytes[HEADER..HEADER + SEGMENT].copy_from_slice(&other[HEADER..HEADER + SEGMENT]);
            });
        }),
        ("6-trocado por outro", Some("ALTERED"), |path, intact| {
            fs::copy(intact, path).unwrap();
        }),
        ("7-apagado", Some("MISSING"), |path, _| {
            fs::remove_file(path).unwrap()
        }),
    ];
    let lab = Lab::new();
    // Todos com o mesmo conteúdo: não é por serem diferentes que se dá pela troca.
    let content: Vec<u8> = MARK.iter().copied().cycle().take(2_100_000).collect();
    for (name, ..) in &damages {
        lab.source(name, &content);
    }
    lab.start(&lab.plan(&lab.folder.join("origem"))).unwrap();
    lab.wait();
    lab.verify(None);
    lab.wait();
    let (all, incidents) = lab.last_verification();
    assert_eq!(
        (all.total, all.checked, all.failed, incidents),
        (8, 8, 0, 0)
    );

    let object_of = |name: &str| {
        let items = lab.evidence().remove(0).items;
        let item = items.into_iter().find(|item| item.path.ends_with(name));
        item.unwrap().evidence.unwrap()
    };
    let intact = lab.object(&object_of(damages[0].0).object_id);
    for (name, _, damage) in &damages {
        damage(&lab.object(&object_of(name).object_id), &intact);
    }
    // Não é quem importou.
    lab.enter("rui", &phrase("rui"));
    lab.verify(None);
    lab.wait();
    let (all, incidents) = lab.last_verification();
    assert_eq!(all.result, VerificationResult::Completed);
    assert_eq!(
        (all.total, all.checked, all.failed, incidents),
        (8, 8, 7, 7)
    );
    for (name, expected, _) in &damages {
        let reason =
            |found: Option<app_services::IncidentView>| found.map(|found| found.reason_code);
        let object = object_of(name);
        assert_eq!(reason(object.incident).as_deref(), *expected, "{name}");
        // Um de cada vez, o resultado é o mesmo.
        lab.verify(Some(object.object_id));
        lab.wait();
        let (one, _) = lab.last_verification();
        assert!(one.path.unwrap().ends_with(name));
        let failed = u32::from(expected.is_some());
        assert_eq!(
            (one.total, one.checked, one.failed),
            (1, 1, failed),
            "{name}"
        );
    }
    let actions = lab.actions();
    let times = |name: &str| actions.iter().filter(|action| *action == name).count();
    assert_eq!(times("INTEGRITY_INCIDENT"), 14);
    assert_eq!(times("VERIFICATION_PASSED"), 2);
    assert_eq!(times("VERIFICATION_FAILED"), 8);
}

/// Parar a meio de um ficheiro grande não o dá como verificado.
#[test]
fn a_verification_can_be_stopped_in_the_middle_of_a_file() {
    let lab = Lab::new();
    let path = lab.folder.join("origem").join("grande");
    let file = fs::File::create(&path).unwrap();
    file.set_len(15_000_000).unwrap();
    drop(file);
    lab.start(&lab.plan(&path)).unwrap();
    lab.wait();
    lab.verify(None);
    lab.run(Command::CancelVerification(lab.input())).unwrap();
    lab.wait();
    let (last, incidents) = lab.last_verification();
    assert_eq!(last.result, VerificationResult::Cancelled);
    assert_eq!(
        (last.total, last.checked, last.failed, incidents),
        (1, 0, 0, 0)
    );
    lab.verify(None);
    lab.wait();
    assert_eq!(
        lab.last_verification().0.result,
        VerificationResult::Completed
    );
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
    assert_eq!(evidence.sha256.as_ref(), Some(&sha256(&content)));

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
    for file in files(&lab.folder.join("data")) {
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

/// Mais ficheiros do que cabem num lote, e alguns que falham no meio dele: cada um tem o seu resultado e o conteúdo
/// certo.
#[test]
fn many_small_files_are_sealed_and_the_ones_that_fail_do_not_take_the_others() {
    let lab = Lab::new();
    let content = |number: usize| format!("conteudo {number}").into_bytes();
    let paths: Vec<_> = (0..150)
        .map(|number| lab.source(&format!("{number:03}"), &content(number)))
        .collect();
    let plan = lab.plan(paths[0].parent().unwrap());
    for changed in [0, 40, 63, 64, 149] {
        fs::write(&paths[changed], b"mudou depois da escolha").unwrap();
    }
    fs::remove_file(&paths[41]).unwrap();
    lab.start(&plan).unwrap();
    lab.wait();

    let import = lab.evidence().remove(0);
    assert_eq!(import.status, ImportStatus::Partial);
    assert_eq!(
        (import.total, import.acquired, import.failed),
        (150, 144, 6)
    );
    let failed: Vec<_> = import.items[..6]
        .iter()
        .map(|item| (&item.path[item.path.len() - 3..], item.outcome.as_str()))
        .collect();
    let mut expected = ["000", "040", "041", "063", "064", "149"].map(|name| (name, "FAILED"));
    expected[2].1 = "NOT_AVAILABLE";
    let mut found = failed;
    found.sort_unstable();
    assert_eq!(found, expected);
    for item in &import.items[6..] {
        let number = item.path[item.path.len() - 3..].parse().unwrap();
        let evidence = item.evidence.as_ref().unwrap();
        assert_eq!(evidence.sha256.as_deref(), Some(&*sha256(&content(number))));
    }
    assert_eq!(files(&lab.case_folder().join("objects")).len(), 144);
    for folder in ["staging", "journal"] {
        assert!(
            files(&lab.case_folder().join(folder)).is_empty(),
            "{folder}"
        );
    }
    assert_eq!(lab.custody().broken, None);
    lab.verify(None);
    lab.wait();
    let (all, incidents) = lab.last_verification();
    assert_eq!((all.checked, all.failed, incidents), (144, 0, 0));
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

    assert_eq!(lab.settle(), Some(0));
    let import = lab.evidence().remove(0);
    assert_eq!(import.status, ImportStatus::Failed);
    let item = &import.items[0];
    assert_eq!(item.reason_code.as_deref(), Some("INTERRUPTED"));
    assert!(files(&lab.case_folder().join("journal")).is_empty());
    // Nada se apaga sozinho.
    assert_eq!(files(&staging).len(), 1);
}

/// Processo com a aplicação, para poder ser morto. Importa a pasta e acaba com a importação.
#[test]
#[ignore = "helper process"]
fn helper_import() {
    let folder = PathBuf::from(std::env::var_os("HELPER_FOLDER").unwrap());
    let stop = std::env::var("HELPER_STOP").unwrap();
    let lab = Lab {
        app: Lab::open(&folder, StorageState::Ready),
        case_id: std::env::var("HELPER_CASE").unwrap(),
        recovery_code: String::new(),
        folder,
        temporary: None,
    };
    lab.enter("eva", &phrase("eva"));
    let stop = format!("{stop} {}", std::process::id());
    let stop_there = || fs::write(lab.folder.join("stop-at"), stop).unwrap();
    if std::env::var_os("HELPER_SETTLE").is_some() {
        stop_there();
        lab.settle();
        return;
    }
    if std::env::var_os("HELPER_ANALYSE").is_some() {
        analysis::start_and_die(&lab);
    }
    let plan = if lab.folder.join("iphone").exists() {
        let password = lab.folder.join("with-password").exists();
        lab.plan_iphone_with(password).unwrap()
    } else {
        lab.plan(&lab.folder.join("origem"))
    };
    stop_there();
    lab.start(&plan).unwrap();
    lab.wait();
}

/// Morto a meio de apurar uma importação que já tinha sido morta a meio.
#[test]
fn a_kill_while_settling_is_settled_the_next_time() {
    let mut lab = Lab::new();
    let content = vec![1; 3_000_000];
    lab.source("1", &content);
    for (import, settle, sealed) in [
        ("STAGING", &["COMMITTING", "COMMITTED"][..], 0),
        (
            "HASHED",
            &["PLACED", "MOVED", "VERIFIED", "COMMITTING", "COMMITTED"],
            1,
        ),
    ] {
        for step in settle {
            for who in ["broker", "both"] {
                let at = format!("both {import}, {who} {step}");
                lab = lab.reopened_after(|lab| {
                    lab.kill_at(&format!("both {import}"), false);
                    lab.kill_at(&format!("{who} {step}"), true);
                });
                assert_eq!(lab.settle(), Some(0), "{at}");
                let import = lab.evidence().remove(0);
                let expected = [ImportStatus::Failed, ImportStatus::Partial][sealed];
                assert_eq!(import.status, expected, "{at}");
                let evidence = import.items[0].evidence.as_ref();
                let hash = evidence.and_then(|evidence| evidence.sha256.clone());
                assert_eq!(hash, (sealed == 1).then(|| sha256(&content)), "{at}");
                assert!(files(&lab.case_folder().join("journal")).is_empty(), "{at}");
                let actions = lab.actions();
                assert_eq!(lab.settle(), Some(0), "{at}");
                assert_eq!(lab.actions(), actions, "{at}");
            }
        }
    }
}

/// SEAL-001: cada processo morto em cada passo, e a seguir a aplicação aberta de novo.
#[test]
fn a_kill_at_any_step_never_gives_a_false_success() {
    let mut lab = Lab::new();
    let contents = [vec![1; 3_000_000], vec![2; 10], Vec::new()];
    for (name, content) in ["1", "2", "3"].iter().zip(&contents) {
        lab.source(name, content);
    }
    let steps = [
        "JOURNAL",
        "STAGING",
        "WRITTEN",
        "HASHED",
        "PLACED",
        "MOVED",
        "VERIFIED",
        "COMMITTING",
        "COMMITTED",
    ];
    let mut objects = 0;
    for (index, step) in steps.into_iter().enumerate() {
        for who in ["broker", "app", "both"] {
            let at = format!("{who} {step}");
            lab = lab.reopened_after(|lab| {
                let killed = lab.kill_at(&at, false);
                assert_eq!(killed.status.success(), who == "broker", "{at}: {killed:?}");
            });
            assert_eq!(lab.settle(), Some(0), "{at}");

            let import = lab.evidence().remove(0);
            let sealed = usize::try_from(import.acquired).unwrap();
            // O sinal demora, sobretudo em Windows: podem ter acabado todos antes de ele chegar.
            let finished = import.status == ImportStatus::Completed;
            let expected = match sealed {
                0 => ImportStatus::Failed,
                3 if finished => ImportStatus::Completed,
                _ => ImportStatus::Partial,
            };
            assert_eq!(import.status, expected, "{at}");
            for item in &import.items {
                let evidence = item.evidence.as_ref();
                assert_eq!(evidence.is_some(), item.outcome == "ACQUIRED", "{at}");
                let hash = evidence.map(|evidence| evidence.sha256.clone().unwrap());
                let number: usize = item.path[item.path.len() - 1..].parse().unwrap();
                assert!(
                    hash.is_none_or(|hash| hash == sha256(&contents[number - 1])),
                    "{at}"
                );
            }
            let first = import.items.iter().find(|item| item.path.ends_with('1'));
            let first = first.unwrap();
            // Se só morre a aplicação, o broker ainda pode acabar este passo e os seguintes.
            if who != "app" || index >= 3 {
                let found = (first.outcome.as_str(), first.reason_code.as_deref());
                let expected = if index < 3 {
                    ("FAILED", Some("INTERRUPTED"))
                } else {
                    ("ACQUIRED", None)
                };
                assert_eq!(found, expected, "{at}");
            }
            // O cofre e o caso dizem o mesmo, e abrir outra vez não muda nada.
            objects += sealed;
            assert_eq!(
                files(&lab.case_folder().join("objects")).len(),
                objects,
                "{at}"
            );
            assert!(files(&lab.case_folder().join("journal")).is_empty(), "{at}");
            let actions = lab.actions();
            let last = if finished {
                "IMPORT_FINISHED"
            } else {
                "IMPORT_RECONCILED"
            };
            assert_eq!(actions.last().unwrap(), last, "{at}");
            assert_eq!(lab.settle(), Some(0), "{at}");
            assert_eq!(lab.actions(), actions, "{at}");
        }
    }
}

#[test]
fn an_object_changed_during_the_interruption_is_quarantined() {
    let mut lab = Lab::new();
    lab.source("1", b"conteudo");
    let mut changed = PathBuf::new();
    lab = lab.reopened_after(|lab| {
        lab.kill_at("both VERIFIED", false);
        changed = files(&lab.case_folder().join("objects")).remove(0);
        let mut bytes = fs::read(&changed).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&changed, bytes).unwrap();
    });
    let bytes = fs::read(&changed).unwrap();
    assert_eq!(lab.settle(), Some(0));
    let import = lab.evidence().remove(0);
    assert_eq!(import.status, ImportStatus::Failed);
    let item = &import.items[0];
    assert_eq!(item.reason_code.as_deref(), Some("INTEGRITY_CHECK_FAILED"));
    assert!(item.evidence.as_ref().unwrap().quarantined);
    assert_eq!(fs::read(&changed).unwrap(), bytes);
}

/// Parte de SEAL-002, com um limite por ficheiro no lugar do disco cheio: o erro é outro, mas
/// chega na mesma a meio de uma escrita.
#[cfg(unix)]
#[test]
fn a_file_that_does_not_fit_leaves_the_earlier_evidence_intact() {
    use std::os::unix::fs::PermissionsExt;

    let mut lab = Lab::new();
    lab = lab.reopened_after(|lab| {
        let program = Lab::program(&lab.folder);
        let real = lab.folder.join("real-broker");
        fs::rename(&program, &real).unwrap();
        let script = format!(
            "#!/bin/sh\ntrap '' XFSZ\nulimit -f 8192\nexec '{}' \"$@\"\n",
            real.display()
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    });
    lab.source("1", b"pequeno");
    // Um falha a meio. O outro, onde o `sh` conta blocos de 1024 bytes, como no macOS, só falha no
    // último segmento, já ao fechar.
    lab.source("2", &vec![7; 20 << 20]);
    lab.source("3", &vec![7; 8 << 20]);
    let last = lab.source("4", b"outro");
    let plan = lab.plan(last.parent().unwrap());
    lab.start(&plan).unwrap();
    lab.wait();
    let import = lab.evidence().remove(0);
    assert_eq!(import.status, ImportStatus::Partial);
    assert_eq!((import.acquired, import.failed), (2, 2));
    for (failed, name) in import.items.iter().zip(['2', '3']) {
        assert!(failed.path.ends_with(name));
        assert_eq!(failed.reason_code.as_deref(), Some("STORAGE_FULL"));
    }
    // O que não coube não fica a ocupar o disco.
    assert_eq!(files(&lab.case_folder().join("objects")).len(), 2);
    for folder in ["staging", "journal"] {
        let left = files(&lab.case_folder().join(folder));
        assert!(left.is_empty(), "{folder}");
    }
}

/// SEAL-002, com um disco mesmo cheio: `TMPDIR` tem de estar num volume pequeno, só para isto.
#[test]
#[ignore = "enche o disco da pasta temporária; no macOS, usar um volume HFS+ e não APFS"]
fn a_full_disk_leaves_the_earlier_evidence_intact() {
    let lab = Lab::new();
    let first = lab.source("1", b"antes");
    let plan = lab.plan(&first);
    lab.start(&plan).unwrap();
    lab.wait();
    let before = files(&lab.case_folder().join("objects"));
    let [object] = &before[..] else {
        panic!("one object expected");
    };
    let bytes = fs::read(object).unwrap();

    lab.source("2", &vec![7; 32 << 20]);
    lab.source("3", b"depois");
    let filler = lab.folder.join("enchimento");
    // Primeiro com menos espaço do que o ficheiro ocupa, e depois sem nenhum.
    for room in [16 << 20, 0] {
        let plan = lab.plan(first.parent().unwrap());
        let mut file = fs::File::create(&filler).unwrap();
        for size in [1 << 20, 4096, 1] {
            while std::io::Write::write_all(&mut file, &vec![1; size]).is_ok() {}
        }
        let size = file.metadata().unwrap().len();
        file.set_len(size - room).unwrap();
        // Pode falhar por estar cheio, que é o que se quer.
        let _ = file.sync_all();
        let started = lab.start(&plan);
        lab.wait();
        println!("com {room} bytes livres: {started:?}");
        // Se nem começasse, isto não provava nada.
        assert!(started.is_ok() || room == 0);
        assert_eq!(fs::read(object).unwrap(), bytes);
        drop(file);
        fs::remove_file(&filler).unwrap();
        let import = lab.evidence().remove(0);
        println!("{:?} {}/{}", import.status, import.acquired, import.total);
        if started.is_ok() {
            assert_ne!(import.status, ImportStatus::Completed);
        }
    }

    // Com espaço outra vez, tudo converge e volta a funcionar.
    let lab = lab.reopened_after(|_| {});
    assert_eq!(lab.settle(), Some(0));
    let imports = lab.evidence();
    for import in &imports {
        println!(
            "no fim: {:?} {}/{}",
            import.status, import.acquired, import.total
        );
    }
    let oldest = imports.last().unwrap();
    assert_eq!(oldest.status, ImportStatus::Completed);
    assert!(
        imports
            .iter()
            .all(|import| import.status != ImportStatus::Interrupted)
    );
    let sealed: u32 = imports.iter().map(|import| import.acquired).sum();
    let objects = files(&lab.case_folder().join("objects"));
    assert_eq!(objects.len(), usize::try_from(sealed).unwrap());
    assert_eq!(fs::read(object).unwrap(), bytes);
    assert!(files(&lab.case_folder().join("journal")).is_empty());
    let plan = lab.plan(first.parent().unwrap());
    lab.start(&plan).unwrap();
    lab.wait();
    assert_eq!(lab.evidence()[0].status, ImportStatus::Completed);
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

/// CUST-002 e CUST-003 com os processos verdadeiros: o broker lembra-se do que assinou, mesmo depois
/// de reiniciar, e uma cópia antiga do caso não passa pela atual.
#[test]
fn an_old_copy_of_the_case_does_not_pass_for_the_current_one() {
    let lab = Lab::new();
    let old = lab.folder.join("antiga.db");
    // Fechada, está toda num ficheiro.
    let lab = lab.reopened_after(|closed| {
        fs::copy(closed.case_folder().join("case.db"), &old).unwrap();
    });
    let file = lab.source("nota.txt", b"conteudo");
    lab.start(&lab.plan(&file)).unwrap();
    lab.wait();

    // Selar assinou, sem ninguém pedir.
    let custody = lab.custody();
    let [signed] = custody.anchoring.checkpoints.as_slice() else {
        panic!("{:?}", custody.anchoring);
    };
    assert_eq!(signed.seq, i64::from(custody.total));
    let input = CheckpointInput {
        case_id: lab.case_id.clone(),
        checkpoint_id: signed.id.clone(),
    };
    let outside = lab.folder.join("pen");
    fs::create_dir(&outside).unwrap();
    let saved = lab
        .app
        .dispatch(Command::SaveCheckpoint(input, outside.clone()));
    let Ok(Reply::SavedCheckpoint(saved)) = saved else {
        panic!("{saved:?}");
    };
    let saved = outside.join(saved.file);
    let compare = |lab: &Lab| {
        let command = Command::VerifyCustody(lab.input(), saved.clone());
        match lab.app.dispatch(command) {
            Ok(Reply::CustodyComparison(comparison)) => comparison.result,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!(compare(&lab), ComparisonResult::Matches);

    // EXPORT-001: sai um relatório, e o broker assina a custódia que já o diz.
    let session_ids = vec![lab.evidence()[0].session_id.clone()];
    let input = ExportPackageInput {
        case_id: lab.case_id.clone(),
        kind: ExportKind::Report,
        session_ids,
        custody_seq: custody.total.into(),
        marks: 0,
        clear: false,
    };
    let exported = Command::ExportPackage(input, outside.clone());
    let Ok(Reply::Exported(exported)) = lab.app.dispatch(exported) else {
        panic!("not exported");
    };
    let report = fs::read(outside.join(exported.file)).unwrap();
    assert_eq!(sha256(&report), exported.sha256);
    let text = String::from_utf8(report).unwrap();
    assert!(text.contains(&sha256(b"conteudo")));
    let after = lab.custody().anchoring.checkpoints.remove(0);
    assert!(exported.signed);
    assert_eq!(after.seq, i64::from(custody.total) + 1);

    let lab = lab.reopened_after(|closed| {
        let current = closed.case_folder().join("case.db");
        fs::copy(&old, &current).unwrap();
        for extra in ["case.db-wal", "case.db-shm"] {
            let _ = fs::remove_file(closed.case_folder().join(extra));
        }
    });
    let custody = lab.custody();
    assert_eq!((custody.total, custody.broken), (1, None));
    assert_eq!(custody.anchoring.signed, SignedStanding::Regressed);
    assert_eq!(compare(&lab), ComparisonResult::Truncated);
    let sign = Command::CreateCheckpoint(lab.input());
    assert_eq!(lab.run(sign), Err(CommandErrorCode::CustodyRegressed));
}

impl Lab {
    /// Começa a exportar tudo para a `pen`, com o `rui`, que é quem pode.
    fn export(&self, clear: bool) -> (app_services::Exported, PathBuf) {
        self.enter("rui", &phrase("rui"));
        let pen = self.folder.join("pen");
        fs::create_dir_all(&pen).unwrap();
        let sessions = self.evidence().into_iter();
        let session_ids: Vec<_> = sessions.map(|import| import.session_id).collect();
        let preview = Command::PreviewExport(PreviewExportInput {
            case_id: self.case_id.clone(),
            kind: ExportKind::EvidencePackage,
            session_ids: session_ids.clone(),
        });
        let seen = match self.app.dispatch(preview) {
            Ok(Reply::ExportPreview(seen)) => seen,
            other => panic!("unexpected {other:?}"),
        };
        let input = ExportPackageInput {
            case_id: self.case_id.clone(),
            kind: ExportKind::EvidencePackage,
            session_ids,
            custody_seq: seen.custody_seq,
            marks: seen.marks,
            clear,
        };
        match self
            .app
            .dispatch(Command::ExportPackage(input, pen.clone()))
        {
            Ok(Reply::Exported(done)) => {
                let path = pen.join(&done.file);
                (done, path)
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Um pacote com um ficheiro grande, já a meio de ser escrito.
    fn exporting_a_large_file(&self) -> PathBuf {
        let path = self.folder.join("origem").join("grande");
        if !path.exists() {
            fs::File::create(&path).unwrap().set_len(128 << 20).unwrap();
            self.start(&self.plan(&path)).unwrap();
            self.wait();
        }
        let (_, package) = self.export(true);
        wait_until("the first bytes", || {
            fs::metadata(&package).is_ok_and(|found| found.len() > 2 << 20)
        });
        package
    }

    fn last_event(&self) -> (String, Option<String>) {
        let last = self.custody().events.pop().unwrap();
        (last.action.unwrap(), last.detail)
    }
}

fn contains(content: &[u8], part: &[u8]) -> bool {
    content.windows(part.len()).any(|window| window == part)
}

/// EXPORT-001, EXPORT-002 e IMP-002: o que sai é verificável sem o produto, tem exatamente o que se
/// importou, e nada do que se anulou.
#[test]
fn a_package_is_verified_without_the_product() {
    let lab = Lab::new();
    let source = lab.folder.join("origem").join("pasta");
    fs::create_dir(&source).unwrap();
    // Mais de um segmento, um vazio, e um com conteúdo que se reconhece.
    let large: Vec<u8> = (0..3_000_000_u32).map(|i| (i % 251) as u8).collect();
    let originals = [
        ("grande", &*large),
        ("nota.txt", b"dentro do pacote"),
        ("vazio", b""),
    ];
    for (name, content) in originals {
        fs::write(source.join(name), content).unwrap();
    }
    lab.start(&lab.plan(&source)).unwrap();
    lab.wait();
    lab.start(&lab.plan(&lab.source("engano.txt", MARK)))
        .unwrap();
    lab.wait();
    lab.enter("rui", &phrase("rui"));
    let mistaken = lab.evidence().remove(0).session_id;
    lab.run(Command::VoidImport(app_services::VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id: mistaken,
        reason: "Engano".to_owned(),
    }))
    .unwrap();

    let (clear, path) = lab.export(true);
    lab.wait();
    assert_eq!(lab.last_event().0, "PACKAGE_EXPORTED");
    assert_eq!(clear.code, None);
    let content = fs::read(&path).unwrap();
    assert!(contains(&content, b"dentro do pacote"));
    assert!(!contains(&content, MARK) && !contains(&content, sha256(MARK).as_bytes()));
    let extracted = lab.folder.join("extraido");
    fs::create_dir(&extracted).unwrap();
    let options = Options {
        code: None,
        checkpoint: None,
        extract_to: Some(&extracted),
    };
    let verified = verify(&*content, &options).unwrap();
    assert_eq!((verified.objects, verified.excluded), (3, 1));
    assert!(verified.withheld > 0 && !verified.sealed);
    // É o que quem exportou diz a quem recebe, por outra via.
    assert_eq!(verified.manifest_sha256, clear.sha256);
    let mut found: Vec<_> = files(&extracted)
        .iter()
        .map(|path| fs::read(path).unwrap())
        .collect();
    found.retain(|content| originals.iter().any(|(_, original)| content == original));
    assert_eq!(found.len(), 3);

    let (sealed, path) = lab.export(false);
    lab.wait();
    assert_eq!(lab.last_event().0, "PACKAGE_EXPORTED");
    let content = fs::read(&path).unwrap();
    for text in [&b"dentro do pacote"[..], b"manifest.json", b"VERIFY.txt"] {
        assert!(!contains(&content, text));
    }
    let code = sealed.code.unwrap();
    let with = |code| Options {
        code,
        checkpoint: None,
        extract_to: None,
    };
    let again = verify(&*content, &with(Some(code.expose()))).unwrap();
    assert!(again.sealed && again.objects == 3);
    assert_eq!(again.public_key, verified.public_key);
    assert!(matches!(
        verify(&*content, &with(None)),
        Err(Refusal::CodeNeeded)
    ));
    let wrong = "0000 0000 0000 0000 0000 0000 0000 0000";
    assert!(verify(&*content, &with(Some(wrong))).is_err());
    // O código não ficou em lado nenhum.
    let kept = files(&lab.folder.join("data"));
    let mut kept = kept.iter().filter_map(|path| fs::read(path).ok());
    assert!(!kept.any(|content| contains(&content, code.expose().as_bytes())));
}

/// EXPORT-001: um objeto que já não é o que se selou não sai, e a custódia diz qual foi.
#[test]
fn a_package_with_an_altered_object_never_leaves() {
    let lab = Lab::new();
    lab.start(&lab.plan(&lab.source("nota.txt", b"conteudo")))
        .unwrap();
    lab.wait();
    let item = lab.evidence().remove(0).items.remove(0);
    let object = lab.object(&item.evidence.unwrap().object_id);
    let mut content = fs::read(&object).unwrap();
    *content.last_mut().unwrap() ^= 1;
    fs::write(&object, content).unwrap();
    let (_, path) = lab.export(true);
    lab.wait();
    assert!(!path.exists());
    let failed = (
        "PACKAGE_EXPORT_FAILED".to_owned(),
        Some("ALTERED".to_owned()),
    );
    assert_eq!(lab.last_event(), failed);
}

/// Um pacote a meio tem evidência em claro: seja como for que se pare, não fica lá.
#[test]
fn a_package_that_stops_leaves_no_file() {
    let lab = Lab::new();
    let failed = |reason: &str| ("PACKAGE_EXPORT_FAILED".to_owned(), Some(reason.to_owned()));
    let package = lab.exporting_a_large_file();
    lab.run(Command::CancelExport(lab.input())).unwrap();
    lab.wait();
    assert!(!package.exists());
    assert_eq!(lab.last_event(), failed("CANCELLED"));

    let package = lab.exporting_a_large_file();
    let pid = lab.app.broker().pid().unwrap().to_string();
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
    lab.wait();
    wait_until("another broker", || {
        lab.app.broker().state() == app_services::BrokerState::Active
    });
    assert!(!package.exists());
    lab.enter("rui", &phrase("rui"));
    assert_eq!(lab.last_event(), failed("INTERRUPTED"));

    // Fechar a aplicação a meio.
    let package = lab.exporting_a_large_file();
    let lab = lab.reopened_after(|_| assert!(!package.exists()));
    lab.enter("rui", &phrase("rui"));
    assert_eq!(lab.last_event(), failed("INTERRUPTED"));
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// KEY-002: outra instalação, com outro keystore e outras contas, só com a pasta dos casos e o papel.
#[test]
fn a_case_and_its_evidence_are_recovered_on_another_machine() {
    let old = Lab::new();
    let content = vec![42; 3 * 1024 * 1024];
    let file = old.source("grande.bin", &content);
    old.start(&old.plan(&file)).unwrap();
    old.wait();
    let before = old.custody().total;
    let outside = tempfile::tempdir().unwrap();
    let old = old.reopened_after(|closed| {
        copy_folder(&closed.case_folder(), outside.path());
    });

    let mut new = Lab::new().reopened_after(|closed| {
        let folder = closed.folder.join("data/cases").join(&old.case_id);
        copy_folder(outside.path(), &folder);
    });
    let own_code = std::mem::take(&mut new.recovery_code);
    new.case_id.clone_from(&old.case_id);
    let Reply::Users(users) = new.app.dispatch(Command::ListUsers).unwrap() else {
        panic!("no users");
    };
    let eva = users.into_iter().find(|user| user.username == "eva");
    let eva = eva.unwrap().id;
    new.enter("rui", &phrase("rui"));
    let recover = |code: &str| {
        new.run(Command::RecoverCaseAccess(RecoverCaseInput {
            case_id: new.case_id.clone(),
            code: code.to_owned().into(),
            second_member_id: eva.clone(),
        }))
    };
    // O da instalação nova também é um código verdadeiro, mas não o deste caso.
    assert_eq!(recover(&own_code), Err(CommandErrorCode::RecoveryCodeWrong));
    // Como se copia à mão.
    assert_eq!(
        recover(&old.recovery_code.to_uppercase().replace('-', " ")),
        Ok(())
    );

    for username in ["rui", "eva"] {
        new.enter(username, &phrase(username));
        assert_eq!(new.settle(), Some(0));
    }
    let [import] = &new.evidence()[..] else {
        panic!("one import expected");
    };
    let evidence = import.items[0].evidence.as_ref().unwrap();
    assert_eq!(evidence.sha256.as_deref(), Some(&*sha256(&content)));
    let custody = new.custody();
    assert_eq!((custody.total, custody.broken), (before + 1, None));
    assert_eq!(custody.anchoring.signed, SignedStanding::Consistent);
    new.verify(None);
    new.wait();
    let (verification, incidents) = new.last_verification();
    assert_eq!(verification.result, VerificationResult::Completed);
    assert_eq!(
        (verification.checked, verification.failed, incidents),
        (1, 0, 0)
    );

    // E o caso continua a receber evidência.
    let file = new.source("outra.txt", b"outra");
    new.start(&new.plan(&file)).unwrap();
    new.wait();
    assert_eq!(new.evidence()[0].status, ImportStatus::Completed);
}
