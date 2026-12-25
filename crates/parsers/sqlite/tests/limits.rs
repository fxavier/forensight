//! Bases pequenas feitas para gastar tempo, memória ou saída, ou para esconder um aviso.

#![forbid(unsafe_code)]

mod common;

use common::{Fixture, parse};
use parser_sqlite::{Limits, Warn, analyze, wire::Encoder};
use rusqlite::Connection;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Base {
    folder: tempfile::TempDir,
    db: Connection,
}

impl Base {
    fn new(sql: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let db = Connection::open(folder.path().join("db")).unwrap();
        db.execute_batch(sql).unwrap();
        Base { folder, db }
    }
    fn path(&self) -> PathBuf {
        self.folder.path().join("db")
    }
    /// Escreve na lista de tabelas uma declaração que o SQLite não aceitaria.
    fn declare(&self, sql: &str) {
        self.db.execute_batch("pragma writable_schema=on").unwrap();
        self.db
            .execute("update sqlite_schema set sql=? where name='t'", [sql])
            .unwrap();
    }
    fn bytes(&self) -> Vec<u8> {
        std::fs::read(self.path()).unwrap()
    }
}

fn quick<T>(work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = work();
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "demorou {took:?}");
    out
}

#[test]
fn a_declaration_with_too_many_columns_costs_little() {
    let base = Base::new("create table t(a); insert into t values(1);");
    for columns in [40_000, 200_000] {
        base.declare(&format!("create table t({})", vec!["a"; columns].join(",")));
        let bytes = base.bytes();
        let out = quick(|| parse(&bytes, None));
        assert_eq!(out.columns("t"), None);
        assert!(out.warned(Warn::SchemaNotInterpreted));
        assert_eq!(out.rows.len(), 1, "a linha não se perde");
    }
}

/// 20 000 colunas por 100 000 linhas: a saída não pode ser o produto das duas.
#[test]
fn wide_tables_do_not_multiply_the_output() {
    let base = Base::new(
        "create table t(a);
         with recursive n(i) as (select 1 union all select i+1 from n where i<100000)
         insert into t select 1 from n;",
    );
    base.declare(&format!("create table t({})", vec!["a"; 20_000].join(",")));
    let bytes = base.bytes();
    let limits = Limits::for_input(bytes.len() as u64);
    let mut output = 0;
    let mut encoder = Encoder::new(|block: &[u8]| output += block.len());
    let summary = quick(|| analyze(&bytes[..], None::<&[u8]>, limits, &mut encoder));
    drop(encoder);
    assert!(summary.rows > 100 && summary.rows < 10_000, "{summary:?}");
    assert!(summary.warnings > 0 && output < bytes.len());
}

/// Um cabeçalho de 8 milhões de nulos ocupava 100 MiB depois de lido.
#[test]
fn a_record_with_millions_of_fields_is_refused() {
    let base = Base::new("create table t(a); insert into t values(zeroblob(3000000));");
    let mut bytes = base.bytes();
    let cell = 4096 + usize::from(u16::from_be_bytes([bytes[4096 + 8], bytes[4096 + 9]]));
    // Tamanho em 4 bytes e rowid num: o cabeçalho começa a seguir.
    let size = 3_000_000 + 5;
    let varint = |n: u32| [21, 14, 7, 0].map(|s| (n >> s & 0x7f) as u8 | u8::from(s > 0) << 7);
    assert_eq!(
        bytes[cell..cell + 4],
        varint(size),
        "não é a célula esperada"
    );
    bytes[cell + 5..cell + 9].copy_from_slice(&varint(size));
    bytes[cell + 9] = 0;
    let out = quick(|| parse(&bytes, None));
    assert!(out.rows.is_empty() && out.warned(Warn::BadRecord));
}

/// Uma tabela cheia de erros não pode calar o aviso de outra.
#[test]
fn a_broken_table_does_not_hide_the_warnings_of_another() {
    let base = Base::new(
        "create table engodo(a); create table vitima(a text); insert into vitima values('segredo');
         with recursive n(i) as (select 1 union all select i+1 from n where i<400)
         insert into engodo select zeroblob(200) from n;",
    );
    let root = |name: &str| -> usize {
        let sql = "select rootpage from sqlite_schema where name=?";
        base.db.query_row(sql, [name], |r| r.get(0)).unwrap()
    };
    let (decoy, victim) = (root("engodo") - 1, root("vitima") - 1);
    let mut bytes = base.bytes();
    for (n, page) in bytes.chunks_mut(4096).enumerate() {
        if page[0] == 13 && n > 0 && n != victim {
            page[3..5].copy_from_slice(&2000_u16.to_be_bytes());
            page[8..4008].fill(0);
        }
    }
    assert_ne!(decoy, victim);
    bytes[victim * 4096 + 8..victim * 4096 + 10].fill(0);
    let out = parse(&bytes, None);
    let of = |kind: Warn, table: &str| {
        let all = out
            .details
            .iter()
            .filter(|d| d.0 == kind as u8 && d.1 == table);
        all.map(|d| d.2).collect::<Vec<_>>()
    };
    assert_eq!(of(Warn::BadCell, "vitima").len(), 1);
    assert_eq!(of(Warn::BadCell, "engodo").len(), 100);
    let hidden = of(Warn::WarningsSuppressed, "engodo");
    assert_eq!(hidden, [out.summary.suppressed]);
    assert!(out.summary.suppressed > 10_000);
}

/// Zeros há em todo o lado: não chegam para dizer que ali esteve uma linha.
#[test]
fn zeros_are_not_a_deleted_row() {
    let columns: Vec<String> = (0..12).map(|i| format!("c{i} int")).collect();
    let row = |first: &str| format!("insert into k values({first}{});", ",1".repeat(11));
    let base = Base::new(&format!(
        "pragma secure_delete=on; create table k({}); {} delete from k where rowid in (2, 6);",
        columns.join(","),
        row("5").repeat(8)
    ));
    let out = Fixture::take("zeros", &base.path()).check();
    assert!(out.recovered.is_empty(), "{:?}", out.recovered.first());
}

/// Sem ter comparado tudo, uma linha viva podia sair como apagada.
#[test]
fn a_live_row_never_comes_out_as_replaced() {
    let base = Base::new(
        "pragma journal_mode=wal; pragma wal_autocheckpoint=0;
         create table t(a integer primary key) without rowid;
         with recursive n(i) as (select 1 union all select i+1 from n where i<400000)
         insert into t select i+1000000 from n;",
    );
    base.db
        .query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))
        .unwrap();
    base.db
        .execute_batch(
            "with recursive n(i) as (select 1 union all select i+1 from n where i<200000)
             insert into t select i from n;",
        )
        .unwrap();
    let mut wal = base.path().into_os_string();
    wal.push("-wal");
    let out = parse(&base.bytes(), Some(&std::fs::read(wal).unwrap()));
    assert_eq!(out.rows.len(), 600_000);
    assert!(out.rows.iter().all(|r| r.origin != 'S'));
    assert!(out.warned(Warn::WalLabelLimit));
}
