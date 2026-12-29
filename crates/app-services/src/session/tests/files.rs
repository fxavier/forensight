use package_format::Identification;
use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, wire::Encoder};
use protocol::{INGEST_PROGRESS, IngestProgress, ParseStop, Parser};

use super::{
    analyses::cut,
    exports::{mark, read as read_report},
    *,
};
use crate::command::{Activity, ActivityKind, FileTotalsView, FilesInput, FilesView, JobStatus};

/// O que o parser diz de um ficheiro: formato, cifra, prova, entropia e estado. Vazio é NULL.
pub(super) type Said = (
    &'static str,
    &'static str,
    &'static str,
    Option<i64>,
    &'static str,
);
const JPEG: Said = ("JPEG", "NOT_SEEN", "", None, "READ");
const UNREADABLE: Said = ("", "NOT_SEEN", "", None, "UNREADABLE");

/// A saída do parser para estes ficheiros, com o número de cada um. Se `ended`, com o registo de fim.
pub(super) fn output(files: &[(i64, Said)], ended: bool) -> Vec<u8> {
    let mut block = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| block.extend_from_slice(bytes));
    let columns = ["file", "format", "encryption", "proof", "entropy", "state"];
    out.table(Table {
        name: "files",
        previous: false,
        columns: Some(&mut columns.iter().copied()),
    });
    for &(file, (format, encryption, proof, entropy, state)) in files {
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(file),
            page: 1,
            offset: 0,
            truncated: false,
            version: None,
        };
        let text = |text: &'static str| match text {
            "" => Cell::Null,
            text => Cell::Text(text.as_bytes().into()),
        };
        let values = [
            Cell::Int(file),
            text(format),
            text(encryption),
            text(proof),
            entropy.map_or(Cell::Null, Cell::Int),
            text(state),
        ];
        out.row(&meta, &mut values.into_iter());
    }
    out.end(&Summary {
        rows: files.len() as u64,
        ..Summary::default()
    });
    if ended { block } else { cut(block) }
}

/// Um caso com estes ficheiros selados, e a importação deles. A ordem em que se identificam é a dos objetos.
fn sealed(names: &[&str]) -> (App, String, String, Vec<Id>) {
    let names = names.iter().map(|name| (*name).to_owned());
    let (app, id, mut objects) = App::with_sealed(|app, id| app.import_names(id, names));
    let session_id = app.evidence(&id).remove(0).session_id;
    objects.sort_unstable_by_key(|object| String::from(*object));
    (app, id, session_id, objects)
}

pub(super) fn many(count: usize) -> (App, String, String, Vec<Id>) {
    let names: Vec<_> = (0..count).map(|name| format!("{name}.jpg")).collect();
    sealed(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

pub(super) fn identify(case_id: &str, session_id: &str) -> Command {
    Command::IdentifyFiles(ImportInput {
        case_id: case_id.to_owned(),
        session_id: session_id.to_owned(),
    })
}

impl App {
    fn totals(&self, case_id: &str) -> FileTotalsView {
        self.evidence(case_id).remove(0).files.unwrap()
    }

    /// Os objetos do último lote que se enviou.
    fn batch(&self) -> Vec<Id> {
        self.batch_for(Parser::Signature)
    }

    pub(super) fn batch_for(&self, parser: Parser) -> Vec<Id> {
        let broker = lock(&self.broker);
        let sent = broker.parses.last().unwrap();
        assert_eq!(sent.parser, parser);
        assert!(sent.copy.is_none() && sent.backup.is_none());
        let sources = sent.sources.iter();
        sources.map(|one| one.as_ref().unwrap().object_id).collect()
    }

    /// O último lote identificou os primeiros `read`, e acabou assim.
    fn batch_ends(&self, read: usize, stop: Option<ParseStop>) {
        let files: Vec<_> = (1..).map(|file| (file, JPEG)).take(read).collect();
        self.output(self.parsing(), &output(&files, stop.is_none()));
        self.finish(self.parsing(), stop);
    }

    /// Identifica o último lote todo.
    fn batch_read(&self) {
        self.batch_ends(self.batch().len(), None);
    }

    /// O pormenor de cada evento da custódia com este nome.
    pub(super) fn details(&self, case_id: &str, action: &str) -> Vec<Value> {
        let mut work = lock(&self.core.work);
        let case = self
            .core
            .open_case(self.core.db(&mut work.db).unwrap(), case_id);
        let (events, _) = case.unwrap().file.custody().unwrap();
        let events = events.into_iter().map(|event| event.payload);
        events
            .filter(|event| event["action"] == action)
            .map(|event| event["detail"].clone())
            .collect()
    }

    pub(super) fn percent(&self) -> Option<u8> {
        self.core.status().activity.map(|activity| activity.percent)
    }
}

/// FILE-003: a lista filtra pelo que se identificou e pelo nome, sem maiúsculas nem acentos, e diz o que falta.
#[test]
fn the_catalogue_shows_what_is_known_and_what_is_missing() {
    let names = ["Férias PRAIA.jpg", "Férias nota.txt", "base.db"];
    let (app, id, session, objects) = sealed(&names);
    let ask = |change: &dyn Fn(&mut FilesInput)| -> FilesView {
        let mut input = FilesInput {
            case_id: id.clone(),
            ..FilesInput::default()
        };
        change(&mut input);
        match app.core.dispatch(Command::ListFiles(input)) {
            Ok(Reply::Files(view)) => view,
            other => panic!("{other:?}"),
        }
    };
    let paths = |view: &FilesView| -> Vec<String> {
        let paths = view.files.iter().map(|file| file.item.path.clone());
        paths.collect()
    };
    let all = ask(&|_| {});
    assert_eq!((all.total, all.unidentified), (3, 3));
    // O nome do objeto de cada lugar do lote.
    let name = |object: Id| {
        let mut files = all.files.iter().map(|file| &file.item);
        let own = |item: &&crate::command::ImportItemView| {
            item.evidence.as_ref().unwrap().object_id == String::from(object)
        };
        files.find(own).unwrap().path.clone()
    };
    app.core.dispatch(identify(&id, &session)).unwrap();
    app.analysing();
    let found = |object: &Id| match name(*object) {
        name if name.ends_with(".jpg") => ("SQLITE", "NOT_SEEN", "", None, "READ"),
        name if name.ends_with(".txt") => ("UNKNOWN", "POSSIBLE", "", Some(7990), "READ"),
        _ => UNREADABLE,
    };
    let files: Vec<_> = (1..).zip(objects.iter().map(found)).collect();
    app.output(app.parsing(), &output(&files, true));
    app.finish(app.parsing(), None);

    let photo = paths(&all).into_iter().find(|path| path.ends_with(".jpg"));
    let photo = photo.unwrap();
    for change in [
        &(|input: &mut FilesInput| input.category = Some("DATABASE".to_owned()))
            as &dyn Fn(&mut FilesInput),
        &|input| input.mismatched = true,
        &|input| input.name = "  ferias praia ".to_owned(),
    ] {
        let view = ask(change);
        assert_eq!((paths(&view), view.unidentified), (vec![photo.clone()], 1));
        let evidence = view.files[0].item.evidence.as_ref().unwrap();
        let identity = evidence.identity.as_ref().unwrap();
        assert_eq!(
            (
                &*identity.category,
                &*identity.format,
                &*identity.name_match
            ),
            ("DATABASE", "SQLITE", "MISMATCH")
        );
        assert_eq!(view.files[0].session_id, session);
    }
    let possible = ask(&|input| input.encryption = Some("POSSIBLE".to_owned()));
    assert_eq!(possible.total, 1);
    assert_eq!(ask(&|input| input.name = "praia nota".to_owned()).total, 0);
    assert_eq!(
        ask(&|input| input.category = Some("VIDEO".to_owned())).total,
        0
    );
    let last = all.files[1].entry;
    assert_eq!(ask(&|input| input.after = last).files.len(), 1);
    // A lista da importação diz o mesmo de cada um.
    let items = app.evidence(&id).remove(0).items;
    let identity = |item: &crate::command::ImportItemView| {
        let evidence = item.evidence.as_ref().unwrap();
        evidence.identity.as_ref().map(|own| own.format.clone())
    };
    let mut formats: Vec<_> = items.iter().map(identity).collect();
    formats.sort_unstable();
    assert_eq!(
        formats,
        [None, Some("SQLITE".to_owned()), Some("UNKNOWN".to_owned())]
    );
}

/// Uma lista já lida volta a ler-se num só pedido, mas ninguém pede o caso inteiro de uma vez.
#[test]
fn the_catalogue_gives_as_many_as_asked_up_to_a_ceiling() {
    let (app, id, ..) = many(60);
    for (limit, given) in [(0, 50), (52, 52), (u32::MAX, 55)] {
        let input = FilesInput {
            case_id: id.clone(),
            limit,
            ..FilesInput::default()
        };
        match app.core.dispatch(Command::ListFiles(input)) {
            Ok(Reply::Files(view)) => {
                assert_eq!((view.total, view.files.len()), (60, given), "{limit}");
            }
            other => panic!("{other:?}"),
        }
    }
}

/// FILE-004: quem lê é o conteúdo que escolhe, se se conhece, e a custódia diz como foi. Uma cópia do WhatsApp conhece-se
/// pelo nome, e o que não tem leitor também fica por ele.
#[test]
fn the_content_chooses_the_reader_and_custody_says_so() {
    let names = ["foto.jpg", "sem nome", "msgstore.db.crypt14", "a.json"];
    let (app, id, session, objects) = sealed(&names);
    let analyse = |object: Id| {
        Command::StartProcessing(StartProcessingInput {
            case_id: id.clone(),
            object_id: object.into(),
            password: None,
            key_object_id: None,
        })
    };
    let items = app.evidence(&id).remove(0).items;
    let path = |object: &Id| {
        let own = String::from(*object);
        let mut items = items.iter();
        let item = items.find(|item| item.evidence.as_ref().unwrap().object_id == own);
        item.unwrap().path.clone()
    };
    let object = |end: &str| *objects.iter().find(|one| path(one).ends_with(end)).unwrap();
    let read = |end: &str| {
        assert_eq!(app.code(analyse(object(end))), None, "{end}");
        let parser = lock(&app.broker).parses.last().unwrap().parser;
        app.finish(app.parsing(), Some(ParseStop::Cancelled));
        let started = app.details(&id, "ANALYSIS_STARTED").pop().unwrap();
        assert_eq!(started["parser"], parser.as_str());
        (parser, started["chosenBy"].as_str().unwrap().to_owned())
    };
    let by = |parser, chosen: &str| (parser, chosen.to_owned());
    assert_eq!(read("foto.jpg"), by(Parser::Exif, "NAME"));
    let before = app.details(&id, "ANALYSIS_STARTED");

    app.core.dispatch(identify(&id, &session)).unwrap();
    app.analysing();
    let format = |object: &Id| match &*path(object) {
        name if name.ends_with(".jpg") => "SQLITE",
        name if name.ends_with(".json") => "ZIP",
        _ => "JPEG",
    };
    let files: Vec<_> = (1..)
        .zip(
            objects
                .iter()
                .map(|one| (format(one), "NOT_SEEN", "", None, "READ")),
        )
        .collect();
    app.output(app.parsing(), &output(&files, true));
    app.finish(app.parsing(), None);
    let own = app.details(&id, "ANALYSIS_STARTED").pop().unwrap();
    assert!(own["chosenBy"].is_null(), "nothing was chosen");

    assert_eq!(read("foto.jpg"), by(Parser::Sqlite, "CONTENT"));
    assert_eq!(read("sem nome"), by(Parser::Exif, "CONTENT"));
    assert_eq!(read("a.json"), by(Parser::Json, "NAME"));
    // São as duas que o conteúdo diz que são imagens. A que só tem o nome de uma é uma base, e fica de fora.
    let images = Command::ReadImages(crate::command::ReadImagesInput {
        case_id: id.clone(),
        session_id: session.clone(),
    });
    app.core.dispatch(images).unwrap();
    assert_eq!(lock(&app.broker).parses.last().unwrap().sources.len(), 2);
    app.finish(app.parsing(), Some(ParseStop::Cancelled));
    let own = app.details(&id, "ANALYSIS_STARTED").pop().unwrap();
    assert_eq!(own["chosenBy"], "CONTENT");
    assert_eq!(read(".crypt14"), by(Parser::Sqlite, "NAME"));
    assert!(lock(&app.broker).parses.last().unwrap().copy.is_some());
    // O que já se tinha analisado não muda.
    assert_eq!(app.details(&id, "ANALYSIS_STARTED")[..1], before);
}

/// FILE-002: um pedido só, em lotes que se seguem sozinhos, e na custódia o que leu cada um.
#[test]
fn the_files_of_an_import_are_identified_batch_after_batch() {
    let (app, id, session, objects) = many(9);
    assert_eq!(app.totals(&id).pending, 9);
    assert_eq!(app.code(identify(&id, &session)), None);
    let busy = Some(CommandErrorCode::ImportRunning);
    assert_eq!(app.code(identify(&id, &session)), busy);
    for (count, files) in [(1, &objects[..4]), (2, &objects[4..8]), (3, &objects[8..])] {
        assert_eq!(app.analysing(), count);
        assert_eq!(app.analysing(), count, "one at a time");
        assert_eq!(app.batch(), files);
        // A percentagem é do pedido todo.
        let before = (count - 1) * 4;
        assert_eq!(app.percent(), Some((before * 100 / 9) as u8));
        let progress = IngestProgress {
            session_id: app.parsing(),
            done_bytes: 1,
            total_bytes: 2,
        };
        app.event(INGEST_PROGRESS, &progress);
        let half = (before * 2 + files.len()) * 100 / 18;
        assert_eq!(app.percent(), Some(half as u8));
        app.batch_read();
        assert_eq!(app.totals(&id).pending as usize, 9 - before - files.len());
    }
    assert_eq!(app.analysing(), 3);
    let nothing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(app.code(identify(&id, &session)), nothing);
    assert_eq!(app.totals(&id).identified, 9);

    let jobs = app.jobs(&id);
    let found: Vec<_> = jobs
        .iter()
        .map(|job| (job.files, job.images, job.status, job.gaps))
        .collect();
    let whole = |files| (files, 0, JobStatus::Completed, false);
    assert_eq!(found, [whole(1), whole(4), whole(4)]);
    assert_eq!(jobs[0].parser, "signature");

    let started = app.details(&id, "ANALYSIS_STARTED");
    assert_eq!(started.len(), 3);
    let list: String = objects[..4]
        .iter()
        .map(|&object| format!("{} {}\n", String::from(object), "07".repeat(32)))
        .collect();
    let hash = Sha256Hex::of(list.as_bytes());
    assert_eq!(
        started[0]["files"],
        serde_json::json!({"count": 4, "listSha256": hash.as_str()})
    );
    for one in &started {
        assert_eq!(
            (&one["images"], &one["automatic"]),
            (&Value::Null, &false.into())
        );
        assert_eq!(one["parser"], "signature");
    }
    // De um só, diz-se qual.
    assert_eq!(started[2]["files"], Value::Null);
    assert_eq!(started[2]["object"]["objectId"], *String::from(objects[8]));
}

/// O ecrã diz o que corre e de que caso é, mas o caso só a quem é membro dele.
#[test]
fn the_activity_names_its_case_only_to_the_members() {
    let (app, id, session, _) = many(1);
    assert_eq!(app.code(identify(&id, &session)), None);
    let seen = || app.core.status().activity.unwrap();
    let shown = |case_id| Activity {
        kind: ActivityKind::Identification,
        percent: 0,
        case_id,
    };
    assert_eq!(seen(), shown(Some(id.clone())));
    // Outro membro.
    app.enter("ivo", PASSWORD);
    assert_eq!(seen(), shown(Some(id.clone())));
    // Nem quem administra, nem quem ainda não entrou.
    app.enter("ana", PASSWORD);
    assert_eq!(seen(), shown(None));
    app.core.dispatch(Command::Logout).unwrap();
    assert_eq!(seen(), shown(None));
}

/// Entre dois lotes o ecrã continua a dizer que se está a identificar, mas só a quem espera por isso.
#[test]
fn the_activity_lasts_until_the_last_batch() {
    let (app, id, session, _) = many(9);
    assert_eq!(app.code(identify(&id, &session)), None);
    app.batch_read();
    let running = || lock(&app.core.work).running.is_some();
    let seen = || app.core.status().activity;
    let waiting = Some(Activity {
        kind: ActivityKind::Identification,
        percent: 44,
        case_id: Some(id.clone()),
    });
    assert!(!running());
    assert_eq!(seen(), waiting);

    // Bloqueada, ou com outra pessoa, não vai começar.
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(seen(), None);
    app.enter("ivo", PASSWORD);
    assert_eq!(seen(), None);
    app.core.tick();
    assert!(!running());
    app.enter("rui", PASSWORD);
    app.core.tick();
    assert_eq!(seen(), waiting);

    // O que se faz entretanto diz-se, e depois volta-se ao que falta.
    app.batch_read();
    assert_eq!(app.percent(), Some(88));
    assert_eq!(app.code(super::verifications::verify(&id, None)), None);
    assert_eq!(seen().unwrap().kind, ActivityKind::Verification);
    let (verify_id, _) = app.asked();
    let finished = protocol::IngestFinished {
        session_id: verify_id,
    };
    app.event(protocol::INGEST_FINISHED, &finished);
    assert_eq!(app.percent(), Some(88));

    // Acabou o último: não há mais nada.
    app.core.tick();
    assert!(running());
    app.batch_read();
    assert_eq!(seen(), None);
    assert!(lock(&app.core.work).follow.is_empty());

    // Também acaba quando se cancela, quando já não se pode, e quando o broker morre.
    for end in ["cancel", "void", "broker"] {
        let (app, id, session, _) = many(9);
        assert_eq!(app.code(identify(&id, &session)), None);
        app.batch_read();
        assert_eq!(app.percent(), Some(44), "{end}");
        match end {
            "cancel" => assert_eq!(app.code(Command::CancelJob(case(&id))), None),
            "void" => assert_eq!(app.code(void(&id, &session, "engano")), None),
            _ => {
                app.core.broker_lost("x");
                app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
            }
        }
        app.core.tick();
        assert_eq!(app.percent(), None, "{end}");
        assert_eq!(app.analysing(), 1, "{end}");
    }
}

/// O nome do primeiro ficheiro não decide como se leem todos.
#[test]
fn a_copy_or_a_backup_is_identified_like_any_other_file() {
    for name in [
        "msgstore.db.crypt15",
        "Manifest.db",
        "a.jpg",
        "sms.db",
        "a.json",
    ] {
        let (app, id, session, objects) = sealed(&[name]);
        assert_eq!(app.code(identify(&id, &session)), None, "{name}");
        assert_eq!(app.batch(), objects);
        app.batch_read();
        assert_eq!(app.totals(&id).identified, 1, "{name}");
        assert_eq!(app.details(&id, "ANALYSIS_STARTED")[0]["copy"], Value::Null);
    }
}

/// FILE-001: os totais de uma importação, para quem a pode ver.
#[test]
fn the_totals_say_what_the_files_are() {
    let zip = ("ZIP", "ENCRYPTED", "ZIP_ENTRY", None, "READ");
    let part = ("PDF", "NOT_SEEN", "", None, "PARTIAL");
    let odd = ("UNKNOWN", "POSSIBLE", "", Some(7990), "READ");
    let empty = ("EMPTY", "NOT_SEEN", "", None, "READ");
    let webp = ("WEBP", "NOT_SEEN", "", None, "READ");
    // Todos com o mesmo nome a menos do número: assim não importa a ordem.
    let (app, id, session, _) = many(8);
    assert_eq!(app.code(identify(&id, &session)), None);
    let first = [(1, JPEG), (2, zip), (3, part), (4, odd)];
    app.output(app.parsing(), &output(&first, true));
    app.finish(app.parsing(), None);
    assert_eq!(app.analysing(), 2);
    let second = [(1, empty), (2, webp), (3, UNREADABLE), (4, JPEG)];
    app.output(app.parsing(), &output(&second, true));
    app.finish(app.parsing(), None);

    let check = |totals: &FileTotalsView| {
        let expected = FileTotalsView {
            identified: 7,
            pending: 1,
            unreadable: 1,
            empty: 1,
            mismatched: 3,
            encrypted: 1,
            possible: 1,
            partial: 1,
            categories: totals.categories.clone(),
            ..FileTotalsView::default()
        };
        assert_eq!(*totals, expected);
        let of = |one: &crate::command::FileCategoryView| (one.category.clone(), one.count);
        let categories: Vec<_> = totals.categories.iter().map(of).collect();
        let expected = [
            ("IMAGE", 3),
            ("DOCUMENT", 1),
            ("ARCHIVE", 1),
            ("UNKNOWN", 1),
            ("EMPTY", 1),
        ];
        assert_eq!(
            categories,
            expected.map(|(one, count)| (one.to_owned(), count))
        );
    };
    check(&app.totals(&id));

    for role in [Role::Admin, Role::Reviewer, Role::Operator] {
        let refused = identify(&id, &session).check(SessionState::Active(role));
        assert_eq!(refused.unwrap_err().code, CommandErrorCode::Forbidden);
    }
    let list = Command::ListEvidence(case(&id));
    assert!(list.check(SessionState::Active(Role::Reviewer)).is_ok());
    // Quem importou vê os totais, e não manda identificar. O administrador não faz uma coisa nem outra.
    let forbidden = Some(CommandErrorCode::Forbidden);
    app.enter("ivo", PASSWORD);
    check(&app.totals(&id));
    assert_eq!(app.code(identify(&id, &session)), forbidden);
    app.enter("ana", PASSWORD);
    assert_eq!(app.code(identify(&id, &session)), forbidden);
    assert_eq!(app.code(Command::ListEvidence(case(&id))), forbidden);

    // O que não se leu volta a pedir-se. Anulada a importação, não se vê nem se pede.
    app.enter("rui", PASSWORD);
    assert_eq!(app.code(identify(&id, &session)), None);
    assert_eq!(app.batch().len(), 1);
    app.batch_read();
    assert_eq!(
        (app.totals(&id).pending, app.totals(&id).unreadable),
        (0, 0)
    );
    assert_eq!(app.code(void(&id, &session, "engano")), None);
    assert_eq!(app.evidence(&id)[0].files, None);
    let nothing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(app.code(identify(&id, &session)), nothing);
    assert_eq!(app.jobs(&id), []);
}

/// O relatório não diz que ninguém tentou quando a leitura falhou, nem perde o que já se sabia.
#[test]
fn a_marked_file_that_could_not_be_read_is_not_shown_as_untried() {
    let (app, id, session, objects) = many(3);
    for object in &objects {
        assert_eq!(app.code(mark(&id, &String::from(*object), true, "")), None);
    }
    let outside = tempfile::tempdir().unwrap();
    let said = || {
        let done = app.export(&id, &[&session], outside.path());
        let (_, report) = read_report(outside.path(), &done);
        let files = report.marked_files.unwrap();
        let of = |object: &Id| {
            let own = files
                .iter()
                .find(|one| one.object_id == String::from(*object));
            let own = own.unwrap();
            (
                own.identification,
                own.format.clone(),
                own.encryption.clone(),
            )
        };
        objects.iter().map(of).collect::<Vec<_>>()
    };
    let jpeg = || {
        let some = |text: &str| Some(text.to_owned());
        (Identification::Read, some("JPEG"), some("NOT_SEEN"))
    };
    let pending = (Identification::Pending, None, None);
    let unreadable = (Identification::Unreadable, None, None);
    assert_eq!(said(), [pending.clone(), pending.clone(), pending.clone()]);

    // O último não chegou a ser visto: a análise parou antes dele.
    assert_eq!(app.code(identify(&id, &session)), None);
    let files = [(1, JPEG), (2, UNREADABLE)];
    app.output(app.parsing(), &output(&files, false));
    app.finish(app.parsing(), Some(ParseStop::Cancelled));
    assert_eq!(said(), [jpeg(), unreadable, pending]);
}

/// O que não se consegue ler não prende os outros, e tenta-se uma vez em cada pedido.
#[test]
fn an_unreadable_file_is_tried_once_in_each_request() {
    let (app, id, session, objects) = many(6);
    for request in 0..2 {
        assert_eq!(app.code(identify(&id, &session)), None);
        for files in [&objects[..4], &objects[4..]] {
            assert_eq!(app.batch(), files, "{request}");
            let said: Vec<_> = (1..)
                .zip(files)
                .map(|(file, _)| (file, UNREADABLE))
                .collect();
            app.output(app.parsing(), &output(&said, true));
            app.finish(app.parsing(), None);
            app.core.tick();
        }
        assert_eq!(app.analysing(), 2 * (request + 1));
        let totals = app.totals(&id);
        assert_eq!((totals.pending, totals.unreadable), (6, 6));
    }
}

#[test]
fn cancelling_stops_every_batch_and_keeps_what_was_read() {
    let (app, id, session, objects) = many(9);
    assert_eq!(app.code(identify(&id, &session)), None);
    app.batch_read();
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.code(Command::CancelJob(case(&id))), None);
    app.batch_ends(1, Some(ParseStop::Cancelled));
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.totals(&id).pending, 4);
    let ended = app.details(&id, "ANALYSIS_INCOMPLETE");
    assert_eq!(ended[0]["reasonCode"], "CANCELLED");
    assert!(ended[0]["cancelledBy"].is_string());

    // Também entre dois lotes, e quando o broker morre.
    assert_eq!(app.code(identify(&id, &session)), None);
    assert_eq!(app.batch(), objects[5..]);
    app.batch_ends(1, Some(ParseStop::Time));
    assert_eq!(app.code(Command::CancelJob(case(&id))), None);
    assert_eq!(app.analysing(), 3);
    assert_eq!(app.code(identify(&id, &session)), None);
    app.core.broker_lost("x");
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert_eq!(app.analysing(), 4);
    // Pedir outra vez continua de onde ficou.
    assert_eq!(app.code(identify(&id, &session)), None);
    assert_eq!(app.batch(), objects[6..]);
}

/// Com a sessão bloqueada o cofre não abre: o lote que corre acaba, e o seguinte espera pela mesma pessoa.
#[test]
fn the_next_batch_waits_for_who_asked_and_holds_nobody() {
    let (app, id, session, objects) = many(9);
    assert_eq!(app.code(identify(&id, &session)), None);
    app.core.dispatch(Command::Lock).unwrap();
    app.batch_read();
    assert_eq!(app.analysing(), 1);
    app.enter("eva", PASSWORD);
    assert_eq!(app.analysing(), 1);
    assert_eq!(app.percent(), None);
    app.enter("rui", PASSWORD);
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.batch(), objects[4..8]);

    // Pedir outra vez entre dois lotes não faz uma segunda fila.
    app.batch_read();
    assert_eq!(app.code(identify(&id, &session)), None);
    assert_eq!(lock(&app.core.work).follow.len(), 1);
    app.batch_read();
    assert_eq!(app.analysing(), 3);
    assert_eq!(app.totals(&id).pending, 0);
    assert!(lock(&app.core.work).follow.is_empty());
}

/// As mensagens de um telefone não esperam que se identifiquem os ficheiros todos.
#[test]
fn answers_come_before_the_next_batch_of_files() {
    let (app, id, session, _) = many(9);
    assert_eq!(app.code(identify(&id, &session)), None);
    let answers = super::analyses::answering;
    let plan = {
        app.batch_read();
        let plan = answers(&app, &id);
        app.sealed(&imports::item_ready(&plan, 1));
        app.event(protocol::INGEST_FINISHED, &imports::finished(&plan));
        plan
    };
    assert_eq!(plan.items.len(), 3);
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.jobs(&id)[0].path, "content://sms");
    app.finish(app.parsing(), Some(ParseStop::Time));
    // A fila das respostas acaba, e só depois seguem os ficheiros.
    app.core.tick();
    assert_eq!(app.analysing(), 3);
    assert_eq!(app.batch().len(), 4);
}

/// Identificar uma resposta não é lê-la: continua a poder analisar-se.
#[test]
fn an_identified_answer_is_still_analysed() {
    let (app, id) = super::analyses::answered();
    // Os contactos seguem-se sozinhos: param-se, e a fila deles com eles.
    app.analysing();
    assert_eq!(app.code(Command::CancelJob(case(&id))), None);
    app.finish(app.parsing(), Some(ParseStop::Cancelled));
    let session = app.evidence(&id).remove(0).session_id;
    assert_eq!(app.code(identify(&id, &session)), None);
    let text = ("TEXT", "NOT_SEEN", "", None, "READ");
    app.output(
        app.parsing(),
        &output(&[(1, text), (2, text), (3, text)], true),
    );
    app.finish(app.parsing(), None);
    assert_eq!(app.totals(&id).no_extension, 3);
    app.core.tick();
    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
}

/// Dois maus seguidos não prendem os que vêm depois.
#[test]
fn two_bad_neighbours_do_not_hold_the_others() {
    let (app, id, session, objects) = many(9);
    assert_eq!(app.code(identify(&id, &session)), None);
    let mut sizes = Vec::new();
    while sizes.len() < 20 && lock(&app.core.work).running.is_some() {
        let batch = app.batch();
        sizes.push(batch.len());
        match batch.iter().position(|one| objects[..2].contains(one)) {
            Some(at) => app.batch_ends(at.min(1), Some(ParseStop::Crashed)),
            None => app.batch_read(),
        }
        app.core.tick();
    }
    assert_eq!(sizes, [4, 2, 1, 1, 1, 2, 4]);
    let totals = app.totals(&id);
    assert_eq!((totals.identified, totals.pending), (7, 2));
}

/// Um ficheiro que faz falhar o parser fica sozinho, salta-se, e os outros identificam-se.
#[test]
fn a_file_that_breaks_the_parser_does_not_stop_the_others() {
    let (app, id, session, objects) = many(9);
    let bad = objects[5];
    assert_eq!(app.code(identify(&id, &session)), None);
    let mut sizes = Vec::new();
    while sizes.len() < 20 && lock(&app.core.work).running.is_some() {
        let batch = app.batch();
        sizes.push(batch.len());
        // O que já saiu antes da falha perdeu-se, menos o primeiro.
        match batch.iter().position(|&object| object == bad) {
            Some(at) => app.batch_ends(at.min(1), Some(ParseStop::Crashed)),
            None => app.batch_read(),
        }
        app.core.tick();
    }
    // 0-3; 4-7 falha depois do 4; 5-6 falha; 5 falha sozinho; 6; 7-8.
    assert_eq!(sizes, [4, 4, 2, 1, 1, 2]);
    let totals = app.totals(&id);
    assert_eq!((totals.identified, totals.pending), (8, 1));
    assert!(lock(&app.core.work).follow.is_empty());
    // Voltar a pedir só tenta esse.
    assert_eq!(app.code(identify(&id, &session)), None);
    assert_eq!(app.batch(), [bad]);
}

/// Se falham todos, o problema não é dos ficheiros: não se fazem milhares de análises falhadas.
#[test]
fn a_parser_that_always_breaks_ends_the_chain() {
    let (app, id, session, _) = many(12);
    assert_eq!(app.code(identify(&id, &session)), None);
    let mut sizes = Vec::new();
    while sizes.len() < 20 && lock(&app.core.work).running.is_some() {
        sizes.push(app.batch().len());
        app.finish(app.parsing(), Some(ParseStop::WorkerFailed));
        app.core.tick();
    }
    assert_eq!(sizes, [4, 2, 1, 1, 1, 1, 1, 1, 1, 1]);
    assert_eq!(app.totals(&id).pending, 12);
}

/// Oito maus seguidos fazem desistir, mas o pedido seguinte continua depois deles, e o outro volta a eles.
#[test]
fn many_bad_neighbours_only_hold_one_request() {
    let (app, id, session, objects) = many(20);
    let ask = || {
        assert_eq!(app.code(identify(&id, &session)), None);
        let first = app.batch()[0];
        let mut batches = 0;
        while batches < 60 && lock(&app.core.work).running.is_some() {
            batches += 1;
            let batch = app.batch();
            match batch.iter().position(|one| objects[1..9].contains(one)) {
                Some(at) => app.batch_ends(at.min(1), Some(ParseStop::Crashed)),
                None => app.batch_read(),
            }
            app.core.tick();
        }
        let totals = app.totals(&id);
        (first, totals.identified, totals.pending)
    };
    assert_eq!(ask(), (objects[0], 1, 19));
    assert_eq!(ask(), (objects[9], 12, 8));
    assert_eq!(ask(), (objects[1], 12, 8));
}

/// Com o trabalho a meio, quem sai do caso deixa de saber qual é, e quem entra passa a saber.
#[test]
fn the_activity_follows_the_members_of_the_case() {
    let (app, id, session, _) = many(1);
    assert_eq!(app.code(identify(&id, &session)), None);
    for (name, member) in [("eva", true), ("ivo", false)] {
        assert_eq!(app.code(set_member(&id, &app.id_of(name), member)), None);
    }
    for (name, told) in [("eva", Some(id.clone())), ("ivo", None)] {
        app.enter(name, PASSWORD);
        assert_eq!(app.core.status().activity.unwrap().case_id, told, "{name}");
    }
}

/// Sem disco, ou com o cofre alterado, o lote seguinte acabava da mesma maneira.
#[test]
fn a_batch_that_was_not_stored_ends_the_chain() {
    for stop in [
        ParseStop::NotStored,
        ParseStop::Cancelled,
        ParseStop::Altered,
    ] {
        let (app, id, session, _) = many(9);
        assert_eq!(app.code(identify(&id, &session)), None);
        app.batch_ends(2, Some(stop));
        assert_eq!(app.analysing(), 1, "{stop:?}");
        assert!(lock(&app.core.work).follow.is_empty());
    }
}

/// O que o parser diz não é de confiança: o que não se conhece não se guarda, e fica por identificar.
#[test]
fn what_a_parser_cannot_say_is_never_stored() {
    let odd = |said: Said| vec![(1, said)];
    for files in [
        odd(("EXE", "NOT_SEEN", "", None, "READ")),
        odd(("JPEG", "SIM", "", None, "READ")),
        odd(("JPEG", "NOT_SEEN", "", None, "LIDO")),
        odd(("ZIP", "ENCRYPTED", "PORQUE_SIM", None, "READ")),
        odd(("ZIP", "ENCRYPTED", "", None, "READ")),
        odd(("ZIP", "NOT_SEEN", "ZIP_ENTRY", None, "READ")),
        odd(("ZIP", "POSSIBLE", "", None, "READ")),
        odd(("UNKNOWN", "NOT_SEEN", "", Some(8001), "READ")),
        odd(("UNKNOWN", "NOT_SEEN", "", Some(-1), "READ")),
        odd(("JPEG", "NOT_SEEN", "", None, "UNREADABLE")),
        odd(("", "NOT_SEEN", "", None, "READ")),
        odd(("", "POSSIBLE", "", None, "UNREADABLE")),
        vec![
            (0, JPEG),
            (-1, JPEG),
            (9, JPEG),
            (i64::MIN, JPEG),
            (i64::MAX, JPEG),
        ],
    ] {
        let (app, id, session, _) = many(2);
        assert_eq!(app.code(identify(&id, &session)), None);
        // O segundo está bem, e veio duas vezes.
        let good = [(2, JPEG), (2, JPEG)];
        let files = [&files[..], &good].concat();
        app.output(app.parsing(), &output(&files, true));
        app.finish(app.parsing(), None);
        let totals = app.totals(&id);
        assert_eq!((totals.identified, totals.pending), (1, 1), "{files:?}");
        assert_eq!(totals.unreadable, 0, "{files:?}");
    }
}
