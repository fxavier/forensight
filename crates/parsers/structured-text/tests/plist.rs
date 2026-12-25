//! Property lists feitas por outra biblioteca, e estragadas de muitas maneiras.
//! Mais tempo: `FUZZ_PLIST=1000000 cargo test --release -p parser-structured-text`.

#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime},
};

use parser_sqlite::wire::{Decoder, Encoder, Event, Owned};
use parser_structured_text::analyze;
use plist::{Data, Dictionary, Integer, Uid, Value};

type Row = (String, String, Owned);

/// O que sai, já passado pelo formato em que chega à aplicação.
fn read(data: &[u8]) -> (Vec<Row>, Vec<&'static str>) {
    let mut blocks = Vec::new();
    analyze(
        data,
        &mut Encoder::new(|block: &[u8]| blocks.push(block.to_vec())),
    );
    let mut decoder = Decoder::default();
    let (mut rows, mut warnings) = (Vec::new(), Vec::new());
    for block in blocks {
        let decoded = decoder.decode(&block, |_, event| match event {
            Event::Row { values, .. } => {
                let [Owned::Text(path), Owned::Text(kind), value] = &values[..] else {
                    panic!("three values expected");
                };
                let text = |text: &[u8]| String::from_utf8(text.to_vec()).unwrap();
                rows.push((text(path), text(kind), value.clone()));
            }
            Event::Warn { kind, .. } => warnings.push(kind.code()),
            Event::Table | Event::End(_) => {}
        });
        decoded.unwrap();
    }
    assert!(decoder.ended());
    (rows, warnings)
}

fn text(text: &str) -> Owned {
    Owned::Text(text.as_bytes().to_vec())
}

fn sample() -> Value {
    let long = "a".repeat(300);
    let inner: Dictionary = [
        ("DeviceName", Value::String("iPhone da Ana 📱".to_owned())),
        ("Ampers & <tag>", Value::String("a & b < c".to_owned())),
        ("Longo", Value::String(long)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    let date = SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_210_096);
    let root: Dictionary = [
        ("IsEncrypted", Value::Boolean(true)),
        ("Lockdown", Value::Dictionary(inner)),
        ("Date", Value::Date(date.into())),
        (
            "BackupKeyBag",
            Value::Data(Data::new((0..=255).collect::<Vec<u8>>()).into()),
        ),
        ("Negative", Value::Integer(Integer::from(-7))),
        ("Large", Value::Integer(Integer::from(u64::MAX))),
        ("Real", Value::Real(0.5)),
        (
            "List",
            Value::Array(vec![Value::Boolean(false), Value::Array(vec![])]),
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    Value::Dictionary(root)
}

fn both(value: &Value) -> [Vec<u8>; 2] {
    let (mut binary, mut xml) = (Vec::new(), Vec::new());
    value.to_writer_binary(&mut binary).unwrap();
    value.to_writer_xml(&mut xml).unwrap();
    [binary, xml]
}

#[test]
fn both_formats_give_every_value_with_its_path() {
    for data in both(&sample()) {
        let (rows, warnings) = read(&data);
        assert_eq!(warnings, [""; 0]);
        let found: BTreeMap<_, _> = rows
            .iter()
            .map(|(path, kind, value)| (&**path, (&**kind, value.clone())))
            .collect();
        assert_eq!(found.len(), rows.len());
        for (path, kind, value) in [
            ("IsEncrypted", "boolean", Owned::Int(1)),
            ("Lockdown/DeviceName", "string", text("iPhone da Ana 📱")),
            ("Lockdown/Ampers & <tag>", "string", text("a & b < c")),
            ("Lockdown/Longo", "string", text(&"a".repeat(300))),
            ("Date", "date", text("2024-02-29T12:34:56Z")),
            ("BackupKeyBag", "data", Owned::Blob((0..=255).collect())),
            ("Negative", "integer", Owned::Int(-7)),
            ("Large", "integer", text("18446744073709551615")),
            ("Real", "real", Owned::Real(0.5_f64.to_bits())),
            ("List/0", "boolean", Owned::Int(0)),
        ] {
            assert_eq!(found[path], (kind, value), "{path}");
        }
        assert_eq!(found["List/1"].0, "array");
        assert_eq!(found[""].0, "dict");
        assert_eq!(rows.len(), 14);
    }
    let archived = Value::Dictionary(
        [("root".to_owned(), Value::Uid(Uid::new(300)))]
            .into_iter()
            .collect(),
    );
    let (rows, _) = read(&both_binary(&archived));
    assert_eq!(rows[1], ("root".into(), "uid".into(), Owned::Int(300)));
}

fn both_binary(value: &Value) -> Vec<u8> {
    let mut binary = Vec::new();
    value.to_writer_binary(&mut binary).unwrap();
    binary
}

#[test]
fn what_is_not_a_property_list_gives_a_warning_and_never_an_empty_answer() {
    let xml = |body: &str| format!("<?xml version=\"1.0\"?><plist version=\"1.0\">{body}</plist>");
    for data in [
        String::new(),
        "SQLite format 3\0".to_owned(),
        "bplist00".to_owned(),
        "{ antiga = 1; }".to_owned(),
        "<plist>".to_owned(),
        xml(""),
        xml("<dict><key>a</key></dict>"),
        xml("<dict><string>a</string></dict>"),
        xml("<dict><key>a</key><string>b</dict>"),
        xml("<array><data>A</data></array>"),
        xml("<array><integer>x</integer></array>"),
        xml("<string>a</string><string>b</string>"),
        xml("<string>&nada;</string>"),
        xml("<outra/>"),
        "<!DOCTYPE plist [<!ENTITY a \"b\">]><plist><string>&a;</string></plist>".to_owned(),
    ] {
        assert_eq!(read(data.as_bytes()).1, ["PLIST_BROKEN"], "{data}");
    }
    // O que estava antes do estrago fica.
    let (rows, warnings) = read(xml("<array><integer>7</integer><x/></array>").as_bytes());
    assert_eq!((rows.len(), warnings), (2, vec!["PLIST_BROKEN"]));
    let (rows, warnings) =
        read(xml("<!-- a --><string>a<![CDATA[<b>]]>&#x43;&#68;</string>").as_bytes());
    assert_eq!((rows[0].2.clone(), warnings.len()), (text("a<b>CD"), 0));
}

/// Referências que repetem o mesmo objeto multiplicam a saída: pára, e diz que parou.
#[test]
fn a_small_list_cannot_ask_for_endless_work() {
    // Cada lista tem 100 vezes a seguinte.
    let mut data = b"bplist00".to_vec();
    let mut offsets = Vec::new();
    for level in 1..=20_u8 {
        offsets.push(data.len() as u16);
        data.extend([0xaf, 0x10, 100]);
        data.extend([level; 100]);
    }
    offsets.push(data.len() as u16);
    data.push(0x09);
    let table = data.len() as u64;
    data.extend(offsets.iter().flat_map(|offset| offset.to_be_bytes()));
    data.extend([0, 0, 0, 0, 0, 0, 2, 1]);
    data.extend((offsets.len() as u64).to_be_bytes());
    data.extend(0_u64.to_be_bytes());
    data.extend(table.to_be_bytes());
    let started = Instant::now();
    let (rows, warnings) = read(&data);
    assert!(rows.len() < 2_000_000 && started.elapsed() < Duration::from_secs(60));
    assert_eq!(warnings, ["BUDGET_EXHAUSTED"]);

    // Uma lista dentro de si própria.
    let cycle = [
        &b"bplist00\xa1\x00\x08"[..],
        &[0, 0, 0, 0, 0, 0, 1, 1],
        &1_u64.to_be_bytes(),
        &0_u64.to_be_bytes(),
        &10_u64.to_be_bytes(),
    ]
    .concat();
    assert_eq!(read(&cycle).1, ["TOO_DEEP"]);
    let deep = format!("<plist>{}", "<array>".repeat(100_000));
    assert_eq!(read(deep.as_bytes()).1, ["TOO_DEEP"]);
}

#[test]
fn a_damaged_list_never_stops_the_parser() {
    let cases = std::env::var("FUZZ_PLIST").map_or(30_000, |cases| cases.parse().unwrap());
    let originals = both(&sample());
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let mut warned = 0;
    for case in 0..cases {
        let mut data = originals[case % 2].clone();
        for _ in 0..=below(4) {
            let at = below(data.len());
            // Nas binárias, o fim diz onde está tudo.
            let at = if below(3) == 0 {
                data.len() - 1 - at % 60
            } else {
                at
            };
            match below(5) {
                0 => data[at] ^= 1 << below(8),
                1 => data[at] = [0, 0xff, 0x7f, 0x0f, 0xaf, 0xdf, b'<', b'&'][below(8)],
                2 => data.truncate(at.max(1)),
                3 => {
                    let from = below(data.len());
                    let copy = data[from..(from + below(40)).min(data.len())].to_vec();
                    data.splice(at..at, copy);
                }
                _ => data[at] = data[at].wrapping_add(1),
            }
        }
        let started = Instant::now();
        warned += usize::from(!read(&data).1.is_empty());
        assert!(started.elapsed() < Duration::from_secs(20), "case {case}");
    }
    assert!(warned > cases / 4, "the damage did not reach the parser");
}
