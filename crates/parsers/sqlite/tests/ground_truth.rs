//! SQL-001: as linhas vivas são iguais às do SQLite oficial, com e sem WAL.

#![forbid(unsafe_code)]

mod common;

use common::{Fixture, NO_TABLE, Output, Rng, Row, Shape, build, differences};
use parser_sqlite::Warn;

const ENCODINGS: [&str; 3] = ["UTF-8", "UTF-16le", "UTF-16be"];

/// As linhas recuperadas têm de ter existido. Uma coluna que se perdeu conta como certa, e sem tabela só vêm
/// os valores gravados.
fn invented(fixture: &Fixture, out: &Output) -> usize {
    let existed = |found: &Row| {
        fixture.expected.iter().any(|r| {
            let stored = |v: &&String| found.table != NO_TABLE || *v != "ausente";
            let values: Vec<_> = r.values.iter().filter(stored).collect();
            values.len() == found.values.len()
                && values
                    .iter()
                    .zip(&found.values)
                    // Sem tabela, o alias do rowid é o nulo que está gravado.
                    .all(|(a, b)| {
                        *a == b || b == "ausente" || found.table == NO_TABLE && b == "nulo"
                    })
        })
    };
    let bad: Vec<_> = out.recovered.iter().filter(|r| !existed(r)).collect();
    bad.iter()
        .for_each(|r| println!("{}: inventado {r:?}", fixture.name));
    bad.len()
}

fn live(encoding: &'static str) {
    let folder = tempfile::tempdir().unwrap();
    for (i, page_size) in [512, 1024, 4096, 8192, 65536].into_iter().enumerate() {
        let path = folder.path().join(page_size.to_string());
        let shape = Shape {
            page_size,
            encoding,
            auto_vacuum: i % 3,
            ..Shape::default()
        };
        drop(build(&path, &shape, &mut Rng(page_size as u64)));
        let fixture = Fixture::take(&format!("{page_size} {encoding}"), &path);
        assert!(fixture.expected.len() > 1500);
        let out = fixture.check();
        assert!(
            out.warnings.is_empty(),
            "{}: {:?}",
            fixture.name,
            out.warnings
        );
        assert_eq!(
            invented(&fixture, &out),
            0,
            "{}: registos inventados numa base sem apagados",
            fixture.name
        );
    }
}

/// Muitas bases sem apagados, para medir quantos registos se inventam:
/// `cargo test -p parser-sqlite --test ground_truth -- --ignored --nocapture many`
#[test]
#[ignore = "medição"]
fn many_databases_without_deletions() {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let measure = |thread: usize| {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("db");
        let (mut bases, mut recovered, mut bad) = (0, 0, 0);
        while std::time::Instant::now() < end {
            let i = bases * 4 + thread;
            let _ = std::fs::remove_file(&path);
            let shape = Shape {
                page_size: [512, 1024, 4096, 8192, 65536][i % 5],
                encoding: ENCODINGS[i % 3],
                auto_vacuum: i % 2,
                ..Shape::default()
            };
            drop(build(&path, &shape, &mut Rng(1000 + i as u64)));
            let fixture = Fixture::take(&(1000 + i).to_string(), &path);
            let out = fixture.check();
            bases += 1;
            recovered += out.recovered.len();
            bad += invented(&fixture, &out);
        }
        (bases, recovered, bad)
    };
    let (mut bases, mut recovered, mut bad) = (0, 0, 0);
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|t| scope.spawn(move || measure(t))).collect();
        for t in threads {
            let (b, r, i) = t.join().unwrap();
            (bases, recovered, bad) = (bases + b, recovered + r, bad + i);
        }
    });
    println!("{bases} bases, {recovered} recuperados, {bad} inventados");
}

#[test]
fn live_rows_match_in_utf8() {
    live(ENCODINGS[0]);
}
#[test]
fn live_rows_match_in_utf16_little_endian() {
    live(ENCODINGS[1]);
}
#[test]
fn live_rows_match_in_utf16_big_endian() {
    live(ENCODINGS[2]);
}

#[test]
fn columns_come_with_their_names() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    drop(build(
        &path,
        &Shape {
            rows: 3,
            big: 1,
            ..Shape::default()
        },
        &mut Rng(1),
    ));
    let out = Fixture::take("nomes", &path).check();
    let columns = |table: &str| out.columns(table).unwrap();
    assert_eq!(
        columns("sms"),
        ["_id", "address", "date", "body", "score", "read"]
    );
    assert_eq!(columns("estranha, (tabela)"), ["col a", "b\"b", "C", "x"]);
    // Pela ordem da declaração, e não pela da gravação.
    assert_eq!(columns("kv"), ["v", "k2", "k1"]);
    assert_eq!(columns("g"), ["a", "dobro", "triplo", "t"]);
}

fn wal(page_size: usize) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("wal");
    let db = build(
        &path,
        &Shape {
            page_size,
            wal: true,
            ..Shape::default()
        },
        &mut Rng(page_size as u64 + 7),
    );
    db.query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))
        .unwrap();
    db.execute_batch(
        "update sms set body='EDITADA' where _id%7=0; delete from sms where _id%11=0;
         insert into sms(address, body) values('wal', 'só no wal');
         update kv set v='x' where k2%5=0; delete from kv where k2%13=0;
         create table nova(a, b); insert into nova values(1, 'só wal'); drop table g;",
    )
    .unwrap();
    let out = Fixture::take(&format!("wal {page_size}"), &path).check();
    assert!(out.summary.wal_frames_applied > 0);
    for origin in ['L', 'W', 'M', 'S'] {
        assert!(
            out.rows.iter().any(|r| r.origin == origin),
            "sem linhas {origin}"
        );
    }

    // Uma transação aberta, com frames já escritos, nunca aparece.
    db.execute_batch("pragma cache_size=2; begin; insert into sms(address, body) select address||'X', body||'POR CONFIRMAR' from sms;")
        .unwrap();
    let out = Fixture::take(&format!("por confirmar {page_size}"), &path).check();
    // O SQLite só acerta o checksum de um frame reescrito quando confirma: até lá, pode ser inválido.
    // Com páginas de 64 KiB cabe tudo na cache, e nada chega ao WAL.
    let declared = [
        Warn::WalUncommittedFrames,
        Warn::WalInvalidTail,
        Warn::WalBroken,
    ]
    .into_iter()
    .any(|kind| out.warned(kind));
    assert_eq!(declared, out.summary.wal_frames_ignored > 0);
    assert!(declared || page_size == 65536);
    assert!(
        !out.rows
            .iter()
            .any(|r| r.values.iter().any(|v| v.contains("POR CONFIRMAR")))
    );
    db.execute_batch("rollback").unwrap();

    // Um byte trocado a meio: o SQLite para na última transação confirmada antes dele.
    // Com páginas pequenas, o WAL pode ter recomeçado, e então o fim seria uma cauda antiga.
    db.query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))
        .unwrap();
    for i in 0..20 {
        db.execute(
            "insert into sms(address, body) values(?1, 'depois')",
            [format!("c{i}")],
        )
        .unwrap();
    }
    let frame = page_size + 24;
    let out = Fixture::take_with(&format!("estragado {page_size}"), &path, |wal| {
        let frames = (wal.len() - 32) / frame;
        wal[32 + (frames - 9) * frame + 24 + 100] ^= 0x40;
    })
    .check();
    assert!(out.warned(Warn::WalBroken));
    let out = Fixture::take_with(&format!("cortado {page_size}"), &path, |wal| {
        wal.truncate(wal.len() - page_size / 2);
    })
    .check();
    assert!(out.warned(Warn::WalBroken));
    let out = Fixture::take_with(&format!("zeros no fim {page_size}"), &path, |wal| {
        let frames = (wal.len() - 32) / frame;
        wal[32 + (frames - 5) * frame..].fill(0);
    })
    .check();
    assert!(out.warned(Warn::WalBroken) && !out.warned(Warn::WalInvalidTail));
    let out = Fixture::take_with(&format!("outro salt {page_size}"), &path, |wal| {
        let frames = (wal.len() - 32) / frame;
        wal[32 + (frames / 2) * frame + 8] ^= 1;
    })
    .check();
    // Os que vêm depois são deste salt: não é uma cauda antiga.
    assert!(out.warned(Warn::WalBroken));

    // O WAL recomeçou por cima: a cauda antiga não se aplica, e diz-se que está lá.
    db.query_row("pragma wal_checkpoint(restart)", [], |_| Ok(()))
        .unwrap();
    db.execute_batch("insert into sms(address, body) values('depois', 'do reinício')")
        .unwrap();
    let out = Fixture::take(&format!("cauda antiga {page_size}"), &path).check();
    assert!(out.warned(Warn::WalInvalidTail) && !out.warned(Warn::WalBroken));

    let path = folder.path().join("so-wal");
    let _open = build(
        &path,
        &Shape {
            page_size,
            rows: 60,
            wal: true,
            ..Shape::default()
        },
        &mut Rng(3),
    );
    let fixture = Fixture::take(&format!("tudo no wal {page_size}"), &path);
    let out = fixture.check();
    assert!(out.rows.iter().all(|r| r.origin == 'W'));
    assert_eq!(invented(&fixture, &out), 0, "{:?}", out.recovered.first());
}

#[test]
fn a_wal_with_small_pages_is_applied_and_labelled() {
    wal(512);
}
#[test]
fn a_wal_with_common_pages_is_applied_and_labelled() {
    wal(4096);
}
#[test]
fn a_wal_with_the_largest_pages_is_applied_and_labelled() {
    wal(65536);
}

#[test]
fn a_column_added_later_is_absent_in_older_rows() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = build(&path, &Shape::default(), &mut Rng(4));
    db.execute_batch("alter table sms add column sub int default 7; insert into sms(address, sub) values('novo', 9);").unwrap();
    drop(db);
    let mut fixture = Fixture::take("alter", &path);
    // O SQLite devolve o valor por omissão; o parser não inventa o que não está gravado.
    let older = fixture
        .expected
        .iter_mut()
        .filter(|r| r.table == "sms" && r.rowid < Some(401));
    older.for_each(|r| *r.values.last_mut().unwrap() = "ausente".into());
    fixture.check();
}

#[test]
fn what_is_not_read_is_declared() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    drop(build(&path, &Shape::default(), &mut Rng(5)));
    let fixture = Fixture::take("truncada", &path);
    let half = common::parse(&fixture.db[..fixture.db.len() / 2 / 4096 * 4096], None);
    let (missing, extra) = differences(&fixture.expected, &half.rows);
    assert!(!missing.is_empty() && !half.truncated.is_empty());
    assert!(extra.is_empty(), "{:?}", extra.first());
    assert!(
        half.warned(Warn::BadHeader) && half.warned(Warn::PageUnreadable),
        "{:?}",
        half.warnings
    );
    // O que não é uma base também não passa por uma base vazia.
    assert!(common::parse(b"isto nao e uma base", None).warned(Warn::BadHeader));
    assert!(common::parse(&[], None).warned(Warn::BadHeader));
}

/// Controlo negativo: a comparação tem de conseguir falhar.
#[test]
fn a_changed_row_is_noticed() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = build(&path, &Shape::default(), &mut Rng(6));
    db.execute_batch("insert into sms(address, body) values('x', 'UNICA-NA-BASE')")
        .unwrap();
    drop(db);
    let mut fixture = Fixture::take("controlo", &path);
    fixture.check();
    let at = fixture
        .db
        .windows(13)
        .position(|w| w == b"UNICA-NA-BASE")
        .unwrap();
    fixture.db[at] = b'A';
    let (missing, extra) = differences(&fixture.expected, &fixture.parse().rows);
    assert_eq!((missing.len(), extra.len()), (1, 1));
}
