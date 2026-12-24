use std::{num::NonZeroU64, path::Path};

use protocol::{
    Event, EventKind, ExecutionGrant, INGEST_FINISHED, INGEST_ITEM_FINISHED, INGEST_OBJECT_READY,
    INGEST_PROGRESS, ImportPlan, IngestFinished, IngestProgress, ItemFinished, MessageType,
    ObjectReady, ProtocolVersion, ReasonCode, Sha256, Sha256Hex, Timestamp,
};
use serde::Serialize;

use super::*;
use crate::command::{
    CustodyView, ImportItemView, ImportPlanView, ImportSource, ImportStatus, ImportView,
};

fn prepare(case_id: &str, selection_id: &str, description: &str) -> Command {
    Command::PrepareImport(PrepareImportInput {
        case_id: case_id.to_owned(),
        selection_id: selection_id.to_owned(),
        source_description: description.to_owned(),
        purpose: String::new(),
        authorization_reference: String::new(),
    })
}

fn start(case_id: &str, plan_hash: &str) -> Command {
    Command::StartImport(StartImportInput {
        case_id: case_id.to_owned(),
        plan_hash: plan_hash.to_owned(),
    })
}

impl App {
    /// Com `rui` lá dentro, membro de um caso com `ivo`, operador.
    fn with_case() -> (Self, String) {
        let app = Self::with_team();
        let id = app.create_case("ivo").id;
        (app, id)
    }

    fn source(&self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::write(&path, name).unwrap();
        path
    }

    fn select(&self, path: &Path) -> Result<ImportSource, CommandErrorCode> {
        let command = Command::SelectImportSource(path.to_owned());
        match self.core.dispatch(command) {
            Ok(Reply::ImportSource(source)) => Ok(source),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    fn prepare(&self, case_id: &str, source: &ImportSource, description: &str) -> ImportPlanView {
        let command = prepare(case_id, &source.selection_id, description);
        match self.core.dispatch(command).unwrap() {
            Reply::ImportPlan(plan) => plan,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn plan(&self, case_id: &str) -> ImportPlanView {
        let source = self.select(&self.source("a.db")).unwrap();
        self.prepare(case_id, &source, "Telemóvel")
    }

    fn import(&self, case_id: &str) -> Option<CommandErrorCode> {
        self.code(start(case_id, &self.plan(case_id).plan_hash))
    }

    /// O que o broker recebeu para a última importação.
    fn received(&self) -> (ExecutionGrant, ImportPlan, String) {
        let broker = lock(&self.broker);
        let (request, jcs) = broker.ingests.last().unwrap();
        let plan = serde_json::from_str(jcs).unwrap();
        (request.grant.clone(), plan, jcs.clone())
    }

    fn event(&self, kind: &str, payload: &impl Serialize) {
        self.core.ingest_event(Event {
            protocol_version: ProtocolVersion::current(),
            kind: EventKind::Event,
            message_type: MessageType::try_from(kind.to_owned()).unwrap(),
            correlation_id: Id::random(),
            sequence: NonZeroU64::MIN,
            occurred_at: Timestamp::now().unwrap(),
            payload: to_payload(payload).unwrap(),
        });
    }

    fn evidence(&self, case_id: &str) -> Vec<ImportView> {
        let command = Command::ListEvidence(super::case(case_id));
        match self.core.dispatch(command).unwrap() {
            Reply::Evidence(imports) => imports,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn import_status(&self, case_id: &str) -> ImportStatus {
        self.evidence(case_id)[0].status
    }

    fn importing(&self) -> bool {
        self.core.status().importing.is_some()
    }
}

fn ready(plan: &ImportPlan) -> ObjectReady {
    item_ready(plan, 0)
}

fn item_ready(plan: &ImportPlan, item: usize) -> ObjectReady {
    ObjectReady {
        session_id: plan.session_id,
        plan_item_id: plan.items[item].plan_item_id,
        object_id: Id::random(),
        sha256: Sha256Hex::from_digest(&[7; 32]),
        size_bytes: plan.items[item].size_bytes,
    }
}

fn item_failed(plan: &ImportPlan, item: usize, reason_code: ReasonCode) -> ItemFinished {
    ItemFinished {
        session_id: plan.session_id,
        plan_item_id: plan.items[item].plan_item_id,
        reason_code,
        quarantined_object_id: None,
    }
}

const fn finished(plan: &ImportPlan) -> IngestFinished {
    IngestFinished {
        session_id: plan.session_id,
    }
}

#[test]
fn a_confirmed_plan_becomes_a_grant_and_then_evidence() {
    let (app, id) = App::with_case();
    let source = app.select(&app.source("a.db")).unwrap();
    assert_eq!((source.name.as_str(), source.size_bytes), ("a.db", 4));
    let plan = app.prepare(&id, &source, " Telemóvel ");
    assert_eq!(plan.source_description, "Telemóvel");
    assert_eq!(app.code(start(&id, &plan.plan_hash)), None);
    assert!(app.importing());
    assert_eq!(app.import_status(&id), ImportStatus::Running);

    let (grant, sent, jcs) = app.received();
    assert_eq!(grant.plan_hash.as_str(), plan.plan_hash);
    assert_eq!(Sha256::of(jcs.as_bytes()), grant.plan_hash);
    assert_eq!(sent.items[0].path, plan.path);
    let grant = serde_json::to_value(grant).unwrap();
    assert_eq!(grant["expiresAt"], "2027-01-15T08:05:00Z");

    let object = ready(&sent);
    app.event(INGEST_OBJECT_READY, &object);
    assert_eq!(lock(&app.broker).committed, [object.object_id]);
    app.event(INGEST_FINISHED, &finished(&sent));
    assert!(!app.importing());
    let imports = app.evidence(&id);
    assert_eq!(imports[0].status, ImportStatus::Completed);
    let evidence = imports[0].items[0].evidence.as_ref().unwrap();
    assert_eq!(evidence.sha256.as_deref(), Some(&*"07".repeat(32)));

    let events: Vec<_> = app.events(&id).into_iter().skip(1).collect();
    let expected = [
        ("IMPORT_CONFIRMED", Some("Telemóvel".to_owned())),
        ("IMPORT_STARTED", None),
        ("EVIDENCE_SEALED", Some("07".repeat(32))),
        ("IMPORT_FINISHED", None),
    ];
    assert_eq!(events, expected.map(|(name, text)| (name.to_owned(), text)));
}

/// A confirmação de quem importa nunca é registada como a aprovação de outra pessoa.
#[test]
fn a_confirmation_is_never_recorded_as_an_approval() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let key = lock(&app.broker).cases[0].database_key.clone();
    let path = app.data().join("cases").join(&id).join("case.db");
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute_batch(&format!("PRAGMA key = \"x'{key}'\";"))
        .unwrap();
    let read = |sql: &str| connection.query_row(sql, [], |row| row.get::<_, String>(0));
    assert_eq!(
        read("SELECT kind FROM plan_clearance").unwrap(),
        "CONFIRMED"
    );
    let event = "SELECT payload_jcs FROM custody_event WHERE payload_jcs LIKE '%IMPORT_CONFIRMED%'";
    let event = read(event).unwrap();
    assert!(event.contains(r#""clearance":"CONFIRMED""#), "{event}");
    assert!(event.contains(r#""thirdPartyApproval":false"#), "{event}");
}

#[test]
fn only_the_plan_on_the_screen_can_be_confirmed() {
    let changed = Some(CommandErrorCode::PlanChanged);
    let (app, id) = App::with_case();
    let other = app.create_case("ivo").id;
    let source = app.select(&app.source("a.db")).unwrap();
    let first = app.prepare(&id, &source, "Telemóvel");
    let second = app.prepare(&id, &source, "Outro telemóvel");
    assert_ne!(first.plan_hash, second.plan_hash);
    // O plano mudou, é de outro caso, ou o hash é inventado.
    assert_eq!(app.code(start(&id, &first.plan_hash)), changed);
    assert_eq!(app.code(start(&other, &second.plan_hash)), changed);
    assert_eq!(app.code(start(&id, "")), changed);
    // Escolher outro ficheiro deita fora o plano, e a escolha anterior.
    app.select(&app.source("b.db")).unwrap();
    assert_eq!(app.code(start(&id, &second.plan_hash)), changed);
    assert_eq!(app.code(prepare(&id, &source.selection_id, "x")), changed);
    // O plano e a escolha são de quem os fez.
    let source = app.select(&app.source("c.db")).unwrap();
    let plan = app.prepare(&id, &source, "x");
    app.enter("ivo", PASSWORD);
    assert_eq!(app.code(start(&id, &plan.plan_hash)), changed);
    assert_eq!(app.code(prepare(&id, &source.selection_id, "x")), changed);

    assert!(lock(&app.broker).ingests.is_empty());
    assert!(app.evidence(&id).is_empty());
    assert_eq!(app.events(&id).len(), 1);
}

#[test]
fn a_plan_is_used_once_and_one_import_runs_at_a_time() {
    let (app, id) = App::with_case();
    let plan = app.plan(&id);
    assert_eq!(app.code(start(&id, &plan.plan_hash)), None);
    let running = Some(CommandErrorCode::ImportRunning);
    assert_eq!(app.code(start(&id, &plan.plan_hash)), running);
    assert_eq!(app.import(&id), running);
    app.event(INGEST_FINISHED, &finished(&app.received().1));
    let changed = Some(CommandErrorCode::PlanChanged);
    assert_eq!(app.code(start(&id, &plan.plan_hash)), changed);
    assert_eq!(app.import(&id), None);
    assert_eq!(app.evidence(&id).len(), 2);
}

#[test]
fn only_a_source_with_ordinary_files_can_be_chosen() {
    let (app, id) = App::with_case();
    let unusable = Err(CommandErrorCode::SourceNotUsable);
    let empty = app.folder.path().join("vazia");
    fs::create_dir(&empty).unwrap();
    assert_eq!(app.select(&empty), unusable);
    assert_eq!(app.select(&app.folder.path().join("nada")), unusable);
    assert_eq!(app.select(Path::new("relativo")), unusable);
    #[cfg(unix)]
    {
        let link = app.folder.path().join("link");
        std::os::unix::fs::symlink(app.source("a.db"), &link).unwrap();
        assert_eq!(app.select(&link), unusable);
    }
    let source = app.select(&app.source("a.db")).unwrap();
    let missing = Some(CommandErrorCode::InvalidImportDetails);
    assert_eq!(app.code(prepare(&id, &source.selection_id, " ")), missing);
}

#[test]
fn a_closed_case_or_an_outsider_cannot_import() {
    let (app, id) = App::with_case();
    let plan = app.plan(&id);
    assert_eq!(app.close(&id), None);
    let refused = app.code(start(&id, &plan.plan_hash));
    assert_eq!(refused, Some(CommandErrorCode::CaseChanged));
    assert!(lock(&app.broker).ingests.is_empty());
    assert!(!app.importing());

    let source = app.source("a.db");
    app.enter("eva", PASSWORD);
    let source = app.select(&source).unwrap();
    let absent = Some(CommandErrorCode::CaseNotFound);
    assert_eq!(app.code(prepare(&id, &source.selection_id, "x")), absent);
    assert_eq!(app.code(Command::ListEvidence(super::case(&id))), absent);
}

/// Um caso fechado não pode receber evidência, nem ficar com um objeto por registar.
#[test]
fn a_case_is_not_closed_while_it_receives_evidence() {
    let (app, id) = App::with_case();
    let other = app.create_case("ivo").id;
    assert_eq!(app.import(&id), None);
    assert_eq!(app.close(&id), Some(CommandErrorCode::ImportRunning));
    assert_eq!(app.close(&other), None);
    let (_, plan, _) = app.received();
    app.event(INGEST_OBJECT_READY, &ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.close(&id), None);
    assert_eq!(app.events(&id).last().unwrap().0, "CASE_CLOSED");
}

#[test]
fn who_cannot_import_is_told_before_choosing_a_file() {
    let app = App::with_team();
    let check = || {
        let command = Command::SelectImportSource(PathBuf::new());
        app.core.check(&command).err().map(|error| error.code)
    };
    assert_eq!(check(), None);
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(check(), Some(CommandErrorCode::SessionLocked));
    app.enter("lia", PASSWORD);
    assert_eq!(check(), Some(CommandErrorCode::Forbidden));
}

/// Uma recusa é um fim; sem resposta não se sabe o que o broker fez.
#[test]
fn a_failed_start_is_recorded_for_what_it_is() {
    for (error, status) in [
        (
            RequestError::Refused(ErrorCode::GrantInvalid),
            ImportStatus::Failed,
        ),
        (RequestError::TimedOut, ImportStatus::Interrupted),
        (RequestError::Unavailable, ImportStatus::Interrupted),
    ] {
        let (app, id) = App::with_case();
        lock(&app.broker).failure = Some((INGEST_START, error));
        assert!(app.import(&id).is_some());
        assert!(!app.importing());
        // Sem resposta a tempo, pode estar a correr: esse processo não pode continuar.
        let replaced = u32::from(error == RequestError::TimedOut);
        assert_eq!(lock(&app.broker).replaced, replaced);
        lock(&app.broker).failure = None;
        app.enter("rui", PASSWORD);
        assert_eq!(app.import_status(&id), status);
        assert_eq!(app.import(&id), None, "another can start");
    }
}

#[test]
fn a_failed_item_is_never_shown_as_evidence() {
    for (reason_code, outcome, quarantined) in [
        (ReasonCode::SourceChanged, "FAILED", false),
        (ReasonCode::PermissionDenied, "PERMISSION_DENIED", false),
        (ReasonCode::SourceNotFound, "NOT_AVAILABLE", false),
        (ReasonCode::IntegrityCheckFailed, "FAILED", true),
    ] {
        let (app, id) = App::with_case();
        assert_eq!(app.import(&id), None);
        let (_, plan, _) = app.received();
        let failed = ItemFinished {
            session_id: plan.session_id,
            plan_item_id: plan.items[0].plan_item_id,
            reason_code,
            quarantined_object_id: quarantined.then(Id::random),
        };
        app.event(INGEST_ITEM_FINISHED, &failed);
        app.event(INGEST_FINISHED, &finished(&plan));
        let import = app.evidence(&id).remove(0);
        assert_eq!(import.status, ImportStatus::Failed);
        assert_eq!(import.items[0].outcome, outcome);
        let evidence = import.items[0].evidence.as_ref();
        assert_eq!(evidence.is_some(), quarantined);
        assert!(evidence.is_none_or(|found| found.quarantined && found.sha256.is_none()));
        let committed = lock(&app.broker).committed.len();
        assert_eq!(committed, usize::from(quarantined));
    }
}

#[test]
fn an_import_that_stops_halfway_is_interrupted_and_stays_so() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    // O que é de outra sessão não conta.
    let stranger = ImportPlan {
        session_id: Id::random(),
        ..plan.clone()
    };
    app.event(INGEST_OBJECT_READY, &ready(&stranger));
    app.event(INGEST_FINISHED, &finished(&stranger));
    assert!(app.importing());

    app.core.broker_lost("morto");
    assert!(!app.importing());
    // Já não há quem os confirme: o resultado tardio fica para o journal.
    app.event(INGEST_OBJECT_READY, &ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    app.enter("rui", PASSWORD);
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);
    assert!(app.evidence(&id)[0].items[0].evidence.is_none());
    assert!(lock(&app.broker).committed.is_empty());

    // Fechar a aplicação também a interrompe.
    assert_eq!(app.import(&id), None);
    app.core.close();
    let app = app.restart();
    app.enter("rui", PASSWORD);
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);
    assert_eq!(app.events(&id).last().unwrap().0, "IMPORT_INTERRUPTED");
    // Se for morta, nada fica escrito: mostra-se o mesmo.
    assert_eq!(app.import(&id), None);
    let app = app.restart();
    app.enter("rui", PASSWORD);
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);
}

/// Se o caso não aceitar o resultado, o journal fica aberto e a sessão não diz que correu bem.
#[test]
fn a_result_that_cannot_be_recorded_is_not_a_success() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    let unknown = ObjectReady {
        plan_item_id: Id::random(),
        ..ready(&plan)
    };
    app.event(INGEST_OBJECT_READY, &unknown);
    app.event(INGEST_FINISHED, &finished(&plan));
    assert!(lock(&app.broker).committed.is_empty());
    assert_eq!(app.import_status(&id), ImportStatus::Failed);
}

impl App {
    /// Uma pasta com `count` ficheiros, já a ser importada.
    fn import_folder(&self, case_id: &str, count: usize) -> ImportPlan {
        let folder = self.folder.path().join("origem");
        fs::create_dir(&folder).unwrap();
        for index in 0..count {
            fs::write(folder.join(format!("{index:0100}")), "x").unwrap();
        }
        let source = self.select(&folder).unwrap();
        let plan = self.prepare(case_id, &source, "Pasta");
        assert_eq!(self.code(start(case_id, &plan.plan_hash)), None);
        self.received().1
    }

    fn custody_page(&self, case_id: &str, before: Option<i64>) -> CustodyView {
        match self
            .core
            .dispatch(Command::ListCustody(super::custody(case_id, before)))
            .unwrap()
        {
            Reply::Custody(custody) => custody,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn items(&self, case_id: &str, session_id: &str, offset: u32) -> Vec<ImportItemView> {
        let command = Command::ListImportItems(ImportItemsInput {
            case_id: case_id.to_owned(),
            session_id: session_id.to_owned(),
            offset,
        });
        match self.core.dispatch(command).unwrap() {
            Reply::ImportItems(items) => items,
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// IMP-001: o que não se pode importar aparece no plano, e a importação acaba parcial.
#[cfg(unix)]
#[test]
fn what_a_folder_cannot_give_is_in_the_plan_and_makes_it_partial() {
    let (app, id) = App::with_case();
    let folder = app.folder.path().join("origem");
    fs::create_dir(&folder).unwrap();
    for name in ["a.db", "a.db-wal", "b"] {
        fs::write(folder.join(name), name).unwrap();
    }
    std::os::unix::fs::symlink(folder.join("b"), folder.join("link")).unwrap();
    let source = app.select(&folder).unwrap();
    assert_eq!((source.name.as_str(), source.files), ("origem", 3));
    let plan = app.prepare(&id, &source, "Pasta");
    assert_eq!((plan.files, plan.size_bytes), (3, 13));
    assert_eq!((plan.groups, plan.rejected), (1, 1));
    assert!(plan.rejected_items[0].path.ends_with("link"));
    assert_eq!(plan.rejected_items[0].reason_code, "SOURCE_NOT_A_FILE");
    assert_eq!(app.code(start(&id, &plan.plan_hash)), None);

    let (_, sent, _) = app.received();
    assert_eq!(sent.source_path, plan.path);
    assert_eq!(sent.items[3].rejected, Some(ReasonCode::SourceNotAFile));
    for item in 0..3 {
        app.event(INGEST_OBJECT_READY, &item_ready(&sent, item));
    }
    let link = item_failed(&sent, 3, ReasonCode::SourceNotAFile);
    app.event(INGEST_ITEM_FINISHED, &link);
    app.event(INGEST_FINISHED, &finished(&sent));
    let import = app.evidence(&id).remove(0);
    assert_eq!(import.status, ImportStatus::Partial);
    assert_eq!((import.total, import.acquired, import.failed), (4, 3, 1));
    // O problema vem primeiro.
    assert!(import.items[0].path.ends_with("link"));
}

/// Um plano maior do que uma mensagem, e uma lista maior do que uma página.
#[test]
fn a_large_folder_goes_in_parts_and_is_read_in_pages() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 1500);
    let parts = |fake: &FakeBroker| {
        let kinds = fake.requests.iter();
        kinds.filter(|kind| *kind == INGEST_PLAN_PART).count()
    };
    assert!(parts(&lock(&app.broker)) > 1);
    let (grant, _, jcs) = app.received();
    assert_eq!(Sha256::of(jcs.as_bytes()), grant.plan_hash);
    let last = item_failed(&plan, 1499, ReasonCode::SourceChanged);
    app.event(INGEST_ITEM_FINISHED, &last);

    let import = app.evidence(&id).remove(0);
    assert_eq!((import.total, import.items.len()), (1500, 50));
    assert!(import.items[0].path.ends_with("1499"));
    let mut paths: Vec<_> = import.items.into_iter().map(|item| item.path).collect();
    loop {
        let offset = u32::try_from(paths.len()).unwrap();
        let page = app.items(&id, &import.session_id, offset);
        if page.is_empty() {
            break;
        }
        paths.extend(page.into_iter().map(|item| item.path));
    }
    assert_eq!(paths.len(), 1500);
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(paths.len(), 1500, "each item once");

    for item in 0..120 {
        app.event(INGEST_OBJECT_READY, &item_ready(&plan, item));
    }
    // Criação, confirmação, início, uma falha e 120 selagens.
    let last = app.custody_page(&id, None);
    assert_eq!(
        (last.total, last.events.len(), last.earlier),
        (124, 100, true)
    );
    assert_eq!(last.events[99].seq, 124);
    let first = app.custody_page(&id, Some(last.events[0].seq));
    assert_eq!((first.events.len(), first.earlier), (24, false));
    assert_eq!((first.events[0].seq, first.events[23].seq), (1, 24));
}

#[test]
fn cancelling_keeps_what_is_sealed_and_says_who_asked() {
    let (app, id) = App::with_case();
    let other = app.create_case("ivo").id;
    let plan = app.import_folder(&id, 3);
    app.event(INGEST_OBJECT_READY, &ready(&plan));
    // De outro caso, não pára nada.
    let cancel = |id: &str| app.code(Command::CancelImport(super::case(id)));
    assert_eq!(cancel(&other), None);
    assert!(lock(&app.broker).cancelled.is_empty());

    // Quem pede pode não ser quem começou, e pedir outra vez não regista outra vez.
    app.enter("ivo", PASSWORD);
    assert_eq!(cancel(&id), None);
    assert_eq!(cancel(&id), None);
    assert_eq!(lock(&app.broker).cancelled, [plan.session_id; 2]);
    assert_eq!(app.import_status(&id), ImportStatus::Cancelling);
    assert!(app.importing());

    let second = item_failed(&plan, 1, ReasonCode::Cancelled);
    app.event(INGEST_ITEM_FINISHED, &second);
    app.event(INGEST_FINISHED, &finished(&plan));
    let import = app.evidence(&id).remove(0);
    assert_eq!(import.status, ImportStatus::Cancelled);
    let outcomes: Vec<_> = import.items.iter().map(|item| &*item.outcome).collect();
    assert_eq!(outcomes, ["CANCELLED", "NOT_ATTEMPTED", "ACQUIRED"]);
    assert_eq!(lock(&app.broker).committed.len(), 1);
    // Já acabou.
    assert_eq!(cancel(&id), None);

    let custody = app.custody_page(&id, None).events;
    let asked: Vec<_> = custody
        .iter()
        .filter(|event| event.action.as_deref() == Some("IMPORT_CANCEL_REQUESTED"))
        .map(|event| event.actor.as_deref().unwrap())
        .collect();
    assert!(
        matches!(asked[..], [actor] if actor.ends_with("(ivo)")),
        "{asked:?}"
    );
}

/// Um cancelamento que chegou tarde não esconde que está tudo selado, e um que não acabou não passa
/// por acabado.
#[test]
fn a_cancellation_never_hides_what_happened() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), None);
    let (_, plan, _) = app.received();
    app.event(INGEST_OBJECT_READY, &ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.import_status(&id), ImportStatus::Completed);

    // Tentou-se tudo: não ficou nada por fazer por causa do cancelamento.
    let plan = app.import_folder(&id, 2);
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), None);
    app.event(INGEST_OBJECT_READY, &ready(&plan));
    let failed = item_failed(&plan, 1, ReasonCode::PermissionDenied);
    app.event(INGEST_ITEM_FINISHED, &failed);
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.import_status(&id), ImportStatus::Partial);

    assert_eq!(app.import(&id), None);
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), None);
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);
}

/// Quem manda parar vê a importação parar, mesmo que o caso não aceite escritas.
#[test]
fn a_cancellation_that_cannot_be_recorded_still_stops_the_import() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 2);
    let now = lock(&app.clock.0).wall;
    // Uma data que não se escreve: o registo falha.
    lock(&app.clock.0).wall = now.replace_year(-1).unwrap();
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), Some(CommandErrorCode::InternalError));
    lock(&app.clock.0).wall = now;
    // O salto do relógio bloqueou a sessão.
    app.enter("rui", PASSWORD);
    assert_eq!(lock(&app.broker).cancelled, [plan.session_id]);
    // Pedir outra vez, já com o caso a aceitar escritas, deixa registado quem pediu.
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), None);
    assert_eq!(app.import_status(&id), ImportStatus::Cancelling);
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.import_status(&id), ImportStatus::Cancelled);
}

/// Percorrer uma pasta demora: entretanto pode ter entrado outra pessoa.
#[test]
fn a_choice_belongs_to_who_made_it() {
    let (app, _) = App::with_case();
    let source = scan::scan(&app.source("a.db")).unwrap();
    let mut work = lock(&app.core.work);
    let refused = app
        .core
        .select_import_source(&mut work, "outra".to_owned(), source);
    let refused = refused.err().map(|error| error.code);
    assert_eq!(refused, Some(CommandErrorCode::NotAuthenticated));
    assert!(work.selection.is_none());
}

#[test]
fn progress_is_a_percentage_of_the_running_import() {
    let (app, id) = App::with_case();
    assert_eq!(app.core.status().importing, None);
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    let progress = |session_id, done_bytes, total_bytes| {
        let progress = IngestProgress {
            session_id,
            done_bytes,
            total_bytes,
        };
        app.event(INGEST_PROGRESS, &progress);
        app.core.status().importing
    };
    assert_eq!(app.core.status().importing, Some(0));
    assert_eq!(progress(plan.session_id, 1, 3), Some(33));
    assert_eq!(progress(Id::random(), 1, 1), Some(33));
    assert_eq!(progress(plan.session_id, u64::MAX, 1), Some(100));
    assert_eq!(progress(plan.session_id, 0, 0), Some(0));
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.core.status().importing, None);
}

#[test]
fn an_import_goes_on_with_the_session_locked() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    app.core.dispatch(Command::Lock).unwrap();
    app.event(INGEST_OBJECT_READY, &ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    app.enter("ivo", PASSWORD);
    let import = app.evidence(&id).remove(0);
    assert_eq!(import.status, ImportStatus::Completed);
    assert_eq!(import.operator, "Rui Tembe (rui)");
}
