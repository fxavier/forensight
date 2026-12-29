use package_format::{Manifest, README_TEXT, Report, ReportEvent};
use protocol::{
    ExpectedObject, INGEST_ITEM_FINISHED, INGEST_PROGRESS, IngestProgress, ItemFinished,
    PACKAGE_FINISHED, PackageFailure, PackageFinished, ReasonCode, Sha256,
};

use super::imports::{item_failed, item_ready};
use super::*;
use crate::command::{Activity, ActivityKind, CaseView, Exported};

fn preview(case_id: &str, kind: ExportKind, sessions: &[&str]) -> Command {
    Command::PreviewExport(PreviewExportInput {
        case_id: case_id.to_owned(),
        kind,
        session_ids: sessions.iter().map(|id| (*id).to_owned()).collect(),
    })
}

fn package(case_id: &str, sessions: &[&str], custody_seq: i64, clear: bool, to: &Path) -> Command {
    let input = ExportPackageInput {
        case_id: case_id.to_owned(),
        kind: ExportKind::EvidencePackage,
        session_ids: sessions.iter().map(|id| (*id).to_owned()).collect(),
        custody_seq,
        marks: 0,
        clear,
    };
    Command::ExportPackage(input, to.to_owned())
}

/// Um caso com uma importação, e uma pasta para onde exportar.
struct Ready {
    app: App,
    id: String,
    session: String,
    outside: TempDir,
}

impl Ready {
    fn new() -> Self {
        let (app, id) = App::with_case();
        let session = app.imported(&id, 1);
        Self {
            app,
            id,
            session,
            outside: tempfile::tempdir().unwrap(),
        }
    }

    fn seq(&self) -> i64 {
        i64::from(self.app.custody(&self.id).unwrap().total)
    }

    fn command(&self, clear: bool) -> Command {
        let (seq, to) = (self.seq(), self.outside.path());
        package(&self.id, &[&self.session], seq, clear, to)
    }

    fn export(&self, clear: bool) -> Exported {
        match self.app.core.dispatch(self.command(clear)) {
            Ok(Reply::Exported(done)) => done,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Nome e conteúdo do que o broker recebeu para o último pacote, pela ordem.
    fn received(&self) -> (Vec<(String, String)>, Vec<ExpectedObject>) {
        let broker = lock(&self.app.broker);
        let (request, text, list) = broker.packages.last().unwrap();
        let mut rest = text.as_str();
        let files = request.files.iter().map(|file| {
            let (content, later) = rest.split_at(file.size_bytes as usize);
            rest = later;
            (file.name.clone(), content.to_owned())
        });
        let files = files.collect();
        assert_eq!(rest, "");
        let list = list.as_ref().unwrap();
        (files, serde_json::from_str(list).unwrap())
    }

    fn package_id(&self) -> Id {
        lock(&self.app.broker).packages.last().unwrap().0.package_id
    }

    fn finish(&self, failure: Option<PackageFailure>, object_id: Option<Id>) {
        let package_id = self.package_id();
        let finished = PackageFinished {
            package_id,
            failure,
            object_id,
            size_bytes: 123,
            file_left: false,
        };
        self.app.event(PACKAGE_FINISHED, &finished);
        self.app.end(package_id);
    }

    fn files(&self) -> usize {
        fs::read_dir(self.outside.path()).unwrap().count()
    }

    fn view(&self) -> CaseView {
        match self.app.core.dispatch(Command::GetCase(case(&self.id))) {
            Ok(Reply::Case(case)) => case,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Conteúdo dos últimos eventos da custódia, do mais antigo para o mais recente.
    fn last<const N: usize>(&self) -> [(String, Value); N] {
        let core = &self.app.core;
        let mut work = lock(&core.work);
        let case = core.open_case(core.db(&mut work.db).unwrap(), &self.id);
        let (events, intact) = case.unwrap().file.custody().unwrap();
        assert!(intact.is_ok());
        let last = events[events.len() - N..].iter().map(|event| {
            let action = event.payload["action"].as_str().unwrap().to_owned();
            (action, event.payload["detail"].clone())
        });
        last.collect::<Vec<_>>().try_into().unwrap()
    }
}

/// EXPORT-001: o manifesto cobre tudo, a custódia cobre o manifesto e a assinatura cobre a custódia.
#[test]
fn a_package_is_recorded_and_signed_before_it_leaves() {
    let ready = Ready::new();
    let (app, id) = (&ready.app, &ready.id);
    let voided = app.imported(id, 2);
    assert_eq!(app.code(void(id, &voided, "Engano")), None);
    let seq = ready.seq();
    // A anulada foi pedida, e fica de fora na mesma.
    let chosen = [&*ready.session, &*voided];
    let command = package(id, &chosen, seq, false, ready.outside.path());
    let Ok(Reply::Exported(done)) = app.core.dispatch(command) else {
        panic!("not exported");
    };
    assert_eq!(done.file, format!("pacote-FS-2027-0001-{seq}.fsp"));
    assert_eq!(done.code.as_ref().unwrap().expose(), "CODIGO");
    assert!(done.signed);

    let (files, objects) = ready.received();
    let names: Vec<_> = files.iter().map(|(name, _)| &**name).collect();
    assert_eq!(
        names,
        [
            "manifest.json",
            "checkpoint.json",
            "custody.jsonl",
            "report.json",
            "VERIFY.txt"
        ]
    );
    let content = |index: usize| files[index].1.as_str();
    let hash = |text: &str| Sha256::of(text.as_bytes()).as_str()[7..].to_owned();
    assert_eq!(hash(content(0)), done.sha256);
    let manifest: Manifest = serde_json::from_str(content(0)).unwrap();
    let packed: Vec<_> = manifest.files.iter().map(|file| &*file.name).collect();
    let object = String::from(objects[0].object_id);
    let object_name = format!("objects/{object}");
    assert_eq!(packed, ["report.json", "VERIFY.txt", &object_name]);
    assert_eq!(manifest.files[0].sha256, hash(content(3)));
    assert_eq!(manifest.files[1].sha256, hash(README_TEXT));
    assert_eq!(manifest.files[2].sha256, "01".repeat(32));
    assert_eq!(objects.len(), 1);

    let checkpoint: Checkpoint = serde_json::from_str(content(1)).unwrap();
    assert!(checkpoint.is_authentic());
    let events = content(2).lines().map(serde_json::from_str);
    let events: Vec<ReportEvent> = events.collect::<Result<_, _>>().unwrap();
    let last = events.last().unwrap();
    assert_eq!(
        (checkpoint.seq, &checkpoint.event_hash),
        (seq + 1, &last.event_hash)
    );
    assert_eq!(last.payload["action"], "PACKAGE_EXPORT_STARTED");
    let detail = &last.payload["detail"];
    assert_eq!(detail["manifestSha256"], *done.sha256);
    assert_eq!(detail["encrypted"], true);
    assert_eq!(detail["objects"], 1);
    assert_eq!(detail["included"], json!([ready.session]));
    assert_eq!(detail["excluded"], json!([voided]));
    // Do que se anulou não vai nada, nem o hash.
    let report: Report = serde_json::from_str(content(3)).unwrap();
    assert_eq!(report.custody.events, events[..events.len() - 1]);
    for (_, content) in &files {
        assert!(!content.contains(&"02".repeat(32)));
    }

    // Enquanto sai, o caso di-lo, e nada mais começa.
    let running = |percent| {
        Some(Activity {
            kind: ActivityKind::Export,
            percent,
            case_id: Some(id.to_owned()),
        })
    };
    assert_eq!(app.core.status().activity, running(0));
    let view = ready.view();
    assert!(view.exporting && !view.verifying);
    let busy = Some(CommandErrorCode::ImportRunning);
    assert_eq!(app.code(ready.command(false)), busy);
    assert_eq!(app.import(id), busy);
    let progress = IngestProgress {
        session_id: ready.package_id(),
        done_bytes: 1,
        total_bytes: 4,
    };
    app.event(INGEST_PROGRESS, &progress);
    assert_eq!(app.core.status().activity, running(25));
    // O que já pode estar no pacote não se anula enquanto ele sai.
    assert_eq!(app.code(void(id, &ready.session, "Engano")), busy);
    // Não acrescenta evidência: o caso pode fechar-se.
    assert_eq!(app.code(Command::CloseCase(case(id))), None);

    ready.finish(None, None);
    assert_eq!(app.core.status().activity, None);
    assert!(!ready.view().exporting);
    let events = app.events(id);
    let last = events.last().unwrap();
    assert_eq!(last.0, "PACKAGE_EXPORTED");
    let expected = format!("{}, SHA-256 {}", done.file, done.sha256);
    assert_eq!(last.1.as_deref(), Some(&*expected));
    let signed = app.custody(id).unwrap().anchoring.checkpoints.remove(0);
    assert_eq!(signed.seq, ready.seq());
    assert_eq!(app.code(void(id, &ready.session, "Engano")), None);
}

/// Em claro só sai se for pedido, e o que saiu diz-se na custódia.
#[test]
fn a_clear_package_has_another_name_and_no_code() {
    let ready = Ready::new();
    let done = ready.export(true);
    assert!(done.file.ends_with(".zip"));
    assert_eq!(done.code, None);
    assert!(!lock(&ready.app.broker).packages[0].0.sealed);
    let [(_, detail)] = ready.last();
    assert_eq!(detail["encrypted"], false);
}

/// O operador exporta relatórios, mas não pacotes; quem consulta não exporta nada.
#[test]
fn only_an_examiner_or_a_manager_exports_packages() {
    let forbidden = Some(CommandErrorCode::Forbidden);
    let absent = Some(CommandErrorCode::CaseNotFound);
    for (role, packages, reports) in [
        (Role::Operator, forbidden, absent),
        (Role::Examiner, absent, absent),
        (Role::LabManager, absent, absent),
        (Role::Reviewer, forbidden, forbidden),
    ] {
        let app = App::with_users(&[("eva", role)]);
        app.enter("eva", PASSWORD);
        let kinds = [
            (ExportKind::EvidencePackage, packages),
            (ExportKind::Report, reports),
        ];
        for (kind, expected) in kinds {
            assert_eq!(app.code(preview("x", kind, &[])), expected);
        }
        let export = package("x", &[], 1, false, Path::new("x"));
        assert_eq!(app.code(export), packages);
        assert_eq!(app.code(Command::CancelExport(case("x"))), packages);
    }
}

/// O que se recusa antes de começar não deixa nada, nem na custódia.
#[test]
fn a_package_that_could_not_be_trusted_is_refused() {
    let ready = Ready::new();
    let (app, id) = (&ready.app, &ready.id);
    let to = ready.outside.path();
    let seq = ready.seq();
    let command = |sessions: &[&str], seq| package(id, sessions, seq, true, to);
    let code = |code| Some(code);
    let changed = code(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(command(&[&ready.session], seq - 1)), changed);
    let nothing = code(CommandErrorCode::NothingToExport);
    assert_eq!(app.code(command(&[], seq)), nothing);

    app.advance(RECENT_AUTHENTICATION);
    let again = code(CommandErrorCode::ReauthenticationRequired);
    assert_eq!(app.code(command(&[&ready.session], seq)), again);
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();

    app.tamper(
        id,
        "DROP TRIGGER custody_event_no_update;
         UPDATE custody_event SET payload_jcs = replace(payload_jcs, 'IMPORT_STARTED', 'X')
         WHERE payload_jcs LIKE '%IMPORT_STARTED%';",
    );
    let broken = code(CommandErrorCode::CustodyBroken);
    assert_eq!(app.code(command(&[&ready.session], seq)), broken);
    assert_eq!(ready.seq(), seq);
    assert_eq!(ready.files(), 0);
    assert!(lock(&app.broker).packages.is_empty());
}

/// O que está em quarentena não é de confiança: fica de fora, sem impedir que o resto saia.
#[test]
fn a_quarantined_object_stays_out_of_the_package() {
    let ready = Ready::new();
    let app = &ready.app;
    let plan = app.import_folder(&ready.id, 2);
    let sealed = item_ready(&plan, 0);
    app.sealed(&sealed);
    let bad = Id::random();
    let failed = ItemFinished {
        quarantined_object_id: Some(bad),
        ..item_failed(&plan, 1, ReasonCode::IntegrityCheckFailed)
    };
    app.event(INGEST_ITEM_FINISHED, &failed);
    app.end(plan.session_id);
    let session = String::from(plan.session_id);
    let to = ready.outside.path();
    let command = package(&ready.id, &[&session], ready.seq(), true, to);
    assert_eq!(app.code(command), None);
    let (files, objects) = ready.received();
    let sent: Vec<_> = objects.iter().map(|object| object.object_id).collect();
    assert_eq!(sent, [sealed.object_id]);
    assert!(!files[0].1.contains(&String::from(bad)));
    assert!(files[3].1.contains("QUARANTINED"));
}

/// Depois de registado o começo, a custódia diz sempre que não saiu, e porquê.
#[test]
fn a_package_that_did_not_start_is_recorded_as_failed() {
    let ready = Ready::new();
    let app = &ready.app;
    let refused = |code| RequestError::Refused(code);
    let cases = [
        (
            CHECKPOINT_SIGN,
            refused(ErrorCode::InternalError),
            CommandErrorCode::InternalError,
            "NOT_SIGNED",
        ),
        (
            PACKAGE_BEGIN,
            refused(ErrorCode::StorageUnavailable),
            CommandErrorCode::FileNotSaved,
            "NOT_WRITTEN",
        ),
        (
            PACKAGE_PART,
            refused(ErrorCode::StorageUnavailable),
            CommandErrorCode::FileNotSaved,
            "NOT_WRITTEN",
        ),
        (
            PACKAGE_WRITE,
            RequestError::TimedOut,
            CommandErrorCode::BrokerUnavailable,
            "INTERRUPTED",
        ),
    ];
    for (kind, failure, code, reason) in cases {
        let seq = ready.seq();
        lock(&app.broker).failure = Some((kind, failure));
        let command = ready.command(true);
        assert_eq!(app.code(command), Some(code), "{kind}");
        lock(&app.broker).failure = None;
        assert_eq!(app.core.status().activity, None);
        assert_eq!(ready.files(), 0, "{kind}");
        let replaced = u32::from(failure == RequestError::TimedOut);
        assert_eq!(lock(&app.broker).replaced, replaced);
        if replaced == 1 {
            // Com o broker foram-se as chaves.
            app.enter("rui", PASSWORD);
        }
        assert_eq!(ready.seq(), seq + 2);
        let [(started, _), (ended, detail)] = ready.last();
        assert_eq!(started, "PACKAGE_EXPORT_STARTED");
        assert_eq!(ended, "PACKAGE_EXPORT_FAILED");
        assert_eq!(detail["reasonCode"], reason, "{kind}");
    }
    // Nunca por cima do que lá está.
    let name = format!("pacote-FS-2027-0001-{}.zip", ready.seq());
    fs::write(ready.outside.path().join(&name), "outro").unwrap();
    let command = ready.command(true);
    assert_eq!(app.code(command), Some(CommandErrorCode::FileNotSaved));
    let kept = || fs::read_to_string(ready.outside.path().join(&name)).unwrap();
    assert_eq!(kept(), "outro");
    let [(_, detail)] = ready.last();
    assert_eq!(detail["fileLeft"], false);

    // Sem resposta, não se sabe de quem é o ficheiro: não se apaga, nem se diz que não ficou nada.
    let name = format!("pacote-FS-2027-0001-{}.zip", ready.seq());
    fs::write(ready.outside.path().join(&name), "outro").unwrap();
    lock(&app.broker).failure = Some((PACKAGE_BEGIN, RequestError::TimedOut));
    let command = ready.command(true);
    assert_eq!(app.code(command), Some(CommandErrorCode::ExportLeftBehind));
    lock(&app.broker).failure = None;
    assert_eq!(
        fs::read_to_string(ready.outside.path().join(&name)).unwrap(),
        "outro"
    );
    app.enter("rui", PASSWORD);
    let [(_, detail)] = ready.last();
    assert_eq!(detail["fileLeft"], true);
}

#[test]
fn a_package_that_stops_in_the_middle_is_recorded_as_failed() {
    let ready = Ready::new();
    let app = &ready.app;
    ready.export(true);
    let object = Id::random();
    ready.finish(Some(PackageFailure::Altered), Some(object));
    let [(action, detail)] = ready.last();
    assert_eq!(action, "PACKAGE_EXPORT_FAILED");
    assert_eq!(detail["reasonCode"], "ALTERED");
    assert_eq!(detail["cancelledBy"], Value::Null);
    assert_eq!(detail["fileLeft"], false);
    let events = app.events(&ready.id);
    assert_eq!(events.last().unwrap().1.as_deref(), Some("ALTERED"));

    // Outro membro pode pará-lo, e fica o seu nome.
    let member = Command::SetCaseMember(SetCaseMemberInput {
        case_id: ready.id.clone(),
        user_id: app.id_of("eva"),
        member: true,
    });
    assert_eq!(app.code(member), None);
    ready.export(true);
    app.enter("eva", PASSWORD);
    let cancel = || Command::CancelExport(case(&ready.id));
    let stopped = app.code(cancel());
    assert_eq!(stopped, None);
    let package_id = ready.package_id();
    assert_eq!(lock(&app.broker).cancelled, [package_id]);
    ready.finish(Some(PackageFailure::Cancelled), None);
    let [(_, detail)] = ready.last();
    assert_eq!(detail["reasonCode"], "CANCELLED");
    assert!(detail["cancelledBy"].as_str().unwrap().ends_with("(eva)"));
    // Já acabou: não há nada a parar.
    assert_eq!(app.code(cancel()), None);
    assert_eq!(lock(&app.broker).cancelled.len(), 1);

    // O broker morreu com o ficheiro a meio: já não o pode apagar.
    app.enter("rui", PASSWORD);
    let before = ready.files();
    ready.export(true);
    assert_eq!(ready.files(), before + 1);
    app.core.broker_lost("morto");
    assert_eq!(ready.files(), before);
    app.enter("rui", PASSWORD);
    let [(_, detail)] = ready.last();
    assert_eq!(detail["reasonCode"], "INTERRUPTED");
}

/// Ao fechar a aplicação, o broker pára o pacote e pode ainda dizê-lo: não foi ninguém que o cancelou.
#[test]
fn a_package_that_nobody_cancelled_is_interrupted() {
    let ready = Ready::new();
    ready.export(true);
    ready.finish(Some(PackageFailure::Cancelled), None);
    let [(action, detail)] = ready.last();
    assert_eq!(action, "PACKAGE_EXPORT_FAILED");
    assert_eq!(detail["reasonCode"], "INTERRUPTED");
    assert_eq!(detail["cancelledBy"], Value::Null);
}

/// O destino pode desaparecer, ou não deixar apagar: não se diz que não ficou nada.
#[test]
fn a_file_that_may_have_stayed_is_never_denied() {
    let ready = Ready::new();
    let app = &ready.app;
    let left = || {
        let events = app.custody(&ready.id).unwrap().events;
        events.last().unwrap().file_left
    };
    ready.export(true);
    let finished = PackageFinished {
        package_id: ready.package_id(),
        failure: Some(PackageFailure::NotWritten),
        object_id: None,
        size_bytes: 0,
        file_left: true,
    };
    app.event(PACKAGE_FINISHED, &finished);
    app.end(finished.package_id);
    assert!(left());
    fs::remove_dir_all(ready.outside.path()).unwrap();

    // Agora sem o broker, e com a pen já fora do computador.
    fs::create_dir(ready.outside.path()).unwrap();
    ready.export(true);
    fs::remove_dir_all(ready.outside.path()).unwrap();
    app.core.broker_lost("morto");
    app.enter("rui", PASSWORD);
    assert!(left());
}

/// O que o broker já deu por completo saiu, mesmo que ele morra logo a seguir.
#[test]
fn a_finished_package_survives_the_death_of_the_broker() {
    let ready = Ready::new();
    let done = ready.export(true);
    let finished = PackageFinished {
        package_id: ready.package_id(),
        failure: None,
        object_id: None,
        size_bytes: 9,
        file_left: false,
    };
    let other = PackageFinished {
        package_id: Id::random(),
        failure: Some(PackageFailure::Missing),
        ..finished
    };
    ready.app.event(PACKAGE_FINISHED, &finished);
    // De outro pacote: não conta.
    ready.app.event(PACKAGE_FINISHED, &other);
    ready.app.core.broker_lost("morto");
    assert!(ready.outside.path().join(done.file).exists());
    ready.app.enter("rui", PASSWORD);
    let [(action, detail)] = ready.last();
    assert_eq!(action, "PACKAGE_EXPORTED");
    assert_eq!(detail["sizeBytes"], 9);
}

/// Enquanto se enviava o relatório para uma pen lenta, tudo o resto podia mudar.
#[test]
fn what_changed_while_sending_stops_the_package() {
    let ready = Ready::new();
    let app = &ready.app;
    let user = app.id_of("rui");
    let start = |user: &str, file: &str| {
        let path = ready.outside.path().join(file);
        let id = ready.package_id();
        let mut work = lock(&app.core.work);
        let sent = Ok(Some(Secret::from("x".to_owned())));
        let started = app
            .core
            .start_package(&mut work, id, user, sent, true, &path);
        started.map(|_| ()).map_err(|error| error.code)
    };
    let done = ready.export(true);
    let cancel = Command::CancelExport(case(&ready.id));
    assert_eq!(app.code(cancel), None);
    let cancelled = Err(CommandErrorCode::ExportCancelled);
    assert_eq!(start(&user, &done.file), cancelled);
    assert_eq!(ready.files(), 0);
    let [(_, detail)] = ready.last();
    assert_eq!(detail["reasonCode"], "CANCELLED");

    // O código é de quem pediu o pacote, e de mais ninguém.
    let done = ready.export(true);
    let refused = Err(CommandErrorCode::NotAuthenticated);
    assert_eq!(start("outra pessoa", &done.file), refused);
    assert_eq!(ready.files(), 0);
    let [(_, detail)] = ready.last();
    assert_eq!(detail["reasonCode"], "INTERRUPTED");

    let done = ready.export(true);
    ready.app.core.interrupt_import(&mut lock(&app.core.work));
    fs::write(ready.outside.path().join(&done.file), "resto").unwrap();
    let gone = Err(CommandErrorCode::BrokerUnavailable);
    assert_eq!(start(&user, &done.file), gone);
    assert_eq!(ready.files(), 0);
}
