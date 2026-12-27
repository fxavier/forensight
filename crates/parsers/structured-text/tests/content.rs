//! Respostas de um Android a `content query`, inteiras, cortadas e feitas para enganar.

#![forbid(unsafe_code)]

use parser_sqlite::wire::{Decoder, Encoder, Event, Owned};
use parser_structured_text::{Format, analyze};

const SMS: &str = "content://sms _id:thread_id:address:date:date_sent:type:read:body";

#[derive(Debug, Default, PartialEq)]
struct Read {
    table: String,
    columns: Vec<String>,
    /// O número da linha e os valores.
    rows: Vec<(Option<i64>, Vec<Owned>)>,
    warnings: Vec<(&'static str, u64)>,
    /// Quais das linhas não se garantem.
    doubtful: Vec<usize>,
}

fn read(answer: &str) -> Read {
    read_bytes(format!("forensight-content 1 {SMS}\n{answer}").as_bytes())
}

fn read_bytes(data: &[u8]) -> Read {
    let mut blocks = Vec::new();
    let mut output = Encoder::new(|block: &[u8]| blocks.push(block.to_vec()));
    analyze(data, Format::Content, &mut output);
    let mut decoder = Decoder::default();
    let mut read = Read::default();
    for block in blocks {
        let decoded = decoder.decode(&block, |_, event| match event {
            Event::Row {
                rowid,
                values,
                truncated,
                ..
            } => {
                read.doubtful.extend(truncated.then_some(read.rows.len()));
                read.rows.push((rowid, values));
            }
            Event::Warn { kind, detail, .. } => read.warnings.push((kind.code(), detail)),
            Event::Table | Event::End(_) => {}
        });
        decoded.unwrap();
    }
    assert!(decoder.ended());
    let table = &decoder.tables[0];
    read.table.clone_from(&table.name);
    read.columns = table.columns.clone().unwrap_or_default();
    read
}

fn text(text: &str) -> Owned {
    Owned::Text(text.as_bytes().to_vec())
}

fn row(number: u32, id: i64, body: &str) -> String {
    format!(
        "Row: {number} _id={id}, thread_id=3, address=+258841234567, date=1700000000000, \
         date_sent=0, type=1, read=NULL, body={body}\n"
    )
}

fn values(id: i64, body: &str) -> (Option<i64>, Vec<Owned>) {
    let values = vec![
        Owned::Int(id),
        Owned::Int(3),
        text("+258841234567"),
        Owned::Int(1_700_000_000_000),
        Owned::Int(0),
        Owned::Int(1),
        Owned::Null,
        text(body),
    ];
    (Some(id), values)
}

#[test]
fn every_row_comes_out_with_its_whole_text() {
    let bodies = [
        "Olá",
        "",
        "duas\nlinhas\n",
        "a, body=b, read=1",
        "Row: 1 _id=9",
        "4",
    ];
    let rows: String = (0..)
        .zip(bodies)
        .map(|(n, body)| row(n, 10 + i64::from(n), body))
        .collect();
    let read = read(&format!("{rows}       0\n 6\n"));
    assert_eq!(read.table, "content://sms");
    assert_eq!(read.columns.len(), 8);
    let expected: Vec<_> = (10..)
        .zip(bodies)
        .map(|(id, body)| values(id, body))
        .collect();
    assert_eq!(read.rows, expected);
    assert_eq!(read.warnings, []);
}

#[test]
fn an_empty_answer_is_not_a_broken_one() {
    let empty = read("No result found.\n0\n1\n");
    assert_eq!((empty.rows.len(), empty.warnings), (0, vec![]));
    for broken in ["", "Error\n5\n", "Row: 1 _id=1\n0\n"] {
        assert_eq!(read(broken).warnings, [("CONTENT_BROKEN", 0)], "{broken}");
    }
    let not_ours = read_bytes(b"Row: 0 _id=1\n0\n");
    assert_eq!(not_ours.warnings, [("CONTENT_BROKEN", 0)]);
}

#[test]
fn what_the_phone_could_not_say_is_announced() {
    let one = row(0, 1, "x");
    let errors = read(&format!("{one}312\n1\n"));
    assert_eq!(errors.warnings, [("CONTENT_INCOMPLETE", 312)]);
    assert_eq!(errors.rows, [values(1, "x")]);
    // Cortada: a última linha pode estar a meio.
    let cut = read(&one);
    assert_eq!(cut.warnings, [("CONTENT_INCOMPLETE", 0)]);
    assert_eq!(cut.rows, [values(1, "x\n")]);
}

/// Uma mensagem pode ter lá dentro o que parece ser outra. Não há como as separar, mas diz-se.
#[test]
fn a_message_that_imitates_another_row_is_announced() {
    let forged = format!("isco\n{}fim", row(1, 666, "falsa"));
    let real = row(1, 2, "verdadeira") + &row(2, 3, "outra");
    let read = read(&format!("{}{real}0\n3\n", row(0, 1, &forged)));
    // A que ficou sem o fim também, e só elas: cada uma leva a marca.
    let both = [("CONTENT_AMBIGUOUS", 0), ("CONTENT_AMBIGUOUS", 1)];
    assert_eq!(read.warnings, both);
    assert_eq!((read.rows.len(), read.doubtful), (3, vec![0, 1]));
    // O que não é um número onde devia ser também.
    let odd = row(0, 1, "x").replace("date_sent=0", "date_sent=ontem");
    let odd = self::read(&format!("{odd}0\n1\n"));
    assert_eq!(odd.warnings, [("CONTENT_AMBIGUOUS", 0)]);
    assert_eq!(odd.rows[0].1[4], text("ontem"));
}

/// Na última mensagem não há uma seguinte que denuncie a falsa: só a contagem.
#[test]
fn a_forged_last_row_does_not_match_the_count() {
    let forged = format!("isco\n{}", row(1, 666, "falsa"));
    let forged = forged.trim_end();
    let all = read(&format!("{}0\n1\n", row(0, 1, forged)));
    // A verdadeira ficou sem o fim.
    let both = [("CONTENT_AMBIGUOUS", 0), ("CONTENT_AMBIGUOUS", 1)];
    assert_eq!(all.warnings, both);
    assert_eq!(all.doubtful, [0, 1]);
    let missing = read(&format!("{}0\n2\n", row(0, 1, "x")));
    assert_eq!(missing.warnings, [("CONTENT_INCOMPLETE", 0)]);
}

/// Uma só mensagem com várias falsas: nenhuma passa sem marca, nem a verdadeira que ficou cortada.
#[test]
fn every_row_of_a_forged_run_is_marked() {
    let forged = format!("isco\n{}{}", row(3, 666, "falsa 1"), row(4, 667, "falsa 2"));
    let real = |from, to| -> String { (from..to).map(|n| row(n, n.into(), "x")).collect() };
    let start = real(0, 2) + &row(2, 2, forged.trim_end());
    let last = read(&format!("{start}0\n3\n"));
    assert_eq!((last.rows.len(), last.doubtful), (5, vec![2, 3, 4]));
    // As verdadeiras 3 e 4 ficam dentro da última falsa, e a contagem está certa.
    let middle = read(&format!("{start}{}0\n7\n", real(3, 7)));
    assert_eq!((middle.rows.len(), middle.doubtful), (7, vec![2, 3, 4]));
    // Dois grupos.
    let again = row(6, 6, &format!("isco\n{}", row(7, 668, "falsa").trim_end()));
    let two = format!("{start}{}{again}{}0\n9\n", real(3, 6), real(7, 9));
    assert_eq!(read(&two).doubtful, [2, 3, 4, 6, 7]);
    // Uma que imita só parte de um grupo não tira a marca ao resto dele.
    let part = row(5, 5, "isco\nRow: 4 _id=9");
    let part = format!("{start}{}{part}{}0\n7\n", real(3, 5), real(6, 7));
    assert_eq!(read(&part).doubtful, [2, 3, 4, 5]);
}

/// Um número ou um nome também são texto livre, e podem trazer as colunas seguintes.
#[test]
fn a_text_that_imitates_the_next_columns_is_announced() {
    let address = "+25884, date=5, date_sent=6, type=2, read=1, body=INVENTADO";
    let one = row(0, 1, "real").replace("+258841234567", address);
    let read = read(&format!("{one}0\n1\n"));
    assert_eq!(read.warnings, [("CONTENT_AMBIGUOUS", 0)]);
}

/// Mais do que uma janela, com linhas que ficam entre duas.
#[test]
fn a_long_answer_is_read_in_pieces() {
    let body = "ação ".repeat(60);
    let mut answer: String = (0..12_000).map(|n| row(n, i64::from(n), &body)).collect();
    answer.push_str("0\n12000\n");
    assert!(answer.len() > 4 << 20);
    let started = std::time::Instant::now();
    let read = read(&answer);
    assert_eq!((read.rows.len(), read.warnings), (12_000, vec![]));
    assert_eq!(read.rows[11_999], values(11_999, &body));
    assert!(started.elapsed().as_secs() < 20);
}

#[test]
fn a_damaged_answer_never_stops_the_parser() {
    let cases = std::env::var("FUZZ_TEXT").map_or(20_000, |cases| cases.parse().unwrap());
    let original: String = (0..5)
        .map(|n| row(n, n.into(), "olá, body=\nRow: "))
        .collect();
    let original = format!("forensight-content 1 {SMS}\n{original}0\n5\n").into_bytes();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let mut warned = 0;
    for _ in 0..cases {
        let mut data = original.clone();
        for _ in 0..=below(4) {
            let at = below(data.len());
            match below(4) {
                0 => data[at] ^= 1 << below(8),
                1 => data[at] = b"\n =,:0"[below(6)],
                2 => data.truncate(at.max(1)),
                _ => {
                    let from = below(data.len());
                    let copy = data[from..(from + below(60)).min(data.len())].to_vec();
                    data.splice(at..at, copy);
                }
            }
        }
        warned += usize::from(!read_bytes(&data).warnings.is_empty());
    }
    assert!(warned > cases / 4, "the damage did not reach the parser");
}
