//! O que é texto: XML, JSON, ou só texto. Vem no fim, depois de tudo o que tem uma assinatura.

use crate::{
    Found,
    file::{File, Miss, find},
};

pub(crate) fn read(file: &File) -> Result<Option<Found>, Miss> {
    let head = file.head();
    if let Some(format) = xml(head) {
        let mut found = Found::of(format);
        // Para isto só se lê o princípio.
        found.partial = !file.whole();
        return Ok(Some(found));
    }
    if !is_text(head, true, file.whole()) {
        return Ok(None);
    }
    let (start, end) = file.end()?;
    // As duas partes têm um número par de bytes, se o ficheiro o tiver.
    let wide = utf16(head).is_some();
    if wide && !file.size().is_multiple_of(2) {
        return Ok(None);
    }
    let valid = match utf16(head) {
        Some(order) if start > 0 => is_utf16(end, order, false, true),
        _ => is_text(end, start == 0, true),
    };
    if !valid {
        return Ok(None);
    }
    let (data, whole) = if start == 0 {
        (end, true)
    } else {
        (head, false)
    };
    let json = !wide && json(data, whole);
    let mut found = Found::of(if json { "JSON" } else { "TEXT" });
    // Está certo nas duas pontas, mas o meio não se leu.
    found.partial = !whole;
    Ok(Some(found))
}

type Order = fn([u8; 2]) -> u16;

/// A ordem dos bytes de um UTF-16 com marca (RFC 2781, 3.2). Sem ela não se adivinha.
fn utf16(data: &[u8]) -> Option<Order> {
    match data.first_chunk::<4>()? {
        [0xff, 0xfe, ..] => Some(u16::from_le_bytes),
        [0xfe, 0xff, ..] => Some(u16::from_be_bytes),
        _ => None,
    }
}

/// `first` e `last`: se é o princípio e o fim do ficheiro. Se não for, pode estar cortado a meio de uma letra.
fn is_text(data: &[u8], first: bool, last: bool) -> bool {
    if let Some(order) = utf16(data).filter(|_| first) {
        return is_utf16(data, order, first, last);
    }
    // RFC 3629, 3: uma letra tem no máximo três bytes depois do primeiro.
    let cut = data.iter().take(3).take_while(|byte| *byte & 0xc0 == 0x80);
    let start = if first { 0 } else { cut.count() };
    let data = data.get(start..).unwrap_or_default();
    let valid = match std::str::from_utf8(data) {
        Ok(_) => true,
        Err(error) => !last && error.error_len().is_none(),
    };
    valid && data.iter().all(|byte| allowed((*byte).into()))
}

fn is_utf16(data: &[u8], order: Order, first: bool, last: bool) -> bool {
    let (pairs, odd) = data.as_chunks::<2>();
    let mut letters = char::decode_utf16(pairs.iter().map(|pair| order(*pair))).peekable();
    if !first {
        // A segunda metade de uma letra cortada.
        letters.next_if(Result::is_err);
    }
    while let Some(letter) = letters.next() {
        let valid = match letter {
            Ok(letter) => allowed(letter.into()),
            Err(_) => !last && letters.peek().is_none(),
        };
        if !valid {
            return false;
        }
    }
    odd.is_empty()
}

/// Um texto não tem outros carateres de controlo além destes: tabulação, mudanças de linha e de página, e o
/// das cores de um terminal.
fn allowed(letter: u32) -> bool {
    letter >= 0x20 && letter != 0x7f || matches!(letter, 9 | 10 | 12 | 13 | 0x1b)
}

/// XML 1.0, 2.8. Sem a declaração é só texto, a não ser que seja uma lista de propriedades da Apple.
fn xml(head: &[u8]) -> Option<&'static str> {
    let narrow: Vec<u8>;
    let data = match utf16(head) {
        // Para isto só interessam as letras do ASCII, e o princípio.
        Some(order) => {
            let pairs = head.as_chunks::<2>().0.iter().take(4096);
            let letters = pairs.map(|pair| u8::try_from(order(*pair)).unwrap_or(b'?'));
            narrow = letters.skip(1).collect();
            &narrow[..]
        }
        None => head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head),
    };
    let declared = data.strip_prefix(b"<?xml").is_some_and(|rest| {
        let version = rest.trim_ascii_start();
        version.len() < rest.len() && version.starts_with(b"version")
    });
    if is_plist(data) {
        Some("PLIST")
    } else {
        declared.then_some("XML")
    }
}

/// Se o tipo do documento, ou o primeiro elemento, é `plist`.
fn is_plist(data: &[u8]) -> bool {
    let mut rest = data;
    loop {
        rest = rest.trim_ascii_start();
        let end = if rest.starts_with(b"<?") {
            find(rest, 2, b"?>").map(|at| at + 2)
        } else if rest.starts_with(b"<!--") {
            find(rest, 4, b"-->").map(|at| at + 3)
        } else {
            break;
        };
        let Some(after) = end.and_then(|end| rest.get(end..)) else {
            return false;
        };
        rest = after;
    }
    let name = match rest.strip_prefix(b"<!DOCTYPE") {
        Some(kind) => kind.trim_ascii_start(),
        None => rest.strip_prefix(b"<").unwrap_or_default(),
    };
    let after = name.strip_prefix(b"plist").and_then(<[u8]>::first);
    after.is_some_and(|byte| b" \t\r\n/>".contains(byte))
}

/// O que se espera a seguir.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Value,
    ValueOrEnd,
    Key,
    KeyOrEnd,
    Colon,
    CommaOrEnd,
}

/// JSON (RFC 8259): objetos ou listas, um só ou um por linha. Um valor solto é texto. Se o ficheiro não couber
/// no que se lê, chega que esteja certo até ao corte.
fn json(data: &[u8], whole: bool) -> bool {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    // Os que estão abertos: nunca são mais do que os bytes que se leram.
    let mut open: Vec<u8> = Vec::new();
    let (mut at, mut next, mut line, mut any) = (0, Next::Value, true, false);
    loop {
        while let Some(space) = data.get(at).filter(|byte| b" \t\r\n".contains(byte)) {
            line |= *space == b'\n';
            at += 1;
        }
        let Some(byte) = data.get(at) else {
            return any && (open.is_empty() || !whole);
        };
        if open.is_empty() && !(line && b"{[".contains(byte)) {
            return false;
        }
        any = true;
        at += 1;
        next = match (byte, next) {
            (b'{', Next::Value | Next::ValueOrEnd) => {
                open.push(b'}');
                Next::KeyOrEnd
            }
            (b'[', Next::Value | Next::ValueOrEnd) => {
                open.push(b']');
                Next::ValueOrEnd
            }
            (b'}', Next::KeyOrEnd | Next::CommaOrEnd)
            | (b']', Next::ValueOrEnd | Next::CommaOrEnd) => {
                if open.pop() != Some(*byte) {
                    return false;
                }
                line = false;
                if open.is_empty() {
                    Next::Value
                } else {
                    Next::CommaOrEnd
                }
            }
            (b',', Next::CommaOrEnd) if open.last() == Some(&b'}') => Next::Key,
            (b',', Next::CommaOrEnd) => Next::Value,
            (b':', Next::Colon) => Next::Value,
            (b'"', Next::Key | Next::KeyOrEnd | Next::Value | Next::ValueOrEnd) => {
                match string(data, at) {
                    Some(Some(end)) => at = end,
                    Some(None) => return !whole,
                    None => return false,
                }
                if matches!(next, Next::Key | Next::KeyOrEnd) {
                    Next::Colon
                } else {
                    Next::CommaOrEnd
                }
            }
            (_, Next::Value | Next::ValueOrEnd) => {
                let word = data.get(at - 1..).unwrap_or_default();
                let part = |byte: &u8| byte.is_ascii_alphanumeric() || b"+-.".contains(byte);
                let end = word.iter().position(|byte| !part(byte));
                let Some(end) = end else {
                    return !whole;
                };
                let word = word.get(..end).unwrap_or_default();
                if !matches!(word, b"true" | b"false" | b"null") && !is_number(word) {
                    return false;
                }
                at += end - 1;
                Next::CommaOrEnd
            }
            _ => return false,
        };
    }
}

/// Onde acaba o texto que começa em `at`. `Some(None)` se o que se lê acabar antes.
fn string(data: &[u8], mut at: usize) -> Option<Option<usize>> {
    loop {
        let Some(byte) = data.get(at) else {
            return Some(None);
        };
        at += 1;
        match byte {
            b'"' => return Some(Some(at)),
            b'\\' => {
                match data.get(at) {
                    Some(b'u') => {
                        let digits = data.get(at + 1..).unwrap_or_default().iter().take(4);
                        if !digits.clone().all(u8::is_ascii_hexdigit) {
                            return None;
                        }
                        at += digits.len();
                    }
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {}
                    Some(_) => return None,
                    None => return Some(None),
                }
                at += 1;
            }
            0..0x20 => return None,
            _ => {}
        }
    }
}

fn is_number(word: &[u8]) -> bool {
    let word = word.strip_prefix(b"-").unwrap_or(word);
    let (whole, rest) = digits(word);
    let mut valid = !whole.is_empty() && (whole.len() == 1 || !whole.starts_with(b"0"));
    let mut rest = rest;
    if let Some(fraction) = rest.strip_prefix(b".") {
        let (fraction, after) = digits(fraction);
        valid &= !fraction.is_empty();
        rest = after;
    }
    if let [b'e' | b'E', exponent @ ..] = rest {
        let signed = exponent.strip_prefix(b"+");
        let signed = signed.or_else(|| exponent.strip_prefix(b"-"));
        let (exponent, after) = digits(signed.unwrap_or(exponent));
        valid &= !exponent.is_empty();
        rest = after;
    }
    valid && rest.is_empty()
}

fn digits(data: &[u8]) -> (&[u8], &[u8]) {
    let end = data.iter().position(|byte| !byte.is_ascii_digit());
    data.split_at_checked(end.unwrap_or(data.len()))
        .unwrap_or_default()
}
