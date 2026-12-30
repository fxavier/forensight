//! DOC-001 e DOC-002, do lado da aplicação: o que se envia, o que se guarda e o que se mostra.

use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, wire::Encoder};
use protocol::{ParseStop, Parser};

use super::{
    analyses::cut,
    files::{Said, identify, many, output},
    *,
};
use crate::command::{Activity, ActivityKind, DocumentState, DocumentTotalsView, DocumentView};

/// Uma linha de uma das quatro tabelas.
pub(super) type Row = (u32, Vec<Cell<'static>>);

fn text(text: &'static str) -> Cell<'static> {
    match text {
        "" => Cell::Null,
        text => Cell::Text(text.as_bytes().into()),
    }
}

/// O texto de um documento, na página `part`.
pub(super) fn page(file: i64, part: i64, body: &'static str) -> Row {
    let kind = if part == 0 { "HEADER" } else { "PAGE" };
    let part = if part == 0 {
        Cell::Null
    } else {
        Cell::Int(part)
    };
    let values = [Cell::Int(file), text(kind), part, Cell::Null, text(body)];
    (1, values.into())
}

fn title(file: i64, value: &'static str) -> Row {
    (2, [Cell::Int(file), text("TITLE"), text(value)].into())
}

pub(super) fn entry(file: i64, name: &'static str) -> Row {
    let modified = text("2026-03-14 09:26:52");
    let numbers = [0, 9, 5].map(Cell::Int);
    let [guessed, size, packed] = numbers;
    let values = [
        Cell::Int(file),
        text(name),
        guessed,
        size,
        packed,
        modified,
        Cell::Int(1),
    ];
    (3, values.into())
}

/// Como ficou o ficheiro: formato, estado, se se cortou, e letras.
pub(super) fn ended(
    file: i64,
    (format, state, cut, letters): (&'static str, &'static str, bool, i64),
) -> Row {
    let values = [
        Cell::Int(file),
        text(format),
        text(state),
        Cell::Int(cut.into()),
        Cell::Int(0),
        Cell::Int(0),
        Cell::Int(letters),
        Cell::Null,
        Cell::Int(0),
    ];
    (0, values.into())
}

/// O que o parser diz, se `whole` com o registo de fim.
pub(super) fn told(rows: Vec<Row>, whole: bool) -> Vec<u8> {
    let mut block = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| block.extend_from_slice(bytes));
    for (name, columns) in [
        ("documents", 9),
        ("text", 5),
        ("metadata", 3),
        ("entries", 7),
    ] {
        out.table(Table {
            name,
            previous: false,
            columns: Some(&mut std::iter::repeat_n("x", columns)),
        });
    }
    let count = rows.len() as u64;
    for (table, values) in rows {
        let meta = Meta {
            origin: Origin::Live,
            table: Some(table),
            rowid: None,
            page: 1,
            offset: 0,
            truncated: false,
            version: None,
        };
        out.row(&meta, &mut values.into_iter());
    }
    out.end(&Summary {
        rows: count,
        ..Summary::default()
    });
    if whole { block } else { cut(block) }
}

const fn is(format: &'static str) -> Said {
    (format, "NOT_SEEN", "", None, "READ")
}

pub(super) fn read(case_id: &str, session_id: &str) -> Command {
    Command::ReadDocuments(ImportInput {
        case_id: case_id.to_owned(),
        session_id: session_id.to_owned(),
    })
}

/// Uma importação com estes formatos já identificados.
fn identified(formats: &[Said]) -> (App, String, String, Vec<Id>) {
    let (app, id, session, objects) = many(formats.len());
    assert_eq!(app.code(identify(&id, &session)), None);
    for batch in formats.chunks(4) {
        let said: Vec<_> = (1..).zip(batch.iter().copied()).collect();
        app.output(app.parsing(), &output(&said, true));
        app.finish(app.parsing(), None);
        app.core.tick();
    }
    (app, id, session, objects)
}

impl App {
    fn documents(&self, case_id: &str) -> DocumentTotalsView {
        self.evidence(case_id).remove(0).documents.unwrap()
    }

    fn says(&self, rows: Vec<Row>, stop: Option<ParseStop>) {
        self.output(self.parsing(), &told(rows, stop.is_none()));
        self.finish(self.parsing(), stop);
    }

    fn document(&self, case_id: &str, object: Id, after: i64) -> DocumentView {
        match self.core.dispatch(show(case_id, object, after)) {
            Ok(Reply::Document(document)) => *document,
            other => panic!("{other:?}"),
        }
    }
}

fn show(case_id: &str, object: Id, after: i64) -> Command {
    Command::GetDocument(DocumentInput {
        case_id: case_id.to_owned(),
        object_id: object.into(),
        after,
    })
}

/// Só vão ao parser os documentos que já se identificaram, em lotes, e de cada um vê-se só o que é dele.
#[test]
fn the_documents_of_an_import_are_read_batch_after_batch() {
    let (app, id, session, _) = many(1);
    let nothing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(app.code(read(&id, &session)), nothing, "not identified");

    let locked = ("OLE", "ENCRYPTED", "OFFICE_PACKAGE", None, "READ");
    let formats = [
        is("DOCX"),
        is("JPEG"),
        is("ZIP"),
        is("SQLITE"),
        is("TEXT"),
        locked,
        is("OLE"),
        is("XLSX"),
        is("RAR"),
        is("PPTX"),
        ("UNKNOWN", "NOT_SEEN", "", None, "READ"),
    ];
    let (app, id, session, objects) = identified(&formats);
    let mut expected = DocumentTotalsView {
        pending: 5,
        encrypted: 1,
        unsupported: 1,
        archives: 1,
        unrecognised: 1,
        // A base SQLite.
        structured: 1,
        ..DocumentTotalsView::default()
    };
    assert_eq!(app.documents(&id), expected);
    let before = app.analysing();
    assert_eq!(app.code(read(&id, &session)), None);
    let first = [objects[0], objects[2], objects[4], objects[7]];
    assert_eq!(app.batch_for(Parser::Documents), first);
    let shown = Activity {
        kind: ActivityKind::Documents,
        percent: 0,
        case_id: Some(id.clone()),
    };
    assert_eq!(app.core.status().activity, Some(shown));

    let rows = vec![
        title(1, "Relatório"),
        page(1, 1, "primeira"),
        page(1, 2, "segunda"),
        page(1, 0, "cabeçalho"),
        ended(1, ("DOCX", "READ", true, 25)),
        entry(2, "gpj.\u{202e}exe"),
        entry(2, "../../etc/passwd"),
        ended(2, ("ZIP", "READ", false, 0)),
        ended(3, ("TEXT", "READ", false, 0)),
        ended(4, ("XLSX", "ENCRYPTED", false, 0)),
    ];
    app.says(rows, None);
    app.core.tick();
    assert_eq!(app.batch_for(Parser::Documents), [objects[9]]);
    assert_eq!(app.core.status().activity.unwrap().percent, 80);
    app.says(vec![ended(1, ("", "UNREADABLE", false, 0))], None);
    app.core.tick();
    assert_eq!(app.analysing(), before + 2);
    assert!(lock(&app.core.work).follow.is_empty());
    expected = DocumentTotalsView {
        read: 2,
        listed: 1,
        empty: 1,
        encrypted: 2,
        cut: 1,
        pending: 1,
        unreadable: 1,
        ..expected
    };
    assert_eq!(app.documents(&id), expected);
    // Identificar não volta a contar: os outros números não mudaram.
    assert_eq!(app.evidence(&id)[0].files.as_ref().unwrap().identified, 11);
    let job = app.jobs(&id).remove(1);
    assert_eq!((&*job.parser, job.files), ("documents", 4));
    let started = app.details(&id, "ANALYSIS_STARTED").pop().unwrap();
    assert_eq!(started["parser"], "documents");

    let word = app.document(&id, objects[0], 0);
    assert_eq!(
        (word.state, word.cut, word.empty),
        (DocumentState::Read, true, false)
    );
    assert_eq!(
        (word.format.as_deref(), &word.job_id),
        (Some("DOCX"), &Some(job.id))
    );
    assert_eq!(
        (&*word.metadata[0].name, &*word.metadata[0].value),
        ("TITLE", "Relatório")
    );
    assert_eq!(word.metadata.len(), 1);
    let pieces: Vec<_> = word
        .text
        .iter()
        .map(|one| (&*one.kind, one.part, &*one.text))
        .collect();
    let all = [
        ("PAGE", Some(1), "primeira"),
        ("PAGE", Some(2), "segunda"),
        ("HEADER", None, "cabeçalho"),
    ];
    assert_eq!((&pieces[..], word.more), (&all[..], None));

    let zip = app.document(&id, objects[2], 0);
    let names: Vec<_> = zip.listed.iter().map(|one| &*one.name).collect();
    assert_eq!(names, ["gpj.[U+202E]exe", "../../etc/passwd"]);
    assert!(
        zip.listed[0].encrypted && !zip.empty && zip.text.is_empty() && zip.metadata.is_empty()
    );

    use DocumentState::{
        ArchiveNotListed, Encrypted, NotADocument, Read, Unreadable, Unrecognised, Unsupported,
    };
    for (at, state) in [
        (1, NotADocument),
        (3, NotADocument),
        (4, Read),
        (5, Encrypted),
        (6, Unsupported),
        (7, Encrypted),
        (8, ArchiveNotListed),
        (9, Unreadable),
        (10, Unrecognised),
    ] {
        let document = app.document(&id, objects[at], 0);
        assert_eq!((document.state, document.empty), (state, at == 4), "{at}");
        assert!(document.text.is_empty() && document.listed.is_empty());
    }

    // O que não se leu volta a pedir-se, e só esse.
    assert_eq!(app.code(read(&id, &session)), None);
    assert_eq!(app.batch_for(Parser::Documents), [objects[9]]);
    app.says(
        vec![page(1, 1, "olá"), ended(1, ("PPTX", "READ", false, 3))],
        None,
    );
    assert_eq!(app.document(&id, objects[9], 0).text[0].text, "olá");
    assert_eq!(
        (app.documents(&id).pending, app.documents(&id).unreadable),
        (0, 0)
    );
    assert_eq!(app.code(read(&id, &session)), nothing);
}

/// O texto lê-se aos poucos, sem faltar nem repetir nada.
#[test]
fn a_long_document_comes_in_pages() {
    let (app, id, session, objects) = identified(&[is("TEXT"), is("ZIP")]);
    assert_eq!(app.code(read(&id, &session)), None);
    let mut rows: Vec<_> = (1..=25).map(|part| page(1, part, "a")).collect();
    rows.push(title(1, "x"));
    rows.push(ended(1, ("TEXT", "READ", false, 25)));
    rows.extend((0..450).map(|_| entry(2, "b")));
    rows.push(ended(2, ("ZIP", "READ", false, 0)));
    app.says(rows, None);
    let (mut parts, mut after) = (Vec::new(), 0);
    loop {
        let document = app.document(&id, objects[0], after);
        assert_eq!(document.metadata.is_empty(), after > 0);
        parts.extend(document.text.iter().map(|piece| piece.part.unwrap()));
        let Some(more) = document.more else { break };
        assert_eq!(document.text.len(), 10);
        after = more;
    }
    assert_eq!(parts, (1..=25).collect::<Vec<_>>());
    let list = app.document(&id, objects[1], 0);
    assert_eq!((list.listed.len(), list.more.is_some()), (200, true));
    let last = app.document(&id, objects[1], list.more.unwrap() + 200);
    assert_eq!((last.listed.len(), last.more), (50, None));
}

/// DOC-002: o que ficou a meio não se mostra, e volta a pedir-se. Um que faça falhar o parser não prende os outros.
#[test]
fn a_document_that_breaks_the_parser_does_not_stop_the_others() {
    let (app, id, session, objects) = identified(&[is("DOCX"); 3]);
    assert_eq!(app.code(read(&id, &session)), None);
    let rows = vec![
        page(1, 1, "um"),
        ended(1, ("DOCX", "READ", false, 2)),
        page(2, 1, "a meio"),
    ];
    app.says(rows, Some(ParseStop::Crashed));
    app.core.tick();
    let half = app.document(&id, objects[1], 0);
    assert_eq!((half.state, half.text.len()), (DocumentState::Pending, 0));
    assert_eq!(app.document(&id, objects[0], 0).text.len(), 1);
    // Sozinho volta a falhar; o seguinte lê-se.
    assert_eq!(app.batch_for(Parser::Documents), [objects[1]]);
    app.finish(app.parsing(), Some(ParseStop::Instructions));
    app.core.tick();
    assert_eq!(app.batch_for(Parser::Documents), [objects[2]]);
    // Cortado antes de haver texto: não se sabe se o tinha, e não se diz que não.
    app.says(vec![ended(1, ("DOCX", "READ", true, 0))], None);
    app.core.tick();
    let totals = app.documents(&id);
    assert_eq!((totals.read, totals.pending), (2, 1));
    assert_eq!((totals.cut, totals.empty), (1, 0));
    assert!(!app.document(&id, objects[2], 0).empty);
    assert!(lock(&app.core.work).follow.is_empty());
}

/// Pedir os documentos entre dois lotes da identificação não a faz parar a meio.
#[test]
fn reading_documents_does_not_take_the_place_of_the_identification() {
    let (app, id, session, objects) = many(5);
    assert_eq!(app.code(identify(&id, &session)), None);
    app.output(app.parsing(), &output(&[(1, is("DOCX"))], true));
    app.finish(app.parsing(), None);
    assert_eq!(app.code(read(&id, &session)), None);
    assert_eq!(app.batch_for(Parser::Documents), [objects[0]]);
    app.says(vec![ended(1, ("DOCX", "READ", false, 0))], None);
    app.core.tick();
    assert_eq!(app.batch_for(Parser::Signature), [objects[4]]);
}

/// O que o parser não pode dizer não se guarda, e o documento fica por ler.
#[test]
fn what_no_parser_says_is_not_stored() {
    let good = || ended(1, ("DOCX", "READ", false, 2));
    let with = |at: usize, value: Cell<'static>| {
        let (table, mut values) = good();
        values[at] = value;
        (table, values)
    };
    for row in [
        with(0, Cell::Int(0)),
        with(1, text("RTF")),
        with(1, Cell::Null),
        with(2, text("OK")),
        with(2, text("UNREADABLE")),
        with(3, Cell::Int(2)),
        with(6, Cell::Int(-1)),
        with(7, text("3")),
        with(8, Cell::Int(1 << 40)),
    ] {
        let (app, id, session, objects) = identified(&[is("DOCX"); 2]);
        assert_eq!(app.code(read(&id, &session)), None);
        // O seguinte não perde nada com isso.
        let next = ended(2, ("DOCX", "READ", false, 2));
        app.says(vec![page(1, 1, "x"), row.clone(), next], None);
        assert_eq!(
            app.document(&id, objects[0], 0).state,
            DocumentState::Pending,
            "{row:?}"
        );
        let totals = app.documents(&id);
        assert_eq!((totals.read, totals.pending), (1, 1), "{row:?}");
    }
    // Duas vezes o mesmo ficheiro: conta a primeira.
    let (app, id, session, objects) = identified(&[is("DOCX")]);
    assert_eq!(app.code(read(&id, &session)), None);
    app.says(
        vec![page(1, 1, "um"), good(), page(1, 1, "dois"), good()],
        None,
    );
    let shown = app.document(&id, objects[0], 0);
    assert_eq!((shown.text.len(), &*shown.text[0].text), (1, "um"));
}

/// Lê-se com o papel de quem analisa, vê-se com o de quem é do caso, e o administrador nunca vê.
#[test]
fn the_text_is_only_for_the_members_and_until_the_import_is_voided() {
    let (app, id, session, objects) = identified(&[is("DOCX")]);
    assert_eq!(app.code(read(&id, &session)), None);
    app.says(
        vec![page(1, 1, "x"), ended(1, ("DOCX", "READ", false, 1))],
        None,
    );
    let show = || show(&id, objects[0], 0);
    for role in [Role::Admin, Role::Reviewer, Role::Operator] {
        let refused = read(&id, &session).check(SessionState::Active(role));
        assert_eq!(refused.unwrap_err().code, CommandErrorCode::Forbidden);
        assert_eq!(
            show().check(SessionState::Active(role)).is_ok(),
            role != Role::Admin
        );
    }
    app.enter("ivo", PASSWORD);
    assert_eq!(app.code(show()), None);
    app.enter("ana", PASSWORD);
    assert_eq!(app.code(show()), Some(CommandErrorCode::Forbidden));
    app.enter("rui", PASSWORD);
    assert_eq!(app.code(void(&id, &session, "engano")), None);
    let nothing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(app.code(show()), nothing);
    assert_eq!(app.code(read(&id, &session)), nothing);
    assert_eq!(app.evidence(&id)[0].documents, None);
}
