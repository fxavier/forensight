//! Um ficheiro como uma tabela: uma linha por valor, com o caminho até ele.

use std::borrow::Cow;

use parser_api::ReadAt;
use parser_sqlite::{Meta, Origin, Sink, Summary, Table, Value, Warn};

use crate::{
    binary::{Binary, Node},
    content, json, markup, xml,
};

/// O que o ficheiro é, pelo nome que tem. É também o nome da tabela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Plist,
    Json,
    Xml,
    /// O que um Android respondeu a `content query`. A tabela tem o nome do que se perguntou.
    Content,
}

impl Format {
    const fn table(self) -> &'static str {
        match self {
            Self::Plist => "plist",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Content => "content",
        }
    }

    /// O aviso de que não se percebe, no todo ou a partir de certo sítio.
    const fn broken(self) -> Warn {
        match self {
            Self::Plist => Warn::PlistBroken,
            Self::Json => Warn::JsonBroken,
            Self::Xml => Warn::XmlBroken,
            Self::Content => Warn::ContentBroken,
        }
    }
}

pub const COLUMNS: [&str; 3] = ["path", "type", "value"];
/// O tipo de um verdadeiro ou falso, cujo valor é 1 ou 0.
pub const BOOLEAN: &str = "boolean";

/// Tem de caber na memória do módulo, com folga para um valor em XML já descodificado.
const MAX_SIZE: u64 = 24 << 20;
pub(crate) const MAX_DEPTH: usize = 64;

/// Quem leu parou antes do fim.
pub(crate) struct Stopped;

/// Escreve as linhas, e conta o que se gasta: uma lista pequena pode repetir o mesmo objeto sem fim.
pub(crate) struct Rows<'s, S: Sink> {
    sink: &'s mut S,
    summary: Summary,
    budget: u64,
}

impl<S: Sink> Rows<'_, S> {
    pub fn row(&mut self, path: &str, kind: &str, value: Value<'_>) -> Result<(), Stopped> {
        let size = match &value {
            Value::Text(text) => text.len(),
            Value::Blob(bytes) => bytes.len(),
            _ => 8,
        };
        let cost = (path.len() as u64)
            .saturating_add(size as u64)
            .saturating_add(64);
        let Some(left) = self.budget.checked_sub(cost) else {
            return Err(self.warn(Warn::BudgetExhausted, 0));
        };
        self.budget = left;
        self.summary.rows += 1;
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: i64::try_from(self.summary.rows).ok(),
            page: 0,
            offset: 0,
            truncated: false,
            version: None,
        };
        let text = |text: &str| Value::Text(Cow::Owned(text.as_bytes().to_vec()));
        self.sink
            .row(&meta, &mut [text(path), text(kind), value].into_iter());
        Ok(())
    }

    pub fn warn(&mut self, warning: Warn, detail: u64) -> Stopped {
        self.summary.warnings += 1;
        self.sink.warn(warning, None, 0, detail);
        Stopped
    }
}

/// Lê o ficheiro todo. O que não se conseguir ler gera um aviso, e o resto fica.
pub fn analyze(source: &(impl ReadAt + ?Sized), format: Format, sink: &mut impl Sink) {
    if format == Format::Content {
        return content::read(source, sink);
    }
    let names = COLUMNS.map(str::to_owned);
    let mut columns = names.iter().map(String::as_str);
    sink.table(Table {
        name: format.table(),
        previous: false,
        columns: Some(&mut columns),
    });
    let size = source.size();
    let mut rows = Rows {
        sink: &mut *sink,
        summary: Summary::default(),
        budget: size.saturating_mul(4).saturating_add(64 << 20),
    };
    if size > MAX_SIZE {
        rows.warn(Warn::FileTooLarge, size);
    } else {
        let mut data = vec![0; usize::try_from(size).unwrap_or_default()];
        if source.read_at(0, &mut data).is_err() {
            rows.warn(format.broken(), 0);
        } else if format != Format::Plist {
            let read = if format == Format::Json {
                if std::str::from_utf8(&data).is_err() {
                    rows.warn(Warn::TextEncoding, 0);
                }
                json::read(&mut rows, &data)
            } else {
                let (text, understood) = markup::decode(&data);
                if !understood {
                    rows.warn(Warn::TextEncoding, 0);
                }
                markup::read(&mut rows, &text)
            };
            // `Err` se o trabalho acabou, que já ficou dito.
            if let Ok(Some(at)) = read {
                rows.warn(format.broken(), at as u64);
            }
        } else if Binary::recognises(&data) {
            match Binary::open(&data) {
                Some(list) => {
                    // Se parou, já o disse.
                    let _ = walk(&mut rows, &list, list.top(), &mut String::new(), 0);
                }
                None => {
                    rows.warn(Warn::PlistBroken, 0);
                }
            }
        } else {
            let _ = xml::read(&mut rows, &data);
        }
    }
    let summary = rows.summary;
    sink.end(&summary);
}

fn walk(
    rows: &mut Rows<'_, impl Sink>,
    list: &Binary<'_>,
    reference: u64,
    path: &mut String,
    depth: usize,
) -> Result<(), Stopped> {
    let Some(node) = list.get(reference) else {
        // Falta este valor; os outros não dependem dele.
        rows.warn(Warn::PlistBroken, reference);
        return rows.row(path, "unreadable", Value::Null);
    };
    let text = |text: String| Value::Text(Cow::Owned(text.into_bytes()));
    match node {
        Node::Null => rows.row(path, "null", Value::Null),
        Node::Bool(value) => rows.row(path, BOOLEAN, Value::Int(value.into())),
        Node::Int(value) => rows.row(path, "integer", int(value)),
        Node::Real(value) => rows.row(path, "real", Value::Real(value)),
        Node::Date(seconds) => {
            let value = date(seconds).map_or(Value::Real(seconds), text);
            rows.row(path, "date", value)
        }
        Node::Data(bytes) => rows.row(path, "data", Value::Blob(bytes)),
        Node::Ascii(bytes) => rows.row(path, "string", Value::Text(Cow::Borrowed(bytes))),
        Node::Utf16(bytes) => rows.row(path, "string", text(utf16(bytes))),
        Node::Uid(value) => rows.row(path, "uid", int(value.into())),
        Node::Array(items) => {
            rows.row(path, "array", count(items.len()))?;
            if depth >= MAX_DEPTH {
                rows.warn(Warn::TooDeep, 0);
                return Ok(());
            }
            for (index, item) in items.iter().enumerate() {
                inside(rows, list, item, path, &index.to_string(), depth)?;
            }
            Ok(())
        }
        Node::Dict { keys, values } => {
            rows.row(path, "dict", count(keys.len()))?;
            if depth >= MAX_DEPTH {
                rows.warn(Warn::TooDeep, 0);
                return Ok(());
            }
            for (key, value) in keys.iter().zip(values.iter()) {
                let key = match list.get(key) {
                    Some(Node::Ascii(key)) => String::from_utf8_lossy(key).into_owned(),
                    Some(Node::Utf16(key)) => utf16(key),
                    _ => {
                        rows.warn(Warn::PlistBroken, key);
                        "?".to_owned()
                    }
                };
                inside(rows, list, value, path, &key, depth)?;
            }
            Ok(())
        }
    }
}

fn inside(
    rows: &mut Rows<'_, impl Sink>,
    list: &Binary<'_>,
    reference: u64,
    path: &mut String,
    name: &str,
    depth: usize,
) -> Result<(), Stopped> {
    let before = path.len();
    enter(path, name);
    let result = walk(rows, list, reference, path, depth + 1);
    path.truncate(before);
    result
}

/// Junta um nome ao caminho.
pub(crate) fn enter(path: &mut String, name: &str) {
    if !path.is_empty() {
        path.push('/');
    }
    path.push_str(name);
}

pub(crate) fn count(count: usize) -> Value<'static> {
    Value::Int(i64::try_from(count).unwrap_or(i64::MAX))
}

/// Um inteiro que não cabe em 64 bits sai como texto, sem perder algarismos.
pub(crate) fn int(value: i128) -> Value<'static> {
    i64::try_from(value).map_or_else(
        |_| Value::Text(Cow::Owned(value.to_string().into_bytes())),
        Value::Int,
    )
}

fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_be_bytes(*unit));
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Segundos desde 2001 como data em UTC. `None` se não for uma data dos anos 1 a 9999.
fn date(seconds: f64) -> Option<String> {
    const TO_2001: i64 = 978_307_200;
    if !(-1e11..3e11).contains(&seconds) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let total = (seconds.floor() as i64) + TO_2001;
    let (days, time) = (total.div_euclid(86_400), total.rem_euclid(86_400));
    // Dias para data, pelo calendário gregoriano, com os anos a começar em março (Howard Hinnant).
    let shifted = days + 719_468;
    let (era, day) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (1..=9999).contains(&year).then(|| {
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            time / 3_600,
            time / 60 % 60,
            time % 60
        )
    })
}

#[cfg(test)]
mod tests {
    use super::date;

    #[test]
    fn dates_are_the_ones_of_the_calendar() {
        for (seconds, expected) in [
            (0.0, "2001-01-01T00:00:00Z"),
            (-978_307_200.0, "1970-01-01T00:00:00Z"),
            (-0.5, "2000-12-31T23:59:59Z"),
            // 2024-02-29T12:34:56Z
            (730_902_896.0, "2024-02-29T12:34:56Z"),
        ] {
            assert_eq!(date(seconds).as_deref(), Some(expected));
        }
        assert_eq!(date(f64::NAN), None);
        assert_eq!(date(1e300), None);
        assert_eq!(date(2.9e11), None);
    }
}
