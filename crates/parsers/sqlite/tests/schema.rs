//! Cada linha tem de sair na sua tabela e com os nomes certos, mesmo quando as tabelas se confundem ou
//! mudaram no WAL. Quando não se sabe, diz-se que não se sabe.

#![forbid(unsafe_code)]

mod common;

use common::{Fixture, NO_TABLE, Output, Row, parse, parse_with};
use parser_sqlite::{Limits, Warn};
use rusqlite::{Connection, params};
use std::path::Path;

fn open(path: &Path, sql: &str) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch("pragma secure_delete=off").unwrap();
    db.execute_batch(sql).unwrap();
    db
}

/// `before` fica na base, e `after` só no WAL.
fn with_wal(before: &str, after: &str) -> Fixture {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = open(
        &path,
        "pragma journal_mode=wal; pragma wal_autocheckpoint=0;",
    );
    db.execute_batch(before).unwrap();
    db.query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))
        .unwrap();
    db.execute_batch(after).unwrap();
    Fixture::take(after, &path)
}

fn values<'a>(rows: &'a [Row], origin: char, table: &str) -> Vec<Vec<&'a str>> {
    let of = |r: &&Row| r.origin == origin && r.table == table;
    let values = |r: &'a Row| r.values.iter().map(String::as_str).collect();
    rows.iter().filter(of).map(values).collect()
}

fn previous(out: &Output, table: &str) -> Vec<String> {
    let mut found = out.tables.iter().filter(|t| t.name == table && t.previous);
    found.next().unwrap().columns.clone().unwrap()
}

#[test]
fn unusual_declarations_give_the_right_values() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    drop(open(
        &path,
        "pragma foreign_keys=off; create table curta(id integer(10) primary key, t text); insert into curta values(7, 'a');
         create table normal(id INTEGER primary key, t text); insert into normal values(7, 'a');
         create table gravada(a int, stored text, primary_ text check (stored <> 'as (x)'));
         insert into gravada values(1, 'b', 'c');
         create table calculada(a int, b int as (a+1), c text default ('stored'), d int as (a) stored);
         insert into calculada(a, c) values(1, 'x');
         create table depois(a, id integer, primary key(id)); insert into depois values('z', 3);
         create table inversa(id integer primary key desc, t text); insert into inversa values(77, 'a');
         create table dura(id \u{a0}integer primary key, t text); insert into dura values(77, 'a');
         create table regra(a int, b int as (a+1) constraint stored not null, c text, d text);
         insert into regra(a, c, d) values(1, 'C', 'D');
         create table aponta(a int, b int as (a+1) references stored(x), c text);
         insert into aponta(a, c) values(1, 'C');",
    ));
    let out = Fixture::take("declarações", &path).check();
    assert!(out.warnings.is_empty(), "{:?}", out.details);
}

/// Não se sabe quantas vezes se grava uma coluna repetida na chave: os valores saem sem nomes.
#[test]
fn a_repeated_key_column_gives_no_names() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    drop(open(
        &path,
        "create table r(a text, b text, c text, primary key(b, a, b)) without rowid;
         insert into r values('a', 'b', 'c');",
    ));
    let bytes = std::fs::read(&path).unwrap();
    let out = parse(&bytes, None);
    assert_eq!(out.columns("r"), None);
    assert!(out.warned(Warn::SchemaNotInterpreted));
    assert_eq!(values(&out.rows, 'L', "r"), [["t:b", "t:a", "t:c"]]);
}

/// Uma mensagem recebida nunca pode aparecer como enviada.
#[test]
fn a_deleted_row_that_fits_two_tables_is_given_to_neither() {
    for drop_table in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("db");
        let db = open(
            &path,
            "create table enviadas(id integer primary key, quem text, corpo text);
             create table recebidas(id integer primary key, quem text, corpo text);
             create table unica(id integer primary key, quem text, n int, corpo text); begin;",
        );
        for i in 0..2000 {
            let text = format!("mensagem recebida numero {i}");
            db.execute(
                "insert into recebidas(quem, corpo) values('+258841234567', ?1)",
                [&text],
            )
            .unwrap();
            db.execute(
                "insert into unica(quem, n, corpo) values('+258841234567', ?1, ?2)",
                params![i, text],
            )
            .unwrap();
        }
        db.execute_batch("commit; delete from recebidas; delete from unica;")
            .unwrap();
        if drop_table {
            // As páginas de `recebidas` passam a ser de `enviadas`, com restos lá dentro.
            db.execute_batch(
                "with recursive n(i) as (select 1 union all select i+1 from n where i<40)
                 insert into enviadas(quem, corpo) select 'eu', 'x' || i from n;",
            )
            .unwrap();
        }
        drop(db);
        let out = Fixture::take("parecidas", &path).check();
        let of = |table: &str| values(&out.recovered, 'R', table).len();
        assert!(of("unica") > 1900, "{}", of("unica"));
        assert!(of(NO_TABLE) > 1900, "{}", of(NO_TABLE));
        assert_eq!((of("enviadas"), of("recebidas")), (0, 0));
    }
}

#[test]
fn a_table_rebuilt_in_the_wal_keeps_both_sets_of_names() {
    let fixture = with_wal(
        "create table msg(_id integer primary key, quem text, corpo text, lida int);
         insert into msg values(1, 'ana', 'ola', 1), (2, 'rui', 'adeus', 0);",
        "create table nova(_id integer primary key, corpo text, quem text);
         insert into nova select _id, corpo, quem from msg; drop table msg;
         alter table nova rename to msg;",
    );
    let out = fixture.parse();
    assert_eq!(out.columns("msg").unwrap(), ["_id", "corpo", "quem"]);
    assert_eq!(previous(&out, "msg"), ["_id", "quem", "corpo", "lida"]);
    assert_eq!(
        values(&out.rows, 'W', "msg"),
        [["i:1", "t:ola", "t:ana"], ["i:2", "t:adeus", "t:rui"]]
    );
    assert_eq!(
        values(&out.rows, 'S', "msg"),
        [
            ["i:1", "t:ana", "t:ola", "i:1"],
            ["i:2", "t:rui", "t:adeus", "i:0"]
        ]
    );
    assert_eq!(out.rows.len(), 4);
}

#[test]
fn a_column_dropped_in_the_wal_does_not_shift_the_old_rows() {
    let out = with_wal(
        "create table msg(quem text, segredo text, corpo text); insert into msg values('ana', 's', 'ola');",
        "alter table msg drop column segredo;",
    )
    .parse();
    assert_eq!(values(&out.rows, 'W', "msg"), [["t:ana", "t:ola"]]);
    assert_eq!(values(&out.rows, 'S', "msg"), [["t:ana", "t:s", "t:ola"]]);
    assert_eq!(out.rows.len(), 2);
}

#[test]
fn a_column_added_in_the_wal_does_not_make_every_row_new() {
    let out = with_wal(
        "create table msg(quem text, corpo text); insert into msg values('ana', 'ola'), ('rui', 'a');",
        "alter table msg add column lida int; update msg set lida=1 where quem='rui';",
    )
    .parse();
    assert_eq!(
        values(&out.rows, 'L', "msg"),
        [["t:ana", "t:ola", "ausente"]]
    );
    assert_eq!(values(&out.rows, 'M', "msg"), [["t:rui", "t:a", "i:1"]]);
    assert_eq!(values(&out.rows, 'S', "msg"), [["t:rui", "t:a"]]);
    assert_eq!(out.rows.len(), 3);
}

/// Uma tabela com rowid que passa a não ter, ou ao contrário, não se compara.
#[test]
fn a_table_that_changed_its_kind_is_not_compared() {
    let out = with_wal(
        "create table k(a text primary key, b int); insert into k values('x', 1);",
        "drop table k; create table k(a text primary key, b int) without rowid; insert into k values('x', 1);",
    )
    .parse();
    assert_eq!(values(&out.rows, 'W', "k"), [["t:x", "i:1"]]);
    assert_eq!(values(&out.rows, 'S', "k"), [["t:x", "i:1"]]);
}

/// Onde pode haver mais apagados e não se procurou, tem de haver um aviso.
#[test]
fn places_that_are_not_searched_are_declared() {
    let fixture = with_wal(
        "create table msg(quem text); insert into msg values('primeiro');",
        "update msg set quem='segundo'; update msg set quem='terceiro';",
    );
    let details = |limits| {
        let out = parse_with(&fixture.db, fixture.wal.as_deref(), limits);
        [
            Warn::WalOldFrames,
            Warn::BasePagesReplaced,
            Warn::BytesAfterEnd,
        ]
        .map(|kind| out.details.iter().find(|d| d.0 == kind as u8).map(|d| d.2))
    };
    let limits = Limits::for_input(1 << 20);
    assert_eq!(details(limits), [None; 3]);
    let max_recovery_steps = 1;
    let little = Limits {
        max_recovery_steps,
        ..limits
    };
    assert_eq!(details(little), [Some(1), Some(1), None]);

    let mut longer = fixture.db.clone();
    longer.extend_from_slice(&[7; 5000]);
    let out = parse(&longer, None);
    let after = (Warn::BytesAfterEnd as u8, NO_TABLE.to_owned(), 5000);
    assert!(out.details.contains(&after), "{:?}", out.details);
}

const RECEIVED: &str = "create table recebidas(id integer primary key, quem text, corpo text);
     with recursive n(i) as (select 1 union all select i+1 from n where i<2000)
     insert into recebidas select i, '+258841234567', 'mensagem recebida ' || i from n;";

fn bytes(sql: &str) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    drop(open(&path, sql));
    std::fs::read(&path).unwrap()
}

/// O apagado vem do meio de páginas em uso. Uma coluna nova não pode fazer perder as linhas antigas.
#[test]
fn rows_deleted_inside_live_pages_come_back() {
    let mut counts = Vec::new();
    for change in ["", "alter table recebidas add column lida int default 0;"] {
        let sql = format!("{RECEIVED} {change} delete from recebidas where id % 2 = 0;");
        let out = parse(&bytes(&sql), None);
        // Umas poucas podem ser de um índice: numa página que perdeu o princípio, ou com um rowid igual ao
        // tamanho do registo.
        let unsure = out
            .recovered
            .iter()
            .filter(|r| r.table != "recebidas")
            .count();
        assert!(unsure <= 5, "{unsure} sem tabela");
        let rows: std::collections::BTreeSet<_> = out
            .recovered
            .iter()
            .map(|r| {
                assert_eq!(r.values[1], "t:+258841234567");
                let number = r.values[2].strip_prefix("t:mensagem recebida ").unwrap();
                let number: i64 = number.parse().unwrap();
                assert!(number <= 2000 && r.rowid.is_none_or(|id| id == number));
                assert!(
                    r.table == NO_TABLE || r.values.len() == 3 + usize::from(!change.is_empty())
                );
                number
            })
            .filter(|n| n % 2 == 0)
            .collect();
        counts.push(rows.len());
    }
    assert!(counts.iter().all(|n| *n > 900), "{counts:?} de 1000");
}

#[test]
fn an_older_shorter_row_is_not_given_to_a_table_with_that_shape_today() {
    let out = parse(
        &bytes(&format!(
            "create table enviadas(id integer primary key, quem text, corpo text); {RECEIVED}
             alter table recebidas add column lida int default 0; delete from recebidas;"
        )),
        None,
    );
    assert!(out.recovered.len() > 1900);
    assert!(out.recovered.iter().all(|r| r.table != "enviadas"));
}

/// As entradas de um índice repetem dados das linhas, mas não são linhas de nenhuma tabela.
#[test]
fn index_entries_are_not_rows_of_a_table() {
    for after in [
        "",
        "with recursive n(i) as (select 1 union all select i+1 from n where i<400)
         insert into contas select 'titular ' || i, i from n;",
    ] {
        let out = parse(
            &bytes(&format!(
                "create table sms(id integer primary key, corpo text);
                 create table contas(titular text, saldo int); insert into contas values('eu', 1);
                 create index ix on sms(corpo);
                 with recursive n(i) as (select 1 union all select i+1 from n where i<3000)
                 insert into sms select i, 'mensagem para maputo numero ' || (1000000+i*37%9999) from n;
                 drop index ix; {after}"
            )),
            None,
        );
        let wrong = |r: &&Row| r.table == "contas" && r.values[0].contains("maputo");
        assert_eq!(out.recovered.iter().find(wrong), None);
    }
}

/// Uma folha que enche passa a página interior, e guarda no meio as linhas que tinha.
#[test]
fn rows_left_in_an_interior_page_come_back() {
    let out = parse(
        &bytes(
            "create table msg(id integer primary key, quem text, corpo text);
             insert into msg values(1, 'primeira', 'esta perde o fim, por baixo dos ponteiros');
             insert into msg values(2, '+258841234567', 'mensagem secreta para amanha');
             with recursive n(i) as (select 3 union all select i+1 from n where i<300)
             insert into msg select i, '+258840000000', 'outra mensagem qualquer ' || i from n;
             update msg set corpo = 'nada' where id = 2;",
        ),
        None,
    );
    let secret = |r: &&Row| r.values.iter().any(|v| v.contains("secreta"));
    assert!(out.recovered.iter().any(|r| secret(&r)));
    assert!(!out.rows.iter().any(|r| secret(&r)));
}

/// Depois de um checkpoint o WAL fica no disco, mas não muda nada na base.
#[test]
fn a_wal_already_copied_to_the_base_replaces_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db");
    let db = open(
        &path,
        "pragma journal_mode=wal; create table m(a text); insert into m values('x');",
    );
    db.query_row("pragma wal_checkpoint(passive)", [], |_| Ok(()))
        .unwrap();
    let out = Fixture::take("copiado", &path).check();
    assert!(out.summary.wal_frames_applied > 0);
    assert!(!out.warned(Warn::BasePagesReplaced));
}

#[test]
fn a_renamed_column_does_not_pass_as_the_old_one() {
    let out = with_wal(
        "create table t(a text, b text); insert into t values('x', 'y');",
        "alter table t rename column b to c;",
    )
    .parse();
    assert_eq!(values(&out.rows, 'W', "t"), [["t:x", "t:y"]]);
    assert_eq!(previous(&out, "t"), ["a", "b"]);
    assert_eq!(values(&out.rows, 'S', "t"), [["t:x", "t:y"]]);
}

/// Que tabela é, que tamanho têm os textos e os números das linhas, e por que ordem se apagou: nada disto
/// pode fazer perder os apagados de uma página em uso.
#[test]
fn what_comes_back_does_not_depend_on_the_kind_of_table() {
    let tables = [
        ("lida int, quando integer", "1, 1700000000", ""),
        ("dados blob", "x'0102030405'", ""),
        ("quando datetime", "1700000000", ""),
        ("lida, estado", "1, 'ok'", ""),
        (
            "lida int",
            "1",
            "alter table m add column nova int default 0;",
        ),
    ];
    let folder = tempfile::tempdir().unwrap();
    let mut worst = Vec::new();
    for (i, (columns, extra, change)) in tables.into_iter().enumerate() {
        for (length, first) in [
            (20, 1000),
            (20, 20_000),
            (200, 1000),
            (200, 20_000),
            (200, 3_000_000),
        ] {
            for (chosen, order) in [("id % 2 = 0", ""), ("id / 5 % 10 = 3", "seguidas")] {
                let path = folder.path().join(format!("{i}-{length}-{first}-{order}"));
                let db = open(
                    &path,
                    &format!(
                        "create table m(id integer primary key, corpo text, {columns});
                         with recursive n(i) as (select 0 union all select i+1 from n where i<1499)
                         insert into m select {first}+i, 'T' || ({first}+i) || '-' ||
                             substr(replace(hex(zeroblob(200)), '0', 'ab '), 1, {length}), {extra} from n;
                         {change}"
                    ),
                );
                let ids: Vec<i64> = db
                    .prepare(&format!("select id from m where {chosen}"))
                    .unwrap()
                    .query_map([], |r| r.get(0))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                // Uma a uma, como faz uma aplicação.
                db.execute_batch("begin").unwrap();
                for id in &ids {
                    db.execute("delete from m where id = ?", [id]).unwrap();
                }
                db.execute_batch("commit").unwrap();
                drop(db);
                let out = Fixture::take("apagadas", &path);
                let out = parse(&out.db, None);
                let texts: std::collections::BTreeSet<_> = out
                    .recovered
                    .iter()
                    .flat_map(|r| &r.values)
                    .filter_map(|v| {
                        v.strip_prefix("t:T")?
                            .split_once('-')?
                            .0
                            .parse::<i64>()
                            .ok()
                    })
                    .collect();
                let found = ids.iter().filter(|id| texts.contains(id)).count();
                worst.push((
                    found * 100 / ids.len(),
                    columns,
                    change,
                    length,
                    first,
                    order,
                ));
            }
        }
    }
    worst.sort_unstable();
    println!("{worst:#?}");
    assert!(worst[0].0 >= 85, "{:?}", worst[0]);
}
