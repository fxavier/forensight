use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, wire::Encoder};
use protocol::{ParseStop, Parser};

use super::{analyses::cut, *};
use crate::command::{Activity, ActivityKind, NotComparedView, SimilarInput, SimilarView};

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

fn missing(view: &SimilarView) -> &NotComparedView {
    view.missing.as_ref().unwrap()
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
        self.batch_for(Parser::Likeness)
    }

    /// O worker disse isto das primeiras do lote, e acabou assim.
    fn hashes(&self, images: &[Said], stop: Option<ParseStop>) {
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
    assert_eq!(
        (
            before.state.as_deref(),
            missing(&before).pending,
            before.total
        ),
        (None, 5, 0)
    );
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), pictures[..4]);
    let shown = Activity {
        kind: ActivityKind::Comparison,
        percent: 0,
        case_id: Some(id.clone()),
    };
    assert_eq!(app.core.status().activity, Some(shown));
    let first = [read(7), ("UNSUPPORTED", None), read(6), ("FLAT", None)];
    app.hashes(&first, None);
    assert_eq!(app.percent(), Some(80));
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.images(), pictures[4..]);
    app.hashes(&[read(u64::MAX)], None);
    assert_eq!(app.analysing(), 2);
    assert_eq!(app.percent(), None);

    let found = app.like(&id, objects[0]);
    assert_eq!(found.state.as_deref(), Some("READ"));
    let counts = [
        found.compared,
        missing(&found).flat,
        missing(&found).unsupported,
        missing(&found).failed,
    ];
    assert_eq!(counts, [3, 1, 1, 0]);
    assert_eq!(
        (
            missing(&found).pending,
            missing(&found).unidentified,
            found.total
        ),
        (0, 6, 1)
    );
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
    app.hashes(&[read(1), ("FAILED", None)], Some(ParseStop::Cancelled));
    assert_eq!(app.analysing(), 1, "nothing follows");
    let found = app.like(&id, objects[0]);
    assert_eq!(
        (
            found.compared,
            missing(&found).failed,
            missing(&found).pending
        ),
        (1, 1, 4)
    );
    let ended = app.details(&id, "ANALYSIS_INCOMPLETE");
    assert_eq!(ended[0]["reasonCode"], "CANCELLED");
    assert!(ended[0]["cancelledBy"].is_string());

    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), objects[2..]);
    let rest = [read(1), ("UNREADABLE", None), read(1), ("DAMAGED", None)];
    app.hashes(&rest, None);
    let found = app.like(&id, objects[0]);
    assert_eq!(
        (
            missing(&found).pending,
            missing(&found).unreadable,
            missing(&found).failed
        ),
        (1, 1, 2)
    );
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), [objects[3]]);
}

/// SIM-001: se o broker morre, ou se fecham a aplicação, a meio de um lote, o que já se resumiu fica.
#[test]
fn a_batch_that_is_interrupted_keeps_what_was_read() {
    let (app, id, objects) = photos(4);
    assert_eq!(app.compare_images(&id), None);
    app.output(app.parsing(), &cut(output(&[read(1), read(1)])));
    app.core.broker_lost("x");
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    let found = app.like(&id, objects[0]);
    assert_eq!((found.compared, missing(&found).pending), (2, 2));
    let ended = app.details(&id, "ANALYSIS_INCOMPLETE");
    assert_eq!(ended[0]["reasonCode"], "INTERRUPTED");
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), objects[2..]);
}

/// SIM-001: e também se matam a aplicação: os resumos guardam-se de tempos a tempos, e escolhem-se quando se volta a
/// abrir o caso.
#[test]
fn what_was_read_before_the_application_died_is_recovered() {
    let (app, id, objects) = photos(4);
    assert_eq!(app.compare_images(&id), None);
    let whole = cut(output(&[read(1), read(1), read(1)]));
    let (first, last) = (cut(output(&[read(1)])), cut(output(&[read(1), read(1)])));
    app.advance(Duration::from_secs(6));
    app.output(app.parsing(), &first);
    // Logo a seguir não se escreve: seria uma escrita por cada imagem.
    app.output(app.parsing(), &last[first.len()..]);
    let app = app.restart();
    app.enter("rui", PASSWORD);
    let open = || app.code(Command::GetCase(case(&id)));
    assert_eq!(open(), None);
    let found = app.like(&id, objects[0]);
    assert_eq!((found.compared, missing(&found).pending), (1, 3));

    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), objects[1..]);
    app.advance(Duration::from_secs(6));
    app.output(app.parsing(), &whole[..first.len()]);
    app.advance(Duration::from_secs(6));
    app.output(app.parsing(), &whole[first.len()..]);
    let app = app.restart();
    app.enter("rui", PASSWORD);
    // Abrir o caso mais do que uma vez não os guarda outra vez.
    for _ in 0..2 {
        assert_eq!(app.code(Command::GetCase(case(&id))), None);
        let found = app.like(&id, objects[0]);
        assert_eq!((found.compared, missing(&found).pending), (4, 0));
    }
}

/// SIM-001: se outra análise já resumiu algumas das mesmas, aproveitam-se as outras; e uma análise que não se recupera
/// não impede as seguintes.
#[test]
fn a_recovery_skips_what_is_known_and_goes_on_after_an_error() {
    let (app, id, objects) = photos(4);
    // Morta a meio de um lote, com estas linhas guardadas.
    let killed = |app: App, said: &[Said]| {
        assert_eq!(app.compare_images(&id), None);
        app.advance(Duration::from_secs(6));
        app.output(app.parsing(), &cut(output(said)));
        let app = app.restart();
        app.enter("rui", PASSWORD);
        app
    };
    let app = killed(app, &[read(1); 2]);
    // Sem abrir o caso, pedem-se outra vez, e só a primeira chega ao fim.
    assert_eq!(app.compare_images(&id), None);
    assert_eq!(app.images(), objects);
    app.hashes(&[read(1)], Some(ParseStop::Cancelled));
    // Esta diz mais imagens do que recebeu, e nunca se recupera.
    let app = killed(app, &[read(1); 9]);
    // E esta não leu a segunda, que só a primeira análise leu.
    let app = killed(app, &[("UNREADABLE", None), read(1), read(1)]);
    assert_eq!(app.code(Command::GetCase(case(&id))), None);
    let found = app.like(&id, objects[0]);
    assert_eq!((found.compared, missing(&found).pending), (4, 0));
}

/// O que não é uma imagem diz-se, e só a primeira página conta o que falta.
#[test]
fn what_is_not_an_image_says_so_and_only_the_first_page_counts() {
    let (app, id, objects) = sealed(&["a.jpg", "b.txt"]);
    assert_eq!(app.like(&id, objects[0]).state, None);
    let text = app.like(&id, objects[1]);
    assert_eq!(text.state.as_deref(), Some("NOT_AN_IMAGE"));
    assert_eq!(app.compare_images(&id), None);
    app.hashes(&[read(1)], None);
    let next = app.core.dispatch(similar(&id, objects[0], 50));
    let Ok(Reply::Similar(next)) = next else {
        panic!("{next:?}")
    };
    assert_eq!((next.compared, next.missing), (1, None));
}

/// Quem lê o caso vê as parecidas, e só quem analisa as manda comparar. Quem administra não vê nada.
#[test]
fn only_who_analyses_compares_and_the_administrator_sees_nothing() {
    let (app, id, objects) = photos(2);
    assert_eq!(app.compare_images(&id), None);
    app.hashes(&[read(1), read(1)], None);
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
    app.hashes(&[read(1), read(1)], None);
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
    app.hashes(&said, None);
    let found = app.like(&id, objects[0]);
    assert_eq!(
        (
            found.compared,
            missing(&found).flat,
            missing(&found).pending
        ),
        (2, 0, 2)
    );
}
