use protocol::{
    ExpectedObject, INGEST_FINISHED, INGEST_OBJECT_READY, INGEST_PROGRESS, ImportPlan,
    IngestFinished, IngestProgress, OBJECT_VERIFIED, ObjectReady, ObjectVerified, Sha256Hex,
    VerifyFailure,
};

use super::*;
use crate::command::{
    Activity, ActivityKind, CaseView, Coverage, IncidentView, VerificationResult, VerificationView,
};

pub(super) fn verify(case_id: &str, object_id: Option<Id>) -> Command {
    Command::VerifyEvidence(VerifyEvidenceInput {
        case_id: case_id.to_owned(),
        object_id: object_id.map(String::from),
    })
}

impl App {
    /// Um caso com três objetos selados e a importação acabada.
    pub(super) fn with_evidence() -> (Self, String, Vec<Id>) {
        Self::with_sealed(|app, id| app.import_folder(id, 3))
    }

    /// Um caso em que se selou tudo o que `import` pediu, pela ordem do plano.
    pub(super) fn with_sealed(
        import: impl FnOnce(&Self, &str) -> ImportPlan,
    ) -> (Self, String, Vec<Id>) {
        let (app, id) = Self::with_case();
        let plan = import(&app, &id);
        let seal = |item: &protocol::PlanItem| {
            let object_id = Id::random();
            let ready = ObjectReady {
                session_id: plan.session_id,
                plan_item_id: item.plan_item_id,
                object_id,
                sha256: Sha256Hex::from_digest(&[7; 32]),
                size_bytes: item.size_bytes,
            };
            app.event(INGEST_OBJECT_READY, &ready);
            object_id
        };
        let ImportPlan { items, .. } = &plan;
        let objects = items.iter().map(seal).collect();
        let session_id = plan.session_id;
        app.event(INGEST_FINISHED, &IngestFinished { session_id });
        (app, id, objects)
    }

    /// O que o broker recebeu na última verificação.
    pub(super) fn asked(&self) -> (Id, Vec<ExpectedObject>) {
        let broker = lock(&self.broker);
        let (request, list) = broker.verifies.last().unwrap();
        (request.verify_id, serde_json::from_str(list).unwrap())
    }

    pub(super) fn seen(&self, verify_id: Id, object_id: Id, failure: Option<VerifyFailure>) {
        let seen = ObjectVerified {
            verify_id,
            object_id,
            failure,
        };
        self.event(OBJECT_VERIFIED, &seen);
    }

    pub(super) fn end(&self, session_id: Id) {
        self.event(INGEST_FINISHED, &IngestFinished { session_id });
    }

    fn view(&self, case_id: &str) -> CaseView {
        match self.core.dispatch(Command::GetCase(case(case_id))) {
            Ok(Reply::Case(case)) => case,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn last(&self, case_id: &str) -> VerificationView {
        self.view(case_id).verifications.remove(0)
    }

    fn incidents(&self, case_id: &str) -> Vec<Option<IncidentView>> {
        let items = self.evidence(case_id).remove(0).items.into_iter();
        items.map(|item| item.evidence.unwrap().incident).collect()
    }
}

fn numbers(view: &VerificationView) -> (VerificationResult, [u32; 3]) {
    (view.result, [view.total, view.checked, view.failed])
}

/// Quem verifica não precisa de poder importar.
#[test]
fn any_member_verifies_the_whole_case_and_sees_the_result() {
    let (app, id, objects) = App::with_evidence();
    app.enter("ivo", PASSWORD);
    assert_eq!(app.view(&id).verifications, []);
    assert_eq!(app.code(verify(&id, None)), None);
    let running = |percent| {
        Some(Activity {
            kind: ActivityKind::Verification,
            percent,
        })
    };
    assert_eq!(app.core.status().activity, running(0));
    let (verify_id, expected) = app.asked();
    assert_eq!(expected.len(), 3);
    let sent = |object: &Id| expected.iter().any(|sent| sent.object_id == *object);
    assert!(objects.iter().all(sent));
    assert_eq!(expected[0].sha256, Sha256Hex::from_digest(&[7; 32]));

    assert!(app.view(&id).verifying);
    // Só uma coisa de cada vez no cofre.
    let busy = Some(CommandErrorCode::ImportRunning);
    assert_eq!(app.code(verify(&id, None)), busy);
    let progress = IngestProgress {
        session_id: verify_id,
        done_bytes: 1,
        total_bytes: 2,
    };
    app.event(INGEST_PROGRESS, &progress);
    assert_eq!(app.core.status().activity, running(50));
    for object in &objects {
        app.seen(verify_id, *object, None);
    }
    // Só está verificado quando acaba.
    assert_eq!(app.view(&id).verifications, []);
    app.end(verify_id);

    assert_eq!(app.core.status().activity, None);
    let view = app.view(&id);
    assert!(!view.verifying);
    assert_eq!(view.incidents, 0);
    let last = &view.verifications[0];
    assert_eq!(numbers(last), (VerificationResult::Completed, [3, 3, 0]));
    assert_eq!(last.path, None);
    assert!(last.verified_by.ends_with("(ivo)"), "{last:?}");
    assert_eq!(app.incidents(&id), [None, None, None]);
    assert_eq!(app.events(&id).last().unwrap().0, "VERIFICATION_PASSED");
}

#[test]
fn a_failure_is_an_incident_that_stays_visible() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(verify(&id, None)), None);
    let (verify_id, _) = app.asked();
    app.seen(verify_id, objects[0], None);
    app.seen(verify_id, objects[1], Some(VerifyFailure::Altered));
    // Já se vê antes do fim.
    assert_eq!(app.view(&id).incidents, 1);
    app.seen(verify_id, objects[2], Some(VerifyFailure::Missing));
    app.end(verify_id);

    let last = app.last(&id);
    assert_eq!(numbers(&last), (VerificationResult::Completed, [3, 3, 2]));
    // Primeiro os que têm problemas.
    let reasons = |app: &App| -> Vec<_> {
        let incidents = app.incidents(&id).into_iter();
        incidents
            .map(|incident| incident.map(|incident| incident.reason_code))
            .collect()
    };
    let expected = [Some("ALTERED".to_owned()), Some("MISSING".to_owned()), None];
    assert_eq!(reasons(&app), expected);
    let events = app.events(&id);
    let found: Vec<_> = events[events.len() - 3..].to_vec();
    let expected_events = [
        ("INTEGRITY_INCIDENT", Some("ALTERED".to_owned())),
        ("INTEGRITY_INCIDENT", Some("MISSING".to_owned())),
        ("VERIFICATION_FAILED", None),
    ];
    let expected_events = expected_events.map(|(name, text)| (name.to_owned(), text));
    assert_eq!(found, expected_events);

    // Só este objeto, e agora passa: o incidente continua.
    assert_eq!(app.code(verify(&id, Some(objects[1]))), None);
    let (again, expected_list) = app.asked();
    assert_eq!(expected_list.len(), 1);
    // Um resultado atrasado da outra não conta nesta.
    app.seen(verify_id, objects[1], Some(VerifyFailure::Altered));
    app.seen(again, objects[1], None);
    app.end(again);
    let last = app.last(&id);
    assert_eq!(numbers(&last), (VerificationResult::Completed, [1, 1, 0]));
    assert!(last.path.is_some());
    assert_eq!(app.view(&id).incidents, 2);
    assert_eq!(reasons(&app), expected);
}

/// Parar, ou perder o broker, nunca passa por ter verificado tudo.
#[test]
fn a_verification_cut_short_is_never_complete() {
    let (app, id, objects) = App::with_evidence();
    let cancel = || Command::CancelVerification(case(&id));
    // Sem nada a correr, não há nada a parar.
    assert_eq!(app.code(cancel()), None);
    assert_eq!(app.code(verify(&id, None)), None);
    let (verify_id, _) = app.asked();
    app.seen(verify_id, objects[0], Some(VerifyFailure::Unreadable));
    // Quem para não é quem começou, e não pode importar nem está a cancelar uma importação.
    app.enter("ivo", PASSWORD);
    assert_eq!(app.code(Command::CancelImport(case(&id))), None);
    assert!(lock(&app.broker).cancelled.is_empty());
    assert_eq!(app.code(cancel()), None);
    assert_eq!(lock(&app.broker).cancelled, [verify_id]);
    app.end(verify_id);
    let last = app.last(&id);
    assert_eq!(numbers(&last), (VerificationResult::Cancelled, [3, 1, 1]));
    assert!(last.verified_by.ends_with("(rui)"), "{last:?}");
    assert_eq!(app.events(&id).last().unwrap().0, "VERIFICATION_CANCELLED");
    assert_eq!(app.view(&id).incidents, 1);

    // Pedido tarde de mais: chegou a todos.
    assert_eq!(app.code(verify(&id, None)), None);
    let (verify_id, _) = app.asked();
    for object in &objects {
        app.seen(verify_id, *object, None);
    }
    assert_eq!(app.code(cancel()), None);
    app.end(verify_id);
    assert_eq!(app.last(&id).result, VerificationResult::Completed);

    // O broker acabou sem dizer nada, ou morreu, ou a aplicação fechou.
    for stop in [
        |app: &App| app.end(app.asked().0),
        |app: &App| assert!(app.core.broker_lost("morto")),
        |app: &App| app.core.close(),
    ] {
        app.enter("rui", PASSWORD);
        assert_eq!(app.code(verify(&id, None)), None);
        app.seen(app.asked().0, objects[0], None);
        stop(&app);
        assert_eq!(app.core.status().activity, None);
        app.enter("rui", PASSWORD);
        let last = app.last(&id);
        assert_eq!(numbers(&last), (VerificationResult::Interrupted, [3, 1, 0]));
        let events = app.events(&id);
        assert_eq!(events.last().unwrap().0, "VERIFICATION_INTERRUPTED");
    }
}

#[test]
fn a_closed_case_is_verified_and_an_outsider_verifies_nothing() {
    let (app, id, objects) = App::with_evidence();
    let other = app.create_case("ivo").id;
    let nothing = Some(CommandErrorCode::NothingToVerify);
    assert_eq!(app.code(verify(&other, None)), nothing);
    // Um objeto de outro caso, ou que não existe.
    assert_eq!(app.code(verify(&other, Some(objects[0]))), nothing);
    assert_eq!(app.code(verify(&id, Some(Id::random()))), nothing);
    app.enter("eva", PASSWORD);
    let absent = Some(CommandErrorCode::CaseNotFound);
    assert_eq!(app.code(verify(&id, None)), absent);
    assert!(lock(&app.broker).verifies.is_empty());

    app.enter("rui", PASSWORD);
    assert_eq!(app.code(verify(&id, None)), None);
    // Uma verificação não acrescenta evidência: o caso pode fechar-se entretanto.
    assert_eq!(app.close(&id), None);
    let (verify_id, _) = app.asked();
    for object in &objects {
        app.seen(verify_id, *object, None);
    }
    app.end(verify_id);
    assert_eq!(app.last(&id).result, VerificationResult::Completed);
    assert_eq!(app.code(verify(&id, None)), None);
    app.end(app.asked().0);
}

#[test]
fn a_verification_that_did_not_start_leaves_nothing_running() {
    let (app, id, _) = App::with_evidence();
    let replaced = lock(&app.broker).replaced;
    lock(&app.broker).failure = Some((OBJECT_VERIFY, RequestError::TimedOut));
    let refused = Some(CommandErrorCode::BrokerUnavailable);
    assert_eq!(app.code(verify(&id, None)), refused);
    // Pode ter começado: esse processo não pode continuar.
    assert_eq!(lock(&app.broker).replaced, replaced + 1);
    assert_eq!(app.core.status().activity, None);
    lock(&app.broker).failure = None;
    app.enter("rui", PASSWORD);
    assert_eq!(app.view(&id).verifications, []);
    assert_eq!(app.code(verify(&id, None)), None);
}

/// Sem isto, a verificação limpa anterior passava por esta.
#[test]
fn a_verification_that_cannot_be_recorded_is_never_silent() {
    let (app, id, objects) = App::with_evidence();
    let check = |failures: &[(Id, VerifyFailure)]| {
        assert_eq!(app.code(verify(&id, None)), None);
        let (verify_id, _) = app.asked();
        for object in &objects[failures.len()..] {
            app.seen(verify_id, *object, None);
        }
        for (object, failure) in failures {
            app.seen(verify_id, *object, Some(*failure));
        }
        app.end(verify_id);
        app.view(&id)
    };
    let clean = check(&[]);
    assert_eq!((clean.unrecorded, clean.verifications.len()), (None, 1));

    // O caso recusa um objeto que não conhece, como recusaria tudo com o disco cheio.
    let stranger = (Id::random(), VerifyFailure::Altered);
    let known = (objects[0], VerifyFailure::Missing);
    let failed = check(&[stranger, known]);
    assert_eq!(app.core.status().activity, None);
    assert_eq!(failed.unrecorded, Some(2));
    // Não há um fim que diga quantos sem dizer quais.
    assert_eq!(failed.verifications, clean.verifications);

    // Verificar só um objeto não apaga o aviso; todo o caso, sim.
    assert_eq!(app.code(verify(&id, Some(objects[1]))), None);
    let (verify_id, _) = app.asked();
    lock(&app.broker).verifies.clear();
    app.seen(verify_id, objects[1], None);
    app.end(verify_id);
    assert_eq!(app.view(&id).unrecorded, Some(2));
    let again = check(&[known]);
    assert_eq!((again.unrecorded, again.incidents), (None, 1));
}

/// Um disco que voltou a ter espaço: o que faltava registar ainda entra.
#[test]
fn an_incident_is_recorded_as_soon_as_the_case_allows_it() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(verify(&id, None)), None);
    let (verify_id, _) = app.asked();
    let path = app.data().join("cases").join(&id).join("case.db");
    let key = lock(&app.broker).cases[0].database_key.clone();
    let other = rusqlite::Connection::open(path).unwrap();
    let refuse = "CREATE TRIGGER full BEFORE INSERT ON integrity_incident
        BEGIN SELECT RAISE(ABORT, 'full'); END;";
    other
        .execute_batch(&format!("PRAGMA key = \"x'{key}'\"; {refuse}"))
        .unwrap();
    app.seen(verify_id, objects[0], Some(VerifyFailure::Altered));
    assert_eq!(app.view(&id).incidents, 0);
    other.execute_batch("DROP TRIGGER full;").unwrap();
    for object in &objects[1..] {
        app.seen(verify_id, *object, None);
    }
    app.end(verify_id);
    let view = app.view(&id);
    assert_eq!((view.incidents, view.unrecorded), (1, None));
    assert_eq!(numbers(&view.verifications[0]).1, [3, 3, 1]);

    // A custódia diz o que se verificou, e que objeto falhou.
    let custody = custody(&id, None);
    let Ok(Reply::Custody(custody)) = app.core.dispatch(Command::ListCustody(custody)) else {
        panic!("no custody");
    };
    let [.., incident, end] = custody.events.as_slice() else {
        panic!("{custody:?}");
    };
    assert_eq!(incident.object_id, Some(String::from(objects[0])));
    assert_eq!((incident.coverage, &end.object_id), (None, &None));
    let whole = Coverage {
        checked: 3,
        total: 3,
        quarantined: 0,
    };
    assert_eq!(end.coverage, Some(whole));
}
