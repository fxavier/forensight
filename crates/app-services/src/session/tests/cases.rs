use storage_sqlite::AppDb;

use super::*;
use crate::command::{
    BreakKind, CaseHeader, CaseSummary, CaseView, CustodyBreak, CustodyEntry, CustodyView,
};

const REFERENCE: &str = "Praia da Costa do Sol";

fn input(second_member_id: &str) -> CreateCaseInput {
    CreateCaseInput {
        reference: REFERENCE.to_owned(),
        title: "Furto de telemóvel".to_owned(),
        classification: "Interno".to_owned(),
        process_number: " 12/2026 ".to_owned(),
        second_member_id: second_member_id.to_owned(),
    }
}

impl App {
    /// Com a chave de recuperação testada e `rui`, responsável de laboratório, lá dentro. Só `por`
    /// tem a chave por verificar.
    fn with_team() -> Self {
        let app = Self::with_users(&[
            ("rui", Role::LabManager),
            ("eva", Role::LabManager),
            ("ivo", Role::Operator),
            ("lia", Role::Examiner),
            ("noa", Role::Admin),
            ("por", Role::LabManager),
        ]);
        app.enter("rui", PASSWORD);
        app.core.dispatch(verify("eva", PASSWORD)).unwrap();
        for username in ["eva", "ivo", "lia", "noa"] {
            app.enter(username, PASSWORD);
            app.core.dispatch(verify("rui", PASSWORD)).unwrap();
        }
        app.enter("rui", PASSWORD);
        let code = app.create_recovery();
        app.core.dispatch(test_recovery(&code)).unwrap();
        app
    }

    fn create_case(&self, second: &str) -> CaseCreated {
        let input = input(&self.id_of(second));
        match self.core.dispatch(Command::CreateCase(input)).unwrap() {
            Reply::CaseCreated(created) => created,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn refused_case(&self, second: &str) -> Option<CommandErrorCode> {
        self.code(Command::CreateCase(input(&self.id_of(second))))
    }

    fn cases(&self) -> Vec<CaseSummary> {
        match self.core.dispatch(Command::ListCases).unwrap() {
            Reply::Cases(cases) => cases,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn case(&self, case_id: &str) -> Result<CaseView, CommandErrorCode> {
        let case_id = case_id.to_owned();
        match self.core.dispatch(Command::GetCase(CaseInput { case_id })) {
            Ok(Reply::Case(case)) => Ok(case),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    fn custody(&self, case_id: &str) -> Result<CustodyView, CommandErrorCode> {
        let case_id = case_id.to_owned();
        let command = Command::ListCustody(CaseInput { case_id });
        match self.core.dispatch(command) {
            Ok(Reply::Custody(custody)) => Ok(custody),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    fn data(&self) -> PathBuf {
        self.folder.path().join("data")
    }

    fn case_folders(&self) -> usize {
        fs::read_dir(self.data().join("cases")).map_or(0, Iterator::count)
    }

    /// Abre a base de um caso como quem tem a chave, por fora da aplicação.
    fn tamper(&self, case_id: &str, change: &str) {
        let key = lock(&self.broker).cases[0].database_key.clone();
        let path = self.data().join("cases").join(case_id).join("case.db");
        let connection = rusqlite::Connection::open(path).unwrap();
        connection
            .execute_batch(&format!("PRAGMA key = \"x'{key}'\"; {change}"))
            .unwrap();
    }
}

#[test]
fn both_members_open_a_new_case_and_see_its_custody() {
    let app = App::with_team();
    let created = app.create_case("ivo");
    assert_eq!(created.number, "FS-2027-0001");
    assert_eq!(app.create_case("ivo").number, "FS-2027-0002");

    for username in ["rui", "ivo"] {
        app.enter(username, PASSWORD);
        let case = app.case(&created.id).unwrap();
        assert_eq!((&case.id, &case.number), (&created.id, &created.number));
        assert_eq!(case.status, domain_cases::CaseStatus::Open);
        assert_eq!(case.reference, REFERENCE);
        assert_eq!(case.title, "Furto de telemóvel");
        assert_eq!(case.classification, "Interno");
        assert_eq!(case.process_number.as_deref(), Some("12/2026"));
        assert_eq!(case.created_at, "2027-01-15T08:00:00Z");
        let mut members: Vec<_> = case.members.into_iter().map(|m| (m.name, m.role)).collect();
        members.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("Rui Tembe (ivo)".to_owned(), Role::Operator),
            ("Rui Tembe (rui)".to_owned(), Role::LabManager),
        ];
        assert_eq!(members, expected);

        let entry = CustodyEntry {
            seq: 1,
            action: Some("CASE_CREATED".to_owned()),
            actor: Some("Rui Tembe (rui)".to_owned()),
            occurred_at: Some("2027-01-15T08:00:00Z".to_owned()),
        };
        let custody = CustodyView {
            events: vec![entry],
            broken: None,
        };
        assert_eq!(app.custody(&created.id), Ok(custody));
    }
}

/// O primeiro evento diz quem são os membros, com que chaves, e quem gerou a de recuperação.
#[test]
fn the_first_event_records_what_the_case_started_with() {
    let app = App::with_team();
    let created = app.create_case("ivo");
    let ids = ["rui", "ivo"].map(|username| app.id_of(username));
    let codes = ["rui", "ivo"].map(|username| {
        let users = app.users().into_iter();
        let mut keys = users.filter(|user| user.username == username);
        keys.next().unwrap().key.unwrap().code
    });
    let key = lock(&app.broker).cases[0].database_key.clone();
    let db = storage_sqlite::CaseDb::open(&app.data(), &created.id, &key).unwrap();
    let (events, _) = db.custody().unwrap();
    let detail = &events[0].payload["detail"];
    assert_eq!(events[0].payload["actorId"], json!(ids[0]));
    assert_eq!(detail["caseNumber"], json!(created.number));
    assert_eq!(detail["reference"], json!(REFERENCE));
    assert_eq!(detail["processNumber"], json!("12/2026"));
    for (index, (id, code)) in ids.iter().zip(&codes).enumerate() {
        let member = &detail["members"][index];
        assert_eq!(
            (&member["userId"], &member["keyCode"]),
            (&json!(id), &json!(code))
        );
        assert_eq!(member["keyVersion"], json!(1));
    }
    assert_eq!(detail["recoveryKey"]["createdBy"], json!("Rui Tembe (rui)"));

    // A chave é cifrada para os dois e para a recuperação, e para mais ninguém.
    let recovery = {
        let work = lock(&app.core.work);
        let key = work.db.as_ref().unwrap().recovery_key().unwrap();
        key.unwrap().id
    };
    let copies: Vec<_> = lock(&app.broker)
        .cases
        .iter()
        .map(|copy| String::from(copy.recipient))
        .collect();
    assert_eq!(copies, [ids[0].clone(), ids[1].clone(), recovery]);

    let (action, event) = app.audit().pop().unwrap();
    assert_eq!(action, "CASE_CREATED");
    let expected = json!({"caseId": created.id, "caseNumber": created.number, "members": ids});
    assert_eq!(
        event["payload"], expected,
        "nothing that only members may see"
    );
}

/// CASE-002 e KEY-006.
#[test]
fn a_case_needs_two_verified_people_and_a_manager() {
    let app = App::with_team();
    let not_eligible = Some(CommandErrorCode::MemberNotEligible);
    assert_eq!(app.refused_case("rui"), not_eligible, "the same person");
    assert_eq!(app.refused_case("noa"), not_eligible, "an administrator");
    let unverified = Some(CommandErrorCode::MemberNotVerified);
    assert_eq!(app.refused_case("por"), unverified);
    let unknown = Command::CreateCase(input("x"));
    assert_eq!(app.code(unknown), not_eligible);

    let lia = app.id_of("lia");
    app.enter("ivo", PASSWORD);
    assert_eq!(
        app.refused_case("lia"),
        Some(CommandErrorCode::ManagerRequired)
    );
    app.enter("por", PASSWORD);
    assert_eq!(
        app.refused_case("rui"),
        Some(CommandErrorCode::KeyNotVerified)
    );

    app.enter("ana", PASSWORD);
    app.core.dispatch(disable(&lia)).unwrap();
    app.enter("rui", PASSWORD);
    let disabled = Command::CreateCase(input(&lia));
    assert_eq!(app.code(disabled), not_eligible);

    assert!(app.cases().is_empty());
    assert_eq!(app.case_folders(), 0);
    assert!(
        !lock(&app.broker)
            .requests
            .iter()
            .any(|kind| kind == CASE_CREATE_KEY)
    );
}

/// KEY-004.
#[test]
fn no_case_exists_before_the_recovery_key_is_tested() {
    let app = App::with_manager();
    let _ = app.core.dispatch(Command::Logout);
    app.enter("eva", PASSWORD);
    app.core.dispatch(verify("rui", PASSWORD)).unwrap();
    let missing = Some(CommandErrorCode::RecoveryKeyMissing);
    assert_eq!(app.refused_case("rui"), missing);
    let code = app.create_recovery();
    assert_eq!(app.refused_case("rui"), missing, "not tested yet");
    app.core.dispatch(test_recovery(&code)).unwrap();
    app.create_case("rui");
}

#[test]
fn a_case_without_its_required_texts_is_refused() {
    let app = App::with_team();
    let id = app.id_of("ivo");
    let changes: [fn(&mut CreateCaseInput); 4] = [
        |input| input.reference = " ".to_owned(),
        |input| input.title.clear(),
        |input| input.classification = "\u{200b}".to_owned(),
        |input| input.process_number = "a\nb".to_owned(),
    ];
    for change in changes {
        let mut input = input(&id);
        change(&mut input);
        let refused = app.code(Command::CreateCase(input));
        assert_eq!(refused, Some(CommandErrorCode::InvalidCaseDetails));
    }
}

/// CASE-003.
#[test]
fn each_person_sees_only_their_own_cases() {
    let app = App::with_team();
    let first = app.create_case("ivo");
    let second = app.create_case("eva");
    let summary = |case: &CaseCreated, header: bool| CaseSummary {
        id: case.id.clone(),
        number: case.number.clone(),
        status: domain_cases::CaseStatus::Open,
        header: header.then(|| CaseHeader {
            reference: REFERENCE.to_owned(),
            title: "Furto de telemóvel".to_owned(),
        }),
    };
    assert_eq!(app.cases(), [summary(&second, true), summary(&first, true)]);
    app.enter("ivo", PASSWORD);
    assert_eq!(app.cases(), [summary(&first, true)]);
    app.enter("lia", PASSWORD);
    assert_eq!(app.cases(), []);

    // A quem não é membro, um caso alheio e um que não existe parecem iguais.
    let missing = Err(CommandErrorCode::CaseNotFound);
    for id in [first.id.as_str(), "x", "../app.db", ""] {
        assert_eq!(app.case(id), missing);
        assert_eq!(app.custody(id).err(), Some(CommandErrorCode::CaseNotFound));
    }

    // KEY-003: o administrador só vê número e estado.
    app.enter("noa", PASSWORD);
    let neutral = [summary(&second, false), summary(&first, false)];
    assert_eq!(app.cases(), neutral);
    assert_eq!(app.case(&first.id), Err(CommandErrorCode::Forbidden));
    let opened = lock(&app.broker).requests.clone();
    app.cases();
    assert_eq!(lock(&app.broker).requests, opened, "no case was opened");

    // Na `app.db`, nem quem a consegue ler encontra o que é dos membros.
    drop(app.core);
    let path = app.folder.path().join("data").join("app.db");
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute_batch(&format!("PRAGMA key = \"x'{DATABASE_KEY}'\""))
        .unwrap();
    let mut tables = connection
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
        .unwrap();
    let tables: Vec<String> = tables
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(tables.iter().any(|name| name == "case_directory"));
    let mut found = false;
    for table in tables {
        let mut query = connection
            .prepare(&format!("SELECT * FROM {table}"))
            .unwrap();
        let columns = query.column_count();
        let mut rows = query.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                let value = format!("{:?}", row.get_ref(column).unwrap());
                let number = format!("{:?}", first.number.as_bytes());
                found |= value.contains(number.trim_matches(['[', ']']));
                for text in [REFERENCE, "Furto", "Interno", "12/2026"] {
                    // Os textos vêm como bytes; compara-se a mesma representação.
                    let bytes = format!("{:?}", text.as_bytes());
                    let bytes = bytes.trim_matches(['[', ']']);
                    assert!(!value.contains(bytes), "{text} in {table}");
                }
            }
        }
    }
    assert!(found, "the search does not find what is there");
}

#[test]
fn a_failure_never_reports_or_lists_a_case() {
    let app = App::with_team();
    let id = app.id_of("ivo");
    lock(&app.broker).failure = Some((CASE_CREATE_KEY, RequestError::TimedOut));
    let refused = app.code(Command::CreateCase(input(&id)));
    assert_eq!(refused, Some(CommandErrorCode::BrokerUnavailable));
    assert_eq!(app.case_folders(), 0);
    lock(&app.broker).failure = None;
    // Com uma cópia a menos, alguém ficava sem acesso, ou o caso sem recuperação.
    lock(&app.broker).loses_a_copy = true;
    let refused = app.code(Command::CreateCase(input(&id)));
    assert_eq!(refused, Some(CommandErrorCode::InternalError));
    assert_eq!(app.case_folders(), 0);
    lock(&app.broker).loses_a_copy = false;

    // A `case.db` fica pronta, mas a `app.db` não a consegue registar.
    let sql = |change: &str| {
        let connection = rusqlite::Connection::open(app.data().join("app.db")).unwrap();
        let change = format!("PRAGMA key = \"x'{DATABASE_KEY}'\"; {change}");
        connection.execute_batch(&change).unwrap();
    };
    sql("CREATE TRIGGER fail BEFORE INSERT ON wrapped_case_key
         BEGIN SELECT RAISE(ABORT, 'x'); END;");
    let refused = app.code(Command::CreateCase(input(&id)));
    assert_eq!(refused, Some(CommandErrorCode::StorageUnavailable));
    assert!(app.cases().is_empty());
    assert_ne!(app.actions().pop().unwrap(), "CASE_CREATED");
    sql("DROP TRIGGER fail;");
    assert_eq!(app.create_case("ivo").number, "FS-2027-0001");
}

#[test]
fn a_damaged_case_does_not_hide_the_others() {
    let app = App::with_team();
    let damaged = app.create_case("ivo");
    let intact = app.create_case("ivo");
    let folder = app.data().join("cases").join(&damaged.id);
    fs::write(folder.join("case.db"), [7; 8192]).unwrap();
    let headers: Vec<_> = app
        .cases()
        .into_iter()
        .map(|case| (case.id, case.header.is_some()))
        .collect();
    assert_eq!(
        headers,
        [(intact.id.clone(), true), (damaged.id.clone(), false)]
    );
    assert_eq!(app.case(&damaged.id), Err(CommandErrorCode::CaseUnreadable));
    app.case(&intact.id).unwrap();

    // Uma cópia que o broker recusa também é um caso danificado, e não uma falta de broker.
    let refused = RequestError::Refused(ErrorCode::IntegrityCheckFailed);
    lock(&app.broker).failure = Some((CASE_OPEN, refused));
    assert_eq!(app.case(&intact.id), Err(CommandErrorCode::CaseUnreadable));
    assert!(app.cases().iter().all(|case| case.header.is_none()));
    lock(&app.broker).failure = Some((CASE_OPEN, RequestError::Unavailable));
    assert_eq!(
        app.code(Command::ListCases),
        Some(CommandErrorCode::BrokerUnavailable)
    );
}

/// O estrago pode só aparecer ao ler, e o ficheiro pode faltar.
#[test]
fn partial_damage_is_blamed_on_the_case_and_not_on_the_installation() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let path = app.data().join("cases").join(&id).join("case.db");
    let intact = fs::read(&path).unwrap();
    let unreadable = CommandErrorCode::CaseUnreadable;
    let (mut info, mut custody) = (0, 0);
    for page in 1..intact.len() / 4096 {
        let mut bytes = intact.clone();
        bytes[page * 4096..][..4096].fill(7);
        fs::write(&path, bytes).unwrap();
        if let Err(error) = app.case(&id) {
            assert_eq!(error, unreadable, "page {page}");
            info += 1;
        }
        if let Err(error) = app.custody(&id) {
            assert_eq!(error, unreadable, "page {page}");
            custody += 1;
        }
    }
    assert!(info >= 2 && custody >= 1, "{info} {custody}");
    fs::write(&path, &intact).unwrap();
    app.case(&id).unwrap();

    app.tamper(&id, "UPDATE case_member SET user_id = 'x' WHERE rowid = 1");
    assert_eq!(app.case(&id), Err(unreadable), "an unknown member");
    fs::remove_file(&path).unwrap();
    assert_eq!(app.case(&id), Err(unreadable));
    assert!(!path.exists());
}

/// CUST-001, do ficheiro alterado até ao que a interface recebe.
#[test]
fn a_tampered_event_is_shown_where_it_is() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    app.tamper(
        &id,
        "DROP TRIGGER custody_event_no_update;
         UPDATE custody_event SET payload_jcs = json_remove(payload_jcs, '$.actorName')",
    );
    let custody = app.custody(&id).unwrap();
    let kind = BreakKind::Altered;
    assert_eq!(custody.broken, Some(CustodyBreak { seq: 1, kind }));
    assert_eq!(custody.events[0].actor, None);
    assert_eq!(custody.events[0].action.as_deref(), Some("CASE_CREATED"));

    app.tamper(&id, "UPDATE custody_event SET payload_jcs = '{\"id\": 1}'");
    assert_eq!(app.custody(&id).unwrap().events[0].action, None);
    app.tamper(
        &id,
        "DROP TRIGGER custody_event_no_delete; DELETE FROM custody_event",
    );
    let kind = BreakKind::Missing;
    let broken = app.custody(&id).unwrap().broken;
    assert_eq!(broken, Some(CustodyBreak { seq: 1, kind }));
}

/// AUTH-002: a tabela do documento é a fonte. Um comando que não esteja lá tem de estar aqui.
#[test]
fn every_role_and_command_match_the_documented_table() {
    // Todos os perfis os podem pedir (`list_cases` responde de outra maneira ao administrador).
    const EVERY_ROLE: [&str; 8] = [
        "get_app_status",
        "bootstrap",
        "login",
        "logout",
        "lock",
        "reauthenticate",
        "set_password",
        "list_cases",
    ];
    let document = include_str!("../../../../../docs/07-SECURITY.md");
    let columns = [
        Role::Operator,
        Role::Examiner,
        Role::LabManager,
        Role::Reviewer,
        Role::Admin,
    ];
    let header = "| Commands | OPERATOR | EXAMINER | LAB_MANAGER | REVIEWER | ADMIN |";
    let table = document.split_once(header).unwrap().1;
    let rows: Vec<Vec<&str>> = table
        .lines()
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|line| line.trim_matches('|').split('|').map(str::trim).collect())
        .collect();

    for command in every_command() {
        let debug = format!("{command:?}");
        let mut name = String::new();
        for letter in debug.chars().take_while(char::is_ascii_alphanumeric) {
            if letter.is_ascii_uppercase() && !name.is_empty() {
                name.push('_');
            }
            name.push(letter.to_ascii_lowercase());
        }
        let quoted = format!("`{name}`");
        let row = rows.iter().find(|row| row[0].contains(&quoted));
        assert_ne!(row.is_some(), EVERY_ROLE.contains(&name.as_str()), "{name}");
        for (index, role) in columns.into_iter().enumerate() {
            let documented = row.is_none_or(|row| match row[index + 1] {
                "✓" => true,
                "–" => false,
                other => panic!("unexpected {other:?} in the table"),
            });
            let refused = command.check(SessionState::Active(role)).err();
            let forbidden = refused.is_some_and(|error| error.code == CommandErrorCode::Forbidden);
            assert_eq!(!forbidden, documented, "{name} as {role:?}");
        }
    }
}

/// Uma `app.db` da versão anterior ganha o diretório dos casos sem perder nada.
#[test]
fn an_existing_installation_gets_the_case_tables() {
    let app = App::installed();
    let folder = app.data();
    drop(app.core);
    let path = folder.join("app.db");
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute_batch(&format!(
            "PRAGMA key = \"x'{DATABASE_KEY}'\";
             DROP TABLE wrapped_case_key; DROP TABLE case_directory; PRAGMA user_version = 3;"
        ))
        .unwrap();
    drop(connection);
    let db = AppDb::open(&folder, DATABASE_KEY, false).unwrap();
    assert_eq!(db.cases(), Ok(vec![]));
    assert_eq!(db.users().unwrap().len(), 1);
}
