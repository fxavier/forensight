//! XML qualquer: um elemento, um atributo ou um texto por linha.
//!
//! O caminho de um elemento é o nome com a posição entre os irmãos, sejam quais forem os nomes deles, a
//! partir de 1: `smses[1]/sms[17]/@body`. Não segue declarações próprias (`<!ENTITY`) nem ficheiros de fora.

use std::borrow::Cow;

use parser_sqlite::{Sink, Value, Warn};

use crate::{
    analyze::{MAX_DEPTH, Rows, Stopped, enter},
    xml::{Reader, unescape},
};

/// Um elemento por fechar.
struct Open<'a> {
    name: &'a [u8],
    /// O tamanho do caminho até ele.
    path: usize,
    children: usize,
}

/// O texto em UTF-8, e se se percebeu a codificação. As antigas do Windows ainda aparecem, e sem isto um
/// nome com acentos ficava sem eles.
pub(crate) fn decode(data: &[u8]) -> (Cow<'_, [u8]>, bool) {
    let name = encoding(data);
    match name.as_deref() {
        Some("iso-8859-1" | "latin1" | "windows-1252" | "cp1252") => {
            let text: String = data.iter().map(|byte| windows(*byte)).collect();
            (Cow::Owned(text.into_bytes()), true)
        }
        None | Some("utf-8" | "utf8") => (Cow::Borrowed(data), std::str::from_utf8(data).is_ok()),
        // Quase todas as outras escrevem estas letras da mesma maneira.
        Some(_) => (Cow::Borrowed(data), data.is_ascii()),
    }
}

/// A codificação que a primeira linha declara, em minúsculas.
fn encoding(data: &[u8]) -> Option<String> {
    let line = data.get(..data.len().min(200))?.strip_prefix(b"<?xml")?;
    let line = String::from_utf8_lossy(line).to_ascii_lowercase();
    let (_, value) = line.split_once("?>")?.0.split_once("encoding")?;
    let value = value.trim_start().strip_prefix('=')?.trim_start();
    let name = value.split(['\'', '"']).nth(1)?;
    Some(name.to_owned())
}

/// Um byte de Windows-1252, que tem as letras todas do ISO-8859-1.
fn windows(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    let high = usize::from(byte).checked_sub(0x80);
    high.and_then(|index| HIGH.get(index).copied())
        .unwrap_or(char::from(byte))
}

/// Lê até ao fim, ou até ao primeiro sítio que não se percebe, e devolve onde é.
pub(crate) fn read(rows: &mut Rows<'_, impl Sink>, data: &[u8]) -> Result<Option<usize>, Stopped> {
    let mut reader = Reader {
        data,
        at: if data.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        },
    };
    let mut open = Vec::new();
    let done = document(rows, &mut reader, &mut open)?;
    Ok(done.is_none().then_some(reader.at))
}

/// `None` se não se percebe. `Err` se o trabalho acabou, que já ficou dito.
fn document<'a>(
    rows: &mut Rows<'_, impl Sink>,
    reader: &mut Reader<'a>,
    open: &mut Vec<Open<'a>>,
) -> Result<Option<()>, Stopped> {
    let mut path = String::new();
    let mut done = false;
    loop {
        let rest = reader.rest();
        let length = rest.iter().position(|byte| *byte == b'<');
        let raw = rest.get(..length.unwrap_or(rest.len())).unwrap_or_default();
        if !raw.trim_ascii().is_empty() {
            // Fora de tudo não há texto.
            let Some(last) = open.last() else {
                return Ok(None);
            };
            path.truncate(last.path);
            let mut text = Cow::Borrowed(&[][..]);
            // Sem `strict`, serve sempre.
            let _ = unescape(raw, &mut text, false);
            rows.row(&path, "text", Value::Text(text))?;
        }
        reader.at += raw.len();
        let rest = reader.rest();
        if rest.is_empty() {
            return Ok((done && open.is_empty()).then_some(()));
        }
        let start = reader.at;
        let skipped = if rest.starts_with(b"<!--") {
            reader.until(b"-->")
        } else if rest.starts_with(b"<?") {
            reader.until(b"?>")
        } else if rest.starts_with(b"<![CDATA[") {
            reader.at += 9;
            let Some((text, last)) = reader.until(b"]]>").zip(open.last()) else {
                reader.at = start;
                return Ok(None);
            };
            path.truncate(last.path);
            rows.row(&path, "text", Value::Text(Cow::Borrowed(text)))?;
            continue;
        } else if rest.starts_with(b"<!") {
            // Com declarações próprias, o que se lesse a seguir podia não ser o que o ficheiro diz.
            reader.until(b">").filter(|inside| !inside.contains(&b'['))
        } else if rest.starts_with(b"</") {
            let closing = reader.until(b">").and_then(|inside| inside.get(2..));
            let closing = closing.map(<[u8]>::trim_ascii_end);
            if closing.is_none() || open.pop_if(|last| Some(last.name) == closing).is_none() {
                reader.at = start;
                return Ok(None);
            }
            continue;
        } else {
            if done && open.is_empty() {
                return Ok(None);
            }
            done = true;
            if element(rows, reader, open, &mut path)?.is_none() {
                return Ok(None);
            }
            continue;
        };
        if skipped.is_none() {
            reader.at = start;
            return Ok(None);
        }
    }
}

/// Uma etiqueta que abre, com os seus atributos.
fn element<'a>(
    rows: &mut Rows<'_, impl Sink>,
    reader: &mut Reader<'a>,
    open: &mut Vec<Open<'a>>,
    path: &mut String,
) -> Result<Option<()>, Stopped> {
    reader.at += 1;
    let Some(name) = name(reader) else {
        return Ok(None);
    };
    let position = open.last_mut().map_or(1, |last| {
        path.truncate(last.path);
        last.children += 1;
        last.children
    });
    enter(
        path,
        &format!("{}[{position}]", String::from_utf8_lossy(name)),
    );
    let own = path.len();
    rows.row(path, "element", Value::Null)?;
    loop {
        let blank = blank(reader);
        match reader.rest() {
            [b'>', ..] => {
                reader.at += 1;
                if open.len() >= MAX_DEPTH {
                    return Err(rows.warn(Warn::TooDeep, reader.at as u64));
                }
                open.push(Open {
                    name,
                    path: own,
                    children: 0,
                });
                return Ok(Some(()));
            }
            [b'/', b'>', ..] => {
                reader.at += 2;
                return Ok(Some(()));
            }
            _ if !blank => return Ok(None),
            _ => {}
        }
        let Some((name, raw)) = attribute(reader) else {
            return Ok(None);
        };
        let mut value = Cow::Borrowed(&[][..]);
        let _ = unescape(raw, &mut value, false);
        enter(path, &format!("@{}", String::from_utf8_lossy(name)));
        rows.row(path, "attribute", Value::Text(value))?;
        path.truncate(own);
    }
}

/// Os atributos de uma etiqueta que já se tem inteira, a partir do nome dela. Acaba no primeiro que não se perceber.
pub fn attributes(inside: &[u8]) -> impl Iterator<Item = (&[u8], Cow<'_, [u8]>)> {
    let mut reader = Reader {
        data: inside,
        at: 0,
    };
    std::iter::from_fn(move || {
        blank(&mut reader);
        let (name, raw) = attribute(&mut reader)?;
        let mut value = Cow::Borrowed(&[][..]);
        let _ = unescape(raw, &mut value, false);
        Some((name, value))
    })
}

/// Salta os espaços, e diz se havia algum.
fn blank(reader: &mut Reader<'_>) -> bool {
    let count = reader.rest().iter();
    let count = count.take_while(|byte| byte.is_ascii_whitespace()).count();
    reader.at += count;
    count > 0
}

fn name<'a>(reader: &mut Reader<'a>) -> Option<&'a [u8]> {
    let rest = reader.rest();
    let end = |byte: &u8| byte.is_ascii_whitespace() || b"<>/='\"&".contains(byte);
    let name = rest.get(..rest.iter().position(end)?)?;
    reader.at += name.len();
    (!name.is_empty()).then_some(name)
}

/// Um nome e o que está entre as suas aspas, que podem ter um `>` dentro.
fn attribute<'a>(reader: &mut Reader<'a>) -> Option<(&'a [u8], &'a [u8])> {
    let name = name(reader)?;
    blank(reader);
    reader.at += reader.rest().strip_prefix(b"=").map(|_| 1)?;
    blank(reader);
    let quote = *reader.rest().first().filter(|byte| b"'\"".contains(byte))?;
    reader.at += 1;
    Some((name, reader.until(&[quote])?))
}
