//! Property lists, JSON e XML comparados com outras bibliotecas, e estragados de muitas maneiras.
//! Mais tempo: `FUZZ_TEXT=1000000 cargo test --release -p parser-structured-text`.

#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime},
};

use parser_sqlite::wire::{Decoder, Encoder, Event, Owned};
use parser_structured_text::{Format, analyze};
use plist::{Data, Dictionary, Integer, Uid, Value};

type Row = (String, String, Owned);

/// O que sai, já passado pelo formato em que chega à aplicação.
fn read(data: &[u8]) -> (Vec<Row>, Vec<&'static str>) {
    read_as(Format::Plist, data)
}

fn read_as(format: Format, data: &[u8]) -> (Vec<Row>, Vec<&'static str>) {
    let mut blocks = Vec::new();
    analyze(
        data,
        format,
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
fn a_damaged_file_never_stops_the_parser() {
    let cases = std::env::var("FUZZ_TEXT").map_or(30_000, |cases| cases.parse().unwrap());
    let [binary, xml] = both(&sample());
    let originals = [
        (Format::Plist, binary),
        (Format::Plist, xml),
        (Format::Json, JSON.as_bytes().to_vec()),
        (Format::Xml, XML.as_bytes().to_vec()),
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let mut warned = 0;
    for case in 0..cases {
        let (format, original) = &originals[case % originals.len()];
        let mut data = original.clone();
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
                1 => {
                    data[at] = [
                        0, 0xff, 0x7f, 0x0f, 0xaf, 0xdf, b'<', b'&', b'"', b'\\', b'[', b'{',
                    ][below(12)]
                }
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
        warned += usize::from(!read_as(*format, &data).1.is_empty());
        assert!(started.elapsed() < Duration::from_secs(20), "case {case}");
    }
    assert!(warned > cases / 4, "the damage did not reach the parser");
}

const JSON: &str = r#"
{"nome": "Ana \"A\" \u00e3\ud83d\ude0a\n", "sozinho": "\ud83dx", "vazio": {}, "lista": [1, -2.50, 1e3, true, null, [], ["a"]],
 "grande": 123456789012345678901234567890, "zero": -0, "texto longo": "ããã", "": {"dentro/fora": false}}
"#;

/// Como a cópia que o «SMS Backup & Restore» faz no Android, e umas preferências de uma aplicação.
const XML: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<!-- ficheiro de teste -->
<tudo versao="2">
  <smses count="2">
    <sms address="+258841234567" date='1741364465000' body="Olá &#55357;&#56842; &lt;b&gt; a > b" />
    <sms address="+258840000000" body="l&#10;2"/>
  </smses>
  <map><string name="conta">ana &amp; rui<![CDATA[ <3 ]]></string><int name="n" value="3"/></map>
</tudo>
"#;

fn flat(path: &str, value: &serde_json::Value, rows: &mut Vec<Row>) {
    use serde_json::Value as Json;
    let (kind, own) = match value {
        Json::Null => ("null", Owned::Null),
        Json::Bool(value) => ("boolean", Owned::Int((*value).into())),
        Json::Number(value) => match value.as_i64() {
            Some(value) => ("integer", Owned::Int(value)),
            None => ("number", Owned::Real(value.as_f64().unwrap().to_bits())),
        },
        Json::String(value) => ("string", text(value)),
        Json::Array(_) => ("array", Owned::Null),
        Json::Object(_) => ("object", Owned::Null),
    };
    rows.push((path.to_owned(), kind.to_owned(), own));
    let inside = |name: &str| match path {
        "" => name.to_owned(),
        path => format!("{path}/{name}"),
    };
    match value {
        Json::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                flat(&inside(&index.to_string()), item, rows);
            }
        }
        Json::Object(items) => {
            for (name, item) in items {
                flat(&inside(&name.replace('/', "\\/")), item, rows);
            }
        }
        _ => {}
    }
}

#[test]
fn json_is_the_same_as_in_another_library() {
    // O outro recusa meio carácter; aqui fica marcado, e o resto lê-se.
    let whole = JSON.replace(r"\ud83dx", "x");
    let (mut rows, warnings) = read_as(Format::Json, whole.as_bytes());
    assert_eq!(warnings, [""; 0]);
    let mut expected = Vec::new();
    flat("", &serde_json::from_str(&whole).unwrap(), &mut expected);
    for row in &mut rows {
        if row.1 == "number" {
            let Owned::Text(raw) = &row.2 else {
                panic!("a number keeps its text");
            };
            let number: f64 = std::str::from_utf8(raw).unwrap().parse().unwrap();
            row.2 = Owned::Real(number.to_bits());
        }
    }
    // A outra biblioteca põe os nomes por ordem.
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(rows, expected);

    let (rows, _) = read_as(Format::Json, JSON.as_bytes());
    let of = |path: &str| &rows.iter().find(|row| row.0 == path).unwrap().2;
    assert_eq!(of("grande"), &text("123456789012345678901234567890"));
    assert_eq!(of("sozinho"), &text("\u{fffd}x"));
}

#[test]
fn xml_is_the_same_as_in_another_library() {
    use quick_xml::{Reader, events::Event};
    let (rows, warnings) = read_as(Format::Xml, XML.as_bytes());
    assert_eq!(warnings, [""; 0]);
    let mut expected = Vec::new();
    let mut reader = Reader::from_str(XML);
    loop {
        match reader.read_event().unwrap() {
            Event::Start(tag) | Event::Empty(tag) => {
                expected.push(tag.name().as_ref().to_owned());
                for attribute in tag.attributes() {
                    let key = attribute.unwrap().key;
                    expected.push(format!("@{}", key.as_ref()));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let found: Vec<_> = rows
        .iter()
        .filter(|(_, kind, _)| kind != "text")
        .map(|(path, _, _)| {
            let last = path.rsplit('/').next().unwrap();
            last.split('[').next().unwrap().to_owned()
        })
        .collect();
    assert_eq!(found, expected);
    let of = |path: &str| {
        let found = rows
            .iter()
            .filter(|row| row.0 == path && row.1 != "element");
        found.map(|row| row.2.clone()).collect::<Vec<_>>()
    };
    for (path, values) in [
        ("tudo[1]/smses[1]/sms[1]/@body", vec!["Olá 😊 <b> a > b"]),
        ("tudo[1]/smses[1]/sms[2]/@body", vec!["l\n2"]),
        ("tudo[1]/map[2]/string[1]", vec!["ana & rui", " <3 "]),
        ("tudo[1]/map[2]/int[2]/@value", vec!["3"]),
    ] {
        let values: Vec<_> = values.into_iter().map(text).collect();
        assert_eq!(of(path), values, "{path}");
    }
}

#[test]
fn accents_are_kept_or_said_to_be_missing() {
    let named =
        |name: &str| format!("<?xml version='1.0' encoding=\"{name}\"?><a n=\"").into_bytes();
    for (name, letters, shown, warnings) in [
        ("ISO-8859-1", &b"Jo\xe3o"[..], "João", &[][..]),
        ("windows-1252", b"\x80 \x93Jo\xe3o\x94", "€ “João”", &[]),
        ("UTF-8", "João".as_bytes(), "João", &[]),
        ("UTF-8", b"Jo\xe3o", "", &["TEXT_ENCODING"]),
        ("KOI8-R", b"Jo\xe3o", "", &["TEXT_ENCODING"]),
        ("US-ASCII", b"Joao", "Joao", &[]),
    ] {
        let data = [&named(name)[..], letters, b"\"/>"].concat();
        let (rows, found) = read_as(Format::Xml, &data);
        assert_eq!(found, warnings, "{name}");
        if warnings.is_empty() {
            assert_eq!(rows[1].2, text(shown), "{name}");
        }
    }
    let (_, warnings) = read_as(Format::Json, b"\"Jo\xe3o\"");
    assert_eq!(warnings, ["TEXT_ENCODING"]);
}

#[test]
fn what_is_not_understood_gives_a_warning_and_what_came_before_stays() {
    for (format, code, data) in [
        (Format::Json, "JSON_BROKEN", ""),
        (Format::Json, "JSON_BROKEN", "{'a': 1}"),
        (Format::Json, "JSON_BROKEN", "[1,]"),
        (Format::Json, "JSON_BROKEN", "[1 2]"),
        (Format::Json, "JSON_BROKEN", "{\"a\"}"),
        (Format::Json, "JSON_BROKEN", "[1}"),
        (Format::Json, "JSON_BROKEN", "{}{}"),
        (Format::Json, "JSON_BROKEN", "\"\\u12\""),
        (Format::Json, "JSON_BROKEN", "nul"),
        (Format::Json, "JSON_BROKEN", "-"),
        (Format::Json, "JSON_BROKEN", "007"),
        (Format::Json, "JSON_BROKEN", "-01.5"),
        (Format::Xml, "XML_BROKEN", ""),
        (Format::Xml, "XML_BROKEN", "texto"),
        (Format::Xml, "XML_BROKEN", "ABX\0"),
        (Format::Xml, "XML_BROKEN", "<a>"),
        (Format::Xml, "XML_BROKEN", "<a></b>"),
        (Format::Xml, "XML_BROKEN", "<a/><b/>"),
        (Format::Xml, "XML_BROKEN", "<a b=c/>"),
        (Format::Xml, "XML_BROKEN", "<a b='1'c='2'/>"),
        (
            Format::Xml,
            "XML_BROKEN",
            "<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>",
        ),
    ] {
        assert_eq!(read_as(format, data.as_bytes()).1, [code], "{data}");
    }
    let (rows, _) = read_as(Format::Json, b"{\"a\": [7, tru");
    assert_eq!(rows.last().unwrap().0, "a/0");
    let (rows, _) = read_as(Format::Xml, b"<a><b>7</b><c d='");
    assert_eq!(rows[2], ("a[1]/b[1]".into(), "text".into(), text("7")));
    // Um nome que não se conhece fica como está escrito, e lê-se o resto.
    let (rows, warnings) = read_as(Format::Xml, b"<a>&nbsp;R&D &#55357;</a>");
    assert_eq!(
        (&rows[1].2, warnings.len()),
        (&text("&nbsp;R&D \u{fffd}"), 0)
    );

    for (format, one) in [(Format::Json, "["), (Format::Xml, "<a>")] {
        assert_eq!(
            read_as(format, one.repeat(100_000).as_bytes()).1,
            ["TOO_DEEP"]
        );
        let large = " ".repeat((24 << 20) + 1);
        assert_eq!(read_as(format, large.as_bytes()).1, ["FILE_TOO_LARGE"]);
    }
}
