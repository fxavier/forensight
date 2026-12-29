use parser_sqlite::{
    Meta, Origin, Place, Sink as _, Summary, Table, Value as Cell, Version, Warn, wire::Encoder,
};
use protocol::{OpenedCopy, PARSE_FINISHED, PARSE_OUTPUT, ParseFinished, ParseOutput, ParseStop};

use storage_sqlite::{AnalysisChange, AnalysisEnd, Batch, CustodyEvent, InputRole, NewAnalysis};

use super::*;
use crate::command::{
    ActivityKind, ArtifactKind, ArtifactsInput, BesideState, CompareInput, ComparisonView,
    ImagesInput, JobStatus, JobView, ParsedView, ReadImagesInput, RowView, VersionView,
};

pub(super) fn analyse(case_id: &str, object_id: Id) -> Command {
    Command::StartProcessing(StartProcessingInput {
        case_id: case_id.to_owned(),
        object_id: String::from(object_id),
        password: None,
        key_object_id: None,
    })
}

/// O que o parser diz de uma tabela com uma linha viva, uma recuperada e outra sem tabela.
fn block(ended: bool) -> Vec<u8> {
    block_with(ended, Warn::WalInvalidTail)
}

fn block_with(ended: bool, warning: Warn) -> Vec<u8> {
    let mut block = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| block.extend_from_slice(bytes));
    let mut columns = ["_id", "body"].iter().copied();
    out.table(Table {
        name: "sms",
        previous: false,
        columns: Some(&mut columns),
    });
    for (origin, table, rowid, text) in [
        (Origin::Live, Some(0), Some(1), "viva"),
        (Origin::Recovered, Some(0), Some(2), "apagada"),
        (Origin::Recovered, None, None, "de quem?"),
    ] {
        let meta = Meta {
            origin,
            table,
            rowid,
            page: 3,
            offset: 7,
            truncated: false,
            version: None,
        };
        let text = Cell::Text(text.as_bytes().into());
        out.row(&meta, &mut [Cell::Null, text].into_iter());
    }
    out.warn(warning, None, 0, 5);
    out.end(&Summary {
        rows: 3,
        warnings: 1,
        ..Summary::default()
    });
    if ended { block } else { cut(block) }
}

/// O mesmo, sem a marca do fim: `e`, seguida de quatro u32 e três u64.
pub(super) fn cut(mut block: Vec<u8>) -> Vec<u8> {
    let end = block.len() - 41;
    assert_eq!(block[end], b'e');
    block.truncate(end);
    block
}

impl App {
    pub(super) fn parsing(&self) -> Id {
        lock(&self.broker).parses.last().unwrap().job_id
    }

    /// Envia o bloco em dois pedaços, como o broker faz com os grandes.
    pub(super) fn output(&self, job_id: Id, block: &[u8]) {
        let (first, last) = block.split_at(block.len() / 2);
        for (more, part) in [(true, first), (false, last)] {
            let data = part.to_vec();
            self.event(PARSE_OUTPUT, &ParseOutput { job_id, more, data });
        }
    }

    pub(super) fn finish(&self, job_id: Id, stop: Option<ParseStop>) {
        self.event(
            PARSE_FINISHED,
            &ParseFinished {
                job_id,
                stop,
                backup: None,
                copy: None,
            },
        );
        self.end(job_id);
    }

    pub(super) fn jobs(&self, case_id: &str) -> Vec<JobView> {
        match self.core.dispatch(Command::ListJobs(case(case_id))) {
            Ok(Reply::Jobs(jobs)) => jobs,
            other => panic!("unexpected {other:?}"),
        }
    }

    pub(super) fn job(&self, case_id: &str, job_id: &str) -> ParsedView {
        let input = JobInput {
            case_id: case_id.to_owned(),
            job_id: job_id.to_owned(),
        };
        match self.core.dispatch(Command::GetJob(input)) {
            Ok(Reply::Job(job)) => *job,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn rows(&self, case_id: &str, job_id: &str, table: Option<u32>, lost: bool) -> Vec<RowView> {
        let input = RowsInput {
            case_id: case_id.to_owned(),
            job_id: job_id.to_owned(),
            table,
            lost,
            after: 0,
        };
        match self.core.dispatch(Command::ListJobRows(input)) {
            Ok(Reply::JobRows(rows)) => rows,
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[test]
fn an_analysis_keeps_every_row_and_where_it_came_from() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    let sources = lock(&app.broker).parses[0].sources.clone();
    assert_eq!(sources[0].as_ref().unwrap().object_id, objects[0]);
    assert_eq!(sources[1], None);
    let activity = app.core.status().activity.unwrap();
    assert_eq!(activity.kind, ActivityKind::Analysis);
    assert_eq!(app.jobs(&id)[0].status, JobStatus::Running);
    // Uma coisa de cada vez.
    let busy = Some(CommandErrorCode::ImportRunning);
    assert_eq!(app.code(analyse(&id, objects[1])), busy);

    // O que chega de outro trabalho não entra neste.
    app.output(Id::random(), &block(true));
    app.output(job_id, &block(true));
    app.finish(job_id, None);
    assert_eq!(app.core.status().activity, None);

    let job = &app.jobs(&id)[0];
    assert_eq!(job.status, JobStatus::Completed);
    assert_eq!(job.object_id, String::from(objects[0]));
    assert_eq!(job.parser_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(job.module_sha256, "09".repeat(32));
    let view = app.job(&id, &job.id);
    let found: Vec<_> = view
        .tables
        .iter()
        .map(|table| (table.name.as_deref(), table.live, table.lost))
        .collect();
    assert_eq!(found, [(Some("sms"), 1, 1), (None, 0, 1)]);
    assert_eq!(view.warnings[0].code, "WAL_INVALID_TAIL");
    assert!(!view.warnings[0].gap && !view.job.gaps);
    assert_eq!(job.journal, BesideState::None);
    let still_live = |table, lost| app.rows(&id, &job.id, table, lost)[0].still_live;
    assert_eq!(still_live(Some(0), false), None);
    assert_eq!(still_live(Some(0), true), Some(false));
    assert_eq!(still_live(None, true), None);
    // As vivas e as recuperadas nunca vêm juntas.
    let texts = |table, lost| -> Vec<_> {
        let rows = app.rows(&id, &job.id, table, lost).into_iter();
        rows.map(|row| (row.origin, row.values[1].text.clone()))
            .collect()
    };
    let row = |origin: &str, text: &str| vec![(origin.to_owned(), text.to_owned())];
    assert_eq!(texts(Some(0), false), row("LIVE", "viva"));
    assert_eq!(texts(Some(0), true), row("RECOVERED", "apagada"));
    assert_eq!(texts(None, true), row("RECOVERED", "de quem?"));

    let events = app.events(&id);
    let names: Vec<_> = events.iter().map(|(name, _)| name.as_str()).collect();
    assert!(
        names.ends_with(&["ANALYSIS_STARTED", "ANALYSIS_COMPLETED"]),
        "{names:?}"
    );
    // Quem só consulta vê os resultados, e não analisa.
    app.enter("ivo", PASSWORD);
    assert_eq!(app.jobs(&id).len(), 1);
    let forbidden = Some(CommandErrorCode::Forbidden);
    assert_eq!(app.code(analyse(&id, objects[0])), forbidden);
    assert_eq!(app.code(Command::CancelJob(case(&id))), forbidden);
}

/// A custódia diz que se deu uma chave e que base estava na cópia, e nunca a chave.
#[test]
fn custody_says_that_a_copy_was_opened_and_never_with_what() {
    let names = ["key", "msgstore.db.crypt15"].map(str::to_owned);
    let (app, id, objects) = App::with_sealed(|app, id| app.import_names(id, names.into_iter()));
    let open = |object: Id, key: Option<&str>, file: Option<Id>| {
        app.code(Command::StartProcessing(StartProcessingInput {
            case_id: id.clone(),
            object_id: String::from(object),
            password: key.map(|key| key.to_owned().into()),
            key_object_id: file.map(String::from),
        }))
    };
    let (file, copy) = (objects[0], objects[1]);
    let refused = Some(CommandErrorCode::NotABackup);
    assert_eq!(open(file, Some("segredo"), None), refused);
    assert_eq!(open(file, None, Some(file)), refused);
    let missing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(open(copy, None, Some(Id::random())), missing);

    let sha256 = Sha256Hex::from_digest(&[5; 32]);
    for (key, file) in [(Some("segredo"), None), (None, Some(file))] {
        assert_eq!(open(copy, key, file), None);
        let job_id = app.parsing();
        let asked = lock(&app.broker)
            .parses
            .last()
            .unwrap()
            .copy
            .clone()
            .unwrap();
        assert_eq!(asked.key.as_ref().map(|key| key.expose()), key);
        assert_eq!(asked.key_file.map(|file| file.object_id), file);
        app.output(job_id, &block(true));
        let finished = ParseFinished {
            job_id,
            stop: None,
            backup: None,
            copy: Some(OpenedCopy {
                sha256: sha256.clone(),
                size_bytes: 9,
            }),
        };
        app.event(PARSE_FINISHED, &finished);
        app.end(job_id);

        let mut work = lock(&app.core.work);
        let case = app.core.open_case(app.core.db(&mut work.db).unwrap(), &id);
        let (events, _) = case.unwrap().file.custody().unwrap();
        let details: Vec<_> = events
            .iter()
            .map(|event| &event.payload["detail"])
            .collect();
        let [.., started, completed] = &details[..] else {
            panic!("no events");
        };
        assert_eq!(started["copy"]["keyGiven"], key.is_some());
        let named = &started["copy"]["keyFile"]["objectId"];
        assert_eq!(named.as_str(), file.map(String::from).as_deref());
        assert_eq!(completed["copy"]["sha256"], *sha256.as_str());
        assert!(!format!("{events:?}").contains("segredo"));
    }
}

/// Uma só análise para todas as imagens: a custódia diz quais, e as que ela não viu voltam a pedir-se.
#[test]
fn the_images_of_an_import_are_one_analysis_and_custody_says_which() {
    let names = ["a.jpg", "b.HEIC", "c.png", "nota.txt"].map(str::to_owned);
    let (app, id, objects) = App::with_sealed(|app, id| app.import_names(id, names.into_iter()));
    let import = || app.evidence(&id).remove(0);
    assert_eq!((import().images, import().unread_images), (3, 3));
    let read = Command::ReadImages(ReadImagesInput {
        case_id: id.clone(),
        session_id: import().session_id,
    });
    assert_eq!(app.code(read), None);
    let parse = lock(&app.broker).parses.last().unwrap().clone();
    assert_eq!(parse.parser, protocol::Parser::Exif);
    let asked: Vec<Id> = parse
        .sources
        .iter()
        .map(|source| source.as_ref().unwrap().object_id)
        .collect();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|asked| objects.contains(asked)));

    // Parou depois da segunda.
    let mut data = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| data.extend_from_slice(bytes));
    for (name, columns) in [
        ("images", &["image", "format", "tags", "state"][..]),
        ("exif", &["image", "block", "group", "tag", "name", "value"]),
    ] {
        out.table(Table {
            name,
            previous: false,
            columns: Some(&mut columns.iter().copied()),
        });
    }
    let text = |text: &'static str| Cell::Text(text.as_bytes().into());
    let mut row = |table, image, cells: &[Cell<'static>]| {
        let meta = Meta {
            origin: Origin::Live,
            table: Some(table),
            rowid: None,
            page: image,
            offset: 0,
            truncated: false,
            version: None,
        };
        let first = Cell::Int(image.into());
        out.row(
            &meta,
            &mut std::iter::once(first).chain(cells.iter().cloned()),
        );
    };
    let date = text("2025:03:07 18:21:05");
    let one = Cell::Int(1);
    row(
        1,
        1,
        &[one, text("exif"), Cell::Int(0x9003), Cell::Null, date],
    );
    // O fuso de outra imagem do mesmo ficheiro não é o desta.
    let (other, zone) = (Cell::Int(2), text("+02:00"));
    row(
        1,
        1,
        &[other, text("exif"), Cell::Int(0x9011), Cell::Null, zone],
    );
    row(0, 1, &[text("JPEG"), Cell::Int(1), text("READ")]);
    row(0, 2, &[Cell::Null, Cell::Int(0), text("UNREADABLE")]);
    out.end(&Summary::default());
    let data = cut(data);
    app.output(parse.job_id, &data);
    app.finish(parse.job_id, Some(ParseStop::Time));

    let job = app.jobs(&id).remove(0);
    assert_eq!((job.images, job.status), (3, JobStatus::Incomplete));
    let images = ImagesInput {
        case_id: id.clone(),
        job_id: job.id.clone(),
        skip: 0,
    };
    let Ok(Reply::Images(images)) = app.core.dispatch(Command::ListImages(images)) else {
        panic!("no images");
    };
    let of = |at: usize| (images[at].number, images[at].object_id.clone());
    assert_eq!(of(0), (1, String::from(asked[0])));
    assert_eq!(of(1), (2, String::from(asked[1])));
    // Sem o fuso não se inventa uma hora em UTC.
    assert_eq!(images[0].taken_raw.as_deref(), Some("2025:03:07 18:21:05"));
    assert_eq!(images[0].taken_ms, None);
    assert_eq!((images.len(), import().unread_images), (2, 2));

    let mut work = lock(&app.core.work);
    let opened = app.core.open_case(app.core.db(&mut work.db).unwrap(), &id);
    let (events, _) = opened.unwrap().file.custody().unwrap();
    let started = events.iter().rev().nth(1).unwrap();
    let detail = &started.payload["detail"]["images"];
    let list: String = asked
        .iter()
        .map(|&asked| format!("{} {}\n", String::from(asked), "07".repeat(32)))
        .collect();
    assert_eq!(detail["count"], 3);
    assert_eq!(
        detail["listSha256"],
        *Sha256Hex::of(list.as_bytes()).as_str()
    );
}

/// Só está completa se o parser o disse e o broker também.
#[test]
fn an_analysis_cut_short_says_so_and_keeps_what_it_read() {
    let (app, id, objects) = App::with_evidence();
    type End = fn(&App, Id);
    let ends: [(bool, End, JobStatus, Option<&str>); 6] = [
        // Chegou ao fim, mas o registo de fim não veio.
        (
            false,
            |app, job| app.finish(job, None),
            JobStatus::Incomplete,
            Some("NO_END"),
        ),
        // O registo de fim veio, mas o processo não acabou bem.
        (
            true,
            |app, job| app.finish(job, Some(ParseStop::Crashed)),
            JobStatus::Incomplete,
            Some("CRASHED"),
        ),
        (
            false,
            |app, job| app.finish(job, Some(ParseStop::Altered)),
            JobStatus::Incomplete,
            Some("ALTERED"),
        ),
        (
            true,
            |app, job| app.end(job),
            JobStatus::Incomplete,
            Some("INTERRUPTED"),
        ),
        (
            true,
            |app, _| assert!(app.core.broker_lost("morto")),
            JobStatus::Incomplete,
            Some("INTERRUPTED"),
        ),
        (
            true,
            |app, _| app.core.close(),
            JobStatus::Incomplete,
            Some("INTERRUPTED"),
        ),
    ];
    for (ended, end, status, reason) in ends {
        app.enter("rui", PASSWORD);
        assert_eq!(app.code(analyse(&id, objects[0])), None);
        let job_id = app.parsing();
        app.output(job_id, &block(ended));
        end(&app, job_id);
        app.enter("rui", PASSWORD);
        let job = app.jobs(&id).remove(0);
        assert_eq!(job.id, String::from(job_id));
        assert_eq!((job.status, job.stop_reason.as_deref()), (status, reason));
        assert_eq!(app.job(&id, &job.id).tables[0].live, 1, "{reason:?}");
        assert_eq!(app.events(&id).last().unwrap().0, "ANALYSIS_INCOMPLETE");
    }
}

/// Dizer que uma linha já não está na base, sem a ter lido toda, seria inventar uma eliminação.
#[test]
fn what_was_not_read_in_full_is_not_said_to_be_gone() {
    let (app, id, objects) = App::with_evidence();
    for (warning, stop, gaps, still_live) in [
        (Warn::FreelistBroken, None, true, Some(false)),
        (Warn::BadCell, None, true, None),
        (Warn::WalBroken, None, true, None),
        (Warn::WalInvalidTail, Some(ParseStop::Time), false, None),
    ] {
        assert_eq!(app.code(analyse(&id, objects[0])), None);
        let job_id = app.parsing();
        app.output(job_id, &block_with(true, warning));
        app.finish(job_id, stop);
        let job = app.jobs(&id).remove(0);
        assert_eq!(job.gaps, gaps, "{warning:?}");
        let rows = app.rows(&id, &job.id, Some(0), true);
        assert_eq!(rows[0].still_live, still_live, "{warning:?}");
    }
}

#[test]
fn a_piece_that_never_ended_leaves_the_analysis_incomplete() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    app.output(job_id, &block(true));
    let (more, data) = (true, vec![b'r']);
    app.event(PARSE_OUTPUT, &ParseOutput { job_id, more, data });
    app.finish(job_id, None);
    assert_eq!(app.jobs(&id)[0].status, JobStatus::Incomplete);
}

#[test]
fn a_case_is_not_closed_during_its_analysis() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    let busy = Some(CommandErrorCode::ImportRunning);
    assert_eq!(app.close(&id), busy);
    app.enter("rui", PASSWORD);
    app.finish(job_id, Some(ParseStop::Cancelled));
    assert_eq!(app.close(&id), None);
}

#[test]
fn output_that_is_not_the_parsers_stops_the_analysis() {
    let (app, id, objects) = App::with_evidence();
    let good = block(true);
    for bad in [vec![b"?".to_vec()], vec![good.clone(), good]] {
        assert_eq!(app.code(analyse(&id, objects[0])), None);
        let job_id = app.parsing();
        for data in bad {
            let more = false;
            app.event(PARSE_OUTPUT, &ParseOutput { job_id, more, data });
        }
        // O broker é mandado parar, e o que ele diz depois não esconde a razão.
        assert_eq!(lock(&app.broker).cancelled.last(), Some(&job_id));
        app.finish(job_id, Some(ParseStop::Cancelled));
        let job = app.jobs(&id).remove(0);
        assert_eq!(job.stop_reason.as_deref(), Some("MALFORMED"));
    }
}

#[test]
fn an_analysis_is_cancelled_by_who_may_analyse() {
    let (app, id, objects) = App::with_evidence();
    let cancel = || Command::CancelJob(case(&id));
    // Sem nada a correr, não há nada a parar.
    assert_eq!(app.code(cancel()), None);
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    // Parar outra coisa não a para.
    assert_eq!(app.code(Command::CancelImport(case(&id))), None);
    assert_eq!(app.code(Command::CancelVerification(case(&id))), None);
    assert!(lock(&app.broker).cancelled.is_empty());
    assert_eq!(app.code(cancel()), None);
    assert_eq!(lock(&app.broker).cancelled, [job_id]);
    app.finish(job_id, Some(ParseStop::Cancelled));
    let job = app.jobs(&id).remove(0);
    assert_eq!(job.stop_reason.as_deref(), Some("CANCELLED"));
}

#[test]
fn only_sealed_evidence_of_an_open_case_is_analysed() {
    let (app, id, objects) = App::with_evidence();
    let nothing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(app.code(analyse(&id, Id::random())), nothing);
    let other = app.create_case("ivo").id;
    assert_eq!(app.code(analyse(&other, objects[0])), nothing);
    app.enter("eva", PASSWORD);
    let absent = Some(CommandErrorCode::CaseNotFound);
    assert_eq!(app.code(analyse(&id, objects[0])), absent);
    app.enter("rui", PASSWORD);

    // Uma análise, e depois a importação é anulada: nem se vê, nem se repete.
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    app.output(job_id, &block(true));
    app.finish(job_id, None);
    let session = app.evidence(&id).remove(0).session_id;
    assert_eq!(app.code(void(&id, &session, "engano")), None);
    assert_eq!(app.jobs(&id), []);
    let hidden = Command::GetJob(JobInput {
        case_id: id.clone(),
        job_id: String::from(job_id),
    });
    assert_eq!(app.code(hidden), nothing);
    assert_eq!(app.code(analyse(&id, objects[0])), nothing);
    assert_eq!(app.code(restore_import(&id, &session)), None);
    assert_eq!(app.jobs(&id).len(), 1);

    assert_eq!(app.close(&id), None);
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(analyse(&id, objects[0])), changed);
    // O que já foi lido continua a ver-se.
    assert_eq!(app.jobs(&id).len(), 1);
    assert_eq!(lock(&app.broker).parses.len(), 1);
}

#[test]
fn an_analysis_that_did_not_start_leaves_nothing_behind() {
    let (app, id, objects) = App::with_evidence();
    let replaced = lock(&app.broker).replaced;
    lock(&app.broker).failure = Some((PARSE_START, RequestError::TimedOut));
    let refused = Some(CommandErrorCode::BrokerUnavailable);
    assert_eq!(app.code(analyse(&id, objects[0])), refused);
    assert_eq!(lock(&app.broker).replaced, replaced + 1);
    assert_eq!(app.core.status().activity, None);
    lock(&app.broker).failure = None;
    app.enter("rui", PASSWORD);
    assert_eq!(app.jobs(&id), []);
}

/// Uma base de SMS lida, e se tem também uma tabela de chamadas que não se conhece.
pub(super) fn sms(rows: &[(Origin, Option<i64>, i64, &str)], calls: bool) -> Vec<u8> {
    let mut data = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| data.extend_from_slice(bytes));
    let mut columns = ["_id", "address", "date", "type", "body"].iter().copied();
    out.table(Table {
        name: "sms",
        previous: false,
        columns: Some(&mut columns),
    });
    if calls {
        let mut columns = ["_id", "quem"].iter().copied();
        out.table(Table {
            name: "calls",
            previous: false,
            columns: Some(&mut columns),
        });
    }
    for (origin, rowid, date, text) in rows.iter().copied() {
        let meta = Meta {
            origin,
            table: Some(0),
            rowid,
            page: 3,
            offset: 7,
            truncated: false,
            version: (origin == Origin::Recovered).then_some(Version {
                place: Place::Journal,
                offset: 512,
            }),
        };
        let mut cells = [
            Cell::Null,
            Cell::Text(b"+258841234567".into()),
            Cell::Int(date),
            Cell::Int(1),
            Cell::Text(text.as_bytes().into()),
        ]
        .into_iter();
        out.row(&meta, &mut cells);
    }
    out.end(&Summary {
        rows: rows.len() as u64,
        ..Summary::default()
    });
    data
}

/// As MMS que o telefone respondeu ainda não se juntam em mensagens. Dizê-lo é diferente de não as haver.
#[test]
fn mms_answers_of_a_phone_are_not_shown_as_an_empty_phone() {
    let (app, id, objects) = App::with_evidence();
    for (rows, expected) in [
        (1, vec![("UNKNOWN_LAYOUT", "content://mms", 1)]),
        (0, vec![]),
    ] {
        let mut data = Vec::new();
        let mut out = Encoder::new(|bytes: &[u8]| data.extend_from_slice(bytes));
        out.table(Table {
            name: "content://mms",
            previous: false,
            columns: Some(&mut ["_id"].iter().copied()),
        });
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(1),
            page: 0,
            offset: 0,
            truncated: false,
            version: None,
        };
        for _ in 0..rows {
            out.row(&meta, &mut [Cell::Int(1)].into_iter());
        }
        out.end(&Summary {
            rows,
            ..Summary::default()
        });
        assert_eq!(app.code(analyse(&id, objects[0])), None);
        let job_id = app.parsing();
        app.output(job_id, &data);
        app.finish(job_id, None);
        let view = app.job(&id, &String::from(job_id));
        let notes = view.artifact_notes.iter();
        let notes: Vec<_> = notes
            .map(|note| (&*note.code, &*note.subject, note.count))
            .collect();
        assert_eq!(notes, expected);
    }
}

/// ART-001, com as linhas de uma base de SMS.
#[test]
fn messages_come_out_of_the_rows_with_the_deleted_ones_apart() {
    let (app, id, objects) = App::with_evidence();
    let rows = [
        (Origin::Live, Some(1), 1_700_000_000_000, "primeira"),
        (Origin::Live, Some(2), 1_700_000_060_000, "segunda"),
        // Uma cópia antiga de uma que está na base, e a mesma apagada duas vezes.
        (Origin::Recovered, Some(2), 1_700_000_060_000, "segunda"),
        (Origin::Recovered, Some(3), 1_700_000_090_000, "apagada"),
        (Origin::Superseded, Some(3), 1_700_000_090_000, "apagada"),
    ];
    let data = sms(&rows, true);
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    app.output(job_id, &data);
    app.finish(job_id, None);

    let job_id = String::from(job_id);
    let view = app.job(&id, &job_id);
    assert_eq!(view.job.status, JobStatus::Completed);
    let counts = view.artifacts;
    assert_eq!((counts.messages, counts.lost_messages), (2, 1));
    assert_eq!((counts.calls, counts.lost_calls), (0, 0));
    assert_eq!(app.jobs(&id)[0].artifacts, counts);
    let notes: Vec<_> = view
        .artifact_notes
        .iter()
        .map(|note| (&*note.code, &*note.subject, note.count))
        .collect();
    assert_eq!(
        notes,
        [("COPIES_HIDDEN", "", 2), ("UNKNOWN_LAYOUT", "calls", 1)]
    );
    let list = |lost, skip| {
        let input = ArtifactsInput {
            case_id: id.clone(),
            job_id: job_id.clone(),
            kind: ArtifactKind::Message,
            lost,
            skip,
        };
        match app.core.dispatch(Command::ListArtifacts(input)) {
            Ok(Reply::Artifacts(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    };
    let live = list(false, 0);
    let texts: Vec<_> = live.iter().map(|found| found.text.as_deref()).collect();
    assert_eq!(texts, [Some("segunda"), Some("primeira")]);
    assert_eq!(list(false, 1)[0].text.as_deref(), Some("primeira"));
    assert_eq!(live[0].number.as_deref(), Some("+258841234567"));
    assert_eq!(live[0].time_ms, Some(1_700_000_060_000));
    let lost = &list(true, 0)[0];
    assert_eq!(lost.text.as_deref(), Some("apagada"));
    assert_eq!((lost.still_live, &*lost.origin), (Some(false), "RECOVERED"));
    let version = VersionView {
        place: "JOURNAL".to_owned(),
        offset: 512,
    };
    assert_eq!((&lost.version, &live[0].version), (&Some(version), &None));
}

/// ART-003: o que está numa cópia e falta na outra, e se a outra se leu toda.
#[test]
fn two_copies_show_what_only_one_of_them_has() {
    let (app, id, objects) = App::with_evidence();
    let live = |number, date, text| (Origin::Live, Some(number), date, text);
    let copies = [
        (
            sms(
                &[
                    live(1, 1_700_000_001_000, "igual"),
                    live(2, 1_700_000_002_000, "apagada depois"),
                    live(3, 1_700_000_003_000, "mudada"),
                    // Já não estava na base: não é isso que se compara.
                    (Origin::Recovered, Some(4), 1_700_000_004_000, "recuperada"),
                ],
                false,
            ),
            objects[0],
        ),
        (
            sms(
                &[
                    // Com outro número de linha, é a mesma mensagem.
                    live(7, 1_700_000_001_000, "igual"),
                    live(3, 1_700_000_003_000, "mudou"),
                    // Voltou do espaço livre, mas já não está na base.
                    (
                        Origin::Recovered,
                        Some(2),
                        1_700_000_002_000,
                        "apagada depois",
                    ),
                ],
                true,
            ),
            objects[1],
        ),
    ];
    let jobs = copies.map(|(data, object)| {
        app.enter("rui", PASSWORD);
        assert_eq!(app.code(analyse(&id, object)), None);
        let job_id = app.parsing();
        app.output(job_id, &data);
        app.finish(job_id, None);
        String::from(job_id)
    });
    let compare = |job: &str, other: &str, skip| {
        app.core
            .dispatch(Command::CompareArtifacts(CompareInput {
                case_id: id.clone(),
                job_id: job.to_owned(),
                other_job_id: other.to_owned(),
                kind: ArtifactKind::Message,
                skip,
            }))
            .map(|reply| match reply {
                Reply::Comparison(found) => found,
                other => panic!("unexpected {other:?}"),
            })
    };
    let texts = |found: &ComparisonView| -> Vec<_> {
        let found = found.artifacts.iter();
        found.map(|item| item.text.clone().unwrap()).collect()
    };
    let missing = compare(&jobs[0], &jobs[1], 0).unwrap();
    assert_eq!(texts(&missing), ["mudada", "apagada depois"]);
    // A outra tem uma tabela que não se conhece.
    assert_eq!(
        (missing.total, missing.other_total, missing.other_read),
        (2, 2, false)
    );
    let next = compare(&jobs[0], &jobs[1], 1).unwrap();
    assert_eq!(
        (texts(&next), next.total),
        (vec!["apagada depois".to_owned()], 2)
    );
    let new = compare(&jobs[1], &jobs[0], 0).unwrap();
    assert_eq!(
        (texts(&new), new.other_read),
        (vec!["mudou".to_owned()], true)
    );
    assert_eq!(compare(&jobs[0], &jobs[0], 0).unwrap().total, 0);
    // Só a mensagem falta: nenhuma mudou apenas de número.
    assert_eq!(
        (missing.readdressed_total, missing.readdressed),
        (0, vec![])
    );
    // Sem a outra análise não se diz que falta tudo.
    let absent = compare(&jobs[0], "x", 0).unwrap_err();
    assert_eq!(absent.code, CommandErrorCode::NothingToAnalyse);
    // Uma análise de quando as MMS não se liam não diz que elas faltam.
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let old = app.parsing();
    {
        let mut work = lock(&app.core.work);
        let db = app.core.db(&mut work.db).unwrap();
        let mut file = app.core.open_case(db, &id).unwrap().file;
        let note = storage_sqlite::ArtifactNote {
            code: "MMS_NOT_SHOWN".to_owned(),
            subject: String::new(),
            count: 1,
        };
        file.add_artifacts(&String::from(old), &[], &[note])
            .unwrap();
    }
    app.output(old, &sms(&[live(1, 1_700_000_001_000, "igual")], false));
    app.finish(old, None);
    assert!(!compare(&jobs[1], &String::from(old), 0).unwrap().other_read);
}

/// Uma análise que o broker não acabou não finge que procurou as mensagens.
#[test]
fn an_interrupted_analysis_says_the_messages_were_not_read() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    app.output(job_id, &block(true));
    app.end(job_id);
    let codes = |job_id| {
        let view = app.job(&id, &String::from(job_id));
        let notes = view.artifact_notes.into_iter();
        (
            view.job.gaps,
            notes.map(|note| note.code).collect::<Vec<_>>(),
        )
    };
    assert_eq!(codes(job_id).1, ["NOT_READ"]);
    // Uma que acabou.
    app.enter("rui", PASSWORD);
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    app.output(job_id, &block(true));
    app.finish(job_id, None);
    // A tabela desta base não tem as colunas que se conhecem, e há uma linha sem tabela.
    assert_eq!(
        codes(job_id),
        (
            false,
            vec!["ROWS_WITHOUT_TABLE".to_owned(), "UNKNOWN_LAYOUT".to_owned()]
        )
    );
}

/// Como as que acabaram antes da migração 008, ou em que tirar as mensagens falhou.
#[test]
fn a_finished_analysis_that_never_looked_for_messages_is_not_complete() {
    let (app, id, objects) = App::with_evidence();
    for (old, notes) in [
        ("antiga", &[][..]),
        // De quando se liam mensagens, mas ainda não os contactos.
        ("anterior", &["CONVERSATIONS", "READ"]),
    ] {
        let mut work = lock(&app.core.work);
        let db = app.core.db(&mut work.db).unwrap();
        let mut file = app.core.open_case(db, &id).unwrap().file;
        let source = file.analysis_source(&String::from(objects[0]));
        let source = source.unwrap().unwrap();
        let event = |event: &str| CustodyEvent {
            id: format!("{old}{event}"),
            actor_id: "a".to_owned(),
            actor_name: "a".to_owned(),
            action: "ANALYSIS_STARTED",
            detail: serde_json::json!({}),
            occurred_at: "2026-12-25T10:00:00Z".to_owned(),
        };
        let started = AnalysisChange::Started(NewAnalysis {
            id: old,
            parser_name: "sqlite",
            parser_version: "0.1.0",
            module_hash: "x",
            role: InputRole::Database,
            source: &source,
        });
        file.change_analysis(&started, &event("e1")).unwrap();
        let end = AnalysisEnd::Completed {
            rows: 0,
            warnings: 0,
            output_hash: "x",
        };
        let rest = &Batch::default();
        let id = old;
        let notes = notes.iter().map(|code| storage_sqlite::ArtifactNote {
            code: (*code).to_owned(),
            subject: String::new(),
            count: 1,
        });
        file.add_artifacts(id, &[], &notes.collect::<Vec<_>>())
            .unwrap();
        let ended = AnalysisChange::Ended { id, rest, end };
        file.change_analysis(&ended, &event("e2")).unwrap();
    }
    let view = app.job(&id, "antiga");
    assert_eq!(view.job.status, JobStatus::Completed);
    let jobs = app.jobs(&id);
    let listed = jobs.iter().find(|job| job.id == "antiga").unwrap();
    assert!(view.job.gaps && listed.gaps);
    // Sem mensagens, não há conversas que faltem.
    let codes: Vec<_> = view.artifact_notes.iter().map(|note| &*note.code).collect();
    assert_eq!(codes, ["NOT_READ"]);

    let view = app.job(&id, "anterior");
    let codes: Vec<_> = view.artifact_notes.iter().map(|note| &*note.code).collect();
    assert_eq!(codes, ["NO_CONTACTS"]);
    let other_read = |kind| {
        let input = CompareInput {
            case_id: id.clone(),
            job_id: "antiga".to_owned(),
            other_job_id: "anterior".to_owned(),
            kind,
            skip: 0,
        };
        match app.core.dispatch(Command::CompareArtifacts(input)) {
            Ok(Reply::Comparison(found)) => found.other_read,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert!(other_read(ArtifactKind::Message) && !other_read(ArtifactKind::Contact));
}

/// Uma análise de antes da migração 013, mesmo interrompida, não passa por ter as mensagens sem número.
#[test]
fn messages_without_their_conversations_say_so() {
    let (app, id, objects) = App::with_evidence();
    assert_eq!(app.code(analyse(&id, objects[0])), None);
    let job_id = app.parsing();
    // Bastante para se escrever antes do fim.
    let long = "a".repeat(9 << 20);
    app.output(job_id, &sms(&[(Origin::Live, Some(1), 1, &long)], false));
    let job = String::from(job_id);
    {
        let mut work = lock(&app.core.work);
        let db = app.core.db(&mut work.db).unwrap();
        let mut file = app.core.open_case(db, &id).unwrap().file;
        let row = file.raw_rows(&job, 0, false, 0, 1).unwrap().remove(0);
        let old = storage_sqlite::NewArtifact {
            row_id: row.id,
            kind: "MESSAGE",
            lost: false,
            direction: None,
            state: None,
            recently_deleted: false,
            number: Some("84".to_owned()),
            number_recovered: false,
            service: None,
            time_raw: None,
            time_ms: None,
            duration: None,
            text: None,
            text_unreadable: false,
            chat: None,
            chat_name: None,
            conversation: None,
            name: None,
            video: None,
            media: None,
            more: Vec::new(),
            subject: None,
            recipients: None,
            text_note: None,
        };
        file.add_artifacts(&job, &[old], &[]).unwrap();
    }
    let view = app.job(&id, &job);
    let codes: Vec<_> = view.artifact_notes.iter().map(|note| &*note.code).collect();
    assert_eq!(codes, ["NOT_READ", "NO_CONVERSATIONS"]);
}

/// Um telefone que respondeu tudo, extraído por quem pode analisar.
pub(super) fn answered() -> (App, String) {
    let (app, id) = App::with_case();
    let plan = answering(&app, &id);
    for item in 0..3 {
        app.sealed(&imports::item_ready(&plan, item));
    }
    app.event(protocol::INGEST_FINISHED, &imports::finished(&plan));
    (app, id)
}

/// Uma extração que ainda não acabou.
pub(super) fn answering(app: &App, id: &str) -> protocol::ImportPlan {
    let names = [
        "content://call_log/calls",
        "content://sms",
        "content://com.android.contacts/data",
    ];
    let mut lines = vec![serde_json::to_string(&device::info()).unwrap()];
    for path in names {
        let item = protocol::FoundItem {
            path: path.to_owned(),
            size_bytes: 0,
            modified_at_ms: None,
            rejected: None,
            bare: false,
        };
        lines.push(serde_json::to_string(&item).unwrap());
    }
    lock(&app.broker).phone = Some(lines.join("\n"));
    let source = app.select_device().unwrap();
    let command = device::prepare(id, &source, &[protocol::DeviceArea::Records]);
    let Ok(Reply::ImportPlan(view)) = app.core.dispatch(command) else {
        panic!("no plan");
    };
    assert_eq!(app.code(imports::start(id, &view.plan_hash)), None);
    app.received().1
}

impl App {
    /// Quantas análises já se mandaram fazer, depois de mais uma volta do relógio.
    pub(super) fn analysing(&self) -> usize {
        self.core.tick();
        lock(&self.broker).parses.len()
    }

    fn paths(&self, case_id: &str) -> Vec<String> {
        let jobs = self.jobs(case_id).into_iter().rev();
        jobs.map(|job| job.path).collect()
    }
}

/// Uma de cada vez, com os contactos primeiro, e a que falha não impede as outras.
#[test]
fn answers_follow_an_extraction_one_at_a_time_and_are_tried_once() {
    let (app, id) = answered();
    assert!(lock(&app.broker).parses.is_empty());
    for count in 1..=3 {
        assert_eq!(app.analysing(), count);
        assert_eq!(app.analysing(), count, "one at a time");
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 3);
    let order = [
        "content://com.android.contacts/data",
        "content://sms",
        "content://call_log/calls",
    ];
    assert_eq!(app.paths(&id), order);
    // Não encontraram nada: quem quiser pode pedi-las outra vez.
    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
    assert_eq!(app.analysing(), 4);
}

/// O pedido anterior não fica à espera do que vier depois.
#[test]
fn asking_for_the_answers_again_replaces_the_earlier_request() {
    let (app, id) = answered();
    for _ in 1..=3 {
        app.analysing();
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 3);
    for _ in 0..2 {
        assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    for count in 6..=7 {
        assert_eq!(app.analysing(), count);
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    // Numa volta acaba um pedido, e o anterior só começaria na seguinte.
    assert_eq!(app.analysing(), 7);
    assert_eq!(app.analysing(), 7);
}

/// Quem pediu as respostas volta depois de outra pessoa extrair outro telefone: só lê as que havia quando pediu.
#[test]
fn a_request_for_the_answers_leaves_out_what_someone_else_extracts_later() {
    let (app, id) = answered();
    let eva = app.id_of("eva");
    assert_eq!(app.code(set_member(&id, &eva, true)), None);
    for _ in 1..=3 {
        app.analysing();
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 3);
    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
    app.core.dispatch(Command::Lock).unwrap();
    app.finish(app.parsing(), Some(ParseStop::Time));

    app.enter("eva", PASSWORD);
    let plan = answering(&app, &id);
    for item in 0..3 {
        app.sealed(&imports::item_ready(&plan, item));
    }
    app.event(protocol::INGEST_FINISHED, &imports::finished(&plan));

    app.enter("rui", PASSWORD);
    for count in 5..=6 {
        assert_eq!(app.analysing(), count);
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 6, "the other extraction");
    app.enter("eva", PASSWORD);
    for count in 7..=9 {
        assert_eq!(app.analysing(), count);
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 9);

    let mut work = lock(&app.core.work);
    let case = app.core.open_case(app.core.db(&mut work.db).unwrap(), &id);
    let (events, _) = case.unwrap().file.custody().unwrap();
    let started = events.iter().filter_map(|event| {
        let automatic = event.payload["detail"]["automatic"].as_bool()?;
        Some((automatic, event.payload["actorId"] == *eva))
    });
    let expected = [[(true, false); 3], [(false, false); 3], [(true, true); 3]];
    assert_eq!(started.collect::<Vec<_>>(), expected.concat());
}

/// O que ainda esperava só dá lugar a um pedido que começou.
#[test]
fn a_request_that_does_not_start_loses_nothing_that_waited() {
    let (app, id) = answered();
    for _ in 1..=3 {
        app.analysing();
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 3);
    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
    app.finish(app.parsing(), Some(ParseStop::Time));
    lock(&app.broker).failure = Some((PARSE_START, RequestError::Unavailable));
    assert!(app.code(Command::AnalyseAnswers(case(&id))).is_some());
    lock(&app.broker).failure = None;
    for count in 5..=6 {
        assert_eq!(app.analysing(), count);
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    assert_eq!(app.analysing(), 6);
}

#[test]
fn cancelling_one_answer_or_losing_the_broker_stops_the_rest() {
    let (app, id) = answered();
    assert_eq!(app.analysing(), 1);
    assert_eq!(app.code(Command::CancelJob(case(&id))), None);
    app.finish(app.parsing(), Some(ParseStop::Cancelled));
    assert_eq!(app.analysing(), 1);

    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
    assert_eq!(app.analysing(), 2);
    app.core.broker_lost("x");
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert_eq!(app.analysing(), 2);
}

/// O cofre está fechado: a análise espera, e não conta como presença de ninguém.
#[test]
fn answers_wait_for_who_extracted_them_to_be_back() {
    let (app, id) = answered();
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(app.analysing(), 0);
    app.enter("eva", PASSWORD);
    // Um pedido de outra pessoa não apaga o que espera por ela.
    let other = app.code(Command::AnalyseAnswers(case("x")));
    assert_eq!(other, Some(CommandErrorCode::CaseNotFound));
    assert_eq!(app.analysing(), 0);
    app.enter("rui", PASSWORD);
    app.advance(INACTIVITY / 2);
    assert_eq!(app.analysing(), 1);
    app.advance(INACTIVITY / 2);
    app.finish(app.parsing(), None);
    assert_eq!(app.analysing(), 1);
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.paths(&id).len(), 2);
}

/// Na custódia vê-se o que ninguém pediu.
#[test]
fn custody_says_which_analyses_nobody_asked_for() {
    let (app, id) = answered();
    for _ in 0..3 {
        app.analysing();
        app.finish(app.parsing(), Some(ParseStop::Time));
    }
    app.analysing();
    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
    let mut work = lock(&app.core.work);
    let case = app.core.open_case(app.core.db(&mut work.db).unwrap(), &id);
    let (events, _) = case.unwrap().file.custody().unwrap();
    let details = events.iter().map(|event| &event.payload["detail"]);
    let automatic: Vec<_> = details
        .filter_map(|one| one["automatic"].as_bool())
        .collect();
    assert_eq!(automatic, [true, true, true, false]);
}

/// Só segue uma extração que acabou, mesmo em parte, e só com o que ela trouxe.
#[test]
fn only_an_extraction_that_ended_is_followed_and_only_by_its_own_answers() {
    let (app, id) = App::with_case();
    let plan = answering(&app, &id);
    app.sealed(&imports::item_ready(&plan, 0));
    assert_eq!(app.code(Command::CancelImport(case(&id))), None);
    let end = |plan| app.event(protocol::INGEST_FINISHED, &imports::finished(plan));
    end(&plan);
    assert_eq!(app.analysing(), 0, "cancelled");

    let plan = answering(&app, &id);
    app.sealed(&imports::item_ready(&plan, 0));
    app.core.broker_lost("x");
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert_eq!(app.analysing(), 0, "interrupted");

    let plan = answering(&app, &id);
    app.sealed(&imports::item_ready(&plan, 1));
    for item in [0, 2] {
        let refused = imports::item_failed(&plan, item, protocol::ReasonCode::PermissionDenied);
        app.event(protocol::INGEST_ITEM_FINISHED, &refused);
    }
    end(&plan);
    assert_eq!(app.analysing(), 1, "partial");
    app.finish(app.parsing(), None);
    assert_eq!(app.analysing(), 1, "its own");
    assert_eq!(app.paths(&id), ["content://sms"]);

    // Anulada, não atrapalha as outras: sobram as chamadas das duas primeiras.
    let latest = app.evidence(&id).remove(0).session_id;
    assert_eq!(app.code(void(&id, &latest, "engano")), None);
    assert_eq!(app.code(Command::AnalyseAnswers(case(&id))), None);
    app.finish(app.parsing(), Some(ParseStop::Time));
    app.analysing();
    app.finish(app.parsing(), Some(ParseStop::Time));
    assert_eq!(app.analysing(), 3);
}
