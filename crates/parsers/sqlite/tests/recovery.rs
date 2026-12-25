//! SQL-002: o que se recupera sai sempre rotulado, e mede-se quanto falta e quanto é inventado.

#![forbid(unsafe_code)]

mod common;

use common::{Fixture, NO_TABLE, Rng, Row};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, BTreeSet};

const ROWS: i64 = 6000;

struct Deleted {
    page_size: usize,
    encoding: &'static str,
    command: &'static str,
    is_deleted: fn(i64) -> bool,
    noise: usize,
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

fn free_pages(db: &[u8], page_size: usize) -> BTreeSet<usize> {
    let page = |n: usize| &db[(n - 1) * page_size..n * page_size];
    let mut free = BTreeSet::new();
    let mut trunk = u32_at(db, 32) as usize;
    while trunk != 0 {
        free.insert(trunk);
        let count = u32_at(page(trunk), 4) as usize;
        free.extend((0..count).map(|i| u32_at(page(trunk), 8 + 4 * i) as usize));
        trunk = u32_at(page(trunk), 0) as usize;
    }
    free
}

fn encode(text: &str, encoding: &str) -> Vec<u8> {
    match encoding {
        "UTF-8" => text.as_bytes().to_vec(),
        "UTF-16le" => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        _ => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

/// Mensagens recuperadas das que estavam em páginas livres, quantas eram, e quantas foram inventadas.
fn measure(case: &Deleted) -> (usize, usize, usize, usize) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let mut rng = Rng(case.page_size as u64);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&format!(
        "pragma page_size={}; pragma encoding='{}'; pragma secure_delete=off;
         create table ruido(id integer primary key, x blob, t text); begin;",
        case.page_size, case.encoding
    ))
    .unwrap();
    for _ in 0..case.noise {
        db.execute("insert into ruido(x) values(?)", [rng.bytes(1 << 20)])
            .unwrap();
    }
    db.execute_batch(
        "commit; delete from ruido;
         create table msg(_id integer primary key, quem text, quando integer, corpo text);
         create table outra(a integer primary key, b text); begin;",
    )
    .unwrap();
    let mut bodies = BTreeMap::new();
    for i in 1..=ROWS {
        let words = 1 + rng.below(13);
        let body = format!("M{i:06}- {}", rng.text(words));
        let from = format!("+25884{:07}", rng.below(10_000_000));
        db.prepare("insert into msg values(?, ?, ?, ?)")
            .unwrap()
            .execute(params![i, from, 1_700_000_000 + i, body])
            .unwrap();
        bodies.insert(
            i,
            vec![
                format!("t:{from}"),
                format!("i:{}", 1_700_000_000 + i),
                format!("t:{body}"),
            ],
        );
    }
    for i in 0..500 {
        db.execute("insert into outra(b) values(?)", [format!("viva {i}")])
            .unwrap();
    }
    db.execute_batch("commit").unwrap();
    let before = std::fs::read(&path).unwrap();
    db.execute_batch(case.command).unwrap();
    drop(db);

    let fixture = Fixture::take(case.command, &path);
    // As apagadas nunca aparecem entre as vivas: `check` só aceita as que o SQLite ainda dá.
    let out = fixture.check();
    assert!(out.recovered.iter().all(|r| r.origin == 'R'));

    let free = free_pages(&fixture.db, case.page_size);
    let recovered: BTreeSet<&[String]> = out
        .recovered
        .iter()
        .filter(|r| r.values.len() == 4)
        .map(|r| &r.values[1..])
        .collect();
    let mut found = 0;
    let mut expected = 0;
    for (page, bytes) in before.chunks(case.page_size).enumerate() {
        // Só as folhas de tabela: 13 é o seu tipo.
        if bytes[0] != 13 || !free.contains(&(page + 1)) {
            continue;
        }
        let mark = encode("M0", case.encoding);
        for at in (0..bytes.len() - mark.len()).filter(|at| bytes[*at..].starts_with(&mark)) {
            // Em UTF-16, um algarismo tem um byte a zero antes ou depois.
            let (skip, width) = match case.encoding {
                "UTF-8" => (1, 1),
                "UTF-16le" => (2, 2),
                _ => (3, 2),
            };
            let digits: String = bytes[at..]
                .iter()
                .skip(skip)
                .step_by(width)
                .take(6)
                .map(|b| *b as char)
                .collect();
            let Ok(id) = digits.parse::<i64>() else {
                continue;
            };
            if (case.is_deleted)(id) {
                expected += 1;
                found += usize::from(recovered.contains(bodies[&id].as_slice()));
            }
        }
    }
    let real: BTreeMap<&[String], i64> = bodies.iter().map(|(i, v)| (v.as_slice(), *i)).collect();
    // Uma linha só é verdadeira com os seus valores, na sua tabela e, se vier, com o seu número.
    let table = if case.command.starts_with("drop") {
        NO_TABLE
    } else {
        "msg"
    };
    let is_real = |r: &Row| match r.values.get(1..) {
        // Do ruído só fica a chave: o valor não cabia na página, e não se segue.
        Some(rest) if r.table == "ruido" => {
            rest.iter().all(|v| v == "ausente")
                && (1..=case.noise as i64).contains(&r.rowid.unwrap_or(0))
        }
        // Uma folha de `outra` que encheu passou a página interior, com as linhas de antes lá dentro.
        Some([text]) if text.starts_with("t:viva ") => {
            r.table != "msg"
                && r.rowid
                    .is_none_or(|id| *text == format!("t:viva {}", id - 1))
        }
        Some(values) => real
            .get(values)
            .is_some_and(|id| r.table == table && r.rowid.is_none_or(|r| r == *id)),
        None => false,
    };
    let invented = out.recovered.iter().filter(|r| !is_real(r)).count();
    let numbered = out.recovered.iter().filter(|r| r.rowid.is_some()).count();
    assert!(
        numbered * 10 > out.recovered.len() * 9,
        "só {numbered} com número"
    );
    for r in out.recovered.iter().filter(|r| !is_real(r)).take(4) {
        println!("inventada: {r:.300?}");
    }
    println!(
        "{:5} {:8} {:40} {found}/{expected}, {} recuperadas, {invented} inventadas",
        case.page_size,
        case.encoding,
        case.command,
        out.recovered.len()
    );
    (found, expected, invented, out.recovered.len())
}

const ALL: fn(i64) -> bool = |_| true;
const RANGE: fn(i64) -> bool = |id| (1000..4000).contains(&id);
const DELETE_ALL: &str = "delete from msg";
const DELETE_RANGE: &str = "delete from msg where _id >= 1000 and _id < 4000";

fn check(cases: &[Deleted]) {
    for case in cases {
        let (found, expected, invented, recovered) = measure(case);
        assert!(expected > 500, "o teste não encontrou o que procurar");
        assert!(found * 100 >= expected * 99, "só {found} de {expected}");
        assert!(invented <= 2, "{invented} inventadas em {recovered}");
    }
}

#[test]
fn rows_in_free_pages_come_back_labelled() {
    check(&[1024, 4096, 65536].map(|page_size| Deleted {
        page_size,
        encoding: "UTF-8",
        command: DELETE_ALL,
        is_deleted: ALL,
        noise: 0,
    }));
    check(&[1024, 4096].map(|page_size| Deleted {
        page_size,
        encoding: "UTF-8",
        command: DELETE_RANGE,
        is_deleted: RANGE,
        noise: 0,
    }));
}

#[test]
fn rows_in_free_pages_come_back_in_utf16() {
    check(&["UTF-16le", "UTF-16be"].map(|encoding| Deleted {
        page_size: 4096,
        encoding,
        command: DELETE_RANGE,
        is_deleted: RANGE,
        noise: 0,
    }));
}

/// Dados aleatórios em páginas livres não podem virar mensagens.
#[test]
fn random_data_is_not_taken_for_rows() {
    check(&["UTF-8", "UTF-16le", "UTF-16be"].map(|encoding| Deleted {
        page_size: 4096,
        encoding,
        command: DELETE_RANGE,
        is_deleted: RANGE,
        noise: 16,
    }));
}

/// Sem a declaração da tabela não se sabem os nomes, mas os valores não se perdem.
#[test]
fn rows_of_a_dropped_table_come_back_without_a_name() {
    check(&[Deleted {
        page_size: 4096,
        encoding: "UTF-8",
        command: "drop table msg",
        is_deleted: ALL,
        noise: 0,
    }]);
}
