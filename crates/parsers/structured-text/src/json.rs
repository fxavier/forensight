//! JSON (RFC 8259), um valor por ficheiro.

use std::borrow::Cow;

use parser_sqlite::{Sink, Value, Warn};

use crate::analyze::{BOOLEAN, MAX_DEPTH, Rows, Stopped, enter};

/// Uma lista ou um objeto por fechar.
struct Open {
    /// O tamanho do caminho até ele.
    path: usize,
    /// Quantos valores já tem. Numa lista, é o nome do seguinte.
    items: usize,
    is_object: bool,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a [u8] {
        self.data.get(self.at..).unwrap_or_default()
    }

    /// O carácter seguinte, sem os espaços antes dele.
    fn peek(&mut self) -> Option<u8> {
        let blank = |byte: &&u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\n');
        self.at += self.rest().iter().take_while(blank).count();
        self.rest().first().copied()
    }

    fn take(&mut self, wanted: u8) -> Option<()> {
        (self.peek()? == wanted).then(|| self.at += 1)
    }

    fn word(&mut self, word: &[u8]) -> Option<()> {
        self.rest().starts_with(word).then(|| self.at += word.len())
    }

    /// Um texto, a partir das aspas.
    fn text(&mut self) -> Option<Cow<'a, [u8]>> {
        self.take(b'"')?;
        let mut text = Cow::Borrowed(&[][..]);
        loop {
            let rest = self.rest();
            let special = |byte: &u8| matches!(byte, b'"' | b'\\' | 0..=0x1f);
            let length = rest.iter().position(special)?;
            let plain = rest.get(..length)?;
            if text.is_empty() {
                text = Cow::Borrowed(plain);
            } else {
                text.to_mut().extend_from_slice(plain);
            }
            self.at += length;
            match rest.get(length)? {
                b'"' => {
                    self.at += 1;
                    return Some(text);
                }
                b'\\' => {
                    let character = self.escape()?;
                    let text = text.to_mut();
                    text.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
                }
                _ => return None,
            }
        }
    }

    fn escape(&mut self) -> Option<char> {
        let character = match self.rest().get(1)? {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.unit()?;
                self.at += 6;
                // Um carácter pode vir em duas metades. Uma sem a outra não é nenhum.
                let second = self.unit().filter(|_| (0xd800..0xdc00).contains(&first));
                let second = second.filter(|unit| (0xdc00..0xe000).contains(unit));
                self.at += second.map_or(0, |_| 6);
                let code = second.map_or(first, |second| {
                    0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                });
                return Some(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            _ => return None,
        };
        self.at += 2;
        Some(character)
    }

    /// O `\uXXXX` que está aqui.
    fn unit(&self) -> Option<u32> {
        let digits = self.rest().strip_prefix(b"\\u")?.get(..4)?;
        let digits = digits.iter().map(|digit| char::from(*digit).to_digit(16));
        digits
            .clone()
            .all(|digit| digit.is_some())
            .then(|| digits.flatten().fold(0, |all, digit| all << 4 | digit))
    }

    /// Um inteiro, ou o número tal como está escrito: assim não perde algarismos.
    fn number(&mut self) -> Option<(&'static str, Value<'a>)> {
        let of = |byte: &&u8| matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E');
        let length = self.rest().iter().take_while(of).count();
        let raw = self.rest().get(..length)?;
        let text = std::str::from_utf8(raw).ok()?;
        let digits = text.strip_prefix('-').unwrap_or(text);
        // O `parse` aceita mais do que o JSON, mas não perde nada do que lá está.
        let zeros = |digits: &[u8]| matches!(digits, [b'0', b'0'..=b'9', ..]);
        if !digits.starts_with(|digit: char| digit.is_ascii_digit())
            || zeros(digits.as_bytes())
            || text.parse::<f64>().is_err()
        {
            return None;
        }
        self.at += length;
        Some(match text.parse() {
            Ok(number) if text != "-0" => ("integer", Value::Int(number)),
            _ => ("number", Value::Text(Cow::Borrowed(raw))),
        })
    }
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
    let done = document(rows, &mut reader)?;
    let done = done.filter(|()| reader.peek().is_none());
    Ok(done.is_none().then_some(reader.at))
}

/// `None` se não se percebe. `Err` se o trabalho acabou, que já ficou dito.
fn document(
    rows: &mut Rows<'_, impl Sink>,
    reader: &mut Reader<'_>,
) -> Result<Option<()>, Stopped> {
    let mut path = String::new();
    let mut open: Vec<Open> = Vec::new();
    loop {
        // Aqui vem um valor, ou o fim de uma lista vazia. Num objeto, o nome vem antes dele.
        if let Some(last) = open.last_mut() {
            path.truncate(last.path);
            if last.is_object {
                let Some(name) = reader.text().filter(|_| reader.take(b':').is_some()) else {
                    return Ok(None);
                };
                // Uma barra do nome não é a que separa os nomes.
                let name = String::from_utf8_lossy(&name);
                enter(&mut path, &name.replace('\\', "\\\\").replace('/', "\\/"));
            } else {
                enter(&mut path, &last.items.to_string());
            }
            last.items += 1;
        }
        let first = reader.peek();
        if let Some(b'{' | b'[') = first {
            reader.at += 1;
            let is_object = first == Some(b'{');
            // O número de valores só se sabe no fim, que ainda não chegou.
            rows.row(
                &path,
                if is_object { "object" } else { "array" },
                Value::Null,
            )?;
            if open.len() >= MAX_DEPTH {
                return Err(rows.warn(Warn::TooDeep, reader.at as u64));
            }
            if reader.peek() != Some(if is_object { b'}' } else { b']' }) {
                open.push(Open {
                    path: path.len(),
                    items: 0,
                    is_object,
                });
                continue;
            }
            reader.at += 1;
        } else {
            let found = match first {
                Some(b'"') => reader.text().map(|text| ("string", Value::Text(text))),
                Some(b't') => reader.word(b"true").map(|()| (BOOLEAN, Value::Int(1))),
                Some(b'f') => reader.word(b"false").map(|()| (BOOLEAN, Value::Int(0))),
                Some(b'n') => reader.word(b"null").map(|()| ("null", Value::Null)),
                _ => reader.number(),
            };
            let Some((kind, value)) = found else {
                return Ok(None);
            };
            rows.row(&path, kind, value)?;
        }
        // Depois de um valor: outro, ou o fim de um ou mais dos que o têm dentro.
        loop {
            let Some(last) = open.last() else {
                return Ok(Some(()));
            };
            let end = if last.is_object { b'}' } else { b']' };
            match reader.peek() {
                Some(b',') => {
                    reader.at += 1;
                    break;
                }
                Some(next) if next == end => {
                    reader.at += 1;
                    open.pop();
                }
                _ => return Ok(None),
            }
        }
    }
}
