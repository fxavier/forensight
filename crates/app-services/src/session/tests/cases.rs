use storage_sqlite::AppDb;

use super::*;
use crate::command::{
    AnchoringView, BreakKind, CaseHeader, CaseSummary, CaseView, CustodyBreak, CustodyEntry,
    CustodyView, MemberAccess, SignedStanding,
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
    pub(super) fn with_team() -> Self {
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

    pub(super) fn create_case(&self, second: &str) -> CaseCreated {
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

    pub(super) fn custody(&self, case_id: &str) -> Result<CustodyView, CommandErrorCode> {
        let command = Command::ListCustody(super::custody(case_id, None));
        match self.core.dispatch(command) {
            Ok(Reply::Custody(custody)) => Ok(custody),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    pub(super) fn data(&self) -> PathBuf {
        self.folder.path().join("data")
    }

    fn case_folders(&self) -> usize {
        fs::read_dir(self.data().join("cases")).map_or(0, Iterator::count)
    }

    /// Abre a base de um caso como quem tem a chave, por fora da aplicação.
    pub(super) fn tamper(&self, case_id: &str, change: &str) {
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
            detail: None,
            object_id: None,
            coverage: None,
            file_left: false,
            seq: 1,
            action: Some("CASE_CREATED".to_owned()),
            actor: Some("Rui Tembe (rui)".to_owned()),
            occurred_at: Some("2027-01-15T08:00:00Z".to_owned()),
        };
        let custody = CustodyView {
            total: 1,
            earlier: false,
            events: vec![entry],
            broken: None,
            anchoring: AnchoringView {
                unanchored: 1,
                since: Some("2027-01-15T08:00:00Z".to_owned()),
                signed: SignedStanding::Consistent,
                checkpoints: vec![],
            },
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

    let ivo = app.id_of("ivo");
    let change = format!("UPDATE case_member SET user_id = 'x' WHERE user_id = '{ivo}'");
    app.tamper(&id, &change);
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

/// Uma `app.db` de antes dos casos ganha as tabelas que faltam sem perder nada.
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
             DROP TABLE installation; DROP VIEW account_issuer; DROP TABLE account_reset;
             DROP TABLE wrapped_case_key; DROP TABLE case_directory; PRAGMA user_version = 3;"
        ))
        .unwrap();
    drop(connection);
    let db = AppDb::open(&folder, DATABASE_KEY, false).unwrap();
    assert_eq!(db.cases(), Ok(vec![]));
    assert_eq!(db.users().unwrap().len(), 1);
    // O período experimental conta-se da conta que já lá estava.
    let started = db.installation().unwrap().started_at;
    assert_eq!(started, Some(1_800_000_000_000));
}

impl App {
    pub(super) fn close(&self, case_id: &str) -> Option<CommandErrorCode> {
        self.code(Command::CloseCase(super::case(case_id)))
    }

    fn archive(&self, case_id: &str) -> Option<CommandErrorCode> {
        self.code(Command::ArchiveCase(super::case(case_id)))
    }

    fn members(&self, case_id: &str) -> Vec<String> {
        let members = self.case(case_id).unwrap().members.into_iter();
        let mut names: Vec<_> = members.map(|member| member.name).collect();
        names.sort();
        names
    }

    /// Ação e pormenor de cada evento de custódia, com a cadeia confirmada.
    pub(super) fn events(&self, case_id: &str) -> Vec<(String, Option<String>)> {
        let custody = self.custody(case_id).unwrap();
        assert_eq!(custody.broken, None);
        let events = custody.events.into_iter();
        events
            .map(|event| (event.action.unwrap(), event.detail))
            .collect()
    }

    /// Muda a `app.db` por fora da aplicação.
    pub(super) fn sql(&self, change: &str) {
        let connection = rusqlite::Connection::open(self.data().join("app.db")).unwrap();
        let change = format!("PRAGMA key = \"x'{DATABASE_KEY}'\"; {change}");
        connection.execute_batch(&change).unwrap();
    }

    fn reconciled(&self) -> usize {
        let actions = self.actions().into_iter();
        actions.filter(|action| action == "CASE_RECONCILED").count()
    }
}

fn name(username: &str) -> String {
    format!("Rui Tembe ({username})")
}

/// CASE-001 e CASE-002.
#[test]
fn a_manager_adds_and_removes_members() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let user = |username: &str| app.id_of(username);
    let (rui, eva, ivo, lia) = (user("rui"), user("eva"), user("ivo"), user("lia"));

    for (person, expected) in [
        (user("noa"), CommandErrorCode::MemberNotEligible),
        ("x".to_owned(), CommandErrorCode::MemberNotEligible),
        (user("por"), CommandErrorCode::MemberNotVerified),
        (ivo.clone(), CommandErrorCode::CaseChanged),
    ] {
        assert_eq!(app.code(set_member(&id, &person, true)), Some(expected));
    }
    let not_a_member = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(set_member(&id, &lia, false)), not_a_member);
    let last_manager = Some(CommandErrorCode::ManagerRequired);
    assert_eq!(app.code(set_member(&id, &rui, false)), last_manager);
    let last_two = Some(CommandErrorCode::TwoMembersRequired);
    assert_eq!(app.code(set_member(&id, &ivo, false)), last_two);
    assert_eq!(app.events(&id).len(), 1, "a refusal changes nothing");

    app.core.dispatch(set_member(&id, &lia, true)).unwrap();
    app.core.dispatch(set_member(&id, &ivo, false)).unwrap();
    assert_eq!(app.members(&id), [name("lia"), name("rui")]);
    app.core.dispatch(set_member(&id, &eva, true)).unwrap();

    app.enter("lia", PASSWORD);
    assert_eq!(app.cases().len(), 1);
    assert_eq!(app.members(&id).len(), 3);
    app.enter("ivo", PASSWORD);
    assert!(app.cases().is_empty());
    assert_eq!(app.case(&id), Err(CommandErrorCode::CaseNotFound));

    // Com outra responsável, quem criou o caso já pode sair, e ela pode trazer o ivo de volta.
    app.enter("rui", PASSWORD);
    app.core.dispatch(set_member(&id, &rui, false)).unwrap();
    assert_eq!(app.case(&id), Err(CommandErrorCode::CaseNotFound));
    app.enter("eva", PASSWORD);
    app.core.dispatch(set_member(&id, &ivo, true)).unwrap();
    let event = |action: &str, username: &str| (action.to_owned(), Some(name(username)));
    assert_eq!(
        app.events(&id)[1..],
        [
            event("CASE_MEMBER_ADDED", "lia"),
            event("CASE_MEMBER_REMOVED", "ivo"),
            event("CASE_MEMBER_ADDED", "eva"),
            event("CASE_MEMBER_REMOVED", "rui"),
            event("CASE_MEMBER_ADDED", "ivo"),
        ]
    );
    app.enter("ivo", PASSWORD);
    assert_eq!(app.members(&id), [name("eva"), name("ivo"), name("lia")]);
    assert_eq!(app.reconciled(), 0);
    let (action, audit) = app
        .audit()
        .into_iter()
        .rfind(|(action, _)| action.starts_with("CASE"))
        .unwrap();
    assert_eq!(
        (action.as_str(), &audit["targetId"]),
        ("CASE_MEMBER_ADDED", &json!(ivo))
    );
}

/// Uma responsável que não é membro não chega ao caso, e uma conta desativada não entra nele.
#[test]
fn only_a_manager_of_the_case_changes_it() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let lia = app.id_of("lia");
    app.enter("ana", PASSWORD);
    app.core.dispatch(disable(&lia)).unwrap();
    app.enter("eva", PASSWORD);
    let absent = Some(CommandErrorCode::CaseNotFound);
    assert_eq!(app.code(set_member(&id, &lia, true)), absent);
    assert_eq!(app.close(&id), absent);
    assert_eq!(app.archive(&id), absent);
    assert_eq!(app.code(reopen(&id, "x")), absent);
    app.enter("rui", PASSWORD);
    let not_eligible = Some(CommandErrorCode::MemberNotEligible);
    assert_eq!(app.code(set_member(&id, &lia, true)), not_eligible);
}

/// CASE-001.
#[test]
fn a_case_is_closed_reopened_with_a_reason_and_archived() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let state = || {
        let status = app.case(&id).unwrap().status;
        assert_eq!(app.cases()[0].status, status);
        status.as_str()
    };
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.archive(&id), changed, "still open");
    assert_eq!(app.code(reopen(&id, "x")), changed, "not closed");
    assert_eq!(app.close(&id), None);
    assert_eq!(app.close(&id), changed);
    assert_eq!(state(), "CLOSED");
    for reason in ["", " ", "\u{200b}"] {
        let refused = app.code(reopen(&id, reason));
        assert_eq!(refused, Some(CommandErrorCode::InvalidReason));
    }
    assert_eq!(app.code(reopen(&id, " Prova nova ")), None);
    assert_eq!(state(), "OPEN");
    assert_eq!(app.close(&id), None);
    assert_eq!(app.archive(&id), None);
    assert_eq!(state(), "ARCHIVED");
    assert_eq!(app.code(reopen(&id, "Recurso")), None);

    let events: Vec<_> = app.events(&id).split_off(1);
    let event = |action: &str, detail: Option<&str>| (action.to_owned(), detail.map(str::to_owned));
    let expected = [
        event("CASE_CLOSED", None),
        event("CASE_REOPENED", Some("Prova nova")),
        event("CASE_CLOSED", None),
        event("CASE_ARCHIVED", None),
        event("CASE_REOPENED", Some("Recurso")),
    ];
    assert_eq!(events, expected);
    // O motivo pode falar do caso: não sai dele.
    assert!(
        !app.audit()
            .iter()
            .any(|(_, event)| event.to_string().contains("Prova nova"))
    );
    app.enter("noa", PASSWORD);
    assert_eq!(app.cases()[0].status.as_str(), "OPEN");
}

/// AUTH-003.
#[test]
fn a_case_does_not_lose_its_last_manager_by_mistake() {
    let app = App::with_team();
    let first = app.create_case("ivo");
    let second = app.create_case("eva");
    let (rui, eva, ivo) = (app.id_of("rui"), app.id_of("eva"), app.id_of("ivo"));
    app.enter("ana", PASSWORD);
    let last = Some(CommandErrorCode::LastManager);
    assert_eq!(app.code(set_role(&rui, Role::Reviewer)), last);
    // KEY-003: nem quem não é o último passa a administrador com a chave de um caso.
    let member = Some(CommandErrorCode::MemberOfCases);
    assert_eq!(app.code(set_role(&eva, Role::Admin)), member);
    assert_eq!(app.code(set_role(&ivo, Role::Admin)), member);
    app.core.dispatch(set_role(&eva, Role::Operator)).unwrap();
    app.core.dispatch(set_role(&eva, Role::LabManager)).unwrap();

    let disabled = |id: &str| match app.core.dispatch(disable(id)).unwrap() {
        Reply::UserDisabled(done) => done.cases_without_manager,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(disabled(&rui), std::slice::from_ref(&first.number));
    // O caso já estava sem responsável: não é esta conta que o deixa assim.
    assert_eq!(disabled(&ivo), Vec::<String>::new());
    assert_eq!(disabled(&eva), [second.number]);
    let event = app
        .audit()
        .into_iter()
        .rfind(|(_, event)| event["targetId"] == json!(rui));
    let expected = json!({"casesWithoutManager": [first.number]});
    assert_eq!(event.unwrap().1["payload"], expected);
}

/// Uma responsável com a conta desativada não conta como responsável do caso.
#[test]
fn a_disabled_manager_does_not_replace_the_last_one() {
    let app = App::with_team();
    let id = app.create_case("eva").id;
    let (rui, eva, ivo) = (app.id_of("rui"), app.id_of("eva"), app.id_of("ivo"));
    app.core.dispatch(set_member(&id, &ivo, true)).unwrap();
    app.enter("ana", PASSWORD);
    app.core.dispatch(disable(&eva)).unwrap();
    app.enter("rui", PASSWORD);
    let required = Some(CommandErrorCode::ManagerRequired);
    assert_eq!(app.code(set_member(&id, &rui, false)), required);
    app.core.dispatch(set_member(&id, &eva, false)).unwrap();
}

/// A `app.db` falha depois de o caso já ter mudado.
#[test]
fn an_interrupted_change_never_leaves_access_and_is_reconciled() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let (ivo, lia) = (app.id_of("ivo"), app.id_of("lia"));
    app.core.dispatch(set_member(&id, &lia, true)).unwrap();
    app.sql(
        "CREATE TRIGGER fail_copy BEFORE UPDATE ON wrapped_case_key
           BEGIN SELECT RAISE(ABORT, 'x'); END;
         CREATE TRIGGER fail_case BEFORE UPDATE ON case_directory
           BEGIN SELECT RAISE(ABORT, 'x'); END;",
    );
    // Já estão feitas e na custódia: não se diz que falharam.
    app.core.dispatch(set_member(&id, &ivo, false)).unwrap();
    assert_eq!(app.close(&id), None);
    assert_eq!(app.events(&id).len(), 4);
    // A cópia continua por revogar, mas já não abre nada.
    app.enter("ivo", PASSWORD);
    assert_eq!(app.case(&id), Err(CommandErrorCode::CaseNotFound));
    assert!(app.cases().is_empty());
    assert_eq!(app.reconciled(), 0);

    app.sql("DROP TRIGGER fail_copy; DROP TRIGGER fail_case;");
    app.enter("rui", PASSWORD);
    assert_eq!(app.cases()[0].status.as_str(), "CLOSED");
    assert_eq!(app.reconciled(), 2, "the state and the copy");
    app.case(&id).unwrap();
    assert_eq!(app.reconciled(), 2, "only once");
    app.enter("noa", PASSWORD);
    assert_eq!(app.cases()[0].status.as_str(), "CLOSED");
}

/// O caso recusa o membro novo depois de a `app.db` já ter a cópia.
#[test]
fn a_copy_without_a_member_gives_no_access() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let lia = app.id_of("lia");
    let copies = || {
        let work = lock(&app.core.work);
        work.db.as_ref().unwrap().case_users(&id).unwrap().len()
    };
    let refuse = "CREATE TRIGGER fail BEFORE INSERT ON case_member
                  BEGIN SELECT RAISE(ABORT, 'x'); END;";
    app.tamper(&id, refuse);
    assert!(app.code(set_member(&id, &lia, true)).is_some());
    assert_eq!(copies(), 2, "taken back at once");
    assert_eq!(app.events(&id).len(), 1);

    // Se nem isso for possível, a cópia não abre o caso e é revogada mais tarde.
    let stuck = "CREATE TRIGGER stuck BEFORE UPDATE ON wrapped_case_key
                 BEGIN SELECT RAISE(ABORT, 'x'); END;";
    app.sql(stuck);
    assert!(app.code(set_member(&id, &lia, true)).is_some());
    assert_eq!(copies(), 3);
    app.enter("lia", PASSWORD);
    assert_eq!(app.case(&id), Err(CommandErrorCode::CaseNotFound));
    app.sql("DROP TRIGGER stuck;");
    assert_eq!(app.case(&id), Err(CommandErrorCode::CaseNotFound));
    assert_eq!(copies(), 2);

    app.tamper(&id, "DROP TRIGGER fail;");
    app.enter("rui", PASSWORD);
    app.core.dispatch(set_member(&id, &lia, true)).unwrap();
    app.enter("lia", PASSWORD);
    app.case(&id).unwrap();
}

impl App {
    /// Repõe a conta como `ana` e devolve a palavra-passe temporária.
    fn reset(&self, username: &str) -> String {
        self.enter("ana", PASSWORD);
        match self.core.dispatch(reset(&self.id_of(username))).unwrap() {
            Reply::PasswordIssued(issued) => issued.temporary_password.expose().to_owned(),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn access(&self, case_id: &str, username: &str) -> MemberAccess {
        let members = self.case(case_id).unwrap().members;
        let mut found = members
            .iter()
            .filter(|member| member.name == name(username));
        found.next().unwrap().access
    }
}

const NEW_PASSWORD: &str = "outra frase comprida";

/// KEY-005, KEY-006 e KEY-007, de princípio a fim.
#[test]
fn a_reset_account_waits_for_a_colleague_to_restore_each_case() {
    let app = App::with_team();
    let first = app.create_case("ivo").id;
    let second = app.create_case("ivo").id;
    let (rui, ivo) = (app.id_of("rui"), app.id_of("ivo"));
    let wrong = Some(CommandErrorCode::InvalidCredentials);
    let unverified = Some(CommandErrorCode::MemberNotVerified);

    let temporary = app.reset("ivo");
    app.core.dispatch(Command::Logout).unwrap();
    assert_eq!(app.code(login("ivo", PASSWORD)), wrong, "revoked");
    app.enter("rui", PASSWORD);
    assert_eq!(app.access(&first, "ivo"), MemberAccess::None);
    assert_eq!(app.access(&first, "rui"), MemberAccess::Active);
    assert_eq!(app.code(restore(&first, &ivo)), unverified, "no key yet");

    app.enter("ivo", &temporary);
    assert_eq!(
        app.code(Command::ListCases),
        Some(CommandErrorCode::PasswordRequired)
    );
    app.core.dispatch(set_password(NEW_PASSWORD)).unwrap();
    assert!(app.cases().is_empty());
    let absent = Some(CommandErrorCode::CaseNotFound);
    assert_eq!(app.case(&first).err(), absent);
    assert_eq!(app.code(restore(&first, &ivo)), absent, "not by oneself");
    app.enter("rui", PASSWORD);
    assert_eq!(app.code(restore(&first, &ivo)), unverified);
    assert_eq!(app.access(&first, "ivo"), MemberAccess::None);
    // Incluir de novo não é um desvio: já consta como membro.
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(set_member(&first, &ivo, true)), changed);

    // `ana` criou e repôs a conta.
    app.enter("ivo", NEW_PASSWORD);
    let refused = Some(CommandErrorCode::VerifierNotAllowed);
    assert_eq!(app.code(verify("ana", PASSWORD)), refused);
    app.core.dispatch(verify("eva", PASSWORD)).unwrap();
    assert!(app.cases().is_empty(), "a verified key is not enough");

    app.enter("rui", PASSWORD);
    assert_eq!(app.access(&first, "ivo"), MemberAccess::Restorable);
    assert_eq!(app.code(restore(&first, &rui)), changed, "already opens it");
    let outsider = app.id_of("lia");
    assert_eq!(app.code(restore(&first, &outsider)), changed);
    app.core.dispatch(restore(&first, &ivo)).unwrap();
    assert_eq!(app.access(&first, "ivo"), MemberAccess::Active);
    assert_eq!(app.code(restore(&first, &ivo)), changed);
    let restored = ("CASE_MEMBER_RESTORED".to_owned(), Some(name("ivo")));
    assert_eq!(app.events(&first)[1..], [restored]);
    let audit = app.audit();
    let of = |action: &str| {
        let mut found = audit.iter().filter(|(name, _)| name == action);
        found.next_back().unwrap().1["payload"].clone()
    };
    assert_eq!(of("USER_RESET"), json!({"revokedKeyVersion": 1}));
    assert_eq!(of("CASE_MEMBER_RESTORED")["keyVersion"], json!(2));
    // Só há uma cópia: a que era para a chave anterior já não existe.
    let work = lock(&app.core.work);
    let users = work.db.as_ref().unwrap().case_users(&first).unwrap();
    assert!(users.contains(&(ivo, 2)) && users.len() == 2);
    drop(work);

    app.enter("ivo", NEW_PASSWORD);
    app.case(&first).unwrap();
    assert_eq!(app.cases().len(), 1);
    assert_eq!(app.case(&second).err(), absent, "one case at a time");
    // Quem foi restaurado também pode restaurar: não é preciso ser responsável.
    let temporary = app.reset("rui");
    app.enter("rui", &temporary);
    app.core.dispatch(set_password(NEW_PASSWORD)).unwrap();
    app.core.dispatch(verify("eva", PASSWORD)).unwrap();
    app.enter("ivo", NEW_PASSWORD);
    app.core.dispatch(restore(&first, &rui)).unwrap();
    app.enter("rui", NEW_PASSWORD);
    app.case(&first).unwrap();
    assert_eq!(app.reconciled(), 0);
}

#[test]
fn a_removed_or_disabled_member_is_not_restored() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let (ivo, lia) = (app.id_of("ivo"), app.id_of("lia"));
    app.core.dispatch(set_member(&id, &lia, true)).unwrap();
    let temporary = app.reset("ivo");
    app.enter("ivo", &temporary);
    app.core.dispatch(set_password(NEW_PASSWORD)).unwrap();
    app.core.dispatch(verify("eva", PASSWORD)).unwrap();
    app.enter("rui", PASSWORD);
    app.core.dispatch(set_member(&id, &ivo, false)).unwrap();
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(app.code(restore(&id, &ivo)), changed);
    app.enter("ana", PASSWORD);
    app.core.dispatch(disable(&lia)).unwrap();
    app.enter("rui", PASSWORD);
    assert_eq!(app.access(&id, "lia"), MemberAccess::None);
    let not_eligible = Some(CommandErrorCode::MemberNotEligible);
    assert_eq!(app.code(restore(&id, &lia)), not_eligible);
}

/// Uma responsável com a conta reposta não conta como responsável, até ser restaurada.
#[test]
fn a_reset_manager_does_not_replace_the_last_one() {
    let app = App::with_team();
    let id = app.create_case("eva").id;
    let (rui, ivo) = (app.id_of("rui"), app.id_of("ivo"));
    app.core.dispatch(set_member(&id, &ivo, true)).unwrap();
    app.reset("eva");
    let last = Some(CommandErrorCode::LastManager);
    assert_eq!(app.code(set_role(&rui, Role::Reviewer)), last);
    app.enter("rui", PASSWORD);
    let required = Some(CommandErrorCode::ManagerRequired);
    assert_eq!(app.code(set_member(&id, &rui, false)), required);
}

/// Se a `app.db` falhar, fica o registo sem o acesso, e nunca o contrário.
#[test]
fn an_interrupted_restore_can_be_repeated() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let ivo = app.id_of("ivo");
    let temporary = app.reset("ivo");
    app.enter("ivo", &temporary);
    app.core.dispatch(set_password(NEW_PASSWORD)).unwrap();
    app.core.dispatch(verify("eva", PASSWORD)).unwrap();
    app.enter("rui", PASSWORD);

    let refuse = "CREATE TRIGGER fail BEFORE INSERT ON custody_event
                  BEGIN SELECT RAISE(ABORT, 'x'); END;";
    app.tamper(&id, refuse);
    assert!(app.code(restore(&id, &ivo)).is_some());
    assert_eq!(app.access(&id, "ivo"), MemberAccess::Restorable);
    app.tamper(&id, "DROP TRIGGER fail");

    app.sql(
        "CREATE TRIGGER fail BEFORE INSERT ON wrapped_case_key
         BEGIN SELECT RAISE(ABORT, 'x'); END;",
    );
    assert!(app.code(restore(&id, &ivo)).is_some());
    assert_eq!(app.access(&id, "ivo"), MemberAccess::Restorable);
    app.sql("DROP TRIGGER fail;");
    app.core.dispatch(restore(&id, &ivo)).unwrap();
    assert_eq!(app.events(&id).len(), 3);
    app.enter("ivo", NEW_PASSWORD);
    app.case(&id).unwrap();
}

/// KEY-007: repor outra vez invalida a palavra-passe anterior e começa um prazo novo.
#[test]
fn only_the_last_temporary_password_of_a_reset_works() {
    let app = App::with_team();
    app.enter("ana", PASSWORD);
    let own = app.id_of("ana");
    let own_account = Some(CommandErrorCode::OwnAccount);
    assert_eq!(app.code(reset(&own)), own_account);
    let first = app.reset("ivo");
    app.advance(Duration::from_secs(23 * 3600));
    let second = app.reset("ivo");
    app.advance(Duration::from_secs(2 * 3600));
    app.core.tick();
    let wrong = Some(CommandErrorCode::InvalidCredentials);
    let _ = app.core.dispatch(Command::Logout);
    assert_eq!(app.code(login("ivo", &first)), wrong);
    app.enter("ivo", &second);
}
