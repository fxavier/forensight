use domain_custody::canonical;
use package_format::{Exclusion, Report};
use protocol::{
    INGEST_FINISHED, INGEST_ITEM_FINISHED, IngestFinished, ObjectReady, ReasonCode, Sha256,
    Sha256Hex, VerifyFailure,
};

use super::{
    imports::{item_failed, item_ready, start},
    verifications::verify,
    *,
};
use crate::command::{
    BookmarkFileInput, ExclusionReason, ExportKind, ExportPackageInput, ExportPreview, Exported,
    PreviewExportInput, SignedStanding,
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
        marks: 0,
        clear: false,
    };
    Command::ExportPackage(input, folder.to_owned())
}

impl App {
    pub(super) fn preview(&self, case_id: &str, sessions: &[&str]) -> ExportPreview {
        match self.core.dispatch(preview(case_id, sessions)) {
            Ok(Reply::ExportPreview(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Exporta o que se acabou de ver.
    pub(super) fn export(&self, case_id: &str, sessions: &[&str], folder: &Path) -> Exported {
        let seen = self.preview(case_id, sessions);
        self.export_seen(case_id, sessions, &seen, folder).unwrap()
    }

    pub(super) fn export_seen(
        &self,
        case_id: &str,
        sessions: &[&str],
        seen: &ExportPreview,
        folder: &Path,
    ) -> Result<Exported, CommandErrorCode> {
        let mut command = export(case_id, sessions, seen.custody_seq, folder);
        if let Command::ExportPackage(input, _) = &mut command {
            input.marks = seen.marks;
        }
        match self.core.dispatch(command) {
            Ok(Reply::Exported(done)) => Ok(done),
            Err(error) => Err(error.code),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// O objeto do único ficheiro desta importação.
    pub(super) fn object_of(&self, case_id: &str, session_id: &str) -> String {
        let mut imports = self.evidence(case_id).into_iter();
        let import = imports.find(|import| import.session_id == session_id);
        let evidence = import.unwrap().items.remove(0).evidence;
        evidence.unwrap().object_id
    }

    /// Uma importação de um ficheiro, já acabada. O hash do conteúdo é só de `byte`.
    pub(super) fn imported(&self, case_id: &str, byte: u8) -> String {
        assert_eq!(self.import(case_id), None);
        let plan = self.received().1;
        self.sealed(&ObjectReady {
            session_id: plan.session_id,
            plan_item_id: plan.items[0].plan_item_id,
            object_id: Id::random(),
            sha256: Sha256Hex::from_digest(&[byte; 32]),
            size_bytes: plan.items[0].size_bytes,
        });
        let session_id = plan.session_id;
        self.event(INGEST_FINISHED, &IngestFinished { session_id });
        String::from(session_id)
    }
}

pub(super) fn read(folder: &Path, done: &Exported) -> (String, Report) {
    let text = fs::read_to_string(folder.join(&done.file)).unwrap();
    let report = Report::from_json(&text).unwrap();
    (text, report)
}

pub(super) fn mark(case_id: &str, object_id: &str, marked: bool, note: &str) -> Command {
    Command::BookmarkFile(BookmarkFileInput {
        case_id: case_id.to_owned(),
        object_id: object_id.to_owned(),
        marked,
        note: note.to_owned(),
    })
}

/// BOOK-003: um ficheiro marcado chega ao relatório com a origem, o hash e a nota, e nada do que ficou de fora.
#[test]
fn marked_files_reach_the_report_and_nothing_of_what_was_left_out() {
    let (app, id) = App::with_case();
    let sessions = [1, 2, 3].map(|byte| app.imported(&id, byte));
    let [first, left, voided] = &sessions;
    let objects = sessions.each_ref().map(|own| app.object_of(&id, own));
    let events = app.custody(&id).unwrap().total;
    let notes = ["é este", "SEGREDO DE FORA", "SEGREDO ANULADO"];
    for (object, note) in objects.iter().zip(notes) {
        assert_eq!(app.code(mark(&id, object, true, note)), None);
    }
    // Marcar não é da custódia, e a lista mostra-o.
    assert_eq!(app.custody(&id).unwrap().total, events);
    let evidence = app.evidence(&id);
    let shown = evidence.iter().map(|import| {
        let evidence = import.items[0].evidence.as_ref().unwrap();
        evidence.bookmark.as_ref().unwrap().note.as_deref()
    });
    // Da mais recente para a mais antiga.
    let mut newest = notes.map(Some);
    newest.reverse();
    assert_eq!(shown.collect::<Vec<_>>(), newest);

    assert_eq!(app.code(void(&id, voided, "Engano")), None);
    let refused = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(mark(&id, &objects[2], true, "x")), refused);
    let chosen = [&**first, &**voided];
    let seen = app.preview(&id, &chosen);
    let counts = |imports: &[crate::command::ExportImport]| -> Vec<_> {
        imports.iter().map(|one| one.marked_files).collect()
    };
    assert_eq!(counts(&seen.included), [1]);
    // Quem exporta vê o que deixa de fora; da anulada, nem isso.
    assert_eq!(counts(&seen.excluded), [1, 0]);

    let outside = tempfile::tempdir().unwrap();
    let done = app
        .export_seen(&id, &chosen, &seen, outside.path())
        .unwrap();
    let (text, report) = read(outside.path(), &done);
    let [file] = report.marked_files.as_deref().unwrap() else {
        panic!("{report:?}");
    };
    let item = &report.imports[0].items[0];
    let object = item.object.as_ref().unwrap();
    assert_eq!(
        (&file.object_id, &file.session_id, &file.path),
        (&objects[0], first, &item.path)
    );
    assert_eq!(Some(&file.sha256), object.sha256.as_ref());
    assert_eq!(Some(file.size_bytes), object.size_bytes);
    assert_eq!(file.mark.note.as_deref(), Some("é este"));
    assert!(file.mark.by.ends_with("(rui)"));
    // Não se identificou: não se inventa o que é, nem se diz que não está cifrado.
    let value: Value = serde_json::from_str(&text).unwrap();
    let written = &value["markedFiles"][0];
    for unknown in ["format", "encryption", "nameMatch", "partial", "proof"] {
        assert_eq!(written.get(unknown), Some(&Value::Null), "{unknown}");
    }
    assert_eq!(written["identification"], "PENDING");
    assert!(codes(&report).contains(&"FILES_BY_CONTENT"));
    for hidden in [
        "SEGREDO",
        &objects[1],
        &objects[2],
        &"02".repeat(32),
        &"03".repeat(32),
    ] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    assert!(report.excluded.iter().any(|one| one.session_id == *left));
}

/// BOOK-002, também com ficheiros: o que se viu e o que sai são a mesma coisa, até ao fim da escrita.
#[test]
fn a_file_marked_after_the_preview_stops_the_export() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let object = app.object_of(&id, &session);
    let outside = tempfile::tempdir().unwrap();
    let files = || fs::read_dir(outside.path()).unwrap().count();
    // Pôr, mudar só a nota e tirar: cada uma conta.
    for (marked, note) in [(true, ""), (true, "nova"), (false, "")] {
        let seen = app.preview(&id, &[&session]);
        assert_eq!(app.code(mark(&id, &object, marked, note)), None);
        let refused = app.export_seen(&id, &[&session], &seen, outside.path());
        assert_eq!(refused.unwrap_err(), CommandErrorCode::CaseChanged);

        // A mesma mudança, depois de se escrever e antes de se registar.
        let user = app.id_of("rui");
        let mut work = lock(&app.core.work);
        let numbers = (seen.custody_seq, seen.marks);
        let late = app
            .core
            .record_export(&mut work, &user, &id, numbers, json!({}));
        assert_eq!(late.unwrap_err().code, CommandErrorCode::CaseChanged);
    }
    assert_eq!(files(), 0);
    let done = app.export(&id, &[&session], outside.path());
    let (_, report) = read(outside.path(), &done);
    assert_eq!(report.marked_files.as_deref(), Some(&[][..]));
    assert!(!codes(&report).contains(&"FILES_BY_CONTENT"));
}

/// Só marca quem analisa, e só num caso aberto, como nos registos.
#[test]
fn only_who_examines_marks_a_file() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let object = app.object_of(&id, &session);
    let long = "x".repeat(2001);
    let refused = Some(CommandErrorCode::InvalidNote);
    assert_eq!(app.code(mark(&id, &object, true, &long)), refused);
    assert_eq!(app.code(Command::CloseCase(case(&id))), None);
    assert!(app.code(mark(&id, &object, true, "")).is_some());
    let seen = app.preview(&id, &[&session]);
    assert_eq!((seen.marks, seen.included[0].marked_files), (0, 0));
    for role in [Role::Reviewer, Role::Operator, Role::Admin] {
        let other = App::with_users(&[("eva", role)]);
        other.enter("eva", PASSWORD);
        let refused = Some(CommandErrorCode::Forbidden);
        assert_eq!(other.code(mark("x", "x", true, "")), refused, "{role:?}");
    }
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
    let pdf = done.pdf.as_ref().unwrap();
    assert_eq!(pdf.file, format!("relatorio-FS-2027-0001-{total}.pdf"));
    let bytes = fs::read(outside.path().join(&pdf.file)).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(
        Sha256::of(&bytes).as_str(),
        format!("sha256:{}", pdf.sha256)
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
        // Também os que não mostram o detalhe se confirmam.
        let chain = domain_custody::Chain::custody(&id);
        let hash = if event.withheld {
            chain.hash_withheld(event.seq, &event.payload, &event.prev_hash)
        } else {
            chain.hash(event.seq, &event.payload, &event.prev_hash)
        };
        assert_eq!(hash.unwrap(), event.event_hash);
    }

    // Só depois de sair é que consta, e o checkpoint já cobre isso.
    let events = app.events(&id);
    let last = events.last().unwrap();
    assert_eq!(last.0, "REPORT_EXPORTED");
    let pdf = done.pdf.as_ref().unwrap();
    let expected = format!(
        "{}, SHA-256 {}; {}, SHA-256 {}",
        done.file, done.sha256, pdf.file, pdf.sha256
    );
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
    let object = app.object_of(&id, &session);
    assert_eq!(app.code(mark(&id, &object, true, "é este")), None);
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
    // O que já lá estava não se apaga, e o que esta exportação criou não fica sozinho.
    let pdf = outside
        .path()
        .join(format!("relatorio-FS-2027-0001-{seq}.pdf"));
    fs::write(&pdf, "outro").unwrap();
    assert_eq!(app.code(command(seq)), Some(CommandErrorCode::FileNotSaved));
    assert_eq!((files(), fs::read(&pdf).unwrap()), (1, b"outro".to_vec()));
    fs::remove_file(&pdf).unwrap();
    assert_eq!(app.code(command(seq)), None);
    assert_eq!(files(), 2);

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

fn codes(report: &Report) -> Vec<&str> {
    let limitations = report.limitations.iter();
    limitations.map(|item| item.code.as_str()).collect()
}

impl App {
    /// Uma verificação em que os objetos de `failed` não passam. Devolve quantos se pediram.
    fn verified(&self, case_id: &str, object_id: Option<Id>, failed: &[Id]) -> usize {
        assert_eq!(self.code(verify(case_id, object_id)), None);
        let (verify_id, asked) = self.asked();
        for object in &asked {
            let failure = failed.contains(&object.object_id);
            let failure = failure.then_some(VerifyFailure::Altered);
            self.seen(verify_id, object.object_id, failure);
        }
        self.end(verify_id);
        asked.len()
    }
}

/// REPORT-001: as falhas de integridade constam, mas só as do que se exportou.
#[test]
fn a_report_tells_every_failure_of_what_it_includes_and_of_nothing_else() {
    let (app, id, objects) = App::with_evidence();
    let session = app.evidence(&id)[0].session_id.clone();
    let mistaken = app.imported(&id, 9);
    let items = app.evidence(&id).remove(0).items;
    let left = items[0].evidence.as_ref().unwrap().object_id.clone();
    let left = Id::try_from(left).unwrap();
    assert_eq!(app.verified(&id, None, &[objects[0], left]), 4);
    app.verified(&id, Some(left), &[left]);
    app.verified(&id, Some(objects[1]), &[]);
    assert_eq!(app.code(void(&id, &mistaken, "Engano")), None);

    let outside = tempfile::tempdir().unwrap();
    let done = app.export(&id, &[&session], outside.path());
    let (text, report) = read(outside.path(), &done);
    let items = &report.imports[0].items;
    let incidents = items.iter().filter_map(|item| {
        let object = item.object.as_ref()?;
        let incident = object.incidents.first()?;
        Some((&*object.object_id, &*incident.reason_code))
    });
    let failed = String::from(objects[0]);
    assert_eq!(incidents.collect::<Vec<_>>(), [(&*failed, "ALTERED")]);
    let verifications = report.verifications.iter();
    let verifications: Vec<_> = verifications
        .map(|item| (item.object_id.clone(), item.total, item.failed))
        .collect();
    assert_eq!(
        verifications,
        [(None, 4, 2), (Some(String::from(objects[1])), 1, 0)]
    );
    // Do que se anulou, nem o identificador do objeto.
    assert!(!text.contains(&String::from(left)));
    let withheld = |event: &&package_format::ReportEvent| {
        event.withheld && event.payload["action"] == "INTEGRITY_INCIDENT"
    };
    assert_eq!(report.custody.events.iter().filter(withheld).count(), 2);
    assert!(!codes(&report).contains(&"VERIFICATION_NOT_RECORDED"));

    // Uma verificação que não se conseguiu registar também se diz.
    assert_eq!(app.code(verify(&id, None)), None);
    let (verify_id, _) = app.asked();
    app.seen(verify_id, Id::random(), Some(VerifyFailure::Altered));
    app.end(verify_id);
    let done = app.export(&id, &[&session], outside.path());
    let (_, report) = read(outside.path(), &done);
    assert!(codes(&report).contains(&"VERIFICATION_NOT_RECORDED"));
}

/// Com a cadeia mexida, um evento já não diz de que importação é.
#[test]
fn an_altered_custody_shows_nothing_of_what_was_left_out() {
    let (app, id) = App::with_case();
    let [kept, voided] = [1, 2].map(|byte| app.imported(&id, byte));
    assert_eq!(app.code(void(&id, &voided, "Engano")), None);
    app.tamper(
        &id,
        "DROP TRIGGER custody_event_no_update;
         UPDATE custody_event SET payload_jcs = replace(payload_jcs, 'Id', 'Ix')
         WHERE seq = (SELECT MAX(seq) FROM custody_event WHERE payload_jcs LIKE '%EVIDENCE_SEALED%');",
    );
    let outside = tempfile::tempdir().unwrap();
    let done = app.export(&id, &[&kept], outside.path());
    let (text, report) = read(outside.path(), &done);
    assert!(!text.contains(&"02".repeat(32)));
    assert!(codes(&report).contains(&"CUSTODY_ALTERED"));
    let broken = report.custody.broken.unwrap().seq;
    let after = report.custody.events.iter();
    let mut after = after.filter(|event| event.seq >= broken);
    assert!(after.all(|event| event.withheld));
    // Antes disso, o que se incluiu lê-se.
    assert!(text.contains(&"01".repeat(32)));
}

/// REPORT-001: uma importação que parou a meio diz o que falta e porquê.
#[test]
fn a_report_says_why_each_file_is_missing() {
    let (app, id) = App::with_case();
    let folder = app.folder.path().join("origem");
    fs::create_dir(&folder).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(folder.join(name), name).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.join("b"), folder.join("d")).unwrap();
    let source = app.select(&folder).unwrap();
    let plan = app.prepare(&id, &source, "Pasta");
    assert_eq!(app.code(start(&id, &plan.plan_hash)), None);
    let sent = app.received().1;
    app.sealed(&item_ready(&sent, 0));
    let failed = item_failed(&sent, 1, ReasonCode::SourceChanged);
    app.event(INGEST_ITEM_FINISHED, &failed);
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);

    let outside = tempfile::tempdir().unwrap();
    let session = String::from(sent.session_id);
    let done = app.export(&id, &[&session], outside.path());
    let (_, report) = read(outside.path(), &done);
    let items = report.imports[0].items.iter();
    let reasons: Vec<_> = items
        .map(|item| (item.object.is_some(), item.reason_code.as_deref()))
        .collect();
    // O terceiro nem se tentou. O último, um atalho, já tinha sido recusado no plano; no Windows,
    // criá-lo pede privilégios.
    let expected = [
        (true, None),
        (false, Some("SOURCE_CHANGED")),
        (false, None),
        (false, Some("SOURCE_NOT_A_FILE")),
    ];
    assert_eq!(reasons, expected[..if cfg!(unix) { 4 } else { 3 }]);
    let codes = codes(&report);
    assert!(codes.contains(&"IMPORT_INTERRUPTED") && codes.contains(&"ITEMS_NOT_ACQUIRED"));
}

/// Enquanto se escrevia o ficheiro, o caso ou a pessoa podiam ter mudado.
#[test]
fn what_changed_while_writing_is_not_recorded_as_exported() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let outside = tempfile::tempdir().unwrap();
    let seq = app.preview(&id, &[&session]).custody_seq;
    let user = app.id_of("rui");
    let record = |user: &str, seq, marks| {
        let mut work = lock(&app.core.work);
        let done = app
            .core
            .record_export(&mut work, user, &id, (seq, marks), json!({}));
        done.map_err(|error| error.code)
    };
    assert_eq!(
        record("outra pessoa", seq, 0),
        Err(CommandErrorCode::NotAuthenticated)
    );
    // Uma marca mudou enquanto se escrevia.
    assert_eq!(record(&user, seq, 1), Err(CommandErrorCode::CaseChanged));

    // Um ficheiro igual que já lá estava não se apaga se não se conseguir registar.
    let done = app.export(&id, &[&session], outside.path());
    let file = outside.path().join(&done.file);
    let next = app.preview(&id, &[&session]).custody_seq;
    let written = {
        let mut work = lock(&app.core.work);
        let chosen = std::slice::from_ref(&session);
        let found = app.core.select_export(&mut work, &id, chosen).unwrap();
        app.core.report(&id, found).unwrap().to_json().unwrap()
    };
    let already = outside
        .path()
        .join(format!("relatorio-FS-2027-0001-{next}.json"));
    fs::write(&already, written).unwrap();
    app.tamper(
        &id,
        "CREATE TRIGGER fail BEFORE INSERT ON custody_event
         BEGIN SELECT RAISE(ABORT, 'x'); END;",
    );
    assert!(
        app.code(export(&id, &[&session], next, outside.path()))
            .is_some()
    );
    assert!(already.exists() && file.exists());
    app.tamper(&id, "DROP TRIGGER fail;");

    assert_eq!(app.code(void(&id, &session, "Engano")), None);
    assert_eq!(record(&user, next, 0), Err(CommandErrorCode::CaseChanged));
    assert_eq!(app.events(&id).last().unwrap().0, "IMPORT_VOIDED");
}
