//! Os filtros de um fluxo (7.4). Um que seja de imagens não dá texto nenhum.

use super::object::{Dict, Object, from_hex};
use crate::{
    inflate::Inflate,
    out::{Out, Stop},
};

/// O que se descomprime de um só fluxo. O conteúdo de uma página tem uns KiB. É um pouco menos de 8 MiB para que o
/// que ainda sai do último bocado caiba, em vez de se pedir o dobro da memória.
pub const MAX_STREAM: usize = (8 << 20) - (64 << 10);

/// Começar a descomprimir também é trabalho, mesmo que não haja nada.
const OPENING: usize = 1 << 10;

/// Aplica um filtro. O que saiu antes de se deixar de perceber serve na mesma, e fica dito.
pub fn decode(
    name: &[u8],
    options: Option<&Dict>,
    data: &[u8],
    out: &mut Out<'_>,
) -> Result<Vec<u8>, Stop> {
    // Percorre-se tudo, mesmo que não saia nada. E pode ocupar muito: pergunta-se antes se cabe.
    out.work(data.len())?;
    let mut to = Vec::new();
    let result = match name {
        b"FlateDecode" | b"Fl" => flate(data, &mut to, out),
        b"LZWDecode" | b"LZW" => {
            let early = options.map(|options| options.get("EarlyChange"));
            lzw(data, early != Some(&Object::Int(0)), &mut to, out)
        }
        b"ASCIIHexDecode" | b"AHx" => {
            let end = data.iter().position(|byte| *byte == b'>');
            to = from_hex(data.get(..end.unwrap_or(data.len())).unwrap_or_default());
            out.work(to.len())
        }
        b"ASCII85Decode" | b"A85" => {
            to = ascii85(data);
            out.work(to.len())
        }
        b"RunLengthDecode" | b"RL" => run_length(data, &mut to, out),
        _ => Err(Stop::Broken),
    };
    match result {
        Err(Stop::Broken) if !to.is_empty() => out.damaged = true,
        result => result?,
    }
    if to.len() > MAX_STREAM {
        to.truncate(MAX_STREAM);
        out.cut = true;
    }
    match options {
        Some(options) if matches!(name, b"FlateDecode" | b"Fl" | b"LZWDecode" | b"LZW") => {
            predict(to, options, out)
        }
        _ => Ok(to),
    }
}

fn flate(data: &[u8], to: &mut Vec<u8>, out: &mut Out<'_>) -> Result<(), Stop> {
    // RFC 1950, 2.2: dois bytes que dizem o método, e cuja soma é múltipla de 31.
    let header = matches!(data, [first, second, ..]
        if first & 15 == 8 && (u16::from(*first) << 8 | u16::from(*second)) % 31 == 0);
    let mut rest = data.get(if header { 2 } else { 0 }..).unwrap_or_default();
    out.work(OPENING)?;
    let mut inflate = Inflate::default();
    while to.len() <= MAX_STREAM {
        let (used, done) = inflate.step(rest, false, to, out)?;
        rest = rest.get(used..).unwrap_or_default();
        if done {
            return Ok(());
        }
    }
    Ok(())
}

/// O LZW do PDF (7.4.4.3): códigos de 9 a 12 bits, com o mais alto primeiro.
fn lzw(data: &[u8], early: bool, to: &mut Vec<u8>, out: &mut Out<'_>) -> Result<(), Stop> {
    // Cada entrada é um pedaço do que já saiu: onde começa, e quantos bytes tem.
    let mut table: Vec<(usize, usize)> = Vec::new();
    let (mut bits, mut count, mut width) = (0_u32, 0, 9);
    let mut last: Option<(usize, usize)> = None;
    for byte in data {
        bits = bits << 8 | u32::from(*byte);
        count += 8;
        if count < width {
            continue;
        }
        count -= width;
        let code = (bits >> count & ((1 << width) - 1)) as usize;
        let start = to.len();
        match code {
            256 => {
                table.clear();
                (width, last) = (9, None);
                continue;
            }
            257 => return Ok(()),
            0..=255 => to.push(code as u8),
            _ => {
                // O primeiro ainda por escrever é o anterior com mais um byte, que é o que vem logo a seguir a ele.
                let (from, length) = match table.get(code - 258) {
                    Some(found) => *found,
                    None if code - 258 == table.len() => last
                        .map(|(from, length)| (from, length + 1))
                        .ok_or(Stop::Broken)?,
                    None => return Err(Stop::Broken),
                };
                for index in from..from + length {
                    let byte = *to.get(index).ok_or(Stop::Broken)?;
                    to.push(byte);
                }
            }
        }
        out.work(to.len() - start)?;
        if let Some((from, length)) = last
            && table.len() < 4096 - 258
        {
            table.push((from, length + 1));
        }
        last = Some((start, to.len() - start));
        width = match table.len() + 258 + usize::from(early) {
            ..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
        if to.len() > MAX_STREAM {
            return Ok(());
        }
    }
    Ok(())
}

fn ascii85(data: &[u8]) -> Vec<u8> {
    let (mut to, mut group) = (
        // De uma vez, com o que pode sair: a crescer, ocupava o dobro.
        Vec::with_capacity(data.len().saturating_mul(4).min(MAX_STREAM + 8)),
        Vec::new(),
    );
    let mut write = |group: &mut Vec<u8>| {
        let given = group.len();
        group.resize(5, 84);
        let value = group.iter().fold(0_u32, |value, digit| {
            value.wrapping_mul(85).wrapping_add((*digit).into())
        });
        to.extend(
            value
                .to_be_bytes()
                .into_iter()
                .take(given.saturating_sub(1)),
        );
        group.clear();
    };
    let mut size = 0;
    for byte in data {
        // Um `z` são quatro bytes. O que passa do que se guarda nem se faz.
        if size > MAX_STREAM {
            break;
        }
        size += if *byte == b'z' { 4 } else { 1 };
        match byte {
            b'~' => break,
            b'z' if group.is_empty() => write(&mut vec![0; 5]),
            b'!'..=b'u' => {
                group.push(byte - b'!');
                if group.len() == 5 {
                    write(&mut group);
                }
            }
            _ => {}
        }
    }
    write(&mut group);
    to
}

fn run_length(mut data: &[u8], to: &mut Vec<u8>, out: &mut Out<'_>) -> Result<(), Stop> {
    while let Some((length, rest)) = data.split_first() {
        let length = usize::from(*length);
        let start = to.len();
        data = match length {
            0..=127 => {
                let (copied, rest) = rest.split_at_checked(length + 1).ok_or(Stop::Broken)?;
                to.extend_from_slice(copied);
                rest
            }
            128 => return Ok(()),
            _ => {
                let (byte, rest) = rest.split_first().ok_or(Stop::Broken)?;
                to.resize(start + 257 - length, *byte);
                rest
            }
        };
        out.work(to.len() - start)?;
        if to.len() > MAX_STREAM {
            return Ok(());
        }
    }
    Ok(())
}

/// Desfaz a previsão (7.4.4.4), que as tabelas de objetos quase sempre têm.
fn predict(data: Vec<u8>, options: &Dict, out: &mut Out<'_>) -> Result<Vec<u8>, Stop> {
    let number = |name, usual: usize| match options.get(name) {
        Object::Null => Ok(usual),
        value => value.whole().ok_or(Stop::Broken),
    };
    let predictor = number("Predictor", 1)?;
    if predictor < 2 {
        return Ok(data);
    }
    let (colors, bits) = (number("Colors", 1)?, number("BitsPerComponent", 8)?);
    let columns = number("Columns", 1)?;
    if !(1..=32).contains(&colors) || !(1..=16).contains(&bits) || !(1..=1 << 20).contains(&columns)
    {
        return Err(Stop::Broken);
    }
    out.work(data.len())?;
    let step = (colors * bits).div_ceil(8);
    // Uma linha maior do que o que há é o que há.
    let width = (colors * bits * columns).div_ceil(8);
    let width = width.min(data.len()).max(1);
    if predictor == 2 {
        // TIFF: só com um byte por cor, que é o que se usa fora das imagens.
        if bits != 8 {
            return Err(Stop::Broken);
        }
        let mut data = data;
        for row in data.chunks_mut(width) {
            for at in step..row.len() {
                let left = row.get(at - step).copied().unwrap_or(0);
                if let Some(byte) = row.get_mut(at) {
                    *byte = byte.wrapping_add(left);
                }
            }
        }
        return Ok(data);
    }
    let mut to: Vec<u8> = Vec::with_capacity(data.len());
    let mut above = vec![0; width];
    for row in data.chunks(width + 1) {
        let Some((kind, row)) = row.split_first() else {
            break;
        };
        let start = to.len();
        for (at, (byte, up)) in row.iter().zip(&above).enumerate() {
            let before = |from: &[u8], base: usize| {
                at.checked_sub(step)
                    .and_then(|at| from.get(base + at))
                    .copied()
            };
            let (left, corner) = (before(&to, start), before(&above, 0));
            let (left, corner) = (left.unwrap_or(0), corner.unwrap_or(0));
            let guess = match kind {
                1 => left,
                2 => *up,
                3 => ((u16::from(left) + u16::from(*up)) / 2) as u8,
                4 => paeth(left, *up, corner),
                _ => 0,
            };
            to.push(byte.wrapping_add(guess));
        }
        let new = to.get(start..).unwrap_or_default();
        above.clear();
        above.extend_from_slice(new);
        above.resize(width, 0);
    }
    Ok(to)
}

/// A especificação do PNG, 9.4.
fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let guess = i16::from(left) + i16::from(up) - i16::from(corner);
    let away = |byte: u8| (guess - i16::from(byte)).abs();
    if away(left) <= away(up) && away(left) <= away(corner) {
        left
    } else if away(up) <= away(corner) {
        up
    } else {
        corner
    }
}
