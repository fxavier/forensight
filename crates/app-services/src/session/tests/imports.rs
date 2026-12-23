use std::{num::NonZeroU64, path::Path};

use protocol::{
    Event, EventKind, ExecutionGrant, INGEST_FINISHED, INGEST_ITEM_FINISHED, INGEST_OBJECT_READY,
    ImportPlan, IngestFinished, ItemFinished, MessageType, ObjectReady, ProtocolVersion,
    ReasonCode, Sha256, Sha256Hex, Timestamp,
};
use serde::Serialize;

use super::*;
use crate::command::{ImportPlanView, ImportSource, ImportStatus, ImportView};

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
        let request = broker.ingests.last().unwrap();
        let plan = serde_json::from_str(&request.plan).unwrap();
        (request.grant.clone(), plan, request.plan.clone())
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
        self.core.status().importing
    }
}

fn ready(plan: &ImportPlan) -> ObjectReady {
    ObjectReady {
        session_id: plan.session_id,
        plan_item_id: plan.items[0].plan_item_id,
        object_id: Id::random(),
        sha256: Sha256Hex::from_digest(&[7; 32]),
        size_bytes: plan.items[0].size_bytes,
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
fn only_a_readable_ordinary_file_can_be_chosen() {
    let (app, id) = App::with_case();
    let unusable = Err(CommandErrorCode::SourceNotUsable);
    assert_eq!(app.select(app.folder.path()), unusable);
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
