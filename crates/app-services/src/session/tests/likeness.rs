use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, wire::Encoder};
use protocol::{ParseStop, Parser};

use super::*;
use crate::command::{Activity, ActivityKind, SimilarInput, SimilarView};

/// O que o worker diz de cada imagem: o estado e o resumo.
type Said = (&'static str, Option<u64>);

const fn read(hash: u64) -> Said {
    ("READ", Some(hash))
}

fn output(images: &[Said]) -> Vec<u8> {
    let mut block = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| block.extend_from_slice(bytes));
    out.table(Table {
        name: "likeness",
        previous: false,
        columns: Some(&mut ["image", "state", "hash"].iter().copied()),
    });
    for (number, (state, hash)) in (1..).zip(images) {
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(number),
            page: 1,
            offset: 0,
            truncated: false,
            version: None,
        };
        let values = [
            Cell::Int(number),
            Cell::Text(state.as_bytes().into()),
            hash.map_or(Cell::Null, |hash| Cell::Int(hash.cast_signed())),
        ];
        out.row(&meta, &mut values.into_iter());
    }
    out.end(&Summary {
        rows: images.len() as u64,
        ..Summary::default()
    });
    block
}

/// Um caso com estes ficheiros selados, que têm de vir por ordem alfabética.
fn sealed(names: &[&str]) -> (App, String, Vec<Id>) {
    let names = names.iter().map(|name| (*name).to_owned());
    App::with_sealed(|app, id| app.import_names(id, names))
}

fn photos(count: usize) -> (App, String, Vec<Id>) {
    let names: Vec<_> = (0..count).map(|name| format!("{name}.jpg")).collect();
    sealed(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

fn similar(case_id: &str, object: Id, skip: u32) -> Command {
    Command::ListSimilarImages(SimilarInput {
        case_id: case_id.to_owned(),
        object_id: object.into(),
        skip,
    })
}

impl App {
    fn compare_images(&self, case_id: &str) -> Option<CommandErrorCode> {
        self.code(Command::CompareImages(case(case_id)))
    }

    /// As imagens do último lote que se enviou.
    fn images(&self) -> Vec<Id> {
        let broker = lock(&self.broker);
        let sent = broker.parses.last().unwrap();
        assert_eq!(sent.parser, Parser::Likeness);
        let sources = sent.sources.iter();
        sources.map(|one| one.as_ref().unwrap().object_id).collect()
    }

    /// O worker disse isto das primeiras do lote, e acabou assim.
    fn says(&self, images: &[Said], stop: Option<ParseStop>) {
        self.output(self.parsing(), &output(images));
        self.finish(self.parsing(), stop);
    }

    fn like(&self, case_id: &str, object: Id) -> SimilarView {
        match self.core.dispatch(similar(case_id, object, 0)) {
            Ok(Reply::Similar(view)) => view,
            other => panic!("{other:?}"),
        }
    }
}

/// SIM-001: um pedido só, em lotes que se seguem, e a custódia diz o que leu cada um.
#[test]
fn the_images_of_a_case_are_compared_batch_after_batch() {
    let names = ["a.jpg", "b.HEIC", "c.txt", "d.png", "e.gif", "f.jpg"];
    let (app, id, objects) = sealed(&names);
    let pictures: Vec<_> = [0, 1, 3, 4, 5].map(|at: usize| objects[at]).to_vec();
    let before = app.like(&id, objects[0]);
    assert_eq!((before.state, before.pending, before.total), (None, 5, 0));
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), pictures[..4]);
    let shown = Activity {
        kind: ActivityKind::Comparison,
        percent: 0,
        case_id: Some(id.clone()),
    };
    assert_eq!(app.core.status().activity, Some(shown));
    let first = [read(7), ("UNSUPPORTED", None), read(6), ("FLAT", None)];
    app.says(&first, None);
    assert_eq!(app.percent(), Some(80));
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.images(), pictures[4..]);
    app.says(&[read(u64::MAX)], None);
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.percent(), None);

    let found = app.like(&id, objects[0]);
    assert_eq!(found.state.as_deref(), Some("READ"));
    let counts = [found.compared, found.flat, found.unsupported, found.failed];
    assert_eq!(counts, [3, 1, 1, 0]);
    assert_eq!((found.pending, found.unidentified, found.total), (0, 6, 1));
    let near = &found.images[0];
    assert_eq!(near.object_id, String::from(objects[3]));
    assert_eq!(near.distance, 1);
    assert_eq!(
        app.compare_images(&id),
        Some(CommandErrorCode::NothingToAnalyse)
    );

    let started = app.details(&id, "ANALYSIS_STARTED");
    assert_eq!(started.len(), 2);
    assert_eq!(started[0]["parser"], "likeness");
    assert_eq!(started[0]["files"]["count"], 4);
    assert!(started[0]["chosenBy"].is_null());
    assert!(started[0]["moduleSha256"].is_string());
    assert_eq!(app.details(&id, "ANALYSIS_COMPLETED").len(), 2);
}

/// SIM-001: parar guarda o que já se resumiu, e pedir outra vez continua daí. O que não se leu volta.
#[test]
fn a_stopped_comparison_goes_on_from_where_it_was() {
    let (app, id, objects) = photos(6);
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.code(Command::CancelJob(case(&id))), None);
    app.says(&[read(1), ("FAILED", None)], Some(ParseStop::Cancelled));
    assert_eq!(app.analysing(), 1, "nothing follows");
    let found = app.like(&id, objects[0]);
    assert_eq!((found.compared, found.failed, found.pending), (1, 1, 4));
    let ended = app.details(&id, "ANALYSIS_INCOMPLETE");
    assert_eq!(ended[0]["reasonCode"], "CANCELLED");
    assert!(ended[0]["cancelledBy"].is_string());

    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), objects[2..]);
    let rest = [read(1), ("UNREADABLE", None), read(1), ("DAMAGED", None)];
    app.says(&rest, None);
    let found = app.like(&id, objects[0]);
    assert_eq!((found.pending, found.unreadable, found.failed), (1, 1, 2));
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), [objects[3]]);
}

/// Quem lê o caso vê as parecidas, e só quem analisa as manda comparar. Quem administra não vê nada.
#[test]
fn only_who_analyses_compares_and_the_administrator_sees_nothing() {
    let (app, id, objects) = photos(2);
    assert_eq!(app.compare_images(&id), None);
    app.says(&[read(1), read(1)], None);
    let look = || similar(&id, objects[0], 0);
    for (role, compares, sees) in [
        (Role::Examiner, true, true),
        (Role::LabManager, true, true),
        (Role::Reviewer, false, true),
        (Role::Operator, false, true),
        (Role::Admin, false, false),
    ] {
        let session = || SessionState::Active(role);
        let compare = Command::CompareImages(case(&id));
        assert_eq!(compare.check(session()).is_ok(), compares, "{role:?}");
        assert_eq!(look().check(session()).is_ok(), sees, "{role:?}");
    }
    let forbidden = Some(CommandErrorCode::Forbidden);
    app.enter("ivo", PASSWORD);
    assert_eq!(app.like(&id, objects[0]).total, 1);
    assert_eq!(app.compare_images(&id), forbidden);
    app.enter("ana", PASSWORD);
    assert_eq!(app.code(look()), forbidden);
    assert_eq!(app.compare_images(&id), forbidden);
}

/// O que se anulou não se compara nem se encontra, e um ficheiro que não é do caso não existe.
#[test]
fn a_voided_import_is_never_compared() {
    let (app, id, objects) = photos(2);
    let nothing = Some(CommandErrorCode::NothingToAnalyse);
    assert_eq!(app.code(similar(&id, Id::random(), 0)), nothing);
    assert_eq!(app.compare_images(&id), None);
    app.says(&[read(1), read(1)], None);
    let session = app.evidence(&id).remove(0).session_id;
    assert_eq!(app.code(void(&id, &session, "engano")), None);
    assert_eq!(app.code(similar(&id, objects[0], 0)), nothing);
    assert_eq!(app.compare_images(&id), nothing);
}

/// Um worker que diga o que não pode não guarda nada disso, e as outras imagens ficam.
#[test]
fn what_a_worker_cannot_say_is_not_kept() {
    let (app, id, objects) = photos(4);
    assert_eq!(app.compare_images(&id), None);
    let said = [read(1), ("SAME", None), ("FLAT", Some(3)), read(1)];
    app.says(&said, None);
    let found = app.like(&id, objects[0]);
    assert_eq!((found.compared, found.flat, found.pending), (2, 0, 2));
}
