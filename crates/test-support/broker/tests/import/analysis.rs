//! Analisar evidência selada, com o parser no seu processo.

use app_services::{
    ArtifactKind, ArtifactView, ArtifactsInput, BesideState, BookmarkInput, CompareInput,
    ConversationInput, ConversationsInput, ConversationsView, ExportPreview, JobInput, JobStatus,
    JobView, LinkRef, LinksInput, LinksView, MediaState, ParsedView, PreviewExportInput, RowView,
    RowsInput, SearchInput, SearchView, StartProcessingInput, TimePrecision, VoidImportInput,
};
use rusqlite::Connection;

use super::*;

impl Lab {
    /// Importa a pasta de origem toda, pela `eva`, e fica com o `rui`, que pode analisar.
    pub(super) fn import_all(&self) {
        self.enter("eva", &phrase("eva"));
        let plan = self.plan(&self.folder.join("origem"));
        self.start(&plan).unwrap();
        self.wait();
        self.enter("rui", &phrase("rui"));
    }

    /// O objeto do ficheiro com este nome.
    pub(super) fn sealed(&self, name: &str) -> String {
        let imports = self.evidence();
        let mut items = imports.iter().flat_map(|import| &import.items);
        let item = items.find(|item| Path::new(&item.path).ends_with(name));
        item.unwrap().evidence.as_ref().unwrap().object_id.clone()
    }

    fn analyse(&self, name: &str) -> Result<(), CommandErrorCode> {
        self.run(Command::StartProcessing(StartProcessingInput {
            case_id: self.case_id.clone(),
            object_id: self.sealed(name),
            password: None,
            key_object_id: None,
        }))
    }

    pub(super) fn jobs(&self) -> Vec<JobView> {
        match self.app.dispatch(Command::ListJobs(self.input())) {
            Ok(Reply::Jobs(jobs)) => jobs,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Analisa e espera. Devolve o que ficou.
    fn analysed(&self, name: &str) -> ParsedView {
        self.analyse(name).unwrap();
        self.wait();
        self.job(&self.jobs().remove(0).id)
    }

    pub(super) fn job(&self, job_id: &str) -> ParsedView {
        let get = Command::GetJob(JobInput {
            case_id: self.case_id.clone(),
            job_id: job_id.to_owned(),
        });
        match self.app.dispatch(get) {
            Ok(Reply::Job(job)) => *job,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn page(&self, job_id: &str, table: Option<u32>, lost: bool, after: i64) -> Vec<RowView> {
        let input = RowsInput {
            case_id: self.case_id.clone(),
            job_id: job_id.to_owned(),
            table,
            lost,
            after,
        };
        match self.app.dispatch(Command::ListJobRows(input)) {
            Ok(Reply::JobRows(rows)) => rows,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Todas as mensagens ou chamadas, da mais recente para a mais antiga.
    pub(super) fn artifacts(
        &self,
        job: &JobView,
        kind: ArtifactKind,
        lost: bool,
    ) -> Vec<ArtifactView> {
        let mut all: Vec<ArtifactView> = Vec::new();
        loop {
            let input = ArtifactsInput {
                case_id: self.case_id.clone(),
                job_id: job.id.clone(),
                kind,
                lost,
                skip: u32::try_from(all.len()).unwrap(),
            };
            let page = match self.app.dispatch(Command::ListArtifacts(input)) {
                Ok(Reply::Artifacts(found)) => found,
                other => panic!("unexpected {other:?}"),
            };
            if page.is_empty() {
                return all;
            }
            all.extend(page);
        }
    }

    fn conversations(&self, job: &JobView) -> ConversationsView {
        let input = ConversationsInput {
            case_id: self.case_id.clone(),
            job_id: job.id.clone(),
            skip: 0,
        };
        match self.app.dispatch(Command::ListConversations(input)) {
            Ok(Reply::Conversations(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn conversation(&self, job: &JobView, key: Option<&str>, lost: bool) -> Vec<ArtifactView> {
        let input = ConversationInput {
            case_id: self.case_id.clone(),
            job_id: job.id.clone(),
            key: key.map(str::to_owned),
            lost,
            skip: 0,
        };
        match self.app.dispatch(Command::GetConversation(input)) {
            Ok(Reply::Artifacts(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    }

    pub(super) fn rows(&self, job: &JobView, table: Option<u32>, lost: bool) -> Vec<RowView> {
        let mut all: Vec<RowView> = Vec::new();
        loop {
            let after = all.last().map_or(0, |row| row.id);
            let rows = self.page(&job.id, table, lost, after);
            if rows.is_empty() {
                return all;
            }
            all.extend(rows);
        }
    }
}

/// Uma base de mensagens como a de um telefone, com 200 linhas.
fn messages(path: &Path, wal: bool) -> Connection {
    let db = Connection::open(path).unwrap();
    let mode = if wal { "wal" } else { "delete" };
    db.execute_batch(&format!(
        "PRAGMA secure_delete = off; PRAGMA journal_mode = {mode}; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE sms (_id INTEGER PRIMARY KEY, address TEXT, body TEXT);
         WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM n WHERE i < 200)
         INSERT INTO sms SELECT i, '+25884' || (1000000 + i), 'mensagem número ' || i FROM n;"
    ))
    .unwrap();
    db
}

fn texts(rows: &[RowView]) -> Vec<(Option<&str>, &str)> {
    rows.iter()
        .map(|row| (row.number.as_deref(), &*row.values[2].text))
        .collect()
}

/// SQL-003 e ART-003: o que só está no `-journal` volta e diz de onde veio; e uma cópia de antes mostra o mesmo.
#[test]
fn what_a_change_deleted_comes_back_from_the_journal_and_from_an_older_copy() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let path = origin.join("mmssms.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA secure_delete = on; PRAGMA journal_mode = persist;
         CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT, date INTEGER,
           type INTEGER, body TEXT);
         WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM n WHERE i < 200)
         INSERT INTO sms SELECT i, 1, '+25884' || (1000000 + i), 1700000000000 + i * 1000, 1,
           'mensagem ' || i FROM n;",
    )
    .unwrap();
    fs::copy(&path, origin.join("antes.db")).unwrap();
    db.execute_batch("DELETE FROM sms WHERE _id BETWEEN 50 AND 59")
        .unwrap();
    drop(db);
    let journal = fs::read(origin.join("mmssms.db-journal")).unwrap();
    lab.import_all();

    let older = lab.analysed("antes.db").job;
    assert_eq!(older.journal, BesideState::None);
    let newer = lab.analysed("mmssms.db").job;
    assert_eq!(newer.journal, BesideState::Included);
    assert!(!newer.gaps && !older.gaps);
    assert_eq!(
        lab.artifacts(&newer, ArtifactKind::Message, false).len(),
        190
    );
    let deleted: Vec<_> = (50..60).rev().map(|i| format!("mensagem {i}")).collect();
    let texts = |found: &[ArtifactView]| -> Vec<_> {
        let found = found.iter().map(|item| item.text.clone().unwrap());
        found.collect()
    };
    let lost = lab.artifacts(&newer, ArtifactKind::Message, true);
    assert_eq!(texts(&lost), deleted);
    for item in &lost {
        assert_eq!((&*item.origin, item.still_live), ("RECOVERED", Some(false)));
        let version = item.version.as_ref().unwrap();
        assert_eq!(version.place, "JOURNAL");
        // A página que se diz tem mesmo a mensagem.
        let page = &journal[usize::try_from(version.offset).unwrap()..][..4096];
        let words = item.text.as_ref().unwrap().as_bytes();
        assert!(page.windows(words.len()).any(|part| part == words));
    }

    let compare = |job: &JobView, other: &JobView| {
        let input = CompareInput {
            case_id: lab.case_id.clone(),
            job_id: job.id.clone(),
            other_job_id: other.id.clone(),
            kind: ArtifactKind::Message,
            skip: 0,
        };
        match lab.app.dispatch(Command::CompareArtifacts(input)) {
            Ok(Reply::Comparison(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    };
    let found = compare(&older, &newer);
    assert_eq!(
        (found.total, found.other_total, found.other_read),
        (10, 190, true)
    );
    assert_eq!(texts(&found.artifacts), deleted);
    assert_eq!(compare(&newer, &older).total, 0);
}

/// O Android escreve cada parte de uma MMS com um número provisório e depois troca-o: a versão antiga, que fica
/// no `-wal`, não faz passar por apagada uma mensagem que está na base. O que ela dizia antes aparece.
#[test]
fn an_mms_that_is_in_the_database_is_not_shown_as_a_deleted_part() {
    let lab = Lab::new();
    let path = lab.folder.join("mmssms.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = wal; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT, date INTEGER,
           type INTEGER, body TEXT);
         CREATE TABLE pdu (_id INTEGER PRIMARY KEY AUTOINCREMENT, thread_id INTEGER, date INTEGER,
           msg_box INTEGER, sub TEXT, sub_cs INTEGER, m_type INTEGER);
         CREATE TABLE addr (_id INTEGER PRIMARY KEY, msg_id INTEGER, address TEXT, type INTEGER);
         CREATE TABLE part (_id INTEGER PRIMARY KEY AUTOINCREMENT, mid INTEGER, ct TEXT, name TEXT,
           fn TEXT, cl TEXT, _data TEXT, text TEXT);
         INSERT INTO part (mid, ct, text) VALUES (1700000000123, 'text/plain', 'viva');
         INSERT INTO part (mid, ct, text) VALUES (1700000000456, 'text/plain', 'rascunho');
         INSERT INTO pdu VALUES (1, 4, 1700000000, 1, NULL, NULL, 132),
           (2, 4, 1700000001, 3, NULL, NULL, 128);
         INSERT INTO addr VALUES (1, 1, '+258841111111', 137), (2, 2, '+258841111111', 151);
         UPDATE part SET mid = _id;
         UPDATE part SET text = 'definitivo' WHERE _id = 2;",
    )
    .unwrap();
    // Com a ligação aberta, para o SQLite não juntar o `-wal` à base.
    for name in ["mmssms.db", "mmssms.db-wal"] {
        fs::copy(lab.folder.join(name), lab.folder.join("origem").join(name)).unwrap();
    }
    drop(db);
    lab.import_all();
    let view = lab.analysed("mmssms.db");
    let texts = |lost| -> Vec<_> {
        let found = lab.artifacts(&view.job, ArtifactKind::Message, lost);
        let found = found.into_iter().map(|item| (item.text, item.state));
        found.collect()
    };
    let text = |text: &str| Some(text.to_owned());
    let state = |state: &str| Some(state.to_owned());
    assert_eq!(
        texts(false),
        [(text("definitivo"), state("DRAFT")), (text("viva"), None)]
    );
    let lost = texts(true);
    assert!(
        !lost.is_empty()
            && lost
                .iter()
                .all(|one| *one == (text("rascunho"), state("PART_ONLY"))),
        "{lost:?}"
    );
    let mut notes = view.artifact_notes.iter();
    assert!(notes.any(|note| note.code == "COPIES_HIDDEN"));
}

/// Os contactos dão nomes aos números das mensagens, mas só aos do mesmo telefone.
#[test]
fn contacts_name_the_numbers_of_their_own_import() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let open = |name: &str, sql: &str| {
        let db = Connection::open(origin.join(name)).unwrap();
        db.execute_batch(sql).unwrap();
    };
    let messages = "CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT,
           date INTEGER, type INTEGER, body TEXT);
         INSERT INTO sms VALUES (1, 1, '+258841234567', 1700000000000, 1, 'olá');";
    open("mmssms.db", messages);
    open(
        "contacts2.db",
        "CREATE TABLE mimetypes (_id INTEGER PRIMARY KEY, mimetype TEXT NOT NULL);
         CREATE TABLE raw_contacts (_id INTEGER PRIMARY KEY AUTOINCREMENT, contact_id INTEGER,
           deleted INTEGER NOT NULL DEFAULT 0, display_name TEXT);
         CREATE TABLE data (_id INTEGER PRIMARY KEY AUTOINCREMENT, mimetype_id INTEGER NOT NULL,
           raw_contact_id INTEGER NOT NULL, data1 TEXT);
         INSERT INTO mimetypes VALUES (5, 'vnd.android.cursor.item/phone_v2');
         INSERT INTO raw_contacts VALUES (1, 1, 0, 'Ana Sitoe'), (2, 2, 0, 'Só o nome');
         INSERT INTO data VALUES (1, 5, 1, '84 123 4567');",
    );
    fs::copy(origin.join("contacts2.db"), origin.join("copia.db")).unwrap();
    lab.import_all();
    let first = lab.analysed("mmssms.db").job;
    let names = |job: &JobView| -> Vec<_> {
        let found = lab.artifacts(job, ArtifactKind::Message, false);
        let names = found[0].names.iter();
        names.map(|one| (one.name.clone(), one.uncertain)).collect()
    };
    // Ainda não se analisou a base dos contactos.
    assert_eq!(names(&first), []);
    let view = lab.analysed("contacts2.db");
    assert_eq!((view.artifacts.contacts, view.artifacts.messages), (2, 0));
    assert_eq!(names(&first), [("Ana Sitoe".to_owned(), false)]);
    let elsewhere = || lab.artifacts(&first, ArtifactKind::Message, false)[0].names[0].elsewhere;
    // A mesma base analisada outra vez não é outra base, e uma cópia dela já é.
    lab.analysed("contacts2.db");
    assert!(!elsewhere());
    lab.analysed("copia.db");
    assert!(elsewhere());

    // Outro telefone do mesmo caso: a mesma pessoa pode ter lá outro nome, e não se adivinha.
    fs::remove_file(origin.join("contacts2.db")).unwrap();
    fs::rename(origin.join("mmssms.db"), origin.join("outro.db")).unwrap();
    lab.import_all();
    assert_eq!(names(&lab.analysed("outro.db").job), []);
}

/// SEARCH-001 e TL-001: procura-se em todas as análises do caso, e cada resultado diz de onde veio, quando, e com
/// que precisão. O que não se pôde ver é dito.
#[test]
fn a_search_finds_what_is_in_every_analysis_and_says_what_it_left_out() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let open = |name: &str, sql: &str| {
        let db = Connection::open(origin.join(name)).unwrap();
        db.execute_batch(sql).unwrap();
    };
    open(
        "mmssms.db",
        "PRAGMA secure_delete = off;
         CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT,
           date INTEGER, type INTEGER, body TEXT);
         INSERT INTO sms VALUES (1, 1, '+258841234567', 1700000000123, 1, 'A POLÍCIA vem às 10 🚓'),
           (2, 2, '+27841234567', 1700000300000, 2, 'paga amanhã'),
           (3, 1, '841234567', 0, 1, 'polícia sem data'),
           (4, 1, '+258841234567', 1700000100000, 1, 'a policia foi avisada');
         DELETE FROM sms WHERE _id = 4;",
    );
    open(
        "msgstore.db",
        "CREATE TABLE messages (_id INTEGER PRIMARY KEY, key_remote_jid TEXT, key_from_me INTEGER,
           timestamp INTEGER, data TEXT, media_wa_type TEXT, remote_resource TEXT, status INTEGER);
         INSERT INTO messages VALUES (1, '258841234567@s.whatsapp.net', 1, 1700000200000, 'sou eu', '0', NULL, 5);",
    );
    open(
        "wa.db",
        "CREATE TABLE wa_contacts (_id INTEGER PRIMARY KEY, jid TEXT, number TEXT, display_name TEXT, wa_name TEXT);
         INSERT INTO wa_contacts VALUES (1, '258841234567@s.whatsapp.net', '841234567', 'Ana Sitoe', NULL);",
    );
    lab.import_all();
    for name in ["mmssms.db", "msgstore.db", "wa.db"] {
        lab.analysed(name);
    }
    let all = || SearchInput {
        case_id: lab.case_id.clone(),
        text: String::new(),
        person: String::new(),
        from_ms: None,
        until_ms: None,
        application: None,
        session_id: None,
        kind: None,
        lost: false,
        marked: false,
        include: Vec::new(),
        skip: 0,
    };
    let search = |input| match lab.app.dispatch(Command::SearchArtifacts(input)) {
        Ok(Reply::Search(found)) => found,
        other => panic!("unexpected {other:?}"),
    };
    let texts = |view: &SearchView| -> Vec<_> {
        let found = view.found.iter();
        found
            .map(|one| one.record().unwrap().artifact.text.clone().unwrap())
            .collect()
    };

    // A timeline: tudo, por data, e o que não tem uma vem no fim.
    let timeline = search(all());
    let (first, last) = ("A POLÍCIA vem às 10 🚓", "polícia sem data");
    assert_eq!(texts(&timeline), ["paga amanhã", "sou eu", first, last]);
    assert_eq!((timeline.total, timeline.lost_total), (4, 1));
    assert_eq!((timeline.undated, timeline.unread), (0, 0));
    assert!(timeline.partial.is_empty(), "{:?}", timeline.partial);
    let one = timeline.found[2].record().unwrap();
    assert_eq!(one.application.as_deref(), Some("ANDROID"));
    assert!(one.path.ends_with("mmssms.db"));
    assert_eq!(one.artifact.origin, "LIVE");
    assert_eq!(one.artifact.time_raw.as_deref(), Some("1700000000123"));
    assert_eq!(one.time_precision, Some(TimePrecision::Millisecond));
    // Sem uma data que se saiba, também não se sabe a precisão.
    assert_eq!(timeline.found[3].record().unwrap().time_precision, None);
    let after = search(SearchInput { skip: 3, ..all() });
    assert_eq!((texts(&after), after.total), (vec![last.to_owned()], 4));

    // Sem acentos, e as apagadas à parte.
    let police = |lost| {
        search(SearchInput {
            text: "policia".to_owned(),
            lost,
            ..all()
        })
    };
    assert_eq!(texts(&police(false)), [first, last]);
    let lost = police(true);
    assert_eq!(
        (texts(&lost), lost.lost_total),
        (vec!["a policia foi avisada".to_owned()], 1)
    );
    assert_eq!(lost.found[0].record().unwrap().artifact.origin, "RECOVERED");
    let emoji = search(SearchInput {
        text: "🚓".to_owned(),
        ..all()
    });
    assert_eq!(texts(&emoji), [first]);

    // A pessoa, por número ou pelo nome que lhe dão os contactos, em todas as aplicações.
    for person in ["84 123 4567", "ana sitoe"] {
        let found = search(SearchInput {
            person: person.to_owned(),
            ..all()
        });
        assert_eq!(texts(&found), ["sou eu", first, last], "{person}");
    }
    let whatsapp = SearchInput {
        person: "Ana".to_owned(),
        application: Some("WHATSAPP".to_owned()),
        ..all()
    };
    assert_eq!(texts(&search(whatsapp)), ["sou eu"]);

    // As datas deixam de fora o que não tem uma, e isso é dito.
    let day = search(SearchInput {
        from_ms: Some(1_700_000_000_123),
        until_ms: Some(1_700_000_200_000),
        ..all()
    });
    assert_eq!((texts(&day), day.undated), (vec![first.to_owned()], 1));
    let contacts = search(SearchInput {
        kind: Some(ArtifactKind::Contact),
        text: "ana".to_owned(),
        ..all()
    });
    assert_eq!(contacts.total, 1);

    // Marcar não muda a evidência nem a análise, e a última versão é a que conta.
    let mark = |id: i64, marked: bool, note: &str| {
        lab.app.dispatch(Command::Bookmark(BookmarkInput {
            case_id: lab.case_id.clone(),
            artifact_id: id,
            marked,
            note: note.to_owned(),
        }))
    };
    let id = timeline.found[2].record().unwrap().artifact.id;
    let custody = lab.custody().total;
    assert!(matches!(
        mark(id, true, "ver"),
        Ok(Reply::Bookmark(Some(_)))
    ));
    assert!(mark(id, true, " ver com calma ").is_ok());
    assert!(mark(timeline.found[1].record().unwrap().artifact.id, true, "").is_ok());
    assert!(matches!(
        mark(timeline.found[1].record().unwrap().artifact.id, false, ""),
        Ok(Reply::Bookmark(None))
    ));
    assert!(mark(contacts.found[0].record().unwrap().artifact.id, true, "").is_ok());
    let code = |answer: Result<Reply, app_services::CommandError>| answer.unwrap_err().code;
    assert_eq!(
        code(mark(id, true, &"a".repeat(2001))),
        CommandErrorCode::InvalidNote
    );
    assert_eq!(code(mark(999_999, true, "")), CommandErrorCode::CaseChanged);
    assert_eq!(lab.custody().total, custody);

    // A mesma base analisada outra vez não repete as mensagens, e o que se marcou não se perde.
    lab.analysed("mmssms.db");
    let marked = search(SearchInput {
        marked: true,
        ..all()
    });
    assert_eq!((marked.total, marked.repeated), (2, 0));
    let found = marked.found[0]
        .record()
        .unwrap()
        .artifact
        .bookmark
        .as_ref()
        .unwrap();
    assert_eq!(
        (
            marked.found[0].record().unwrap().artifact.id,
            found.note.as_deref()
        ),
        (id, Some("ver com calma"))
    );
    assert!(found.by.contains("rui"));
    let again = search(all());
    assert_eq!((again.total, again.repeated), (4, 1));
    let session = lab.evidence()[0].session_id.clone();
    let only = search(SearchInput {
        session_id: Some(session),
        ..all()
    });
    assert_eq!(only.total, 4);
    let none = search(SearchInput {
        session_id: Some("x".to_owned()),
        ..all()
    });
    assert_eq!((none.total, none.found.len()), (0, 0));

    // Noutro telefone, os contactos deste não dizem quem é.
    fs::remove_file(origin.join("wa.db")).unwrap();
    fs::remove_file(origin.join("msgstore.db")).unwrap();
    fs::rename(origin.join("mmssms.db"), origin.join("outro.db")).unwrap();
    lab.import_all();
    lab.analysed("outro.db");
    let of = |person: &str| {
        search(SearchInput {
            person: person.to_owned(),
            ..all()
        })
    };
    assert_eq!((of("ana").total, of("841234567").total), (3, 5));

    // Uma base que nunca se lê toda também só conta uma vez, e o que não se sabe de quem é, é dito.
    for entry in fs::read_dir(&origin).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }
    open(
        "parte.db",
        "CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT,
           date INTEGER, type INTEGER, body TEXT);
         INSERT INTO sms VALUES (1, 1, NULL, 1700000001000, 1, 'sem número');
         CREATE TABLE calls (_id INTEGER PRIMARY KEY, outra TEXT);",
    );
    lab.import_all();
    lab.analysed("parte.db");
    lab.analysed("parte.db");
    let imports = lab.evidence();
    let mut part = imports.iter().filter(|import| {
        import
            .items
            .iter()
            .any(|item| item.path.ends_with("parte.db"))
    });
    let part = part.next().unwrap().session_id.clone();
    let of = |person: &str| {
        search(SearchInput {
            person: person.to_owned(),
            session_id: Some(part.clone()),
            ..all()
        })
    };
    let found = of("");
    assert_eq!(
        (found.total, found.repeated, found.partial.len()),
        (1, 1, 1)
    );
    let voided = found.found[0].record().unwrap().artifact.id;
    assert!(mark(voided, true, "").is_ok());
    // Entre os marcados também se diz que não se sabe de quem são todos.
    let marked = |person: &str| {
        search(SearchInput {
            person: person.to_owned(),
            session_id: Some(part.clone()),
            marked: true,
            ..all()
        })
    };
    assert_eq!((marked("").total, marked("").partial.len()), (1, 0));
    assert_eq!((marked("rosa").total, marked("rosa").partial.len()), (0, 1));
    let found = of("+258859999999");
    assert_eq!((found.total, found.anonymous), (0, 1));

    // De uma importação anulada não se encontra nada.
    let input = VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id: part.clone(),
        reason: "engano".to_owned(),
    };
    lab.app.dispatch(Command::VoidImport(input)).unwrap();
    let found = of("");
    assert_eq!(
        (found.total, found.partial.len(), found.repeated),
        (0, 0, 0)
    );
    // Nem o que lá se marcou, e já não se pode marcar.
    let marked = search(SearchInput {
        marked: true,
        ..all()
    });
    assert_eq!(marked.total, 2);
    let refused = mark(voided, true, "");
    assert_eq!(code(refused), CommandErrorCode::CaseChanged);
}

/// BOOK-002 e PDF-001: o relatório leva o que se marcou, com a nota e a origem, e nada das importações que ficam de fora.
#[test]
fn a_report_has_what_was_marked_and_a_pdf() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let long = "comprida ".repeat(1_000);
    let create = |name: &str, first: &str| {
        let db = Connection::open(origin.join(name)).unwrap();
        db.execute_batch(&format!(
            "PRAGMA secure_delete = off;
             CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT,
               date INTEGER, type INTEGER, body TEXT);
             INSERT INTO sms VALUES (1, 1, '+258841234567', 1700000000123, 1, '{first}'),
               (2, 1, '+258841234567', 1700000100000, 1, 'apagada à pressa'),
               (3, 1, '+258841234567', 1700000200000, 2, 'ninguém a marcou');
             DELETE FROM sms WHERE _id = 2;
             CREATE TABLE pdu (_id INTEGER PRIMARY KEY AUTOINCREMENT, thread_id INTEGER,
               date INTEGER, date_sent INTEGER DEFAULT 0, msg_box INTEGER, sub TEXT,
               sub_cs INTEGER, m_type INTEGER);
             CREATE TABLE addr (_id INTEGER PRIMARY KEY, msg_id INTEGER, contact_id INTEGER,
               address TEXT, type INTEGER, charset INTEGER, sub_id INTEGER DEFAULT -1);
             CREATE TABLE part (_id INTEGER PRIMARY KEY AUTOINCREMENT, mid INTEGER,
               seq INTEGER DEFAULT 0, ct TEXT, name TEXT, chset INTEGER, cd TEXT, fn TEXT,
               cid TEXT, cl TEXT, ctt_s INTEGER, ctt_t TEXT, _data TEXT, text TEXT,
               sub_id INTEGER DEFAULT -1);
             INSERT INTO pdu VALUES (1, 1, 1700000300, 0, 1, 'Fotografias', 106, 132);
             INSERT INTO part (mid, ct, _data) VALUES (1, 'image/jpeg', '/data/app_parts/PART_1'),
               (1, 'image/jpeg', '/data/app_parts/PART_2'),
               (1, 'image/jpeg', '/data/app_parts/PART_3');",
        ))
        .unwrap();
    };
    let photo = |folder: &str, name: &str| {
        let folder = origin.join(folder).join("data/app_parts");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(name), folder.to_str().unwrap()).unwrap();
    };
    let mark = |id: i64, marked: bool, note: &str| {
        let input = BookmarkInput {
            case_id: lab.case_id.clone(),
            artifact_id: id,
            marked,
            note: note.to_owned(),
        };
        lab.app.dispatch(Command::Bookmark(input)).unwrap();
    };
    create("mmssms.db", &long);
    photo("a", "PART_1");
    lab.import_all();
    let job = lab.analysed("mmssms.db").job;
    let live = lab.artifacts(&job, ArtifactKind::Message, false);
    let first = live.iter().find(|one| one.cut).unwrap().id;
    let lost = lab.artifacts(&job, ArtifactKind::Message, true)[0].id;
    mark(lost, true, "");
    mark(first, true, "ver com calma");
    let mms = live.iter().find(|one| one.media.is_some()).unwrap().id;
    mark(mms, true, "");
    let chosen = lab.evidence()[0].session_id.clone();

    // Outro telefone, que não se escolhe.
    fs::remove_file(origin.join("mmssms.db")).unwrap();
    create("outro.db", "segredo de outro caso");
    fs::remove_dir_all(origin.join("a")).unwrap();
    photo("b", "PART_2");
    photo("c", "PART_2");
    lab.import_all();
    let job = lab.analysed("outro.db").job;
    for one in lab.artifacts(&job, ArtifactKind::Message, false) {
        mark(one.id, true, "de fora");
    }

    let preview = || {
        let input = PreviewExportInput {
            case_id: lab.case_id.clone(),
            kind: ExportKind::Report,
            session_ids: vec![chosen.clone()],
        };
        match lab.app.dispatch(Command::PreviewExport(input)) {
            Ok(Reply::ExportPreview(seen)) => seen,
            other => panic!("unexpected {other:?}"),
        }
    };
    let export = |seen: &ExportPreview| {
        let input = ExportPackageInput {
            case_id: lab.case_id.clone(),
            kind: ExportKind::Report,
            session_ids: vec![chosen.clone()],
            custody_seq: seen.custody_seq,
            marks: seen.marks,
            clear: false,
        };
        let folder = lab.folder.join("pen");
        fs::create_dir_all(&folder).unwrap();
        let done = lab
            .app
            .dispatch(Command::ExportPackage(input, folder.clone()));
        done.map(|done| match done {
            Reply::Exported(done) => (folder, done),
            other => panic!("unexpected {other:?}"),
        })
    };
    let seen = preview();
    let marked = |import: &app_services::ExportImport| (import.marked, import.marked_lost);
    assert_eq!(marked(&seen.included[0]), (3, 1));
    assert_eq!(marked(&seen.excluded[0]), (3, 0));
    // Uma marca que muda depois de se ver o que sai obriga a ver outra vez.
    mark(first, true, "é o mesmo número");
    let refused = export(&seen).map(|_| ()).unwrap_err();
    assert_eq!(refused.code, CommandErrorCode::CaseChanged);

    let (folder, done) = export(&preview()).unwrap();
    let text = fs::read_to_string(folder.join(&done.file)).unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let records = report["records"].as_array().unwrap();
    assert_eq!(records.len(), 3);
    let [one, mms, other] = [&records[0], &records[1], &records[2]];
    assert_eq!(
        (&one["live"], &other["live"]),
        (&true.into(), &false.into())
    );
    assert_eq!(one["text"], long);
    // O que só está numa importação que ficou de fora não se diz que falta, nem quantos há.
    let files = mms["files"].as_array().unwrap().iter();
    let states: Vec<_> = files.map(|file| file["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["PRESENT", "EXCLUDED", "MISSING"]);
    assert_eq!(one["mark"]["note"], "é o mesmo número");
    assert_eq!(one["application"], "ANDROID");
    assert_eq!(one["timePrecision"], "MILLISECOND");
    assert_eq!(other["text"], "apagada à pressa");
    assert_eq!(other["origin"], "RECOVERED");
    let analyses = report["analyses"].as_array().unwrap();
    assert_eq!(analyses.len(), 1);
    assert_eq!(analyses[0]["id"], one["analysisId"]);
    assert_eq!(analyses[0]["complete"], true);
    let codes = report["limitations"].as_array().unwrap().iter();
    let codes: Vec<_> = codes.map(|one| one["code"].as_str().unwrap()).collect();
    assert!(codes.contains(&"RECORDS_RECOVERED") && !codes.contains(&"ANALYSIS_NOT_COMPLETE"));
    for hidden in ["ninguém a marcou", "segredo de outro caso", "de fora"] {
        assert!(!text.contains(&format!("\"{hidden}\"")), "{hidden}");
    }
    let pdf = done.pdf.unwrap();
    let bytes = fs::read(folder.join(&pdf.file)).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(sha256(&bytes), pdf.sha256);

    // Um pacote leva o mesmo relatório, e o verificador sabe lê-lo.
    let (_, path) = lab.export(true);
    lab.wait();
    let extracted = lab.folder.join("extraido");
    fs::create_dir(&extracted).unwrap();
    let options = forensight_verify::Options {
        code: None,
        checkpoint: None,
        extract_to: Some(&extracted),
    };
    forensight_verify::verify(&*fs::read(&path).unwrap(), &options).unwrap();
    let text = fs::read_to_string(extracted.join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["records"].as_array().unwrap().len(), 6);
}

/// O Android escreve o nome de uma chamada depois dela. A linha de antes, que fica no `-wal`, não a faz passar por
/// apagada.
#[test]
fn a_call_that_got_its_name_later_is_not_shown_as_deleted() {
    let lab = Lab::new();
    let db = Connection::open(lab.folder.join("calllog.db")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = wal; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE calls (_id INTEGER PRIMARY KEY AUTOINCREMENT, number TEXT, date INTEGER,
           duration INTEGER, type INTEGER, name TEXT);
         INSERT INTO calls VALUES (1, '841', 1700000000000, 61, 1, NULL);
         UPDATE calls SET name = 'Ana Sitoe';",
    )
    .unwrap();
    for name in ["calllog.db", "calllog.db-wal"] {
        fs::copy(lab.folder.join(name), lab.folder.join("origem").join(name)).unwrap();
    }
    drop(db);
    lab.import_all();
    let view = lab.analysed("calllog.db");
    assert_eq!((view.artifacts.calls, view.artifacts.lost_calls), (1, 0));
    let calls = lab.artifacts(&view.job, ArtifactKind::Call, false);
    assert_eq!(calls[0].name.as_deref(), Some("Ana Sitoe"));
    let mut notes = view.artifact_notes.iter();
    assert!(notes.any(|note| note.code == "COPIES_HIDDEN"));
}

/// PROC-001 e SQL-001: tudo o que a base tem, com e sem WAL, e de onde veio. O original não muda.
#[test]
fn a_sealed_database_gives_its_rows_and_the_deleted_ones() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let db = messages(&origin.join("sms.db"), false);
    db.execute_batch("DELETE FROM sms WHERE _id > 100").unwrap();
    drop(db);
    // Com a ligação aberta, o que é novo está só no WAL.
    let db = messages(&origin.join("chat.db"), true);
    db.execute_batch(
        "PRAGMA wal_checkpoint(TRUNCATE);
         INSERT INTO sms VALUES (201, '+258840000000', 'só no WAL');
         DELETE FROM sms WHERE _id = 5;",
    )
    .unwrap();
    lab.source("nota.txt", b"isto nao e uma base de dados");
    let _ = fs::remove_file(origin.join("chat.db-shm"));
    let before: Vec<_> = ["sms.db", "chat.db", "chat.db-wal"]
        .map(|name| fs::read(origin.join(name)).unwrap())
        .into();
    lab.import_all();
    drop(db);

    let view = lab.analysed("sms.db");
    let job = &view.job;
    assert_eq!(
        (job.status, job.wal),
        (JobStatus::Completed, BesideState::None)
    );
    assert_eq!(job.object_id, lab.sealed("sms.db"));
    let digest = sha256(wasm_host::SQLITE);
    assert_eq!(job.module_sha256, digest);
    let table = view
        .tables
        .iter()
        .position(|table| table.name.as_deref() == Some("sms"));
    let table = &view.tables[table.unwrap()];
    let columns = ["_id", "address", "body"].map(str::to_owned);
    assert_eq!(table.columns.as_deref(), Some(&columns[..]));
    assert_eq!(table.live, 100);
    let live = lab.rows(job, table.position, false);
    let expected: Vec<_> = (1..=100)
        .map(|i| (i.to_string(), format!("mensagem número {i}")))
        .collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|(n, text)| (Some(&**n), &**text))
        .collect();
    assert_eq!(texts(&live), expected);
    assert!(live.iter().all(|row| row.origin == "LIVE" && row.page > 0));
    // As apagadas voltam, e nunca no meio das vivas.
    let lost = lab.rows(job, table.position, true);
    assert_eq!(lost.len() as u64, table.lost);
    assert!(lost.iter().all(|row| row.origin == "RECOVERED"));
    let back = lost.iter().filter(|row| {
        let number = row.values[2].text.strip_prefix("mensagem número ");
        number.is_some_and(|number| number.parse::<u32>().is_ok_and(|number| number > 100))
    });
    assert!(back.count() > 90, "{}", lost.len());

    let view = lab.analysed("chat.db");
    assert_eq!(view.job.wal, BesideState::Included);
    let table = view
        .tables
        .iter()
        .find(|table| table.name.as_deref() == Some("sms"));
    let table = table.unwrap();
    assert_eq!(table.live, 200);
    let live = lab.rows(&view.job, table.position, false);
    assert!(texts(&live).contains(&(Some("201"), "só no WAL")));
    assert!(!texts(&live).iter().any(|(number, _)| *number == Some("5")));
    let lost = lab.rows(&view.job, table.position, true);
    // A que o WAL apagou: a versão da base, e o que sobrou dela na página nova.
    let mut old = lost.iter().filter(|row| row.number.as_deref() == Some("5"));
    assert!(old.clone().all(|row| row.still_live == Some(false)));
    assert!(old.any(|row| row.origin == "SUPERSEDED"));

    // O que não é uma base não finge que é uma base vazia.
    let view = lab.analysed("nota.txt");
    assert!(
        !view.warnings.is_empty() && view.tables.is_empty(),
        "{view:?}"
    );

    // SQL-001: a evidência continua a ser o que foi selado, e a origem o que era.
    lab.verify(None);
    lab.wait();
    let (verification, incidents) = lab.last_verification();
    assert_eq!((verification.failed, incidents), (0, 0));
    for (name, before) in ["sms.db", "chat.db", "chat.db-wal"].iter().zip(before) {
        let imports = lab.evidence();
        let mut items = imports.iter().flat_map(|import| &import.items);
        let item = items.find(|item| Path::new(&item.path).ends_with(name));
        let found = &item.unwrap().evidence.as_ref().unwrap().sha256;
        assert_eq!(*found, Some(sha256(&before)), "{name}");
    }
    let actions = lab.actions();
    let analyses = actions
        .iter()
        .filter(|action| *action == "ANALYSIS_COMPLETED");
    assert_eq!(analyses.count(), 3);
}

/// O que se vê de uma mensagem ou de uma chamada: sentido, estado, número, hora, duração e texto.
type Seen<'a> = (
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<i64>,
    Option<i64>,
    Option<&'a str>,
);

fn seen(found: &ArtifactView) -> Seen<'_> {
    (
        found.direction.as_deref(),
        found.state.as_deref(),
        found.number.as_deref(),
        found.time_ms,
        found.duration,
        found.text.as_deref(),
    )
}

/// ART-001: as mensagens e as chamadas do Android e do iPhone, iguais ao que se escreveu.
#[test]
fn messages_and_calls_of_both_systems_are_what_was_written() {
    const AT: i64 = 1_700_000_000;
    /// A mesma hora, contada como o iPhone conta.
    const APPLE: i64 = AT - 978_307_200;
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let open = |name: &str, sql: &str| {
        let db = Connection::open(origin.join(name)).unwrap();
        db.execute_batch(sql).unwrap();
    };
    // As colunas e a ordem delas são as do AOSP.
    open(
        "mmssms.db",
        &format!(
            "PRAGMA secure_delete = off;
             CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT,
               person INTEGER, date INTEGER, date_sent INTEGER DEFAULT 0, protocol INTEGER,
               read INTEGER DEFAULT 0, status INTEGER DEFAULT -1, type INTEGER,
               reply_path_present INTEGER, subject TEXT, body TEXT, service_center TEXT,
               locked INTEGER DEFAULT 0, sub_id INTEGER DEFAULT -1, error_code INTEGER DEFAULT 0,
               creator TEXT, seen INTEGER DEFAULT 0);
             CREATE TABLE pdu (_id INTEGER PRIMARY KEY AUTOINCREMENT, thread_id INTEGER,
               date INTEGER, date_sent INTEGER DEFAULT 0, msg_box INTEGER, sub TEXT,
               sub_cs INTEGER, m_type INTEGER);
             CREATE TABLE addr (_id INTEGER PRIMARY KEY, msg_id INTEGER, contact_id INTEGER,
               address TEXT, type INTEGER, charset INTEGER, sub_id INTEGER DEFAULT -1);
             CREATE TABLE part (_id INTEGER PRIMARY KEY AUTOINCREMENT, mid INTEGER,
               seq INTEGER DEFAULT 0, ct TEXT, name TEXT, chset INTEGER, cd TEXT, fn TEXT,
               cid TEXT, cl TEXT, ctt_s INTEGER, ctt_t TEXT, _data TEXT, text TEXT,
               sub_id INTEGER DEFAULT -1);
             INSERT INTO pdu VALUES (1, 4, {AT} - 1, 0, 1, 'Festa', 106, 132);
             INSERT INTO addr (msg_id, address, type) VALUES (1, '+258849999999', 137);
             INSERT INTO part (mid, ct, _data, text) VALUES (1, 'text/plain', NULL, 'vem'),
               (1, 'image/jpeg', '/data/user_de/0/com.android.providers.telephony/app_parts/PART_1',
                 NULL),
               (1, 'image/jpeg', '/data/user_de/0/com.android.providers.telephony/app_parts/PART_2',
                 NULL);
             WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM n WHERE i < 120)
             INSERT INTO sms (_id, address, date, type, body)
               SELECT i, '+25884' || (1000000 + i), ({AT} + i) * 1000, 1 + i % 2, 'olá ' || i
               FROM n;
             DELETE FROM sms WHERE _id > 60;"
        ),
    );
    open(
        "calllog.db",
        &format!(
            "CREATE TABLE calls (_id INTEGER PRIMARY KEY AUTOINCREMENT, number TEXT,
               presentation INTEGER NOT NULL DEFAULT 1, date INTEGER, duration INTEGER,
               type INTEGER);
             INSERT INTO calls (number, date, duration, type) VALUES
               ('841', {AT}000, 61, 1), ('842', {AT}000 - 1, 0, 3), ('843', {AT}000 - 2, 5, 2);"
        ),
    );
    open(
        "sms.db",
        &format!(
            "CREATE TABLE message (ROWID INTEGER PRIMARY KEY AUTOINCREMENT, guid TEXT, text TEXT,
               handle_id INTEGER DEFAULT 0, service TEXT, date INTEGER, is_from_me INTEGER,
               attributedBody BLOB, item_type INTEGER DEFAULT 0);
             CREATE TABLE handle (ROWID INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT);
             CREATE TABLE chat (ROWID INTEGER PRIMARY KEY AUTOINCREMENT, chat_identifier TEXT);
             CREATE TABLE chat_message_join (chat_id INTEGER, message_id INTEGER,
               PRIMARY KEY (chat_id, message_id));
             INSERT INTO handle VALUES (3, '+258861');
             INSERT INTO chat VALUES (8, '+258862');
             INSERT INTO chat_message_join VALUES (8, 2);
             INSERT INTO message VALUES
               (1, 'a', 'recebida', 3, 'SMS', {APPLE}000000000, 0, NULL, 0),
               (2, 'b', NULL, 0, 'iMessage', {APPLE}000000000 - 1000000, 1,
                 CAST(x'040b' || 'streamtyped' || x'84084E53537472696E67019484012B07'
                   || 'enviada' || x'86' AS BLOB), 0);"
        ),
    );
    open(
        "CallHistory.storedata",
        &format!(
            "CREATE TABLE ZCALLRECORD (Z_PK INTEGER PRIMARY KEY, ZANSWERED INTEGER,
               ZORIGINATED INTEGER, ZDATE TIMESTAMP, ZDURATION FLOAT, ZADDRESS VARCHAR,
               ZSERVICE_PROVIDER VARCHAR);
             INSERT INTO ZCALLRECORD VALUES
               (1, 1, 0, {APPLE}.25, 12.7, '+258863', 'com.apple.Telephony'),
               (2, 0, 0, {APPLE} - 1, 0, '+258864', 'com.apple.FaceTime'),
               (3, 0, 1, {APPLE} - 2, 30, '+258865', 'com.apple.Telephony');"
        ),
    );
    let parts = origin.join("com.android.providers.telephony/app_parts");
    fs::create_dir_all(&parts).unwrap();
    fs::write(parts.join("PART_1"), b"fotografia").unwrap();
    lab.import_all();

    let view = lab.analysed("mmssms.db");
    let live = lab.artifacts(&view.job, ArtifactKind::Message, false);
    assert_eq!((live.len(), view.artifacts.messages), (61, 61));
    // A MMS, com o ficheiro que está no caso e o que falta.
    let mms = &live[60];
    let expected = (
        Some("INCOMING"),
        None,
        Some("+258849999999"),
        Some((AT - 1) * 1000),
        None,
        Some("vem"),
    );
    assert_eq!(seen(mms), expected);
    assert_eq!(mms.subject.as_deref(), Some("Festa"));
    let states: Vec<_> = mms
        .media
        .iter()
        .chain(&mms.more)
        .map(|one| one.state)
        .collect();
    assert_eq!(states, [MediaState::Present, MediaState::Missing]);
    for (found, i) in live.iter().zip((1..=60).rev()) {
        let direction = if i % 2 == 0 { "INCOMING" } else { "OUTGOING" };
        let (number, text) = (format!("+25884{}", 1_000_000 + i), format!("olá {i}"));
        let time = (AT + i) * 1000;
        let expected = (
            Some(direction),
            None,
            Some(&*number),
            Some(time),
            None,
            Some(&*text),
        );
        assert_eq!(seen(found), expected);
    }
    let lost = lab.artifacts(&view.job, ArtifactKind::Message, true);
    assert_eq!(lost.len() as u64, view.artifacts.lost_messages);
    assert!(lost.len() > 50, "{}", lost.len());
    assert!(lost.iter().all(|found| found.origin == "RECOVERED"));

    let ms = AT * 1000;
    let (incoming, outgoing) = (Some("INCOMING"), Some("OUTGOING"));
    let all = |name: &str, kind| {
        let view = lab.analysed(name);
        assert!(view.artifact_notes.is_empty(), "{:?}", view.artifact_notes);
        lab.artifacts(&view.job, kind, false)
    };
    let found = all("calllog.db", ArtifactKind::Call);
    assert_eq!(
        found.iter().map(seen).collect::<Vec<_>>(),
        [
            (incoming, None, Some("841"), Some(ms), Some(61), None),
            (
                incoming,
                Some("MISSED"),
                Some("842"),
                Some(ms - 1),
                Some(0),
                None
            ),
            (outgoing, None, Some("843"), Some(ms - 2), Some(5), None),
        ]
    );
    let found = all("sms.db", ArtifactKind::Message);
    assert_eq!(
        found.iter().map(seen).collect::<Vec<_>>(),
        [
            (
                incoming,
                None,
                Some("+258861"),
                Some(ms),
                None,
                Some("recebida")
            ),
            (
                outgoing,
                None,
                Some("+258862"),
                Some(ms - 1),
                None,
                Some("enviada")
            ),
        ]
    );
    let found = all("CallHistory.storedata", ArtifactKind::Call);
    assert_eq!(
        found.iter().map(seen).collect::<Vec<_>>(),
        [
            (
                incoming,
                None,
                Some("+258863"),
                Some(ms + 250),
                Some(12),
                None
            ),
            (
                incoming,
                Some("NOT_ANSWERED"),
                Some("+258864"),
                Some(ms - 1000),
                Some(0),
                None
            ),
            (
                outgoing,
                None,
                Some("+258865"),
                Some(ms - 2000),
                Some(30),
                None
            ),
        ]
    );
}

/// ART-001 e ART-002: as conversas do WhatsApp, e o ficheiro de cada mensagem, se está no caso.
#[test]
fn whatsapp_messages_come_with_their_people_and_files() {
    const AT: i64 = 1_700_000_000_000;
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let folder = origin.join("com.whatsapp");
    let images = folder.join("Media/WhatsApp Images");
    fs::create_dir_all(images.join("Sent")).unwrap();
    fs::write(images.join("a.jpg"), b"imagem").unwrap();
    // O mesmo nome noutra pasta não é o mesmo ficheiro.
    fs::write(images.join("Sent/a.jpg"), b"outra").unwrap();
    fs::write(images.join("b.jpg"), b"trocada").unwrap();
    fs::write(images.join("mudou-de-nome.jpg"), b"video").unwrap();
    // Duas pastas com o mesmo nome e fotografias diferentes: não se escolhe uma.
    for copy in ["um", "dois"] {
        let folder = origin.join(copy).join("Media/WhatsApp Images");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("c.jpg"), copy).unwrap();
    }
    // Os SHA-256 de «imagem» e de «video», em base64.
    let hash = |bytes: &[u8]| {
        let hex = sha256(bytes);
        base64(hex.strip_prefix("sha256:").unwrap_or(&hex))
    };
    let db = Connection::open(folder.join("msgstore.db")).unwrap();
    db.execute_batch(&format!(
        "PRAGMA secure_delete = off;
         CREATE TABLE jid (_id INTEGER PRIMARY KEY AUTOINCREMENT, user TEXT NOT NULL,
           server TEXT NOT NULL, raw_string TEXT);
         CREATE TABLE jid_map (lid_row_id INTEGER PRIMARY KEY, jid_row_id INTEGER NOT NULL);
         CREATE TABLE chat (_id INTEGER PRIMARY KEY AUTOINCREMENT, jid_row_id INTEGER UNIQUE,
           subject TEXT);
         CREATE TABLE message (_id INTEGER PRIMARY KEY AUTOINCREMENT, chat_row_id INTEGER NOT NULL,
           from_me INTEGER NOT NULL, key_id TEXT NOT NULL, sender_jid_row_id INTEGER, status INTEGER,
           timestamp INTEGER, message_type INTEGER, text_data TEXT);
         CREATE TABLE message_media (message_row_id INTEGER PRIMARY KEY, chat_row_id INTEGER,
           file_path TEXT, file_size INTEGER, mime_type TEXT, file_hash TEXT, media_name TEXT,
           media_caption TEXT);
         CREATE TABLE group_participant_user (_id INTEGER PRIMARY KEY, group_jid_row_id INTEGER,
           user_jid_row_id INTEGER, rank INTEGER);
         CREATE TABLE call_log (_id INTEGER PRIMARY KEY, jid_row_id INTEGER, from_me INTEGER,
           timestamp INTEGER, video_call INTEGER, duration INTEGER, call_result INTEGER,
           group_jid_row_id INTEGER);
         CREATE TABLE group_participants (_id INTEGER PRIMARY KEY, gjid TEXT, jid TEXT, admin INTEGER);
         INSERT INTO jid VALUES (1, '841', 's.whatsapp.net', '841@s.whatsapp.net'),
           (2, '77', 'lid', '77@lid'), (3, '842', 's.whatsapp.net', '842@s.whatsapp.net'),
           (4, '120', 'g.us', '120@g.us');
         INSERT INTO jid_map VALUES (2, 3);
         INSERT INTO chat VALUES (1, 1, NULL), (2, 4, 'Família');
         INSERT INTO message VALUES
           (1, 1, 0, 'k1', 0, 0, {AT}, 0, 'esta apaga-se já a seguir'),
           (2, 1, 0, 'k2', 0, 0, {AT} + 2, 0, 'olá'),
           (3, 2, 0, 'k3', 2, 0, {AT} + 3, 1, NULL),
           (4, 2, 1, 'k4', 0, 13, {AT} + 4, 3, NULL),
           (5, 2, 1, 'k5', 0, 13, {AT} + 5, 1, NULL),
           (6, 2, 1, 'k6', 0, 13, {AT} + 6, 2, NULL),
           (7, 2, 1, 'k7', 0, 13, {AT} + 7, 1, NULL);
         DELETE FROM message WHERE _id = 1;
         INSERT INTO message_media VALUES
           (3, 2, 'Media/WhatsApp Images/a.jpg', 6, 'image/jpeg', NULL, NULL, 'vê isto'),
           (4, 2, 'Media/WhatsApp Video/v.mp4', 5, 'video/mp4', '{}', NULL, NULL),
           (5, 2, 'Media/WhatsApp Images/b.jpg', 6, 'image/jpeg', '{}', NULL, NULL),
           (6, 2, 'Media/WhatsApp Voice Notes/n.opus', 9, 'audio/ogg', NULL, NULL, NULL),
           (7, 2, 'Media/WhatsApp Images/c.jpg', 2, 'image/jpeg', NULL, NULL, NULL);
         INSERT INTO group_participant_user VALUES (1, 4, 3, 2), (2, 4, 1, 0);
         INSERT INTO call_log VALUES (1, 1, 1, {AT}, 1, 61, 5, 0), (2, 1, 0, {AT} - 1, 0, 9, 5, 4);
         INSERT INTO group_participants VALUES (1, '120@g.us', '841@s.whatsapp.net', 0);",
        hash(b"video"),
        hash(b"imagem original")
    ))
    .unwrap();
    drop(db);
    lab.import_all();

    let view = lab.analysed("msgstore.db");
    let notes: Vec<_> = view.artifact_notes.iter().map(|note| &*note.code).collect();
    assert_eq!(notes, ["GROUP_CALL_PEOPLE", "TWO_VERSIONS"]);
    let found = lab.artifacts(&view.job, ArtifactKind::Message, false);
    let numbers: Vec<_> = found
        .iter()
        .rev()
        .map(|found| (found.time_ms.unwrap() - AT, found.number.as_deref()))
        .collect();
    let known = [
        (2, Some("841@s.whatsapp.net")),
        (3, Some("842@s.whatsapp.net")),
    ];
    assert_eq!(numbers[..2], known);
    assert_eq!(numbers[2..], [4, 5, 6, 7].map(|at| (at, None)));
    assert_eq!(found[4].chat_name.as_deref(), Some("Família"));
    let media: Vec<_> = found
        .iter()
        .rev()
        .filter_map(|found| found.media.as_ref())
        .map(|media| {
            (
                &*media.kind,
                media.state,
                media.confirmed,
                media.object_id.clone(),
            )
        })
        .collect();
    let id = |name: &str| Some(lab.sealed(name));
    assert_eq!(
        media,
        [
            (
                "IMAGE",
                MediaState::Present,
                None,
                id("WhatsApp Images/a.jpg")
            ),
            // Pelo conteúdo, mesmo com outro nome.
            (
                "VIDEO",
                MediaState::Present,
                Some(true),
                id("mudou-de-nome.jpg")
            ),
            ("IMAGE", MediaState::Present, Some(false), id("b.jpg")),
            ("AUDIO", MediaState::Missing, None, None),
            ("IMAGE", MediaState::Ambiguous, None, None),
        ]
    );
    let caption = found[4].media.as_ref().unwrap().caption.as_deref();
    assert_eq!(caption, Some("vê isto"));

    let lost = lab.artifacts(&view.job, ArtifactKind::Message, true);
    let mut texts = lost.iter().filter_map(|found| found.text.as_deref());
    assert!(
        texts.any(|text| text.starts_with("esta apaga-se")),
        "{lost:?}"
    );
    let calls = lab.artifacts(&view.job, ArtifactKind::Call, false);
    let call = (
        calls[0].number.as_deref(),
        calls[0].video,
        calls[0].duration,
    );
    assert_eq!(call, (Some("841@s.whatsapp.net"), Some(true), Some(61)));
    let members = lab.artifacts(&view.job, ArtifactKind::Member, false);
    let members: Vec<_> = members
        .iter()
        .map(|found| (found.number.as_deref(), found.state.as_deref()))
        .collect();
    assert_eq!(
        members,
        [
            (Some("842@s.whatsapp.net"), Some("ADMIN")),
            (Some("841@s.whatsapp.net"), None),
            // A mesma, na tabela antiga.
            (Some("841@s.whatsapp.net"), None)
        ]
    );
    assert_eq!((view.artifacts.members, view.artifacts.calls), (3, 2));

    // ART-004: as mensagens e as chamadas de cada um juntas, e as apagadas à parte.
    let all = lab.conversations(&view.job);
    let seen: Vec<_> = all
        .conversations
        .iter()
        .map(|one| {
            let counts = (one.messages, one.calls);
            (one.address.as_deref(), one.name.as_deref(), counts)
        })
        .collect();
    let known = [
        (Some("120@g.us"), Some("Família"), (5, 1)),
        (Some("841@s.whatsapp.net"), None, (1, 1)),
    ];
    assert_eq!((all.total, &*seen), (2, &known[..]));
    assert!(all.conversations[1].lost_messages > 0);
    let ana = Some("=841@s.whatsapp.net");
    let kinds: Vec<_> = lab
        .conversation(&view.job, ana, false)
        .iter()
        .map(|found| found.kind)
        .collect();
    assert_eq!(kinds, [ArtifactKind::Message, ArtifactKind::Call]);
    let lost = lab.conversation(&view.job, ana, true);
    assert!(lost.iter().all(|found| found.origin == "RECOVERED"));
}

fn base64(hex: &str) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits: String = hex
        .chars()
        .map(|digit| format!("{:04b}", digit.to_digit(16).unwrap()))
        .collect();
    bits.push_str("00");
    let letters = bits.as_bytes().chunks(6).map(|six| {
        let six = std::str::from_utf8(six).unwrap();
        char::from(LETTERS[usize::from_str_radix(six, 2).unwrap()])
    });
    letters.chain(['=']).collect()
}

/// PROC-002: nada do que acontece à análise toca na evidência ou na aplicação.
#[test]
fn an_analysis_that_stops_is_never_complete() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    // Com poucas linhas, a análise podia acabar antes de chegar quem a mata: no Windows, é um processo novo.
    let db = messages(&origin.join("sms.db"), false);
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (VALUES (201) UNION ALL SELECT i + 1 FROM n WHERE i < 200000)
         INSERT INTO sms SELECT i, '+258841234567', 'mensagem número ' || i FROM n;",
    )
    .unwrap();
    drop(db);
    lab.import_all();
    let last = || {
        let job = lab.jobs().remove(0);
        assert!(job.finished_at.is_some());
        (job.status, job.stop_reason)
    };
    let incomplete = |reason: &str| (JobStatus::Incomplete, Some(reason.to_owned()));

    lab.analyse("sms.db").unwrap();
    lab.run(Command::CancelJob(lab.input())).unwrap();
    lab.wait();
    assert_eq!(last(), incomplete("CANCELLED"));

    // O processo do parser morre; o broker e a aplicação continuam.
    #[cfg(unix)]
    {
        let broker = lab.app.broker().pid().unwrap().to_string();
        lab.analyse("sms.db").unwrap();
        let mut worker = String::new();
        wait_until("the parser", || {
            let mut children = std::process::Command::new("pgrep");
            let found = children.args(["-P", &broker]).output().unwrap().stdout;
            String::from_utf8(found)
                .unwrap()
                .trim()
                .clone_into(&mut worker);
            !worker.is_empty()
        });
        kill(&worker);
        lab.wait();
        assert_eq!(last(), incomplete("WORKER_FAILED"));
        assert_eq!(lab.app.broker().pid().unwrap().to_string(), broker);
    }

    // Morre o broker.
    lab.analyse("sms.db").unwrap();
    kill(&lab.app.broker().pid().unwrap().to_string());
    lab.wait();
    wait_until("another broker", || {
        lab.app.broker().state() == app_services::BrokerState::Active
    });
    lab.enter("rui", &phrase("rui"));
    assert_eq!(last(), incomplete("INTERRUPTED"));

    // Fechar a aplicação a meio.
    lab.analyse("sms.db").unwrap();
    let lab = lab.reopened_after(|_| ());
    lab.enter("rui", &phrase("rui"));
    let job = lab.jobs().remove(0);
    assert_eq!(job.stop_reason.as_deref(), Some("INTERRUPTED"));

    // Matá-la: não houve quem registasse o fim.
    let lab = lab.reopened_after(|closed| {
        let mut helper = std::process::Command::new(std::env::current_exe().unwrap());
        helper
            .args(["--exact", "helper_import", "--ignored"])
            .env("HELPER_FOLDER", &closed.folder)
            .env("HELPER_CASE", &closed.case_id)
            .env("HELPER_STOP", "-")
            .env("HELPER_ANALYSE", "1");
        assert!(!helper.output().unwrap().status.success());
    });
    lab.enter("rui", &phrase("rui"));
    let job = lab.jobs().remove(0);
    assert_eq!(
        (job.status, job.finished_at),
        (JobStatus::Interrupted, None)
    );
    let actions = lab.actions();
    assert_eq!(
        actions
            .iter()
            .rfind(|action| action.starts_with("ANALYSIS"))
            .unwrap(),
        "ANALYSIS_STARTED"
    );

    // E a seguir analisa-se como se nada fosse.
    let started = Instant::now();
    assert_eq!(lab.analysed("sms.db").job.status, JobStatus::Completed);
    println!("uma análise inteira: {:?}", started.elapsed());
    lab.verify(None);
    lab.wait();
    assert_eq!(lab.last_verification().1, 0);
}

/// O parser nunca recebe bytes que não sejam os que foram selados.
#[test]
fn altered_evidence_is_not_analysed() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    drop(messages(&origin.join("sms.db"), false));
    drop(messages(&origin.join("outra.db"), false));
    lab.import_all();
    let path = lab.object(&lab.sealed("sms.db"));
    let mut bytes = fs::read(&path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    #[expect(clippy::permissions_set_readonly_false, reason = "a test file")]
    {
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }
    fs::write(&path, bytes).unwrap();
    let view = lab.analysed("sms.db");
    assert_eq!(view.job.stop_reason.as_deref(), Some("ALTERED"));
    assert!(view.tables.is_empty());

    fs::remove_file(lab.object(&lab.sealed("outra.db"))).unwrap();
    let view = lab.analysed("outra.db");
    assert_eq!(view.job.stop_reason.as_deref(), Some("MISSING"));
}

/// Medição, e não verificação: `FORENSIGHT_LARGE_FILE` é o caminho de uma base SQLite grande.
#[test]
#[ignore = "precisa de uma base grande e demora"]
fn measure_a_large_database() {
    let lab = Lab::new();
    let path = PathBuf::from(std::env::var_os("FORENSIGHT_LARGE_FILE").unwrap());
    let plan = lab.plan(&path);
    lab.start(&plan).unwrap();
    lab.wait();
    lab.enter("rui", &phrase("rui"));
    let started = Instant::now();
    lab.analyse(path.file_name().unwrap().to_str().unwrap())
        .unwrap();
    println!("começou em {:?}", started.elapsed());
    while lab.importing() {
        thread::sleep(Duration::from_secs(1));
    }
    println!("{} bytes em {:?}", plan.size_bytes, started.elapsed());
    lab.enter("rui", &phrase("rui"));
    let size = fs::metadata(lab.case_folder().join("case.db"))
        .unwrap()
        .len();
    println!("case.db com {size} bytes");
    let started = Instant::now();
    let job = lab.jobs().remove(0);
    println!("{job:?}\nlista em {:?}", started.elapsed());
    let started = Instant::now();
    let view = lab.job(&job.id);
    println!("{:?}\ntabelas em {:?}", view.tables, started.elapsed());
    for lost in [false, true] {
        let started = Instant::now();
        let rows = lab.page(&job.id, view.tables[0].position, lost, 0);
        println!("{} linhas em {:?}", rows.len(), started.elapsed());
    }
    println!("{:?} {:?}", view.artifacts, view.artifact_notes);
    for lost in [false, true] {
        for skip in [0, 100_000] {
            let input = ArtifactsInput {
                case_id: lab.case_id.clone(),
                job_id: job.id.clone(),
                kind: ArtifactKind::Message,
                lost,
                skip,
            };
            let started = Instant::now();
            let found = lab.app.dispatch(Command::ListArtifacts(input));
            assert!(found.is_ok());
            println!("mensagens {lost} {skip} em {:?}", started.elapsed());
        }
    }
    // Consigo mesma: compara tudo, e não falta nada.
    let input = CompareInput {
        case_id: lab.case_id.clone(),
        job_id: job.id.clone(),
        other_job_id: job.id,
        kind: ArtifactKind::Message,
        skip: 0,
    };
    let started = Instant::now();
    let found = lab.app.dispatch(Command::CompareArtifacts(input));
    assert!(matches!(found, Ok(Reply::Comparison(found)) if found.total == 0));
    println!("comparação em {:?}", started.elapsed());
    let started = Instant::now();
    let all = lab.conversations(&view.job);
    println!("{} conversas em {:?}", all.total, started.elapsed());
    let started = Instant::now();
    let found = lab.conversation(&view.job, all.conversations[0].key.as_deref(), false);
    println!("{} de uma em {:?}", found.len(), started.elapsed());
    for (text, person) in [("", ""), ("não existe", ""), ("", "841234567"), ("", "ana")] {
        let input = SearchInput {
            case_id: lab.case_id.clone(),
            text: text.to_owned(),
            person: person.to_owned(),
            from_ms: None,
            until_ms: None,
            application: None,
            session_id: None,
            kind: None,
            lost: false,
            marked: false,
            include: Vec::new(),
            skip: 0,
        };
        let started = Instant::now();
        let Ok(Reply::Search(found)) = lab.app.dispatch(Command::SearchArtifacts(input)) else {
            panic!("a pesquisa falhou");
        };
        println!(
            "{} com «{text}{person}» em {:?}",
            found.total,
            started.elapsed()
        );
    }
    let mut link = None;
    for _ in 0..2 {
        let input = LinksInput {
            case_id: lab.case_id.clone(),
            session_id: None,
            application: None,
            from_ms: None,
            until_ms: None,
            link: link.take(),
            skip: 0,
        };
        let started = Instant::now();
        let Ok(Reply::Links(found)) = lab.app.dispatch(Command::ListLinks(input)) else {
            panic!("as ligações falharam");
        };
        println!("{} ligações em {:?}", found.total, started.elapsed());
        link = found.links.into_iter().next().map(|one| one.link);
    }
}

/// LINK-001 e TL-001: quem comunicou com quem e quando, com contagens iguais às feitas à mão.
#[test]
fn links_count_who_talked_to_whom_without_joining_people_by_a_guess() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let open = |name: &str, sql: &str| {
        let db = Connection::open(origin.join(name)).unwrap();
        db.execute_batch(sql).unwrap();
    };
    let sms = "CREATE TABLE sms (_id INTEGER PRIMARY KEY, thread_id INTEGER, address TEXT,
           date INTEGER, type INTEGER, body TEXT);
         INSERT INTO sms VALUES (1, 1, '+258841234567', 1700000000123, 1, 'um');";
    open(
        "mmssms.db",
        &format!(
            "PRAGMA secure_delete = off; {sms}
             INSERT INTO sms VALUES (2, 2, '+27841234567', 1700000300000, 2, 'dois'),
               (3, 1, '841234567', 0, 1, 'sem data'),
               (5, 3, '+258869999999', 1700000100000, 3, 'rascunho'),
               (4, 1, '+258841234567', 1700000100000, 1, 'apagada');
             DELETE FROM sms WHERE _id = 4;"
        ),
    );
    open(
        "msgstore.db",
        "CREATE TABLE messages (_id INTEGER PRIMARY KEY, key_remote_jid TEXT, key_from_me INTEGER,
           timestamp INTEGER, data TEXT, media_wa_type TEXT, remote_resource TEXT, status INTEGER);
         INSERT INTO messages VALUES
           (1, '258841234567@s.whatsapp.net', 1, 1700010000000, 'privada', '0', NULL, 5),
           (2, '120@g.us', 0, 1700010001000, 'da Ana', '0', '258841234567@s.whatsapp.net', 0),
           (3, '120@g.us', 1, 1700010002000, 'minha', '0', NULL, 5),
           (4, '120@g.us', 0, 1700010003000, 'de quem?', '0', NULL, 0),
           (5, '120@g.us', 0, 1700010004000, NULL, '0', '258843333333@s.whatsapp.net', 6);",
    );
    open(
        "wa.db",
        "CREATE TABLE wa_contacts (_id INTEGER PRIMARY KEY, jid TEXT, number TEXT, display_name TEXT, wa_name TEXT);
         INSERT INTO wa_contacts VALUES (1, '258841234567@s.whatsapp.net', '841234567', 'Ana Sitoe', NULL);",
    );
    lab.import_all();
    for name in ["mmssms.db", "msgstore.db", "wa.db"] {
        lab.analysed(name);
    }
    let all = || LinksInput {
        case_id: lab.case_id.clone(),
        session_id: None,
        application: None,
        from_ms: None,
        until_ms: None,
        link: None,
        skip: 0,
    };
    let list = |input| match lab.app.dispatch(Command::ListLinks(input)) {
        Ok(Reply::Links(found)) => found,
        other => panic!("unexpected {other:?}"),
    };
    let seen = |view: &LinksView| -> Vec<_> {
        let mut seen: Vec<_> = (view.links.iter())
            .map(|one| {
                let who = (one.link.person.clone(), one.link.other.clone());
                (who, one.counts.messages, one.outgoing, one.incoming)
            })
            .collect();
        seen.sort();
        seen
    };
    let (ana, group) = ("+258841234567", "120@g.us");
    let who = |person: Option<&str>, other: &str| (person.map(str::to_owned), other.to_owned());

    let view = list(all());
    let expected = [
        (who(None, ana), 1, 1, 0),
        (who(None, ana), 2, 0, 2),
        (who(None, "+27841234567"), 1, 1, 0),
        (who(None, group), 1, 1, 0),
        // A Ana escreveu no grupo: liga-se a ele, e a mais ninguém.
        (who(Some(ana), group), 1, 0, 1),
    ];
    let mut expected = expected.to_vec();
    expected.sort();
    assert_eq!(seen(&view), expected);
    assert_eq!(
        (view.total, view.counts.messages, view.counts.calls),
        (5, 9, 0)
    );
    assert_eq!((view.nobody, view.undated, view.lost_total), (1, 1, 1));
    // O rascunho e quem entrou no grupo contam nos dias, e não ligam ninguém.
    assert_eq!(view.no_contact, 2);
    assert_eq!((view.copies, view.repeated), (0, 0));
    let days: Vec<_> = (view.days.iter())
        .map(|one| (one.day, one.counts.messages))
        .collect();
    assert_eq!((days, view.days_left), (vec![(19_675, 3), (19_676, 5)], 0));
    let hours: Vec<_> = view.hours.iter().map(|one| one.messages).collect();
    assert_eq!((hours.len(), hours[22], hours[1]), (24, 3, 5));
    // A que tem mais vem primeiro, com o nome que lhe dão os contactos.
    let first = &view.links[0];
    assert_eq!(first.names[0].name, "Ana Sitoe");
    assert_eq!(
        (first.first_ms, first.last_ms),
        (Some(1_700_000_000_123), Some(1_700_000_000_123))
    );

    // Cada ligação abre os registos que a provam, e só esses.
    for link in &view.links {
        let one = list(LinksInput {
            link: Some(link.link.clone()),
            ..all()
        });
        assert_eq!(one.links, std::slice::from_ref(link));
        assert_eq!(one.found.len() as u64, link.counts.messages);
        assert_eq!(one.counts, link.counts);
    }
    let with_ana = LinkRef {
        ..first.link.clone()
    };
    let proof = list(LinksInput {
        link: Some(with_ana.clone()),
        ..all()
    });
    let texts: Vec<_> = (proof.found.iter())
        .map(|one| one.artifact.text.as_deref())
        .collect();
    assert_eq!(texts, [Some("um"), Some("sem data")]);
    assert_eq!((proof.lost_total, proof.undated, proof.nobody), (1, 1, 0));
    let rest = list(LinksInput {
        link: Some(with_ana),
        skip: 1,
        ..all()
    });
    assert_eq!((rest.found.len(), rest.links.len()), (1, 1));

    // Com datas, o que não tem uma fica de fora e é dito.
    let day = list(LinksInput {
        from_ms: Some(1_700_006_400_000),
        until_ms: Some(1_700_092_800_000),
        ..all()
    });
    assert_eq!((day.counts.messages, day.undated, day.total), (5, 1, 3));
    let whatsapp = list(LinksInput {
        application: Some("WHATSAPP".to_owned()),
        ..all()
    });
    assert_eq!((whatsapp.total, whatsapp.counts.messages), (3, 5));

    // Analisar outra vez a mesma base não conta a dobrar. Outra cópia conta, e é dito.
    lab.analysed("mmssms.db");
    let again = list(all());
    assert_eq!(
        (again.counts, again.repeated, again.copies),
        (view.counts, 1, 0)
    );
    // O que não tem data também se reconhece.
    let undated = "INSERT INTO sms VALUES (3, 1, '841234567', 0, 1, 'sem data');";
    open("copia.db", &format!("{sms} {undated}"));
    for name in ["mmssms.db", "msgstore.db", "wa.db"] {
        fs::remove_file(origin.join(name)).unwrap();
    }
    lab.import_all();
    lab.analysed("copia.db");
    let copied = list(all());
    assert_eq!((copied.counts.messages, copied.copies), (11, 2));
    // De outra importação: pode ser outro telefone, e não se juntam.
    assert_eq!(copied.total, 6);
}

fn kill(pid: &str) {
    let killed = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", pid])
            .output()
    } else {
        std::process::Command::new("kill")
            .args(["-KILL", pid])
            .output()
    };
    assert!(killed.unwrap().status.success());
}

/// Noutro processo: começa a analisar e morre ali.
pub(super) fn start_and_die(lab: &Lab) {
    lab.enter("rui", &phrase("rui"));
    lab.analyse("sms.db").unwrap();
    std::process::abort();
}

/// BOOK-002: deixar uma importação de fora não faz um ficheiro parecer mais certo do que é.
#[test]
fn a_report_says_when_what_was_left_out_could_change_a_file() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let images = origin.join("Media");
    let write = |files: &[(&str, &str)]| {
        fs::create_dir_all(&images).unwrap();
        for (name, content) in files {
            fs::write(images.join(name), content).unwrap();
        }
        lab.import_all();
    };
    let hash = base64(&sha256(b"certo"));
    let db = Connection::open(origin.join("msgstore.db")).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE jid (_id INTEGER PRIMARY KEY AUTOINCREMENT, user TEXT NOT NULL,
           server TEXT NOT NULL, raw_string TEXT);
         CREATE TABLE chat (_id INTEGER PRIMARY KEY AUTOINCREMENT, jid_row_id INTEGER UNIQUE,
           subject TEXT);
         CREATE TABLE message (_id INTEGER PRIMARY KEY AUTOINCREMENT, chat_row_id INTEGER NOT NULL,
           from_me INTEGER NOT NULL, key_id TEXT NOT NULL, sender_jid_row_id INTEGER,
           status INTEGER, timestamp INTEGER, message_type INTEGER, text_data TEXT);
         CREATE TABLE message_media (message_row_id INTEGER PRIMARY KEY, chat_row_id INTEGER,
           file_path TEXT, file_size INTEGER, mime_type TEXT, file_hash TEXT, media_name TEXT,
           media_caption TEXT);
         INSERT INTO jid VALUES (1, '841', 's.whatsapp.net', '841@s.whatsapp.net');
         INSERT INTO chat VALUES (1, 1, NULL);
         INSERT INTO message SELECT value, 1, 0, 'k' || value, 0, 0, 1709210096000 + value, 1, NULL
           FROM json_each('[1, 2, 3, 4]');
         INSERT INTO message_media (message_row_id, chat_row_id, file_path, mime_type, file_hash)
           VALUES (1, 1, 'Media/a.jpg', 'image/jpeg', '{hash}'),
             (2, 1, 'Media/b.jpg', 'image/jpeg', NULL), (3, 1, 'Media/c.jpg', 'image/jpeg', NULL),
             (4, 1, 'Media/d.jpg', 'image/jpeg', NULL);"
    ))
    .unwrap();
    drop(db);
    lab.import_all();
    let job = lab.analysed("msgstore.db").job;
    for one in lab.artifacts(&job, ArtifactKind::Message, false) {
        let input = BookmarkInput {
            case_id: lab.case_id.clone(),
            artifact_id: one.id,
            marked: true,
            note: String::new(),
        };
        lab.app.dispatch(Command::Bookmark(input)).unwrap();
    }
    fs::remove_file(origin.join("msgstore.db")).unwrap();
    write(&[("a.jpg", "errado"), ("b.jpg", "um"), ("d.jpg", "igual")]);
    write(&[
        ("a.jpg", "certo"),
        ("b.jpg", "dois"),
        ("c.jpg", "só aqui"),
        ("d.jpg", "igual"),
    ]);
    // Da mais recente para a mais antiga.
    let mut chosen: Vec<_> = lab
        .evidence()
        .into_iter()
        .map(|one| one.session_id)
        .collect();
    let mut seen = Vec::new();
    for _ in 0..2 {
        let kind = ExportKind::Report;
        let input = PreviewExportInput {
            case_id: lab.case_id.clone(),
            kind,
            session_ids: chosen.clone(),
        };
        let Ok(Reply::ExportPreview(preview)) = lab.app.dispatch(Command::PreviewExport(input))
        else {
            panic!("no preview");
        };
        let input = ExportPackageInput {
            case_id: lab.case_id.clone(),
            kind,
            session_ids: chosen.clone(),
            custody_seq: preview.custody_seq,
            marks: preview.marks,
            clear: false,
        };
        let done = lab
            .app
            .dispatch(Command::ExportPackage(input, lab.folder.clone()));
        let Ok(Reply::Exported(done)) = done else {
            panic!("{done:?}");
        };
        let text = fs::read_to_string(lab.folder.join(&done.file)).unwrap();
        let report: serde_json::Value = serde_json::from_str(&text).unwrap();
        let files = report["records"].as_array().unwrap().iter();
        let files = files.map(|record| {
            let file = &record["files"][0];
            let state = file["state"].as_str().unwrap().to_owned();
            let other = file["otherExcluded"].as_bool().unwrap();
            (state, file["confirmed"].as_bool(), other)
        });
        seen.push(files.collect::<Vec<_>>());
        chosen.remove(0);
    }
    let file = |state: &str, confirmed, other| (state.to_owned(), confirmed, other);
    let whole = [
        file("PRESENT", Some(true), false),
        file("AMBIGUOUS", None, false),
        file("PRESENT", None, false),
        file("PRESENT", None, false),
    ];
    assert_eq!(seen[0], whole);
    let without_the_last = [
        file("PRESENT", Some(false), true),
        file("PRESENT", None, true),
        file("EXCLUDED", None, false),
        // O outro é igual: não muda nada.
        file("PRESENT", None, false),
    ];
    assert_eq!(seen[1], without_the_last);
}
