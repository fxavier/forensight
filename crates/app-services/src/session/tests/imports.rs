use std::{num::NonZeroU64, path::Path};

use protocol::{
    Event, EventKind, ExecutionGrant, INGEST_FINISHED, INGEST_ITEM_FINISHED, INGEST_OBJECTS_READY,
    INGEST_PROGRESS, ImportPlan, IngestFinished, IngestProgress, ItemFinished, MessageType,
    ObjectReady, ObjectsReady, ProtocolVersion, ReasonCode, Sha256, Sha256Hex, Timestamp,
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
        areas: Vec::new(),
        temporary_password: false,
    })
}

pub(super) fn start(case_id: &str, plan_hash: &str) -> Command {
    Command::StartImport(StartImportInput {
        case_id: case_id.to_owned(),
        plan_hash: plan_hash.to_owned(),
    })
}

impl App {
    /// Com `rui` lá dentro, membro de um caso com `ivo`, operador.
    pub(super) fn with_case() -> (Self, String) {
        let app = Self::with_team();
        let id = app.create_case("ivo").id;
        (app, id)
    }

    fn source(&self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::write(&path, name).unwrap();
        path
    }

    pub(super) fn select(&self, path: &Path) -> Result<ImportSource, CommandErrorCode> {
        let command = Command::SelectImportSource(path.to_owned());
        match self.core.dispatch(command) {
            Ok(Reply::ImportSource(source)) => Ok(source),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    pub(super) fn prepare(
        &self,
        case_id: &str,
        source: &ImportSource,
        description: &str,
    ) -> ImportPlanView {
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

    pub(super) fn import(&self, case_id: &str) -> Option<CommandErrorCode> {
        self.code(start(case_id, &self.plan(case_id).plan_hash))
    }

    /// O que o broker recebeu para a última importação.
    pub(super) fn received(&self) -> (ExecutionGrant, ImportPlan, String) {
        let broker = lock(&self.broker);
        let (request, jcs) = broker.ingests.last().unwrap();
        let plan = serde_json::from_str(jcs).unwrap();
        (request.grant.clone(), plan, jcs.clone())
    }

    pub(super) fn event(&self, kind: &str, payload: &impl Serialize) {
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

    pub(super) fn evidence(&self, case_id: &str) -> Vec<ImportView> {
        let command = Command::ListEvidence(super::case(case_id));
        match self.core.dispatch(command).unwrap() {
            Reply::Evidence(imports) => imports,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn import_status(&self, case_id: &str) -> ImportStatus {
        self.evidence(case_id)[0].status
    }

    /// O broker diz que selou este objeto.
    pub(super) fn sealed(&self, object: &ObjectReady) {
        let objects = vec![object.clone()];
        self.event(INGEST_OBJECTS_READY, &ObjectsReady { objects });
    }

    fn importing(&self) -> bool {
        self.core.status().activity.is_some()
    }
}

fn ready(plan: &ImportPlan) -> ObjectReady {
    item_ready(plan, 0)
}

pub(super) fn item_ready(plan: &ImportPlan, item: usize) -> ObjectReady {
    ObjectReady {
        session_id: plan.session_id,
        plan_item_id: plan.items[item].plan_item_id,
        object_id: Id::random(),
        sha256: Sha256Hex::from_digest(&[7; 32]),
        size_bytes: plan.items[item].size_bytes,
    }
}

pub(super) fn item_failed(plan: &ImportPlan, item: usize, reason_code: ReasonCode) -> ItemFinished {
    ItemFinished {
        session_id: plan.session_id,
        plan_item_id: plan.items[item].plan_item_id,
        reason_code,
        quarantined_object_id: None,
    }
}

pub(super) const fn finished(plan: &ImportPlan) -> IngestFinished {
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
    app.sealed(&object);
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

/// IMP-002: anular marca a importação e mais nada; só o responsável o faz, e desfaz.
#[test]
fn a_mistaken_import_is_voided_and_restored() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    let session = String::from(plan.session_id);
    let running = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(void(&id, &session, "Engano")), running);
    app.sealed(&ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    let before = app.evidence(&id);
    let events = app.events(&id).len();

    let refused = Some(CommandErrorCode::InvalidReason);
    assert_eq!(app.code(void(&id, &session, "  ")), refused);
    let unknown = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(void(&id, "outra", "Engano")), unknown);
    assert_eq!(app.code(restore_import(&id, &session)), unknown);
    assert_eq!(app.events(&id).len(), events);

    // Descoberto depois de fechar o caso.
    let closed = app.core.dispatch(Command::CloseCase(super::case(&id)));
    closed.unwrap();
    assert_eq!(app.code(void(&id, &session, " Pasta errada ")), None);
    let mut after = app.evidence(&id);
    let mark = after[0].voided.take().unwrap();
    assert_eq!(mark.reason, "Pasta errada");
    assert!(mark.by.contains("(rui)"), "{}", mark.by);
    // Os totais dos ficheiros não se dizem de uma importação anulada.
    assert_eq!(after[0].files, None);
    after[0].files.clone_from(&before[0].files);
    assert_eq!(after[0].documents, None);
    after[0].documents.clone_from(&before[0].documents);
    assert_eq!(after, before);

    // Quem importou vê a marca, mas não a tira.
    app.enter("ivo", PASSWORD);
    let forbidden = Some(CommandErrorCode::Forbidden);
    assert_eq!(app.code(restore_import(&id, &session)), forbidden);
    assert_eq!(app.code(void(&id, &session, "x")), forbidden);
    assert!(app.evidence(&id)[0].voided.is_some());

    app.enter("rui", PASSWORD);
    assert_eq!(app.code(restore_import(&id, &session)), None);
    assert_eq!(app.evidence(&id), before);
    let events = app.events(&id);
    let expected = [
        ("IMPORT_VOIDED", "Telemóvel: Pasta errada"),
        ("IMPORT_RESTORED", "Telemóvel"),
    ];
    assert_eq!(
        events[events.len() - 2..],
        expected.map(|(name, text)| (name.to_owned(), Some(text.to_owned())))
    );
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
    app.sealed(&ready(&plan));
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
    app.sealed(&ready(&stranger));
    app.event(INGEST_FINISHED, &finished(&stranger));
    assert!(app.importing());

    app.core.broker_lost("morto");
    assert!(!app.importing());
    // Já não há quem os confirme: o resultado tardio fica para o journal.
    app.sealed(&ready(&plan));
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
    app.sealed(&unknown);
    app.event(INGEST_FINISHED, &finished(&plan));
    assert!(lock(&app.broker).committed.is_empty());
    assert_eq!(app.import_status(&id), ImportStatus::Failed);
}

impl App {
    /// Uma pasta com `count` ficheiros, já a ser importada.
    pub(super) fn import_folder(&self, case_id: &str, count: usize) -> ImportPlan {
        self.import_names(case_id, (0..count).map(|index| format!("{index:0100}")))
    }

    pub(super) fn import_names(
        &self,
        case_id: &str,
        names: impl Iterator<Item = String>,
    ) -> ImportPlan {
        let folder = self.folder.path().join("origem");
        fs::create_dir(&folder).unwrap();
        for name in names {
            fs::write(folder.join(name), "x").unwrap();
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
        app.sealed(&item_ready(&sent, item));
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

/// Um lote fica todo no caso, com um evento por objeto, ou não fica nenhum, e só o que ficou se confirma ao cofre.
#[test]
fn a_batch_is_recorded_whole_or_not_at_all() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 5);
    let mut objects: Vec<_> = (0..3).map(|item| item_ready(&plan, item)).collect();
    let before = app.events(&id).len();
    // Um deles já não se pode registar: nem os outros.
    objects[1].plan_item_id = Id::random();
    let batch = |objects: &[ObjectReady]| ObjectsReady {
        objects: objects.to_vec(),
    };
    app.event(INGEST_OBJECTS_READY, &batch(&objects));
    assert_eq!(app.evidence(&id)[0].acquired, 0);
    assert_eq!(app.events(&id).len(), before);
    assert!(lock(&app.broker).committed.is_empty());

    objects[1].plan_item_id = plan.items[1].plan_item_id;
    // O que é de outra sessão fica de fora.
    let mut sent = objects.clone();
    sent.push(ObjectReady {
        session_id: Id::random(),
        ..item_ready(&plan, 3)
    });
    app.event(INGEST_OBJECTS_READY, &batch(&sent));
    let ids: Vec<_> = objects.iter().map(|object| object.object_id).collect();
    assert_eq!(lock(&app.broker).committed, ids);
    assert_eq!(app.evidence(&id)[0].acquired, 3);
    let events = app.events(&id);
    assert_eq!(events.len(), before + 3);
    let sealed = events
        .iter()
        .filter(|(action, _)| action == "EVIDENCE_SEALED");
    assert_eq!(sealed.count(), 3);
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
        app.sealed(&item_ready(&plan, item));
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
    app.sealed(&ready(&plan));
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
    app.sealed(&ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.import_status(&id), ImportStatus::Completed);

    // Tentou-se tudo: não ficou nada por fazer por causa do cancelamento.
    let plan = app.import_folder(&id, 2);
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), None);
    app.sealed(&ready(&plan));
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

impl App {
    /// O que o cofre ainda tem no journal deste item.
    fn leave(&self, plan: &ImportPlan, item: usize, complete: bool) -> Id {
        let object_id = Id::random();
        lock(&self.broker).pending.push(PendingObject {
            session_id: plan.session_id,
            plan_item_id: plan.items[item].plan_item_id,
            object_id,
            complete,
        });
        object_id
    }

    /// Abre o caso e diz o que ficou por apurar.
    fn unresolved(&self, case_id: &str) -> Option<u32> {
        match self.core.dispatch(Command::GetCase(super::case(case_id))) {
            Ok(Reply::Case(case)) => case.unresolved,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn actions_of(&self, case_id: &str) -> Vec<String> {
        let events = self.custody_page(case_id, None).events.into_iter();
        events.filter_map(|event| event.action).collect()
    }
}

/// SEAL-001: a aplicação foi morta a meio. Cada objeto acaba como o cofre o tem, e a importação
/// nunca como completa.
#[test]
fn opening_a_case_settles_what_an_interruption_left() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 5);
    // Registado, sem que o cofre o tenha sabido.
    let sealed = ready(&plan);
    lock(&app.broker).failure = Some((OBJECT_COMMIT, RequestError::Unavailable));
    app.sealed(&sealed);
    lock(&app.broker).failure = None;
    lock(&app.broker).pending.push(PendingObject {
        session_id: plan.session_id,
        plan_item_id: sealed.plan_item_id,
        object_id: sealed.object_id,
        complete: true,
    });
    let cut = app.leave(&plan, 1, false);
    let whole = app.leave(&plan, 2, true);
    let changed = app.leave(&plan, 3, true);

    // Só é interrompida: a aplicação morta não chegou a dizê-lo.
    let app = app.restart();
    app.enter("ivo", PASSWORD);
    assert_eq!(app.unresolved(&id), Some(0));
    assert!(app.importing());
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);
    let request = lock(&app.broker).resumed.pop().unwrap();
    assert_eq!(request.object_ids, [whole, changed]);
    assert_eq!(lock(&app.broker).committed, [sealed.object_id, cut]);
    // Não é uma importação que se possa parar, e o caso espera por ela.
    let cancel = Command::CancelImport(super::case(&id));
    assert_eq!(app.code(cancel), Some(CommandErrorCode::ImportRunning));

    let result = ObjectReady {
        object_id: whole,
        ..item_ready(&plan, 2)
    };
    app.sealed(&result);
    let quarantined = ItemFinished {
        quarantined_object_id: Some(changed),
        ..item_failed(&plan, 3, ReasonCode::IntegrityCheckFailed)
    };
    app.event(INGEST_ITEM_FINISHED, &quarantined);
    let resume_id = request.resume_id;
    let end = IngestFinished {
        session_id: resume_id,
    };
    app.event(INGEST_FINISHED, &end);
    assert!(!app.importing());

    let import = app.evidence(&id).remove(0);
    assert_eq!(import.status, ImportStatus::Partial);
    let results: Vec<_> = import
        .items
        .iter()
        .map(|item| (&*item.outcome, item.reason_code.as_deref()))
        .collect();
    let expected = [
        ("FAILED", Some("INTERRUPTED")),
        ("FAILED", Some("INTEGRITY_CHECK_FAILED")),
        ("NOT_ATTEMPTED", None),
        ("ACQUIRED", None),
        ("ACQUIRED", None),
    ];
    assert_eq!(results, expected);
    assert!(import.items[1].evidence.as_ref().unwrap().quarantined);
    let settled = app.actions_of(&id);
    assert_eq!(
        settled[4..],
        [
            "IMPORT_ITEM_FAILED",
            "IMPORT_INTERRUPTED",
            "EVIDENCE_SEALED",
            "IMPORT_ITEM_FAILED",
            "IMPORT_RECONCILED"
        ]
    );
    // Converge: abrir outra vez não muda nada.
    assert_eq!(app.unresolved(&id), Some(0));
    assert_eq!(app.actions_of(&id), settled);
    assert!(lock(&app.broker).resumed.is_empty());
}

/// O disco falhou ao acabar de selar, mas o objeto estava inteiro.
#[test]
fn an_object_that_the_disk_kept_after_all_is_not_lost() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 2);
    app.event(
        INGEST_ITEM_FINISHED,
        &item_failed(&plan, 0, ReasonCode::StorageUnavailable),
    );
    app.event(
        INGEST_ITEM_FINISHED,
        &item_failed(&plan, 1, ReasonCode::StorageFull),
    );
    let object_id = app.leave(&plan, 0, true);
    let cut = app.leave(&plan, 1, false);
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.import_status(&id), ImportStatus::Failed);
    assert_eq!(app.unresolved(&id), Some(0));
    let resumed = lock(&app.broker).resumed.pop().unwrap();
    assert_eq!(resumed.object_ids, [object_id]);
    assert_eq!(lock(&app.broker).committed, [cut]);
    let result = ObjectReady {
        object_id,
        ..ready(&plan)
    };
    app.sealed(&result);
    app.event(
        INGEST_FINISHED,
        &IngestFinished {
            session_id: resumed.resume_id,
        },
    );
    let import = app.evidence(&id).remove(0);
    assert_eq!(import.status, ImportStatus::Partial);
    assert_eq!((import.acquired, import.failed), (1, 1));
}

/// O que não se consegue apurar diz-se, não se apaga e não se tenta sem fim.
#[test]
fn what_cannot_be_settled_is_shown_and_kept() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 2);
    let stranger = ImportPlan {
        session_id: Id::random(),
        ..plan.clone()
    };
    app.leave(&stranger, 0, true);
    app.leave(&plan, 1, true);
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert_eq!(app.unresolved(&id), Some(1));
    let request = lock(&app.broker).resumed.pop().unwrap();
    // O broker não o conseguiu ler: não diz nada dele.
    app.event(
        INGEST_FINISHED,
        &IngestFinished {
            session_id: request.resume_id,
        },
    );
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);
    assert_eq!(app.unresolved(&id), Some(2));
    assert!(lock(&app.broker).resumed.is_empty());
    assert!(!app.importing());
    assert!(lock(&app.broker).committed.is_empty());
    // Com outro broker, tenta-se de novo.
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert_eq!(app.unresolved(&id), Some(1));
    assert_eq!(lock(&app.broker).resumed.len(), 1);
    // Se este morrer a meio, a importação continua por apurar.
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert_eq!(app.import_status(&id), ImportStatus::Interrupted);

    // Sem resposta do cofre, o caso abre-se e diz-se que não se sabe.
    lock(&app.broker).failure = Some((JOURNAL_PENDING, RequestError::TimedOut));
    assert_eq!(app.unresolved(&id), None);
}

/// Morrer entre registar o resultado e fechar o journal não deixa um aviso para sempre.
#[test]
fn a_settlement_cut_short_is_finished_the_next_time() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 2);
    app.leave(&plan, 0, false);
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    lock(&app.broker).failure = Some((OBJECT_COMMIT, RequestError::Unavailable));
    app.unresolved(&id);
    assert_eq!(lock(&app.broker).pending.len(), 1);
    lock(&app.broker).failure = None;
    let settled = app.actions_of(&id);
    assert_eq!(app.unresolved(&id), Some(0));
    assert!(lock(&app.broker).pending.is_empty());
    assert_eq!(app.actions_of(&id), settled);

    // Um objeto completo de um item que já tem outro resultado não se fecha: mostra-se.
    app.leave(&plan, 0, true);
    assert_eq!(app.unresolved(&id), Some(1));
    assert_eq!(lock(&app.broker).pending.len(), 1);
}

/// Com outro trabalho a correr não se pergunta ao cofre, e diz-se que não se sabe.
#[test]
fn nothing_is_said_to_be_settled_without_looking() {
    let (app, id) = App::with_case();
    let other = app.create_case("ivo").id;
    let plan = app.import_folder(&id, 1);
    assert_eq!((app.unresolved(&id), app.unresolved(&other)), (None, None));
    app.leave(&plan, 0, true);
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    // Sem resposta, o broker pode ter começado: é trocado.
    let replaced = lock(&app.broker).replaced;
    lock(&app.broker).failure = Some((JOURNAL_RESUME, RequestError::TimedOut));
    assert_eq!(app.unresolved(&id), None);
    assert_eq!(lock(&app.broker).replaced, replaced + 1);
    assert!(!app.importing());
}

/// Mais do que cabe numa resposta.
#[test]
fn a_long_journal_is_settled_in_parts() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 7);
    for item in 0..7 {
        app.leave(&plan, item, false);
    }
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert_eq!(app.unresolved(&id), Some(0));
    assert_eq!(app.import_status(&id), ImportStatus::Failed);
    assert_eq!(lock(&app.broker).committed.len(), 7);
    assert!(!app.importing());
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

fn percent(app: &App) -> Option<u8> {
    app.core.status().activity.map(|activity| activity.percent)
}

#[test]
fn progress_is_a_percentage_of_the_running_import() {
    let (app, id) = App::with_case();
    assert_eq!(percent(&app), None);
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    let progress = |session_id, done_bytes, total_bytes| {
        let progress = IngestProgress {
            session_id,
            done_bytes,
            total_bytes,
        };
        app.event(INGEST_PROGRESS, &progress);
        percent(&app)
    };
    assert_eq!(percent(&app), Some(0));
    assert_eq!(progress(plan.session_id, 1, 3), Some(33));
    assert_eq!(progress(Id::random(), 1, 1), Some(33));
    assert_eq!(progress(plan.session_id, u64::MAX, 1), Some(100));
    assert_eq!(progress(plan.session_id, 0, 0), Some(0));
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(percent(&app), None);
}

#[test]
fn an_import_goes_on_with_the_session_locked() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let (_, plan, _) = app.received();
    app.core.dispatch(Command::Lock).unwrap();
    app.sealed(&ready(&plan));
    app.event(INGEST_FINISHED, &finished(&plan));
    app.enter("ivo", PASSWORD);
    let import = app.evidence(&id).remove(0);
    assert_eq!(import.status, ImportStatus::Completed);
    assert_eq!(import.operator, "Rui Tembe (rui)");
}
