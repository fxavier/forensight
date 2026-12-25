//! O bloco de EXIF, que tem a forma de um ficheiro TIFF: listas de campos que apontam umas para as outras.

use std::{borrow::Cow, fmt::Write as _};

use parser_api::{ReadAt, ReadError};
use parser_sqlite::{Sink, Value};

use crate::{Fault, Output, bytes, fill};

/// O maior valor que sai inteiro. As notas do fabricante passam às vezes disto; mais nada passa.
const MAX_VALUE: u64 = 64 << 10;

/// Os textos em UTF-8, desde o EXIF 3.0.
const UTF8: u64 = 129;

/// Só o bloco: o que aponta para fora dele não se lê.
struct Block<'a, R> {
    source: &'a R,
    start: u64,
    length: u64,
    little: bool,
}

impl<R: ReadAt> ReadAt for Block<'_, R> {
    fn size(&self) -> u64 {
        self.length
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        self.source.read_at(self.start + off, buf)
    }
}

impl<R> Block<'_, R> {
    fn number(&self, bytes: &[u8]) -> u64 {
        let join = |all: u64, byte: &u8| all << 8 | u64::from(*byte);
        if self.little {
            bytes.iter().rev().fold(0, join)
        } else {
            bytes.iter().fold(0, join)
        }
    }
}

/// Lê todos os campos do bloco. Um valor que não se consiga ler fica dito, e os outros leem-se.
pub(crate) fn read(
    source: &impl ReadAt,
    start: u64,
    length: u64,
    output: &mut Output<'_, impl Sink>,
) -> Result<(), Fault> {
    let end = start.checked_add(length);
    if end.is_none_or(|end| end > source.size()) {
        return Err(Fault::Broken);
    }
    let mut block = Block {
        source,
        start,
        length,
        little: false,
    };
    let [a, b, mark @ .., p, q, r, s]: [u8; 8] = bytes(&block, 0)?;
    block.little = match [a, b] {
        [b'I', b'I'] => true,
        [b'M', b'M'] => false,
        _ => return Err(Fault::Broken),
    };
    if block.number(&mark) != 42 {
        return Err(Fault::Broken);
    }
    // Cada lista lê-se uma vez, por mais que elas se apontem em círculo.
    let mut lists = Lists {
        exif: None,
        gps: None,
        interop: None,
        thumbnail: None,
    };
    let mut result = list(
        &block,
        "image",
        block.number(&[p, q, r, s]),
        &mut lists,
        output,
    );
    for (group, next) in [
        ("exif", (|lists| lists.exif) as fn(&Lists) -> Option<u64>),
        ("gps", |lists| lists.gps),
        ("interop", |lists| lists.interop),
        ("thumbnail", |lists| lists.thumbnail),
    ] {
        if result == Err(Fault::TooMuch) {
            break;
        }
        if let Some(at) = next(&lists) {
            result = result.and(list(&block, group, at, &mut lists, output));
        }
    }
    result
}

/// Onde está cada uma das outras listas, a partir do que as já lidas dizem.
struct Lists {
    exif: Option<u64>,
    gps: Option<u64>,
    interop: Option<u64>,
    thumbnail: Option<u64>,
}

fn list(
    block: &Block<'_, impl ReadAt>,
    group: &'static str,
    at: u64,
    lists: &mut Lists,
    output: &mut Output<'_, impl Sink>,
) -> Result<(), Fault> {
    let count = block.number(&bytes::<2>(block, at)?);
    let from = at + 2;
    // Se a lista está cortada, leem-se os campos que ainda lá estão.
    let there = count.min(block.length.saturating_sub(from) / 12);
    output.spend(there * 12)?;
    let mut entries = vec![0; usize::try_from(there * 12).map_err(|_| Fault::TooMuch)?];
    fill(block, from, &mut entries)?;
    let mut result = if there == count {
        Ok(())
    } else {
        Err(Fault::Broken)
    };
    for entry in entries.as_chunks::<12>().0 {
        let [t0, t1, k0, k1, n0, n1, n2, n3, value @ ..] = entry;
        let tag = u16::try_from(block.number(&[*t0, *t1])).unwrap_or_default();
        let kind = block.number(&[*k0, *k1]);
        let count = block.number(&[*n0, *n1, *n2, *n3]);
        let read = field(block, group, tag, kind, count, value, output);
        let pointer = match read {
            Ok(pointer) => pointer,
            Err(Fault::TooMuch) => return Err(Fault::TooMuch),
            Err(fault) => {
                result = result.and(Err(fault));
                output.tag(group, tag, Value::Null, true)?;
                continue;
            }
        };
        let slot = match (group, tag) {
            ("image", 0x8769) => &mut lists.exif,
            ("image", 0x8825) => &mut lists.gps,
            ("exif", 0xa005) => &mut lists.interop,
            _ => continue,
        };
        *slot = slot.or(pointer);
    }
    if group == "image" && there == count {
        // Alguns programas não escrevem que não há outra.
        let next = bytes::<4>(block, from + there * 12);
        lists.thumbnail = next.ok().map(|next| block.number(&next));
        // Há quem deixe aqui lixo: só conta se for um sítio do bloco.
        lists.thumbnail = lists
            .thumbnail
            .filter(|next| (1..block.length).contains(next));
    }
    result
}

/// Escreve um campo. Se for um só número, devolve-o também: pode ser onde está outra lista.
fn field(
    block: &Block<'_, impl ReadAt>,
    group: &str,
    tag: u16,
    kind: u64,
    count: u64,
    value: &[u8; 4],
    output: &mut Output<'_, impl Sink>,
) -> Result<Option<u64>, Fault> {
    let unit: u8 = match kind {
        1 | 2 | 6 | 7 | UTF8 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return Err(Fault::Broken),
    };
    // Cabe sempre: 32 bits vezes 8.
    let whole = count * u64::from(unit);
    let size = whole.min(MAX_VALUE);
    output.spend(size)?;
    let mut buffer = Vec::new();
    let data = match value.get(..usize::try_from(whole).unwrap_or(usize::MAX)) {
        Some(data) => data,
        None => {
            let at = block.number(value);
            // Tem de lá estar todo, mesmo que não saia todo.
            if at.checked_add(whole).is_none_or(|end| end > block.length) {
                return Err(Fault::Broken);
            }
            buffer.resize(usize::try_from(size).unwrap_or_default(), 0);
            fill(block, at, &mut buffer)?;
            &buffer[..]
        }
    };
    let truncated = size < whole;
    let text = |text: String| Value::Text(Cow::Owned(text.into_bytes()));
    let (value, single) = match kind {
        2 | UTF8 => {
            let end = data.iter().rposition(|byte| *byte != 0);
            let shown = data.get(..end.map_or(0, |end| end + 1)).unwrap_or_default();
            (Value::Text(Cow::Borrowed(shown)), None)
        }
        // Os textos do Windows, que são UTF-16 em bytes soltos.
        1 if (0x9c9b..=0x9c9f).contains(&tag) => {
            let units = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit));
            let units = units.take_while(|unit| *unit != 0);
            let shown = char::decode_utf16(units);
            let shown = shown.map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER));
            (text(shown.collect()), None)
        }
        // Um comentário diz primeiro em que letras está.
        1 | 7 if tag == 0x9286 && data.starts_with(b"ASCII\0\0\0") => {
            let comment = data.get(8..).unwrap_or_default();
            (Value::Text(Cow::Borrowed(comment)), None)
        }
        7 => (Value::Blob(data), None),
        1 if count != 1 => (Value::Blob(data), None),
        _ if count == 1 => {
            let raw = block.number(data);
            match kind {
                5 | 10 | 11 | 12 => (one(block, kind, data), None),
                6 | 8 | 9 => (Value::Int(signed(raw, unit)), None),
                _ => (
                    Value::Int(i64::try_from(raw).unwrap_or_default()),
                    Some(raw),
                ),
            }
        }
        _ => {
            let mut all = String::new();
            for part in data.chunks_exact(unit.into()) {
                let space = if all.is_empty() { "" } else { " " };
                let raw = block.number(part);
                let _ = match one(block, kind, part) {
                    Value::Text(part) => write!(all, "{space}{}", String::from_utf8_lossy(&part)),
                    Value::Real(part) => write!(all, "{space}{part}"),
                    _ if matches!(kind, 6 | 8 | 9) => write!(all, "{space}{}", signed(raw, unit)),
                    _ => write!(all, "{space}{raw}"),
                };
            }
            (text(all), None)
        }
    };
    output.tag(group, tag, value, truncated)?;
    Ok(single)
}

/// Uma fração, tal como está, ou um número com vírgula. `Null` para os outros.
fn one(block: &Block<'_, impl ReadAt>, kind: u64, data: &[u8]) -> Value<'static> {
    let raw = block.number(data);
    match (kind, data.split_at_checked(4)) {
        (5 | 10, Some((above, below))) => {
            let (above, below) = (block.number(above), block.number(below));
            let shown = if kind == 5 {
                format!("{above}/{below}")
            } else {
                format!("{}/{}", signed(above, 4), signed(below, 4))
            };
            Value::Text(Cow::Owned(shown.into_bytes()))
        }
        (11, _) => Value::Real(f32::from_bits(u32::try_from(raw).unwrap_or_default()).into()),
        (12, _) => Value::Real(f64::from_bits(raw)),
        _ => Value::Null,
    }
}

/// `raw` tem `unit` bytes, em complemento para dois.
fn signed(raw: u64, unit: u8) -> i64 {
    let shift = 64 - 8 * u32::from(unit);
    (raw << shift).cast_signed() >> shift
}
