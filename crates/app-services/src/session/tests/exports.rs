use domain_custody::canonical;
use package_format::{Exclusion, Report};
use protocol::{
    INGEST_FINISHED, INGEST_OBJECT_READY, IngestFinished, ObjectReady, Sha256, Sha256Hex,
};

use super::*;
use crate::command::{
    ExclusionReason, ExportKind, ExportPackageInput, ExportPreview, Exported, PreviewExportInput,
    SignedStanding,
};

fn preview(case_id: &str, sessions: &[&str]) -> Command {
    Command::PreviewExport(PreviewExportInput {
        case_id: case_id.to_owned(),
        kind: ExportKind::Report,
        session_ids: sessions.iter().map(|id| (*id).to_owned()).collect(),
    })
}

fn export(case_id: &str, sessions: &[&str], custody_seq: i64, folder: &Path) -> Command {
    let input = ExportPackageInput {
        case_id: case_id.to_owned(),
        kind: ExportKind::Report,
        session_ids: sessions.iter().map(|id| (*id).to_owned()).collect(),
        custody_seq,
    };
    Command::ExportPackage(input, folder.to_owned())
}

impl App {
    fn preview(&self, case_id: &str, sessions: &[&str]) -> ExportPreview {
        match self.core.dispatch(preview(case_id, sessions)) {
            Ok(Reply::ExportPreview(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Exporta o que se acabou de ver.
    fn export(&self, case_id: &str, sessions: &[&str], folder: &Path) -> Exported {
        let seq = self.preview(case_id, sessions).custody_seq;
        match self.core.dispatch(export(case_id, sessions, seq, folder)) {
            Ok(Reply::Exported(done)) => done,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Uma importação de um ficheiro, já acabada. O hash do conteúdo é só de `byte`.
    fn imported(&self, case_id: &str, byte: u8) -> String {
        assert_eq!(self.import(case_id), None);
        let plan = self.received().1;
        self.event(
            INGEST_OBJECT_READY,
            &ObjectReady {
                session_id: plan.session_id,
                plan_item_id: plan.items[0].plan_item_id,
                object_id: Id::random(),
                sha256: Sha256Hex::from_digest(&[byte; 32]),
                size_bytes: plan.items[0].size_bytes,
            },
        );
        let session_id = plan.session_id;
        self.event(INGEST_FINISHED, &IngestFinished { session_id });
        String::from(session_id)
    }
}

fn read(folder: &Path, done: &Exported) -> (String, Report) {
    let text = fs::read_to_string(folder.join(&done.file)).unwrap();
    let report = serde_json::from_str(&text).unwrap();
    (text, report)
}

/// REPORT-001, EXPORT-001 e a parte de IMP-002 que é do relatório.
#[test]
fn a_report_says_what_it_has_and_what_was_left_out() {
    let (app, id) = App::with_case();
    let [first, second, third] = [1, 2, 3].map(|byte| app.imported(&id, byte));
    assert_eq!(app.code(void(&id, &second, "Pasta errada")), None);

    // A anulada foi escolhida, e fica de fora na mesma.
    let chosen = [&*first, &*second];
    let seen = app.preview(&id, &chosen);
    let included: Vec<_> = seen.included.iter().map(|item| &*item.session_id).collect();
    assert_eq!(included, [&*first]);
    assert_eq!((seen.included[0].total, seen.included[0].acquired), (1, 1));
    let excluded = seen.excluded.iter();
    let excluded: Vec<_> = excluded
        .map(|item| (&*item.session_id, item.exclusion))
        .collect();
    assert_eq!(
        excluded,
        [
            (&*second, Some(ExclusionReason::Voided)),
            (&*third, Some(ExclusionReason::NotSelected))
        ]
    );
    let total = i64::from(app.custody(&id).unwrap().total);
    assert_eq!(seen.custody_seq, total);

    let outside = tempfile::tempdir().unwrap();
    let done = app.export(&id, &chosen, outside.path());
    assert!(done.signed);
    assert_eq!(done.file, format!("relatorio-FS-2027-0001-{total}.json"));
    let (text, report) = read(outside.path(), &done);
    assert_eq!(
        Sha256::of(text.as_bytes()).as_str(),
        format!("sha256:{}", done.sha256)
    );
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(canonical(&value).unwrap(), text);

    assert_eq!(report.case.number, "FS-2027-0001");
    assert_eq!(report.software.version, env!("CARGO_PKG_VERSION"));
    let [import] = report.imports.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(
        (&*import.session_id, &*import.status),
        (&*first, "COMPLETED")
    );
    assert_eq!(import.clearance, "CONFIRMED");
    assert_eq!(import.method.source_type, "IMPORT");
    assert_eq!(import.method.provider_id, protocol::IMPORT_PROVIDER);
    let object = import.items[0].object.as_ref().unwrap();
    assert_eq!(object.sha256.as_deref(), Some(&*"01".repeat(32)));
    assert_eq!(
        (&*object.state, &*object.hash_origin),
        ("SEALED", "HOST_ONLY")
    );
    let [voided, left] = report.excluded.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(
        (voided.reason, left.reason),
        (Exclusion::Voided, Exclusion::NotSelected)
    );
    assert_eq!(voided.voided.as_ref().unwrap().reason, "Pasta errada");
    let codes: Vec<_> = report.limitations.iter().map(|item| &*item.code).collect();
    assert!(codes.contains(&"IMPORTS_EXCLUDED") && codes.contains(&"HASH_AT_IMPORT"));
    assert!(!codes.contains(&"ITEMS_NOT_ACQUIRED"));

    // A custódia vem toda, mas nada do que ficou de fora se lê nela.
    assert_eq!(report.custody.broken, None);
    assert_eq!(report.custody.events.len() as i64, total);
    for byte in ["02", "03"] {
        assert!(!text.contains(&byte.repeat(32)));
    }
    let withheld = report.custody.events.iter().filter(|event| event.withheld);
    // Confirmar, começar, selar e acabar, duas vezes, e anular.
    assert_eq!(withheld.count(), 9);
    for event in &report.custody.events {
        let hash =
            domain_custody::Chain::custody(&id).hash(event.seq, &event.payload, &event.prev_hash);
        assert_eq!(hash.unwrap() == event.event_hash, !event.withheld);
    }

    // Só depois de sair é que consta, e o checkpoint já cobre isso.
    let events = app.events(&id);
    let last = events.last().unwrap();
    assert_eq!(last.0, "REPORT_EXPORTED");
    let expected = format!("{}, SHA-256 {}", done.file, done.sha256);
    assert_eq!(last.1.as_deref(), Some(&*expected));
    let anchoring = app.custody(&id).unwrap().anchoring;
    assert_eq!(anchoring.checkpoints[0].seq, total + 1);
    assert_eq!(anchoring.signed, SignedStanding::Consistent);
}

/// REPORT-002.
#[test]
fn the_same_case_gives_the_same_bytes() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let outside = tempfile::tempdir().unwrap();
    let build = |app: &App| {
        let mut work = lock(&app.core.work);
        let found = app
            .core
            .select_export(&mut work, &id, std::slice::from_ref(&session))
            .unwrap();
        app.core.report(&id, found).unwrap().to_json().unwrap()
    };
    let before = build(&app);
    app.advance(Duration::from_secs(3600));
    app.enter("rui", PASSWORD);
    assert_eq!(build(&app), before);
    let done = app.export(&id, &[&session], outside.path());
    assert_eq!(read(outside.path(), &done).0, before);
    // Mais um evento já é outra entrada.
    assert_ne!(build(&app), before);
}

/// EXPORT-001: sem reautenticação, sem o que se viu ou sem se conseguir registar, não sai nada.
#[test]
fn nothing_leaves_without_being_confirmed_and_recorded() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let outside = tempfile::tempdir().unwrap();
    let files = || fs::read_dir(outside.path()).unwrap().count();
    let command = |seq| export(&id, &[&session], seq, outside.path());
    let seq = app.preview(&id, &[&session]).custody_seq;

    app.advance(RECENT_AUTHENTICATION);
    let again = CommandErrorCode::ReauthenticationRequired;
    assert_eq!(app.code(command(seq)), Some(again));
    // Já se sabe antes de escolher a pasta.
    assert_eq!(app.core.check(&command(seq)).unwrap_err().code, again);
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(command(seq - 1)), changed);
    assert_eq!(app.code(preview(&id, &["x"])), changed);
    assert_eq!(
        app.code(preview("x", &[])),
        Some(CommandErrorCode::CaseNotFound)
    );
    let missing = export(&id, &[], seq, &outside.path().join("nada"));
    assert_eq!(app.code(missing), Some(CommandErrorCode::FileNotSaved));
    assert_eq!(app.preview(&id, &[]).custody_seq, seq);

    app.tamper(
        &id,
        "CREATE TRIGGER fail BEFORE INSERT ON custody_event
         BEGIN SELECT RAISE(ABORT, 'x'); END;",
    );
    assert!(app.code(command(seq)).is_some());
    assert_eq!(files(), 0);
    app.tamper(&id, "DROP TRIGGER fail;");
    assert_eq!(app.code(command(seq)), None);
    assert_eq!(files(), 1);

    // Quem só consulta não exporta.
    app.enter("ivo", PASSWORD);
    assert_eq!(app.code(preview(&id, &[])), None);
    let reviewer = App::with_users(&[("eva", Role::Reviewer)]);
    reviewer.enter("eva", PASSWORD);
    let forbidden = Some(CommandErrorCode::Forbidden);
    assert_eq!(reviewer.code(preview("x", &[])), forbidden);
    assert_eq!(
        reviewer.code(export("x", &[], 1, outside.path())),
        forbidden
    );
}

/// Uma custódia mexida não impede de relatar: é dita no relatório, e não se assina.
#[test]
fn a_report_declares_the_state_of_the_custody() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let outside = tempfile::tempdir().unwrap();
    let signed = app.custody(&id).unwrap().anchoring.checkpoints.remove(0);
    let anchor = Command::AnchorCheckpoint(AnchorCheckpointInput {
        case_id: id.clone(),
        checkpoint_id: signed.id,
        location: "Cofre 2".to_owned(),
    });
    assert_eq!(app.code(anchor), None);
    let done = app.export(&id, &[], outside.path());
    let (_, report) = read(outside.path(), &done);
    let anchored = report.anchoring.last_anchor.unwrap();
    assert_eq!((anchored.seq, &*anchored.location), (signed.seq, "Cofre 2"));
    assert!(anchored.matches_custody && anchored.declared_by.ends_with("(rui)"));
    assert_eq!(report.anchoring.unanchored, 1);
    assert!(report.imports.is_empty());

    app.tamper(
        &id,
        "DROP TRIGGER custody_event_no_update;
         UPDATE custody_event SET payload_jcs = replace(payload_jcs, 'IMPORT_STARTED', 'X')
         WHERE payload_jcs LIKE '%IMPORT_STARTED%';",
    );
    let done = app.export(&id, &[&session], outside.path());
    assert!(!done.signed);
    let (_, report) = read(outside.path(), &done);
    assert_eq!(report.custody.broken.unwrap().kind, "ALTERED");
    // O da primeira exportação é mais recente, mas ninguém o declarou.
    assert_eq!(report.anchoring.last_anchor.unwrap().seq, signed.seq);
}

/// O que ainda está a entrar fica de fora, e não aparece a meio.
#[test]
fn an_import_that_is_running_is_left_out() {
    let (app, id) = App::with_case();
    assert_eq!(app.import(&id), None);
    let session = String::from(app.received().1.session_id);
    let seen = app.preview(&id, &[&session]);
    assert!(seen.included.is_empty());
    assert_eq!(seen.excluded[0].exclusion, Some(ExclusionReason::Running));
}
