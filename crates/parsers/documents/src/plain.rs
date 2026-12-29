//! Texto simples: UTF-8, ou UTF-16 com a marca. Sem ela não se adivinha, como na identificação.

use parser_api::ReadAt;

use crate::out::{Out, Place, Stop};

/// O que se lê de cada vez, e o tamanho de um pedaço, mais ou menos.
const CHUNK: usize = 64 << 10;
const PIECE: usize = 16 << 10;

pub(crate) fn read(file: &dyn ReadAt, out: &mut Out<'_>) -> Result<(), Stop> {
    let mut text = Vec::new();
    let mut raw = Vec::new();
    let mut order: Option<fn([u8; 2]) -> u16> = None;
    let (mut at, mut line) = (0, 1);
    while at < file.size() {
        let size = (file.size() - at).min(CHUNK as u64);
        let start = raw.len();
        raw.resize(start + size as usize, 0);
        let new = raw.get_mut(start..).unwrap_or_default();
        file.read_at(at, new).map_err(|_| Stop::Unreadable)?;
        out.work(size as usize)?;
        if at == 0 {
            // RFC 2781, 3.2, e RFC 3629, 6.
            let mark = match &*raw {
                [0xff, 0xfe, ..] => {
                    order = Some(u16::from_le_bytes);
                    2
                }
                [0xfe, 0xff, ..] => {
                    order = Some(u16::from_be_bytes);
                    2
                }
                [0xef, 0xbb, 0xbf, ..] => 3,
                _ => 0,
            };
            raw.drain(..mark);
        }
        at += size;
        let last = at == file.size();
        match order {
            None => text.append(&mut raw),
            Some(order) => wide(&mut raw, order, last, &mut text, out),
        }
        pieces(&mut text, &mut line, last, out)?;
    }
    Ok(())
}

/// Passa a UTF-8 o que já está inteiro.
fn wide(
    raw: &mut Vec<u8>,
    order: fn([u8; 2]) -> u16,
    last: bool,
    text: &mut Vec<u8>,
    out: &mut Out<'_>,
) {
    let mut units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|two| order(*two))
        .collect();
    // A primeira metade de uma letra espera pela outra.
    if !last
        && units
            .last()
            .is_some_and(|unit| (0xd800..0xdc00).contains(unit))
    {
        units.pop();
    }
    raw.drain(..units.len() * 2);
    out.damaged |= last && !raw.is_empty();
    for letter in char::decode_utf16(units) {
        out.damaged |= letter.is_err();
        let letter = letter.unwrap_or(char::REPLACEMENT_CHARACTER);
        text.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
    }
}

/// Entrega `text` em pedaços que acabam no fim de uma linha, se elas não forem enormes.
fn pieces(text: &mut Vec<u8>, line: &mut u32, last: bool, out: &mut Out<'_>) -> Result<(), Stop> {
    let mut rest = &text[..];
    while rest.len() >= PIECE || last && !rest.is_empty() {
        let part = rest.get(..PIECE).unwrap_or(rest);
        let end = if rest.len() <= PIECE && last {
            rest.len()
        } else if let Some(end) = part.iter().rposition(|byte| *byte == b'\n') {
            end + 1
        } else {
            // Sem partir uma letra: as seguintes começam por 10 (RFC 3629, 3).
            let back = part
                .iter()
                .rev()
                .take(4)
                .position(|byte| *byte & 0xc0 != 0x80);
            let back = back.filter(|_| part.last().is_some_and(|byte| *byte >= 0x80));
            part.len() - back.map_or(0, |back| back + 1)
        };
        let Some((piece, after)) = rest.split_at_checked(end) else {
            return Err(Stop::Broken);
        };
        let place = Place {
            kind: "LINE",
            part: Some(*line),
            name: None,
        };
        out.text(&place, piece)?;
        let lines = piece.iter().filter(|byte| **byte == b'\n').count();
        *line = line.saturating_add(u32::try_from(lines).unwrap_or(u32::MAX));
        rest = after;
    }
    let left = rest.len();
    text.drain(..text.len() - left);
    Ok(())
}
