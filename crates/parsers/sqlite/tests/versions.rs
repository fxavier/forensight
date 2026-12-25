//! SQL-003: o que só existe em versões antigas de uma página, no WAL ou no `-journal`.

#![forbid(unsafe_code)]

mod common;

use common::{Fixture, Output, parse_all};
use parser_sqlite::{Limits, Place, Warn};
use rusqlite::Connection;
use std::{collections::BTreeSet, fs, path::Path};

/// Nada do que a base larga fica nela: o que se encontra só pode vir do outro ficheiro.
const TABLE: &str = "pragma secure_delete=on; pragma cache_spill=off;
     create table msg(id integer primary key, quem text, corpo text);
     create table outra(x blob);
     with recursive n(i) as (select 1 union all select i+1 from n where i<300)
     insert into msg select i, '+25884' || i, 'mensagem número ' || i from n;";

fn texts(out: &Output, place: Place) -> Vec<(i64, String)> {
    let old = out.old.iter().filter(|old| old.version.place == place);
    let old = old.filter(|old| old.row.table == "msg");
    old.map(|old| (old.row.rowid.unwrap(), old.row.values[2].clone()))
        .collect()
}

fn text(id: i64) -> (i64, String) {
    (id, format!("t:mensagem número {id}"))
}

/// Uma cópia do que já se mostrou não se diz outra vez, e nenhuma linha antiga passa por viva.
fn nothing_repeated(out: &Output) {
    let shown = out.rows.iter().chain(&out.recovered);
    let shown: BTreeSet<_> = shown.map(|r| (&r.table, r.rowid, &r.values)).collect();
    let mut seen = BTreeSet::new();
    for old in &out.old {
        let row = (&old.row.table, old.row.rowid, &old.row.values);
        assert!(!shown.contains(&row), "{old:?}");
        assert!(seen.insert(row), "{old:?}");
    }
}

fn with_journal(path: &Path) -> (Output, Vec<u8>, Vec<u8>) {
    let db = fs::read(path).unwrap();
    let journal = fs::read(path.with_file_name("db-journal")).unwrap();
    let limits = Limits::for_input((db.len() + journal.len()) as u64);
    (parse_all(&db, None, Some(&journal), limits), db, journal)
}

#[test]
fn every_version_that_the_wal_still_has_is_told_once() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    db.execute_batch("pragma journal_mode=wal; pragma wal_autocheckpoint=0;")
        .unwrap();
    // Cada alteração escreve a página outra vez. As linhas novas ficam em páginas que já existiam.
    db.execute_batch(
        "insert into msg values(1000, 'rui', 'escrita');
         update msg set corpo='mudada' where id=1000;
         delete from msg where id=1000;
         insert into msg values(1001, 'ana', 'fica');",
    )
    .unwrap();
    let fixture = Fixture::take("versões", &path);
    let out = fixture.check();
    nothing_repeated(&out);
    let wal = fixture.wal.unwrap();
    let mut found = texts(&out, Place::WalOld);
    found.sort();
    assert_eq!(
        found,
        [
            (1000, "t:escrita".to_owned()),
            (1000, "t:mudada".to_owned())
        ]
    );
    // O sítio que se diz tem mesmo a linha.
    for old in &out.old {
        let page = &wal[usize::try_from(old.version.offset).unwrap()..][..4096];
        let words = old.row.values[2].trim_start_matches("t:").as_bytes();
        assert!(page.windows(words.len()).any(|part| part == words));
        assert_eq!(page[0], 13);
    }
    assert!(!out.warned(Warn::WalOldFrames) && !out.warned(Warn::BasePagesReplaced));
}

/// Depois de recomeçar, o WAL ainda tem no fim o que a utilização anterior escreveu.
#[test]
fn what_an_earlier_use_of_the_wal_left_behind_comes_back() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    db.execute_batch(
        "pragma journal_mode=wal; pragma wal_autocheckpoint=0;
         insert into outra values(0);
         insert into msg values(1000, 'rui', 'escrita');
         delete from msg where id = 1000;",
    )
    .unwrap();
    db.query_row("pragma wal_checkpoint(restart)", [], |_| Ok(()))
        .unwrap();
    db.execute_batch("insert into outra values(1);").unwrap();
    let out = Fixture::take("recomeçado", &path).check();
    nothing_repeated(&out);
    assert!(out.warned(Warn::WalInvalidTail));
    let found = texts(&out, Place::WalOld);
    assert_eq!(found, [(1000, "t:escrita".to_owned())]);
}

/// O telefone parou a meio: o que está no WAL sem confirmar não é da base, mas também não se cala.
#[test]
fn what_was_never_confirmed_is_said_to_be_so() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    db.execute_batch(
        "pragma journal_mode=wal; pragma wal_autocheckpoint=0; insert into outra values(1);
         pragma cache_size=1; pragma cache_spill=1; begin;
         insert into msg values(1000, 'rui', 'por confirmar');
         insert into outra select randomblob(3000) from msg;",
    )
    .unwrap();
    let out = Fixture::take("a meio", &path).check();
    nothing_repeated(&out);
    assert!(out.warned(Warn::WalUncommittedFrames));
    let found = texts(&out, Place::WalUncommitted);
    assert!(
        found.contains(&(1000, "t:por confirmar".to_owned())),
        "{found:?}"
    );
}

/// O Android guardou assim as mensagens durante anos: confirma, e deixa lá as páginas de antes.
#[test]
fn a_journal_gives_back_what_a_change_deleted() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    db.execute_batch("pragma journal_mode=persist; delete from msg where id between 100 and 250;")
        .unwrap();
    drop(db);
    let (out, _, journal) = with_journal(&path);
    assert_eq!(journal[..28], [0; 28]);
    nothing_repeated(&out);
    let mut found = texts(&out, Place::Journal);
    found.sort();
    assert_eq!(found, (100..=250).map(text).collect::<Vec<_>>());
    assert!(!out.warned(Warn::JournalHot) && !out.warned(Warn::JournalUnreadable));
    // Sem o `-journal`, não havia nenhuma.
    assert!(out.recovered.iter().all(|row| row.table != "msg"));

    // Uma alteração mais pequena escreve por cima do princípio; o resto da anterior continua lá.
    let db = Connection::open(&path).unwrap();
    db.execute_batch("pragma journal_mode=persist; delete from msg where id = 1;")
        .unwrap();
    drop(db);
    let (out, _, _) = with_journal(&path);
    nothing_repeated(&out);
    let found = texts(&out, Place::Journal);
    assert!(
        found.contains(&text(1)) && found.contains(&text(250)),
        "{found:?}"
    );
}

#[test]
fn a_journal_that_was_never_undone_is_declared() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    db.execute_batch(
        "pragma cache_size=1; pragma cache_spill=1; begin;
         delete from msg where id between 100 and 200;
         insert into outra select randomblob(3000) from msg;",
    )
    .unwrap();
    let (out, _, _) = with_journal(&path);
    assert!(out.warned(Warn::JournalHot));
    nothing_repeated(&out);
    let found = texts(&out, Place::Journal);
    assert!(found.contains(&text(150)), "{found:?}");
}

#[test]
fn what_is_not_a_journal_is_declared_and_gives_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    drop(db);
    let db = fs::read(&path).unwrap();
    let limits = Limits::for_input(1 << 20);
    let clean = parse_all(&db, None, None, limits);
    let noise: Vec<u8> = common::Rng(7).bytes(40_000);
    let zeros = vec![0; 40_000];
    let journals: [&[u8]; 4] = [&noise, &zeros, b"x", &noise[..600]];
    for journal in journals {
        let out = parse_all(&db, None, Some(journal), limits);
        assert!(out.warned(Warn::JournalUnreadable), "{}", journal.len());
        assert!(out.old.is_empty());
        assert_eq!(out.rows, clean.rows);
    }
    let out = parse_all(&db, None, Some(b""), limits);
    assert!(!out.warned(Warn::JournalUnreadable));
}

/// Uma alteração com vários cabeçalhos deixa restos que não seguem no mesmo passo.
#[test]
fn what_a_larger_change_left_in_the_journal_comes_back() {
    for (deleted, updated, least) in [(1500, 400, 1000), (2500, 1500, 900), (1500, 1500, 0)] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "pragma secure_delete=on;
             create table msg(id integer primary key, quem text, corpo text);
             create table outra(id integer primary key, x blob);
             with recursive n(i) as (select 1 union all select i+1 from n where i<3000)
             insert into msg select i, '+25884' || i, 'mensagem ' || i || '#' || hex(zeroblob(400)) from n;
             with recursive n(i) as (select 1 union all select i+1 from n where i<3000)
             insert into outra select i, zeroblob(900) from n;
             pragma journal_mode=persist; pragma synchronous=full; pragma cache_size=20;
             delete from msg where id <= {deleted};
             update outra set x=randomblob(900) where id <= {updated};"
        ))
        .unwrap();
        let (out, _, journal) = with_journal(&path);
        nothing_repeated(&out);
        let held = |i: i64| {
            let words = format!("mensagem {i}#{}", "0".repeat(790));
            journal
                .windows(words.len())
                .any(|part| part == words.as_bytes())
        };
        let held = (1..=deleted).filter(|i| held(*i)).count();
        let found = texts(&out, Place::Journal).len();
        println!("{deleted} {updated}: {held} no ficheiro, {found} lidas");
        // Só se perde o que está na página onde a alteração mais recente acabou.
        assert!(held >= least && found + 8 >= held, "{held} {found}");
    }
}

/// A página é hoje de outra tabela com as mesmas colunas: não se diz que a linha era dela.
#[test]
fn an_old_row_is_not_given_to_the_table_that_has_the_page_now() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(TABLE).unwrap();
    db.execute_batch(
        "create table rascunho(id integer primary key, quem text, corpo text);
         pragma journal_mode=wal; pragma wal_autocheckpoint=0;
         insert into msg values(5000, 'rui', 'so no wal');
         delete from msg;
         with recursive n(i) as (select 1 union all select i+1 from n where i<300)
         insert into rascunho select i+9000, '+25884' || i, 'rascunho ' || i from n;",
    )
    .unwrap();
    let out = Fixture::take("dono", &path).check();
    let found = out.old.iter().find(|old| old.row.rowid == Some(5000));
    let row = &found.unwrap().row;
    assert_eq!(row.table, common::NO_TABLE);
    assert!(row.values.contains(&"t:so no wal".to_owned()));
}

/// O que só está na base que o WAL trocou diz que veio dali, e não do espaço livre de agora.
#[test]
fn a_page_of_the_base_that_the_wal_replaced_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "pragma secure_delete=off;
         create table msg(id integer primary key, quem text, corpo text);
         with recursive n(i) as (select 1 union all select i+1 from n where i<20)
         insert into msg select i, '+25884' || i, 'mensagem comprida ' || i from n;
         delete from msg where id=10;
         pragma journal_mode=wal; pragma wal_autocheckpoint=0; pragma secure_delete=on; vacuum;",
    )
    .unwrap();
    let fixture = Fixture::take("trocada", &path);
    let out = fixture.check();
    assert!(out.recovered.is_empty(), "{:?}", out.recovered);
    let [old] = &out.old[..] else {
        panic!("{:?}", out.old);
    };
    assert_eq!(old.version.place, Place::BaseReplaced);
    let page = &fixture.db[usize::try_from(old.version.offset).unwrap()..][..4096];
    let words = b"mensagem comprida 10";
    assert!(page.windows(words.len()).any(|part| part == words));
}
