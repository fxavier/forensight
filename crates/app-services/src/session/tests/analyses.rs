use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, Warn, wire::Encoder};
use protocol::{PARSE_FINISHED, PARSE_OUTPUT, ParseFinished, ParseOutput, ParseStop};

use super::*;
use crate::command::{ActivityKind, JobStatus, JobView, ParsedView, RowView};

fn analyse(case_id: &str, object_id: Id) -> Command {
    Command::StartProcessing(StartProcessingInput {
        case_id: case_id.to_owned(),
        object_id: String::from(object_id),
    })
}

/// O que o parser diz de uma tabela com uma linha viva, uma recuperada e outra sem tabela.
fn block(ended: bool) -> Vec<u8> {
    block_with(ended, Warn::WalOldFrames)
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
    if !ended {
        // O fim é a última marca, `e`, seguida de quatro u32 e três u64.
        let end = block.len() - 41;
        assert_eq!(block[end], b'e');
        block.truncate(end);
    }
    block
}

impl App {
    fn parsing(&self) -> Id {
        lock(&self.broker).parses.last().unwrap().job_id
    }

    /// Envia o bloco em dois pedaços, como o broker faz com os grandes.
    fn output(&self, job_id: Id, block: &[u8]) {
        let (first, last) = block.split_at(block.len() / 2);
        for (more, part) in [(true, first), (false, last)] {
            let data = part.to_vec();
            self.event(PARSE_OUTPUT, &ParseOutput { job_id, more, data });
        }
    }

    fn finish(&self, job_id: Id, stop: Option<ParseStop>) {
        self.event(PARSE_FINISHED, &ParseFinished { job_id, stop });
        self.end(job_id);
    }

    fn jobs(&self, case_id: &str) -> Vec<JobView> {
        match self.core.dispatch(Command::ListJobs(case(case_id))) {
            Ok(Reply::Jobs(jobs)) => jobs,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn job(&self, case_id: &str, job_id: &str) -> ParsedView {
        let input = JobInput {
            case_id: case_id.to_owned(),
            job_id: job_id.to_owned(),
        };
        match self.core.dispatch(Command::GetJob(input)) {
            Ok(Reply::Job(job)) => job,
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
    assert_eq!(job.parser_version, "0.1.0");
    assert_eq!(job.module_sha256, "09".repeat(32));
    let view = app.job(&id, &job.id);
    let found: Vec<_> = view
        .tables
        .iter()
        .map(|table| (table.name.as_deref(), table.live, table.lost))
        .collect();
    assert_eq!(found, [(Some("sms"), 1, 1), (None, 0, 1)]);
    assert_eq!(view.warnings[0].code, "WAL_OLD_FRAMES");
    assert!(!view.warnings[0].gap && !view.job.gaps && !job.journal);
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
        (Warn::WalOldFrames, Some(ParseStop::Time), false, None),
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
