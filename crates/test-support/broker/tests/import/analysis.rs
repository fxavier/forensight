//! Analisar evidência selada, com o parser no seu processo.

use app_services::{
    JobInput, JobStatus, JobView, ParsedView, RowView, RowsInput, StartProcessingInput, WalState,
};
use rusqlite::Connection;

use super::*;

impl Lab {
    /// Importa a pasta de origem toda, pela `eva`, e fica com o `rui`, que pode analisar.
    fn import_all(&self) {
        self.enter("eva", &phrase("eva"));
        let plan = self.plan(&self.folder.join("origem"));
        self.start(&plan).unwrap();
        self.wait();
        self.enter("rui", &phrase("rui"));
    }

    /// O objeto do ficheiro com este nome.
    fn sealed(&self, name: &str) -> String {
        let imports = self.evidence();
        let mut items = imports.iter().flat_map(|import| &import.items);
        let item = items.find(|item| Path::new(&item.path).ends_with(name));
        item.unwrap().evidence.as_ref().unwrap().object_id.clone()
    }

    fn analyse(&self, name: &str) -> Result<(), CommandErrorCode> {
        self.run(Command::StartProcessing(StartProcessingInput {
            case_id: self.case_id.clone(),
            object_id: self.sealed(name),
        }))
    }

    fn jobs(&self) -> Vec<JobView> {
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

    fn job(&self, job_id: &str) -> ParsedView {
        let get = Command::GetJob(JobInput {
            case_id: self.case_id.clone(),
            job_id: job_id.to_owned(),
        });
        match self.app.dispatch(get) {
            Ok(Reply::Job(job)) => job,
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

    fn rows(&self, job: &JobView, table: Option<u32>, lost: bool) -> Vec<RowView> {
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
        (JobStatus::Completed, WalState::None)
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
    assert_eq!(view.job.wal, WalState::Included);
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

/// PROC-002: nada do que acontece à análise toca na evidência ou na aplicação.
#[test]
fn an_analysis_that_stops_is_never_complete() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    drop(messages(&origin.join("sms.db"), false));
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
    assert_eq!(lab.analysed("sms.db").job.status, JobStatus::Completed);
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
