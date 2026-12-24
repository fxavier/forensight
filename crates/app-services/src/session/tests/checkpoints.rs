use protocol::{INGEST_FINISHED, IngestFinished};

use super::*;
use crate::command::{AnchoringView, ComparisonResult, CustodyComparison, SignedStanding};

fn anchor(case_id: &str, checkpoint_id: &str, location: &str) -> Command {
    Command::AnchorCheckpoint(AnchorCheckpointInput {
        case_id: case_id.to_owned(),
        checkpoint_id: checkpoint_id.to_owned(),
        location: location.to_owned(),
    })
}

fn create(case_id: &str) -> Command {
    Command::CreateCheckpoint(case(case_id))
}

fn save(case_id: &str, checkpoint_id: &str, folder: &Path) -> Command {
    let input = CheckpointInput {
        case_id: case_id.to_owned(),
        checkpoint_id: checkpoint_id.to_owned(),
    };
    Command::SaveCheckpoint(input, folder.to_owned())
}

impl App {
    fn anchoring(&self, case_id: &str) -> AnchoringView {
        self.custody(case_id).unwrap().anchoring
    }

    /// Onde está cada checkpoint, do mais avançado para o mais antigo.
    fn signed(&self, case_id: &str) -> Vec<i64> {
        let checkpoints = self.anchoring(case_id).checkpoints.into_iter();
        checkpoints.map(|item| item.seq).collect()
    }

    fn compare(&self, case_id: &str, file: &Path) -> Result<ComparisonResult, CommandErrorCode> {
        self.compared(case_id, file).map(|compared| compared.result)
    }

    fn compared(&self, case_id: &str, file: &Path) -> Result<CustodyComparison, CommandErrorCode> {
        let command = Command::VerifyCustody(case(case_id), file.to_owned());
        match self.core.dispatch(command) {
            Ok(Reply::CustodyComparison(comparison)) => Ok(comparison),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    fn save(&self, case_id: &str, checkpoint_id: &str, folder: &Path) -> PathBuf {
        match self.core.dispatch(save(case_id, checkpoint_id, folder)) {
            Ok(Reply::SavedCheckpoint(saved)) => folder.join(saved.file),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn case_file(&self, case_id: &str) -> PathBuf {
        self.data().join("cases").join(case_id).join("case.db")
    }
}

/// CUST-004.
#[test]
fn a_checkpoint_only_protects_after_someone_declares_where_it_is() {
    let (app, id) = App::with_case();
    let start = app.anchoring(&id);
    assert_eq!((start.unanchored, start.checkpoints), (1, vec![]));
    assert_eq!(start.since.as_deref(), Some("2027-01-15T08:00:00Z"));
    assert_eq!(start.signed, SignedStanding::Consistent);

    assert_eq!(app.code(create(&id)), None);
    // Assinar outra vez a mesma posição não acrescenta nada.
    assert_eq!(app.code(create(&id)), None);
    let signed = app.anchoring(&id);
    assert_eq!((signed.unanchored, signed.checkpoints.len()), (1, 1));
    let checkpoint = &signed.checkpoints[0];
    assert_eq!((checkpoint.seq, &checkpoint.anchor), (1, &None));

    let refused = app.code(anchor(&id, &checkpoint.id, " "));
    assert_eq!(refused, Some(CommandErrorCode::InvalidLocation));
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(anchor(&id, "x", "Cofre")), changed);

    app.advance(Duration::from_secs(60));
    assert_eq!(app.code(anchor(&id, &checkpoint.id, " Cofre 2 ")), None);
    assert_eq!(app.code(anchor(&id, &checkpoint.id, "Outro")), changed);
    let after = app.anchoring(&id);
    let declared = after.checkpoints[0].anchor.as_ref().unwrap();
    assert_eq!(declared.location, "Cofre 2");
    assert!(declared.by.ends_with("(rui)"), "{declared:?}");
    // A própria declaração é um evento, e esse ainda não está ancorado.
    assert_eq!(after.unanchored, 1);
    assert_eq!(after.since.as_deref(), Some("2027-01-15T08:01:00Z"));
    let last = app.custody(&id).unwrap().events.pop().unwrap();
    assert_eq!(last.action.as_deref(), Some("CHECKPOINT_ANCHORED"));
    assert_eq!(last.detail.as_deref(), Some("Cofre 2"));
}

#[test]
fn sealing_and_closing_sign_a_checkpoint_by_themselves() {
    let (app, id) = App::with_case();
    let plan = app.import_folder(&id, 1);
    let session_id = plan.session_id;
    assert!(app.signed(&id).is_empty());
    app.event(INGEST_FINISHED, &IngestFinished { session_id });
    let head = |app: &App| i64::from(app.custody(&id).unwrap().total);
    let finished = head(&app);
    assert_eq!(app.signed(&id), [finished]);

    // Uma interrompida só está selada depois de apurada, e isso acontece ao abrir o caso.
    assert_eq!(app.import(&id), None);
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert_eq!(app.signed(&id), [finished]);
    app.core.dispatch(Command::GetCase(case(&id))).unwrap();
    let reconciled = head(&app);
    assert_eq!(app.signed(&id), [reconciled, finished]);
    app.core.dispatch(Command::GetCase(case(&id))).unwrap();
    assert_eq!(app.signed(&id), [reconciled, finished]);

    app.core.dispatch(Command::CloseCase(case(&id))).unwrap();
    assert_eq!(app.signed(&id)[0], head(&app));
    app.core.dispatch(Command::ArchiveCase(case(&id))).unwrap();
    assert_eq!(app.signed(&id)[0], head(&app));
    let signed = app.signed(&id);
    app.core.dispatch(reopen(&id, "Nova prova")).unwrap();
    assert_eq!(app.signed(&id), signed);
}

#[test]
fn a_checkpoint_that_cannot_be_signed_never_stops_the_work() {
    let (app, id) = App::with_case();
    app.enter("rui", PASSWORD);
    let failure = (
        CHECKPOINT_SIGN,
        RequestError::Refused(ErrorCode::KeyUnavailable),
    );
    lock(&app.broker).failure = Some(failure);
    assert_eq!(app.code(Command::CloseCase(case(&id))), None);
    let after = app.anchoring(&id);
    assert_eq!((after.unanchored, after.checkpoints), (2, vec![]));
    // A pedido, diz-se.
    let unavailable = Some(CommandErrorCode::KeyUnavailable);
    assert_eq!(app.code(create(&id)), unavailable);

    for (error, standing) in [
        (
            RequestError::Refused(ErrorCode::IntegrityCheckFailed),
            SignedStanding::Damaged,
        ),
        (
            RequestError::Refused(ErrorCode::StorageUnavailable),
            SignedStanding::Unknown,
        ),
    ] {
        lock(&app.broker).failure = Some((CHECKPOINT_LAST, error));
        assert_eq!(app.anchoring(&id).signed, standing);
    }
}

/// CUST-002, com os ficheiros verdadeiros: repõe-se uma cópia antiga do caso.
#[test]
fn a_restored_old_copy_of_the_case_is_noticed() {
    let (app, id) = App::with_case();
    let old = fs::read(app.case_file(&id)).unwrap();
    app.enter("rui", PASSWORD);
    app.core.dispatch(Command::CloseCase(case(&id))).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let checkpoint = app.anchoring(&id).checkpoints.remove(0);
    let file = app.save(&id, &checkpoint.id, outside.path());
    assert!(file.ends_with("checkpoint-FS-2027-0001-2.json"), "{file:?}");
    assert_eq!(app.compare(&id, &file), Ok(ComparisonResult::Matches));

    fs::write(app.case_file(&id), old).unwrap();
    // A cadeia confere por si.
    let custody = app.custody(&id).unwrap();
    assert_eq!((custody.total, custody.broken), (1, None));
    assert_eq!(app.compare(&id, &file), Ok(ComparisonResult::Truncated));
    assert_eq!(custody.anchoring.signed, SignedStanding::Regressed);
    let regressed = Some(CommandErrorCode::CustodyRegressed);
    assert_eq!(app.code(create(&id)), regressed);

    // Nem crescer para lá do que se assinou apaga o rasto.
    for command in [
        Command::CloseCase(case(&id)),
        reopen(&id, "x"),
        Command::CloseCase(case(&id)),
    ] {
        app.core.dispatch(command).unwrap();
    }
    assert_eq!(app.compare(&id, &file), Ok(ComparisonResult::Different));
    assert_eq!(app.code(create(&id)), regressed);
    let after = app.anchoring(&id);
    assert_eq!(after.signed, SignedStanding::Regressed);
    assert_eq!(after.checkpoints, vec![]);
}

/// Quem tem a pen, mas não a máquina, pode assinar o que quiser com uma chave sua.
#[test]
fn a_checkpoint_signed_by_a_stranger_is_told_apart() {
    let (app, id) = App::with_case();
    app.core.dispatch(create(&id)).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let own = app.anchoring(&id).checkpoints.remove(0);
    let own = app.save(&id, &own.id, outside.path());
    assert!(app.compared(&id, &own).unwrap().known_signer);

    let forged = Checkpoint::sign(&[99; 32], &id, 5000, &format!("sha256:{}", "0".repeat(64)));
    let file = outside.path().join("falso.json");
    fs::write(&file, serde_json::to_vec(&forged).unwrap()).unwrap();
    let compared = app.compared(&id, &file).unwrap();
    assert_eq!(compared.result, ComparisonResult::Truncated);
    assert!(!compared.known_signer);
}

#[test]
fn a_broken_custody_is_never_signed() {
    let (app, id) = App::with_case();
    app.tamper(
        &id,
        "DROP TRIGGER custody_event_no_update;
         UPDATE custody_event SET payload_jcs = replace(payload_jcs, 'Interno', 'Externo');",
    );
    assert!(app.custody(&id).unwrap().broken.is_some());
    assert_eq!(app.code(create(&id)), Some(CommandErrorCode::CustodyBroken));
    // Nem por si, ao fechar; e o trabalho não para por isso.
    assert_eq!(app.close(&id), None);
    assert_eq!(app.anchoring(&id).checkpoints, vec![]);
}

#[test]
fn a_lost_record_of_the_broker_is_noticed_and_a_new_signature_heals_it() {
    let (app, id) = App::with_case();
    app.core.dispatch(create(&id)).unwrap();
    lock(&app.broker).signed.clear();
    assert_eq!(app.anchoring(&id).signed, SignedStanding::Damaged);
    assert_eq!(app.close(&id), None);
    assert_eq!(app.anchoring(&id).signed, SignedStanding::Consistent);
}

/// Entre guardar um e declará-lo podem assinar-se muitos outros.
#[test]
fn every_checkpoint_after_the_last_anchor_can_still_be_declared() {
    let (app, id) = App::with_case();
    app.core.dispatch(create(&id)).unwrap();
    let first = app.anchoring(&id).checkpoints.remove(0);
    for _ in 0..4 {
        assert_eq!(app.close(&id), None);
        app.core.dispatch(Command::ArchiveCase(case(&id))).unwrap();
        app.core.dispatch(reopen(&id, "x")).unwrap();
    }
    assert_eq!(app.signed(&id).len(), 9);
    assert_eq!(app.code(anchor(&id, &first.id, "Cofre")), None);
    assert_eq!(app.signed(&id).len(), 9);
    let newest = app.anchoring(&id).checkpoints.remove(0);
    assert_eq!(app.code(anchor(&id, &newest.id, "Cofre")), None);
    assert_eq!(app.signed(&id).len(), 5);
}

/// O que está na base não chega: um ancorado que a custódia já não tem não cobre nada, e um cuja
/// assinatura foi mexida não sai para uma pen.
#[test]
fn a_checkpoint_changed_in_the_database_protects_nothing() {
    let (app, id) = App::with_case();
    app.core.dispatch(create(&id)).unwrap();
    let checkpoint = app.anchoring(&id).checkpoints.remove(0);
    assert_eq!(app.code(anchor(&id, &checkpoint.id, "Cofre")), None);
    assert_eq!(app.anchoring(&id).unanchored, 1);
    let other = format!("sha256:{}", "0".repeat(64));
    app.tamper(
        &id,
        &format!(
            "DROP TRIGGER checkpoint_no_update; UPDATE checkpoint SET event_hash = '{other}';"
        ),
    );
    assert_eq!(app.anchoring(&id).unanchored, 2);
    let outside = tempfile::tempdir().unwrap();
    let refused = app.code(save(&id, &checkpoint.id, outside.path()));
    assert_eq!(refused, Some(CommandErrorCode::CaseUnreadable));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn only_a_checkpoint_of_this_case_can_be_compared() {
    let (app, id) = App::with_case();
    app.enter("rui", PASSWORD);
    let other = app.create_case("ivo").id;
    app.core.dispatch(create(&id)).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let checkpoint = app.anchoring(&id).checkpoints.remove(0);
    let file = app.save(&id, &checkpoint.id, outside.path());
    let foreign = Err(CommandErrorCode::CheckpointOfAnotherCase);
    assert_eq!(app.compare(&other, &file), foreign);

    let content = fs::read_to_string(&file).unwrap();
    // Guardar outra vez é inofensivo; nunca se escreve por cima de outra coisa.
    app.save(&id, &checkpoint.id, outside.path());
    let changed = content.replace("\"seq\": 1", "\"seq\": 2");
    assert_ne!(changed, content);
    let invalid = Err(CommandErrorCode::InvalidCheckpoint);
    for wrong in [&changed, "", "{}"] {
        fs::write(&file, wrong).unwrap();
        assert_eq!(app.compare(&id, &file), invalid, "{wrong}");
    }
    let refused = app.code(save(&id, &checkpoint.id, outside.path()));
    assert_eq!(refused, Some(CommandErrorCode::CheckpointNotSaved));
    assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
    assert_eq!(app.compare(&id, outside.path()), invalid, "a folder");
    let missing = app.code(save(&id, "x", outside.path()));
    assert_eq!(missing, Some(CommandErrorCode::CaseChanged));
}
