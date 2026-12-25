//! Bases com verdade conhecida. A verdade vem sempre do SQLite oficial, aberto sobre cópias.
#![allow(dead_code)]

use parser_sqlite::wire::{Decoder, Encoder, Event, Layout, Owned};
use parser_sqlite::{Limits, Origin, ReadAt, Summary, Version, Warn, analyze};
use rusqlite::{Connection, params, types::Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    pub fn text(&mut self, words: usize) -> String {
        const WORDS: [&str; 14] = [
            "olá",
            "maputo",
            "beira",
            "nampula",
            "tete",
            "mensagem",
            "chamada",
            "contacto",
            "你好",
            "😀",
            "ação",
            "evidência",
            "relatório",
            "praia",
        ];
        (0..words)
            .map(|_| WORDS[self.below(WORDS.len())])
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn value(&mut self) -> Value {
        match self.below(11) {
            0 => Value::Null,
            1 => Value::Integer(0),
            2 => Value::Integer(1),
            3 => Value::Integer(-1),
            4 => Value::Integer(self.next() as i64),
            5 => Value::Integer(self.below(80_000) as i64 - 40_000),
            6 => Value::Real(self.below(1_000_000) as f64 / 7.0),
            7 => Value::Real(3.0),
            8 => Value::Text({
                let words = self.below(12);
                self.text(words)
            }),
            9 => Value::Blob({
                let n = self.below(40);
                self.bytes(n)
            }),
            _ => Value::Text(String::new()),
        }
    }
}

/// Uma linha em forma comparável: origem, tabela, rowid e valores.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Row {
    pub origin: char,
    pub table: String,
    pub rowid: Option<i64>,
    pub values: Vec<String>,
}

/// Uma linha que só há numa versão antiga de uma página.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Old {
    pub row: Row,
    pub page: u32,
    pub version: Version,
}

fn show(value: &Owned) -> String {
    match value {
        Owned::Null => "nulo".into(),
        Owned::Absent => "ausente".into(),
        Owned::Int(i) => format!("i:{i}"),
        Owned::Real(bits) => format!("r:{bits:016x}"),
        Owned::Text(t) => format!("t:{}", String::from_utf8_lossy(t)),
        Owned::Blob(b) => format!("b:{b:02x?}"),
    }
}

fn owned(value: Value) -> Owned {
    match value {
        Value::Null => Owned::Null,
        Value::Integer(i) => Owned::Int(i),
        Value::Real(r) => Owned::Real(r.to_bits()),
        Value::Text(t) => Owned::Text(t.into_bytes()),
        Value::Blob(b) => Owned::Blob(b),
    }
}

/// O que o parser disse de uma base.
#[derive(Default)]
pub struct Output {
    pub rows: Vec<Row>,
    /// Da base, ou do que o WAL lhe trocou.
    pub recovered: Vec<Row>,
    pub old: Vec<Old>,
    /// Lidas só em parte, e assinaladas como tal.
    pub truncated: Vec<Row>,
    /// Quantos avisos de cada tipo.
    pub warnings: BTreeMap<u8, u64>,
    /// Tipo, tabela e pormenor de cada aviso.
    pub details: Vec<(u8, String, u64)>,
    pub tables: Vec<Layout>,
    pub summary: Summary,
}

impl Output {
    pub fn warned(&self, kind: Warn) -> bool {
        self.warnings.contains_key(&(kind as u8))
    }
    /// As colunas de agora.
    pub fn columns(&self, table: &str) -> Option<Vec<String>> {
        let mut found = self
            .tables
            .iter()
            .filter(|t| t.name == table && !t.previous);
        found.next().expect("tabela por anunciar").columns.clone()
    }
}

/// O nome de uma tabela que não se sabe qual é.
pub const NO_TABLE: &str = "?";

pub fn parse(db: &[u8], wal: Option<&[u8]>) -> Output {
    let size = db.len() + wal.map_or(0, <[u8]>::len);
    parse_with(db, wal, Limits::for_input(size as u64))
}

pub fn parse_with(db: &[u8], wal: Option<&[u8]>, limits: Limits) -> Output {
    parse_all(db, wal, None, limits)
}

pub fn parse_all(db: &[u8], wal: Option<&[u8]>, journal: Option<&[u8]>, limits: Limits) -> Output {
    let mut out = Output::default();
    let mut decoder = Decoder::default();
    let mut end = None;
    let mut encoder = Encoder::new(|block: &[u8]| {
        let each = |tables: &[Layout], event: Event<'_>| {
            let name = |t: Option<usize>| t.map_or(NO_TABLE.into(), |t| tables[t].name.clone());
            match event {
                Event::Table => {}
                Event::End(summary) => end = Some(summary),
                Event::Warn {
                    kind,
                    table,
                    detail,
                    ..
                } => {
                    *out.warnings.entry(kind as u8).or_default() += 1;
                    out.details.push((kind as u8, name(table), detail));
                }
                Event::Row {
                    origin,
                    table,
                    rowid,
                    values,
                    content,
                    truncated,
                    version,
                    page,
                    ..
                } => {
                    let kept = parser_sqlite::wire::values(content);
                    assert!(
                        kept.as_ref() == Some(&values),
                        "o que se guarda lê-se igual"
                    );
                    let row = Row {
                        origin: origin as u8 as char,
                        table: name(table),
                        rowid,
                        values: values.iter().map(show).collect(),
                    };
                    match origin {
                        Origin::Recovered if version.is_some() => out.old.push(Old {
                            row,
                            page,
                            version: version.unwrap(),
                        }),
                        Origin::Recovered => out.recovered.push(row),
                        _ if truncated => out.truncated.push(row),
                        _ => out.rows.push(row),
                    }
                }
            }
        };
        decoder.decode(block, each).expect("o formato é nosso");
    });
    let journal = journal.as_ref().map(|journal| journal as &dyn ReadAt);
    let summary = analyze(db, wal, journal, limits, &mut encoder);
    drop(encoder);
    assert!(decoder.ended());
    assert_eq!(end, Some(summary));
    out.tables = decoder.tables;
    out.summary = summary;
    out.rows.sort();
    out
}

type Table = (Option<usize>, Vec<(Option<i64>, Vec<String>)>);

/// Todas as linhas, segundo o SQLite oficial.
fn dump(path: &Path) -> BTreeMap<String, Table> {
    let db = Connection::open(path).unwrap();
    let list = |sql: &str| -> Vec<(String, String)> {
        let mut query = db.prepare(sql).unwrap();
        query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let without_rowid: Vec<String> = list("select name, '' from pragma_table_list where wr = 1")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let mut out = BTreeMap::new();
    for (name, sql) in
        list("select name, coalesce(sql, '') from sqlite_schema where type = 'table'")
    {
        if sql.to_uppercase().starts_with("CREATE VIRTUAL") {
            continue;
        }
        let hidden: Vec<i64> = db
            .prepare("select hidden from pragma_table_xinfo(?1)")
            .unwrap()
            .query_map([&name], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let has_rowid = !without_rowid.contains(&name);
        let quoted = name.replace('"', "\"\"");
        let mut query = db
            .prepare(&format!(
                "select {}* from \"{quoted}\"",
                if has_rowid { "_rowid_, " } else { "" }
            ))
            .unwrap();
        let first = usize::from(has_rowid);
        let rows = query
            .query_map([], |r| {
                let rowid = if has_rowid { Some(r.get(0)?) } else { None };
                let mut values = Vec::new();
                for (i, hidden) in hidden.iter().enumerate() {
                    // Uma coluna calculada não está gravada: o parser não a inventa.
                    values.push(show(&if *hidden == 2 {
                        Owned::Absent
                    } else {
                        owned(r.get(first + i)?)
                    }));
                }
                Ok((rowid, values))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        out.insert(name, (has_rowid.then_some(0), rows));
    }
    out
}

pub struct Fixture {
    pub name: String,
    pub db: Vec<u8>,
    pub wal: Option<Vec<u8>>,
    pub expected: Vec<Row>,
}

fn wal_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-wal");
    name.into()
}

impl Fixture {
    /// Fotografa a base como ela está no disco, mesmo com uma ligação aberta.
    pub fn take(name: &str, path: &Path) -> Self {
        Self::take_with(name, path, |_| {})
    }

    pub fn take_with(name: &str, path: &Path, change_wal: impl Fn(&mut Vec<u8>)) -> Self {
        let db = std::fs::read(path).unwrap();
        let mut wal = std::fs::read(wal_path(path)).ok().filter(|w| !w.is_empty());
        if let Some(wal) = &mut wal {
            change_wal(wal);
        }
        let expected = expected(&db, wal.as_deref());
        Fixture {
            name: name.into(),
            db,
            wal,
            expected,
        }
    }

    pub fn parse(&self) -> Output {
        parse(&self.db, self.wal.as_deref())
    }

    /// Falha se uma só linha não vier, vier a mais, ou vier com outra origem.
    pub fn check(&self) -> Output {
        let out = self.parse();
        let (missing, extra) = differences(&self.expected, &out.rows);
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{}: faltam {} e sobram {} de {}\nfalta {:?}\nsobra {:?}",
            self.name,
            missing.len(),
            extra.len(),
            self.expected.len(),
            missing.first(),
            extra.first()
        );
        out
    }
}

/// Compara como multiconjuntos: uma linha repetida também é um erro.
pub fn differences(expected: &[Row], got: &[Row]) -> (Vec<Row>, Vec<Row>) {
    let mut count: BTreeMap<&Row, i64> = BTreeMap::new();
    expected
        .iter()
        .for_each(|r| *count.entry(r).or_default() += 1);
    got.iter().for_each(|r| *count.entry(r).or_default() -= 1);
    let pick = |sign: i64| {
        count
            .iter()
            .filter(|(_, n)| **n * sign > 0)
            .flat_map(|(r, n)| vec![(*r).clone(); n.unsigned_abs() as usize])
            .collect()
    };
    (pick(1), pick(-1))
}

fn expected(db: &[u8], wal: Option<&[u8]>) -> Vec<Row> {
    let folder = tempfile::tempdir().unwrap();
    let open = |name: &str, wal: Option<&[u8]>| {
        let path = folder.path().join(name);
        std::fs::write(&path, db).unwrap();
        if let Some(wal) = wal {
            std::fs::write(wal_path(&path), wal).unwrap();
        }
        dump(&path)
    };
    let live = open("completa", wal);
    let base = if wal.is_some_and(|w| w.len() > 32) {
        Some(open("sozinha", None))
    } else {
        None
    };
    let mut out = Vec::new();
    let mut add = |origin, table: &str, rowid: Option<i64>, values: &[String]| {
        out.push(Row {
            origin,
            table: table.into(),
            rowid,
            values: values.to_vec(),
        });
    };
    for (table, (has_rowid, rows)) in &live {
        let Some(old) = base.as_ref().map(|b| b.get(table)) else {
            rows.iter().for_each(|(id, v)| add('L', table, *id, v));
            continue;
        };
        let old = old.map(|t| t.1.as_slice()).unwrap_or_default();
        if has_rowid.is_some() {
            let before: BTreeMap<_, _> = old.iter().map(|(id, v)| (*id, v)).collect();
            let after: BTreeMap<_, _> = rows.iter().map(|(id, v)| (*id, v)).collect();
            for (id, v) in rows {
                let origin = before
                    .get(id)
                    .map_or('W', |b| if *b == v { 'L' } else { 'M' });
                add(origin, table, *id, v);
            }
            old.iter()
                .filter(|(id, v)| after.get(id) != Some(&v))
                .for_each(|(id, v)| add('S', table, *id, v));
        } else {
            rows.iter()
                .for_each(|r| add(if old.contains(r) { 'L' } else { 'W' }, table, None, &r.1));
            old.iter()
                .filter(|r| !rows.contains(r))
                .for_each(|r| add('S', table, None, &r.1));
        }
    }
    for (table, (_, rows)) in base
        .iter()
        .flatten()
        .filter(|(t, _)| !live.contains_key(*t))
    {
        rows.iter().for_each(|(id, v)| add('S', table, *id, v));
    }
    out.sort();
    out
}

pub struct Shape {
    pub page_size: usize,
    pub encoding: &'static str,
    pub auto_vacuum: usize,
    pub rows: usize,
    pub big: usize,
    pub wal: bool,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            page_size: 4096,
            encoding: "UTF-8",
            auto_vacuum: 0,
            rows: 400,
            big: 25,
            wal: false,
        }
    }
}

/// Uma base com o que os telefones têm, e com o que um CREATE TABLE pode ter de estranho.
pub fn build(path: &Path, shape: &Shape, rng: &mut Rng) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "pragma page_size={}; pragma encoding='{}'; pragma auto_vacuum={}; pragma secure_delete=off;",
        shape.page_size, shape.encoding, shape.auto_vacuum
    ))
    .unwrap();
    if shape.wal {
        db.execute_batch("pragma journal_mode=wal; pragma wal_autocheckpoint=0;")
            .unwrap();
    }
    db.execute_batch(
        "begin;
         create table sms(_id integer primary key autoincrement, address text not null, date integer, body text, score real, read int default 0);
         create table \"estranha, (tabela)\"([col a], \"b\"\"b\" blob, `C` /* com, vírgula */ varchar(10) check (c <> ')'), -- fim
          x numeric);
         create table kv(v text, k2 int, k1 text, primary key(K1, k2)) without rowid;
         create table g(a int, dobro int generated always as (a*2) virtual, triplo int as (a*3) stored, t text);
         create table big(id integer primary key, data blob, t text);
         create index i1 on sms(address, date); create index i2 on big(t);",
    )
    .unwrap();
    for i in 0..shape.rows {
        let words = rng.below(30);
        let score = [Some(1.0), Some(2.5), None, Some(1e300)][rng.below(4)];
        let address = format!("+2588{:08}", rng.below(100_000_000));
        db.prepare("insert into sms(address, date, body, score, read) values(?, ?, ?, ?, ?)")
            .unwrap()
            .execute(params![
                address,
                1_700_000_000_000 + i as i64,
                rng.text(words),
                score,
                i as i64 % 2
            ])
            .unwrap();
        db.prepare("insert into \"estranha, (tabela)\" values(?, ?, ?, ?)")
            .unwrap()
            .execute(params![rng.value(), rng.value(), rng.text(1), rng.value()])
            .unwrap();
        let words = rng.below(60);
        db.prepare("insert into kv values(?, ?, ?)")
            .unwrap()
            .execute(params![rng.text(words), i as i64, format!("k{}", i % 17)])
            .unwrap();
        db.prepare("insert into g(a, t) values(?, ?)")
            .unwrap()
            .execute(params![i as i64, rng.text(2)])
            .unwrap();
    }
    for i in 0..shape.big {
        let id = [-1, 1][rng.below(2)] * i as i64 * 10_i64.pow(rng.below(15) as u32);
        let data = rng.below(5 * shape.page_size);
        let words = rng.below(shape.page_size / 12);
        db.execute(
            "insert or ignore into big values(?, ?, ?)",
            params![id, rng.bytes(data), rng.text(words)],
        )
        .unwrap();
    }
    db.execute_batch("commit").unwrap();
    db
}
