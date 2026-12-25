//! Property lists em XML. Só o que a Apple escreve: sem entidades próprias nem ficheiros externos.

use std::borrow::Cow;

use parser_sqlite::{Sink, Value, Warn};

use crate::analyze::{BOOLEAN, MAX_DEPTH, Rows, Stopped, count, enter, int};

/// Um `dict` ou um `array` por fechar.
struct Open {
    /// O tamanho do caminho até ele.
    path: usize,
    /// Quantos valores já tem. Num `array`, é o nome do seguinte.
    items: usize,
    /// A chave que espera por um valor. Só num `dict`.
    key: Option<String>,
    is_dict: bool,
}

pub(crate) struct Reader<'a> {
    pub data: &'a [u8],
    pub at: usize,
}

enum Tag<'a> {
    Open(&'a [u8]),
    Close(&'a [u8]),
    /// `<nome/>`.
    Empty(&'a [u8]),
}

impl<'a> Reader<'a> {
    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.at..).unwrap_or_default()
    }

    /// Avança até depois de `end` e devolve o que estava antes.
    pub fn until(&mut self, end: &[u8]) -> Option<&'a [u8]> {
        let rest = self.rest();
        let found = rest.windows(end.len()).position(|window| window == end)?;
        self.at += found + end.len();
        rest.get(..found)
    }

    /// A etiqueta seguinte, sem comentários nem declarações. O texto entre etiquetas ignora-se se for
    /// só espaço. `None` no fim, ou se não se perceber: `at` diz onde.
    fn tag(&mut self) -> Option<Tag<'a>> {
        loop {
            let blank = self
                .rest()
                .iter()
                .take_while(|byte| byte.is_ascii_whitespace());
            self.at += blank.count();
            let rest = self.rest();
            if rest.starts_with(b"<!--") {
                self.until(b"-->")?;
            } else if rest.starts_with(b"<?") {
                self.until(b"?>")?;
            } else if rest.starts_with(b"<!") {
                // Um DOCTYPE com declarações próprias não é da Apple.
                let end = rest.iter().position(|byte| matches!(byte, b'>' | b'['))?;
                if rest.get(end) != Some(&b'>') {
                    return None;
                }
                self.at += end + 1;
            } else if rest.first() == Some(&b'<') {
                let start = self.at;
                self.at += 1;
                let Some(inside) = self.until(b">") else {
                    self.at = start;
                    return None;
                };
                let (inside, closed) = match inside.strip_suffix(b"/") {
                    Some(inside) => (inside, true),
                    None => (inside, false),
                };
                let name = inside.split(u8::is_ascii_whitespace).next()?;
                return Some(match name.strip_prefix(b"/") {
                    Some(name) if !closed => Tag::Close(name),
                    None if closed => Tag::Empty(name),
                    None => Tag::Open(name),
                    Some(_) => {
                        self.at = start;
                        return None;
                    }
                });
            } else {
                return None;
            }
        }
    }

    /// O texto até `</name>`.
    fn text(&mut self, name: &[u8]) -> Option<Cow<'a, [u8]>> {
        let start = self.at;
        let mut text = Cow::Borrowed(&[][..]);
        loop {
            let rest = self.rest();
            let length = rest.iter().position(|byte| *byte == b'<')?;
            unescape(rest.get(..length)?, &mut text, true)?;
            self.at += length;
            let rest = self.rest();
            if rest.starts_with(b"<![CDATA[") {
                self.at += 9;
                text.to_mut().extend_from_slice(self.until(b"]]>")?);
            } else if rest.starts_with(b"<!--") {
                self.until(b"-->")?;
            } else if rest.starts_with(b"</") {
                self.at += 2;
                let closing = self.until(b">")?;
                return if closing.trim_ascii_end() == name {
                    Some(text)
                } else {
                    self.at = start;
                    None
                };
            } else {
                return None;
            }
        }
    }
}

/// Junta `raw` a `text`, com as entidades trocadas pelo que valem. `None` numa que não se conhece, se
/// `strict`; senão, fica como está escrita.
pub(crate) fn unescape<'a>(raw: &'a [u8], text: &mut Cow<'a, [u8]>, strict: bool) -> Option<()> {
    if text.is_empty() && !raw.contains(&b'&') {
        *text = Cow::Borrowed(raw);
        return Some(());
    }
    let text = text.to_mut();
    let mut pieces = raw.split(|byte| *byte == b'&');
    text.extend_from_slice(pieces.next()?);
    // A primeira metade de um carácter que alguns programas do Android escrevem como dois.
    let mut half: Option<u32> = None;
    for piece in pieces {
        let Some((code, rest)) = entity(piece) else {
            if strict {
                return None;
            }
            if half.take().is_some() {
                text.extend_from_slice(LOST);
            }
            text.push(b'&');
            text.extend_from_slice(piece);
            continue;
        };
        let code = match (half.take(), code) {
            (Some(high), 0xdc00..=0xdfff) => 0x1_0000 + ((high - 0xd800) << 10) + (code - 0xdc00),
            (Some(_), _) => {
                text.extend_from_slice(LOST);
                code
            }
            (None, _) => code,
        };
        if (0xd800..=0xdbff).contains(&code) && rest.is_empty() {
            half = Some(code);
            continue;
        }
        let character = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        text.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        text.extend_from_slice(rest);
    }
    if half.is_some() {
        text.extend_from_slice(LOST);
    }
    Some(())
}

/// Um carácter que não existe, em UTF-8.
const LOST: &[u8] = "\u{fffd}".as_bytes();

/// O carácter que `piece` diz depois do `&`, e o que vem a seguir.
fn entity(piece: &[u8]) -> Option<(u32, &[u8])> {
    let end = piece.iter().take(12).position(|byte| *byte == b';')?;
    let (name, rest) = piece.split_at_checked(end)?;
    let code = match name {
        b"amp" => '&'.into(),
        b"lt" => '<'.into(),
        b"gt" => '>'.into(),
        b"quot" => '"'.into(),
        b"apos" => '\''.into(),
        _ => {
            let number = std::str::from_utf8(name.strip_prefix(b"#")?).ok()?;
            match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            }
        }
    };
    Some((code, rest.get(1..)?))
}

fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0_u32, 0_u32);
    let mut ended = false;
    for byte in text.iter().filter(|byte| !byte.is_ascii_whitespace()) {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                ended = true;
                continue;
            }
            _ => return None,
        };
        if ended {
            return None;
        }
        bits = (bits << 6) | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push(u8::try_from(bits >> held & 0xff).ok()?);
            bits &= (1 << held) - 1;
        }
    }
    // Seis bits a sobrar são uma letra sem par: falta uma parte.
    (held < 6).then_some(bytes)
}

fn number(text: &[u8]) -> Option<i128> {
    let text = std::str::from_utf8(text).ok()?.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i128::from(u64::from_str_radix(hex, 16).ok()?).into(),
        None => text.parse().ok(),
    }
}

/// Lê a lista toda, ou até ao primeiro sítio que não se percebe, que fica dito num aviso.
pub(crate) fn read(rows: &mut Rows<'_, impl Sink>, data: &[u8]) -> Result<(), Stopped> {
    let mut reader = Reader {
        data: data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data),
        at: 0,
    };
    let done = document(rows, &mut reader)?;
    if done {
        Ok(())
    } else {
        Err(rows.warn(Warn::PlistBroken, reader.at as u64))
    }
}

/// Se chegou ao fim. `Err` se o trabalho acabou, que já ficou dito.
fn document(rows: &mut Rows<'_, impl Sink>, reader: &mut Reader<'_>) -> Result<bool, Stopped> {
    if !matches!(reader.tag(), Some(Tag::Open(b"plist"))) {
        return Ok(false);
    }
    let mut path = String::new();
    let mut open: Vec<Open> = Vec::new();
    let mut done = false;
    loop {
        let start = reader.at;
        let Some(tag) = reader.tag() else {
            return Ok(false);
        };
        let (name, empty) = match tag {
            Tag::Close(b"plist") if open.is_empty() => return Ok(done),
            Tag::Close(name) => {
                let expected = |last: &Open| {
                    let kind: &[u8] = if last.is_dict { b"dict" } else { b"array" };
                    kind == name && last.key.is_none()
                };
                if !open.pop_if(|last| expected(last)).is_some() {
                    reader.at = start;
                    return Ok(false);
                }
                continue;
            }
            Tag::Open(name) => (name, false),
            Tag::Empty(name) => (name, true),
        };
        let mut content = || {
            if empty {
                Some(Cow::Borrowed(&[][..]))
            } else {
                reader.text(name)
            }
        };
        // Onde fica este valor. Só há um fora de tudo.
        match open.last_mut() {
            Some(last) if last.is_dict && last.key.is_none() => {
                let key = (name == b"key").then(&mut content).flatten();
                let Some(key) = key else { return Ok(false) };
                last.key = Some(String::from_utf8_lossy(&key).into_owned());
                continue;
            }
            Some(last) => {
                path.truncate(last.path);
                let name = last.key.take().unwrap_or_else(|| last.items.to_string());
                enter(&mut path, &name);
                last.items += 1;
            }
            None if done => return Ok(false),
            None => done = true,
        }
        let row = match name {
            b"dict" | b"array" => {
                let is_dict = name == b"dict";
                // O número de valores só se sabe no fim, que ainda não chegou.
                let value = if empty { count(0) } else { Value::Null };
                rows.row(&path, if is_dict { "dict" } else { "array" }, value)?;
                if empty {
                    continue;
                }
                if open.len() >= MAX_DEPTH {
                    return Err(rows.warn(Warn::TooDeep, reader.at as u64));
                }
                open.push(Open {
                    path: path.len(),
                    items: 0,
                    key: None,
                    is_dict,
                });
                continue;
            }
            b"true" | b"false" => {
                content().map(|_| (BOOLEAN, Value::Int((name == b"true").into())))
            }
            b"string" => content().map(|text| ("string", Value::Text(text))),
            b"date" => content().map(|text| ("date", Value::Text(text))),
            b"integer" => content().and_then(|text| Some(("integer", int(number(&text)?)))),
            b"real" => content().and_then(|text| {
                let text = std::str::from_utf8(&text).ok()?;
                Some(("real", Value::Real(text.trim().parse().ok()?)))
            }),
            b"data" => {
                let bytes = content().and_then(|text| base64(&text));
                let Some(bytes) = bytes else {
                    reader.at = start;
                    return Ok(false);
                };
                rows.row(&path, "data", Value::Blob(&bytes))?;
                continue;
            }
            _ => None,
        };
        let Some((kind, value)) = row else {
            reader.at = start;
            return Ok(false);
        };
        rows.row(&path, kind, value)?;
    }
}
