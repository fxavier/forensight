use super::*;
use crate::command::{MemberAccess, RecoverCaseInput, RecoverableCases};

fn recover(case_id: &str, code: &str, second_member_id: &str) -> Command {
    Command::RecoverCaseAccess(RecoverCaseInput {
        case_id: case_id.to_owned(),
        code: code.to_owned().into(),
        second_member_id: second_member_id.to_owned(),
    })
}

impl App {
    fn recoverable(&self) -> RecoverableCases {
        match self.core.dispatch(Command::ListRecoverableCases).unwrap() {
            Reply::RecoverableCases(cases) => cases,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// O que a `app.db` diz do caso, sem o abrir: abri-lo acertava a lista.
    fn listed_status(&self, case_id: &str) -> String {
        let work = lock(&self.core.work);
        let cases = work.db.as_ref().unwrap().cases().unwrap().into_iter();
        let mut found = cases.filter(|case| case.id == case_id);
        found.next().unwrap().status
    }

    /// O código que está em papel.
    fn code_on_paper(&self) -> String {
        lock(&self.broker).recovery[0].1.expose().to_owned()
    }

    /// Outra instalação, para onde só se copiou a pasta dos casos.
    fn moved(&self) -> Self {
        let new = Self::with_team();
        let (from, to) = (self.data().join("cases"), new.data().join("cases"));
        fs::create_dir_all(&to).unwrap();
        for case in fs::read_dir(from).unwrap() {
            let case = case.unwrap();
            let folder = to.join(case.file_name());
            fs::create_dir(&folder).unwrap();
            for file in fs::read_dir(case.path()).unwrap() {
                let file = file.unwrap();
                fs::copy(file.path(), folder.join(file.file_name())).unwrap();
            }
        }
        // O verdadeiro não guarda nada disto: são as contas que o papel e a cópia permitem fazer.
        let old = lock(&self.broker);
        let mut fake = lock(&new.broker);
        fake.recovery.extend(old.recovery.iter().cloned());
        fake.cases.extend(old.cases.iter().map(|copy| FakeCopy {
            wrapped: copy.wrapped.clone(),
            case_id: copy.case_id,
            recipient: copy.recipient,
            database_key: copy.database_key.clone(),
        }));
        drop(fake);
        new
    }
}

/// KEY-002, com as bases verdadeiras.
#[test]
fn a_case_opens_on_another_machine_with_the_recovery_code() {
    let old = App::with_team();
    let id = old.create_case("ivo").id;
    assert_eq!(old.close(&id), None);
    let code = old.code_on_paper();
    let new = old.moved();
    // Já lá havia um com o mesmo número.
    let own = new.create_case("ivo");
    assert_eq!(own.number, "FS-2027-0001");

    let found = new.recoverable();
    assert_eq!(found.folder, new.data().display().to_string());
    let [case] = found.cases.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!((&*case.id, &*case.number), (&*id, "FS-2027-0001"));
    assert_eq!(
        new.code(Command::GetCase(super::case(&id))),
        Some(CommandErrorCode::CaseNotFound)
    );

    // O número no ficheiro não está provado: não é ele que vai para a auditoria.
    let file = new.data().join("cases").join(&id).join("recovery.json");
    let forged = fs::read_to_string(&file)
        .unwrap()
        .replace("FS-2027-0001", "FS-1999-0009");
    fs::write(&file, forged).unwrap();

    let ivo = new.id_of("ivo");
    let wrong = Some(CommandErrorCode::RecoveryCodeWrong);
    for wrong_code in [&*new.code_on_paper(), "", &"x".repeat(5000)] {
        assert_eq!(new.code(recover(&id, wrong_code, &ivo)), wrong);
    }
    assert_eq!(new.recoverable().cases.len(), 1);
    let (action, detail) = new.audit().pop().unwrap();
    assert_eq!(action, "CASE_RECOVERY_FAILED");
    assert!(!detail.to_string().contains("FS-"), "{detail}");
    let rui = new.id_of("rui");
    let alone = Some(CommandErrorCode::MemberNotEligible);
    assert_eq!(new.code(recover(&id, &code, &rui)), alone);
    assert_eq!(
        new.code(recover("x", &code, &ivo)),
        Some(CommandErrorCode::CaseNotFound)
    );
    new.advance(RECENT_AUTHENTICATION);
    let again = Some(CommandErrorCode::ReauthenticationRequired);
    assert_eq!(new.code(recover(&id, &code, &ivo)), again);
    new.core.dispatch(reauthenticate(PASSWORD)).unwrap();

    assert_eq!(new.code(recover(&id, &code, &ivo)), None);
    assert_eq!(new.listed_status(&id), "CLOSED");
    let (action, payload) = new.audit().pop().unwrap();
    assert_eq!(action, "CASE_RECOVERED");
    assert_eq!(payload["payload"]["caseNumber"], "FS-2027-0001-R2");
    // A cópia de recuperação fica para a chave da outra instalação, que é a que o papel abre.
    let key_id = |app: &App| {
        let work = lock(&app.core.work);
        let key = work.db.as_ref().unwrap().recovery_key().unwrap();
        key.unwrap().id
    };
    let (theirs, ours) = (key_id(&old), key_id(&new));
    let kept = |key: &str| {
        let work = lock(&new.core.work);
        work.db.as_ref().unwrap().recovery_copy(&id, key).unwrap()
    };
    assert!(kept(&theirs).is_some() && kept(&ours).is_none());
    // Os membros que saíram ficam na custódia.
    let key = lock(&old.broker).cases[0].database_key.clone();
    let database = storage_sqlite::CaseDb::open(&new.data(), &id, &key).unwrap();
    let (events, _) = database.custody().unwrap();
    let mut gone = [old.id_of("ivo"), old.id_of("rui")];
    gone.sort();
    let mut unknown: Vec<_> = events[2].payload["detail"]["unknownMembers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    unknown.sort();
    assert_eq!(unknown, gone);
    assert!(new.recoverable().cases.is_empty());
    let changed = Some(CommandErrorCode::CaseChanged);
    assert_eq!(new.code(recover(&id, &code, &ivo)), changed);
    for username in ["rui", "ivo"] {
        new.enter(username, PASSWORD);
        let Reply::Case(view) = new
            .core
            .dispatch(Command::GetCase(super::case(&id)))
            .unwrap()
        else {
            panic!("no case");
        };
        // As contas da outra máquina já não constam; o resto está como estava.
        assert_eq!(
            (view.number.as_str(), view.members.len()),
            ("FS-2027-0001", 2)
        );
        assert_eq!(view.status.as_str(), "CLOSED");
    }
    let actions: Vec<_> = new
        .events(&id)
        .into_iter()
        .map(|(action, _)| action)
        .collect();
    assert_eq!(actions, ["CASE_CREATED", "CASE_CLOSED", "CASE_RECOVERED"]);

    // Na lista distinguem-se, e a numeração continua.
    new.enter("noa", PASSWORD);
    let Reply::Cases(cases) = new.core.dispatch(Command::ListCases).unwrap() else {
        panic!("no cases");
    };
    let mut numbers: Vec<_> = cases.into_iter().map(|case| case.number).collect();
    numbers.sort();
    assert_eq!(numbers, ["FS-2027-0001", "FS-2027-0001-R2"]);
    new.enter("rui", PASSWORD);
    assert_eq!(new.create_case("ivo").number, "FS-2027-0002");
}

/// Na mesma instalação, só quando já ninguém abre o caso. Quem constava continua a constar.
#[test]
fn a_case_that_someone_opens_is_not_recovered() {
    let app = App::with_team();
    let id = app.create_case("ivo").id;
    let code = app.code_on_paper();
    app.enter("eva", PASSWORD);
    let lia = app.id_of("lia");
    let changed = Some(CommandErrorCode::CaseChanged);
    app.enter("ana", PASSWORD);
    app.core.dispatch(reset(&app.id_of("rui"))).unwrap();
    app.enter("eva", PASSWORD);
    assert!(app.recoverable().cases.is_empty());
    assert_eq!(app.code(recover(&id, &code, &lia)), changed);

    app.enter("ana", PASSWORD);
    app.core.dispatch(reset(&app.id_of("ivo"))).unwrap();
    app.enter("eva", PASSWORD);
    assert_eq!(app.recoverable().cases.len(), 1);
    // Aqui vale a cópia da `app.db`: a do ficheiro pode estar mexida ou ter desaparecido.
    let file = app.data().join("cases").join(&id).join("recovery.json");
    let good = fs::read_to_string(&file).unwrap();
    fs::write(&file, good.replace("FS-2027-0001", "FS-1999-0009")).unwrap();
    assert_eq!(app.recoverable().cases[0].number, "FS-2027-0001");
    fs::remove_file(&file).unwrap();
    // O estado na lista volta a ser o do caso.
    app.sql("UPDATE case_directory SET status = 'ARCHIVED';");
    // A `app.db` falha depois de o caso já ter mudado: ninguém ganhou acesso, e repete-se.
    app.sql(
        "CREATE TRIGGER fail BEFORE INSERT ON wrapped_case_key
         BEGIN SELECT RAISE(ABORT, 'x'); END;",
    );
    assert!(app.code(recover(&id, &code, &lia)).is_some());
    assert_eq!(app.recoverable().cases.len(), 1);
    app.sql("DROP TRIGGER fail;");
    assert_eq!(app.code(recover(&id, &code, &lia)), None);
    assert_eq!(app.listed_status(&id), "OPEN");
    let Reply::Case(view) = app
        .core
        .dispatch(Command::GetCase(super::case(&id)))
        .unwrap()
    else {
        panic!("no case");
    };
    let mut access: Vec<_> = view
        .members
        .into_iter()
        .map(|member| (member.name, member.access))
        .collect();
    access.sort_by(|one, other| one.0.cmp(&other.0));
    let expected = [
        ("eva", MemberAccess::Active),
        ("ivo", MemberAccess::None),
        ("lia", MemberAccess::Active),
        ("rui", MemberAccess::None),
    ];
    assert_eq!(
        access,
        expected.map(|(name, access)| (format!("Rui Tembe ({name})"), access))
    );
}

#[test]
fn a_damaged_recovery_copy_is_told_apart_from_a_wrong_code() {
    let old = App::with_team();
    let id = old.create_case("ivo").id;
    let code = old.code_on_paper();
    let new = old.moved();
    let ivo = new.id_of("ivo");
    let file = new.data().join("cases").join(&id).join("recovery.json");
    let good = fs::read_to_string(&file).unwrap();
    let copy: Value = serde_json::from_str(&good).unwrap();
    let wrapped = copy["wrappedKey"].as_str().unwrap();
    fs::write(&file, good.replace(wrapped, "outra")).unwrap();
    let damaged = Some(CommandErrorCode::CaseUnreadable);
    assert_eq!(new.code(recover(&id, &code, &ivo)), damaged);

    // O que não se percebe, ou está na pasta de outro caso, não se oferece.
    for content in ["", "{}", &good.replace(&id, &String::from(Id::random()))] {
        fs::write(&file, content).unwrap();
        let found = new.recoverable();
        assert!(found.cases.is_empty(), "{content}");
        assert_eq!(found.unreadable, 1, "{content}");
    }
    fs::write(&file, good).unwrap();
    assert_eq!(new.code(recover(&id, &code, &ivo)), None);
}
