use package_format::ReportVersion;
use sha2::{Digest as _, Sha256};

use super::{
    exports::{mark, read as read_report},
    *,
};
use crate::command::{FilesView, HashListView};

/// Uma linha com o hash de [`App::imported`] com este byte.
fn line(byte: u8) -> String {
    format!("{byte:02x}").repeat(32) + "\n"
}

fn add(case_id: &str, name: &str, path: &Path) -> Command {
    let input = AddHashListInput {
        case_id: case_id.to_owned(),
        name: name.to_owned(),
        version: " 2026-12 ".to_owned(),
        origin: "Laboratório de Maputo".to_owned(),
    };
    Command::AddHashList(input, path.to_owned())
}

fn using(case_id: &str, list_id: &str, used: bool) -> Command {
    Command::UseHashList(UseHashListInput {
        case_id: case_id.to_owned(),
        list_id: list_id.to_owned(),
        used,
    })
}

impl App {
    fn add_list(
        &self,
        case_id: &str,
        name: &str,
        content: &str,
    ) -> Result<HashListView, CommandErrorCode> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lista.txt");
        fs::write(&path, content).unwrap();
        match self.core.dispatch(add(case_id, name, &path)) {
            Ok(Reply::HashList(list)) => Ok(list),
            Err(error) => Err(error.code),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn lists(&self, case_id: &str) -> Vec<HashListView> {
        match self.core.dispatch(Command::ListHashLists(case(case_id))) {
            Ok(Reply::HashLists(lists)) => lists,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn found(&self, case_id: &str, lists: Option<&[&str]>) -> FilesView {
        let lists = lists.map(|lists| lists.iter().map(|id| (*id).to_owned()).collect());
        let input = FilesInput {
            case_id: case_id.to_owned(),
            hash_lists: lists,
            ..FilesInput::default()
        };
        match self.core.dispatch(Command::ListFiles(input)) {
            Ok(Reply::Files(view)) => view,
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// HASH-001: a lista entra com o que se disse dela, a custódia guarda o hash e as contagens, e só se encontra o que
/// está nela.
#[test]
fn a_list_enters_with_its_custody_and_finds_only_what_it_has() {
    let (app, id) = App::with_case();
    let sessions = [1, 2, 3].map(|byte| app.imported(&id, byte));
    let content = format!("{}{}{}olá\n", line(2), line(9), line(2));
    let list = app.add_list(&id, " Casos antigos ", &content).unwrap();
    assert_eq!(
        (&*list.name, list.version.as_deref()),
        ("Casos antigos", Some("2026-12"))
    );
    assert_eq!(
        (list.hashes, list.repeated, list.invalid, list.used),
        (2, 1, 1, true)
    );
    assert!(list.added_by.ends_with("(rui)"));
    assert_eq!(app.lists(&id), std::slice::from_ref(&list));

    let hash: String = Sha256::digest(&content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let (action, subject) = app.events(&id).pop().unwrap();
    assert_eq!(action, "HASH_LIST_ADDED");
    let expected = format!("Casos antigos (2026-12), SHA-256 {hash}");
    assert_eq!(subject, Some(expected));
    let mut work = lock(&app.core.work);
    let case = app.core.open_case(app.core.db(&mut work.db).unwrap(), &id);
    let (events, _) = case.unwrap().file.custody().unwrap();
    drop(work);
    // Nada do que o caso tem: um relatório mostra este evento.
    assert_eq!(
        events.last().unwrap().payload["detail"],
        json!({"listId": list.id, "listName": "Casos antigos", "listVersion": "2026-12",
            "origin": "Laboratório de Maputo", "sha256": hash, "sizeBytes": content.len(),
            "hashes": 2, "repeated": 1, "invalidLines": 1})
    );

    let view = app.found(&id, Some(&[&list.id]));
    assert_eq!((view.total, view.incomparable), (1, Some(0)));
    assert_eq!(view.files[0].session_id, sessions[1]);
    let named = |view: &FilesView| -> Vec<Option<String>> {
        let files = view.files.iter();
        files
            .map(|file| file.hash_lists.first().map(|list| list.name.clone()))
            .collect()
    };
    let name = Some("Casos antigos".to_owned());
    let all = app.found(&id, None);
    assert_eq!(
        (named(&all), all.incomparable),
        (vec![None, name, None], None)
    );

    // Deixa de se usar, e nada se apaga.
    assert_eq!(app.code(using(&id, &list.id, false)), None);
    assert_eq!(app.found(&id, Some(&[&list.id])).total, 0);
    assert!(!app.lists(&id)[0].used);
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(using(&id, &list.id, false)), changed);
    assert_eq!(app.code(using(&id, "x", false)), changed);
    let taken = app.add_list(&id, "Casos antigos", &line(1));
    assert_eq!(taken, Err(CommandErrorCode::HashListNameTaken));
    assert_eq!(app.code(using(&id, &list.id, true)), None);
    let names: Vec<_> = app.events(&id).into_iter().map(|event| event.0).collect();
    assert!(names.ends_with(&[
        "HASH_LIST_RETIRED".to_owned(),
        "HASH_LIST_RESTORED".to_owned()
    ]));
}

/// Uma lista recusada não deixa nada no caso, nem na custódia, e a razão é a certa.
#[test]
fn a_refused_list_leaves_nothing() {
    let (app, id) = App::with_case();
    let events = app.custody(&id).unwrap().total;
    let md5 = "ab".repeat(16);
    for (name, content, code) in [
        ("x", md5.clone(), CommandErrorCode::HashListOfAnotherKind),
        ("x", line(1) + &md5, CommandErrorCode::HashListOfAnotherKind),
        ("x", String::new(), CommandErrorCode::InvalidHashList),
        ("x", "nada\n".to_owned(), CommandErrorCode::InvalidHashList),
        (" ", line(1), CommandErrorCode::InvalidHashListDetails),
        (
            "x\u{202e}",
            line(1),
            CommandErrorCode::InvalidHashListDetails,
        ),
        (
            &"x".repeat(201),
            line(1),
            CommandErrorCode::InvalidHashListDetails,
        ),
    ] {
        assert_eq!(
            app.add_list(&id, name, &content),
            Err(code),
            "{name} {content}"
        );
    }
    assert_eq!(app.code(Command::CloseCase(case(&id))), None);
    let closed = app.add_list(&id, "x", &line(1));
    assert_eq!(closed, Err(CommandErrorCode::CaseChanged));
    assert_eq!(app.lists(&id), []);
    assert_eq!(app.custody(&id).unwrap().total, events + 1);
}

/// Traz listas quem analisa; vê-as quem vê o caso; e o administrador não faz uma coisa nem outra.
#[test]
fn only_who_examines_brings_a_list() {
    let refused = |command: &Command, role| {
        let checked = command.check(SessionState::Active(role));
        checked.err().map(|error| error.code)
    };
    let forbidden = Some(CommandErrorCode::Forbidden);
    for (role, changes, sees) in [
        (Role::Operator, forbidden, None),
        (Role::Examiner, None, None),
        (Role::LabManager, None, None),
        (Role::Reviewer, forbidden, None),
        (Role::Admin, forbidden, forbidden),
    ] {
        assert_eq!(refused(&add("x", "x", Path::new("x")), role), changes);
        assert_eq!(refused(&using("x", "x", true), role), changes);
        assert_eq!(refused(&Command::ListHashLists(case("x")), role), sees);
    }
}

/// HASH-001 e REPORT-001: o relatório diz o nome da lista ao lado de cada ficheiro marcado, e nada do que ficou de
/// fora; e o que mudar depois da pré-visualização pára a exportação.
#[test]
fn the_report_names_the_lists_and_hides_what_was_left_out() {
    let (app, id) = App::with_case();
    let sessions = [1, 2, 3].map(|byte| app.imported(&id, byte));
    let objects = sessions.each_ref().map(|own| app.object_of(&id, own));
    for object in &objects {
        assert_eq!(app.code(mark(&id, object, true, "")), None);
    }
    // Está nela um ficheiro que sai, e outro que fica de fora.
    let content = line(1) + &line(3);
    let list = app.add_list(&id, "Casos antigos", &content).unwrap();
    let retired = app.add_list(&id, "Outra", &content).unwrap();
    assert_eq!(app.code(using(&id, &retired.id, false)), None);

    let outside = tempfile::tempdir().unwrap();
    let chosen = [&*sessions[0], &*sessions[1]];
    let seen = app.preview(&id, &chosen);
    let done = app
        .export_seen(&id, &chosen, &seen, outside.path())
        .unwrap();
    let (text, report) = read_report(outside.path(), &done);
    assert_eq!(report.report_version, ReportVersion::V1_3);
    let shown = report.hash_lists.as_deref().unwrap();
    let ids: Vec<_> = shown.iter().map(|list| &*list.id).collect();
    assert_eq!(ids, [&*list.id]);
    assert_eq!((shown[0].hashes, &shown[0].sha256), (2, &list.sha256));
    let files = report.marked_files.as_deref().unwrap().iter();
    let lists: Vec<_> = files
        .map(|file| file.hash_comparison.as_ref().unwrap().lists.clone())
        .collect();
    assert_eq!(lists, [vec![list.id.clone()], vec![]]);
    let codes: Vec<_> = report.limitations.iter().map(|one| &*one.code).collect();
    assert!(codes.contains(&"HASH_LISTS"));
    assert!(!text.contains(&objects[2]) && !text.contains(line(3).trim()));

    // Trazer uma lista, deixar de a usar e voltar: cada uma muda o que sai.
    for change in 0..3 {
        let seen = app.preview(&id, &chosen);
        match change {
            0 => drop(app.add_list(&id, "Nova", &content).unwrap()),
            1 => assert_eq!(app.code(using(&id, &list.id, false)), None),
            _ => assert_eq!(app.code(using(&id, &list.id, true)), None),
        }
        let refused = app.export_seen(&id, &chosen, &seen, outside.path());
        assert_eq!(
            refused.unwrap_err(),
            CommandErrorCode::CaseChanged,
            "{change}"
        );
        // A mesma mudança, depois de se escrever e antes de se registar.
        let user = app.id_of("rui");
        let mut work = lock(&app.core.work);
        let numbers = (seen.custody_seq, seen.marks);
        let late = app
            .core
            .record_export(&mut work, &user, &id, numbers, json!({}));
        assert_eq!(late.unwrap_err().code, CommandErrorCode::CaseChanged);
    }
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 2);
}

/// Os mesmos dados dão os mesmos bytes.
#[test]
fn the_same_lists_give_the_same_report() {
    let (app, id) = App::with_case();
    let session = app.imported(&id, 1);
    let object = app.object_of(&id, &session);
    assert_eq!(app.code(mark(&id, &object, true, "")), None);
    for name in ["b", "a"] {
        app.add_list(&id, name, &line(1)).unwrap();
    }
    let written = || {
        let mut work = lock(&app.core.work);
        let chosen = [session.clone()];
        let found = app.core.select_export(&mut work, &id, &chosen).unwrap();
        app.core.report(&id, found).unwrap().to_json().unwrap()
    };
    assert_eq!(written(), written());
}
