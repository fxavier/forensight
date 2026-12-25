//! Onde está o EXIF em cada formato de imagem.

use parser_api::ReadAt;

use crate::{Fault, bytes, fill};

/// Partes de um ficheiro que se percorrem. Uma imagem a sério tem poucas centenas; um PNG enorme, uns
/// milhares.
const MAX_PARTS: usize = 50_000;
/// A lista do que há num HEIF. A de uma fotografia de iPhone tem uns 4 KB.
const MAX_META: u64 = 1 << 20;
/// Uma imagem tem um só EXIF; as que juntam várias, um por cada, e o da principal vem primeiro.
const MAX_ITEMS: usize = 16;

type Found = Result<&'static str, (Option<&'static str>, Fault)>;

/// Acrescenta a `blocks` o princípio e o tamanho de cada bloco de EXIF, e diz o formato.
pub(crate) fn find(image: &impl ReadAt, blocks: &mut Vec<(u64, u64)>) -> Found {
    let mut start = [0; 12];
    let length = usize::try_from(image.size()).map_or(12, |size| size.min(12));
    let head = start.get_mut(..length).unwrap_or_default();
    fill(image, 0, head).map_err(|fault| (None, fault))?;
    let (format, found) = match &start {
        [0xff, 0xd8, ..] => ("JPEG", jpeg(image, blocks)),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => ("PNG", png(image, blocks)),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => {
            ("WEBP", webp(image, blocks))
        }
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => {
            blocks.push((0, image.size()));
            ("TIFF", Ok(()))
        }
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => ("HEIF", heif(image, blocks)),
        _ => return Err((None, Fault::Unknown)),
    };
    found
        .map(|()| format)
        .map_err(|fault| (Some(format), fault))
}

/// Tira o `Exif\0\0` que vem antes do bloco num JPEG, e em alguns WebP.
fn marked(image: &impl ReadAt, start: u64, length: u64) -> Result<Option<(u64, u64)>, Fault> {
    if length < 6 {
        return Ok(None);
    }
    let mark: [u8; 6] = bytes(image, start)?;
    Ok(mark
        .starts_with(b"Exif\0")
        .then_some((start + 6, length - 6)))
}

fn jpeg(image: &impl ReadAt, blocks: &mut Vec<(u64, u64)>) -> Result<(), Fault> {
    let mut at = 2;
    for _ in 0..MAX_PARTS {
        let [mark, kind] = bytes(image, at)?;
        match (mark, kind) {
            // Enchimento.
            (0xff, 0xff) => at += 1,
            // Começa a imagem, ou acabou: depois disto não há mais nada para nós.
            (0xff, 0xda | 0xd9) => return Ok(()),
            (0xff, 0x01 | 0xd0..=0xd7) => at += 2,
            (0xff, _) => {
                let length = u64::from(u16::from_be_bytes(bytes(image, at + 2)?));
                let content = length.checked_sub(2).ok_or(Fault::Broken)?;
                if kind == 0xe1 {
                    blocks.extend(marked(image, at + 4, content)?);
                }
                at += 2 + length;
            }
            _ => return Err(Fault::Broken),
        }
    }
    Err(Fault::TooMuch)
}

fn png(image: &impl ReadAt, blocks: &mut Vec<(u64, u64)>) -> Result<(), Fault> {
    let mut at = 8;
    for _ in 0..MAX_PARTS {
        let [a, b, c, d, kind @ ..]: [u8; 8] = bytes(image, at)?;
        let length = u64::from(u32::from_be_bytes([a, b, c, d]));
        match &kind {
            b"IEND" => return Ok(()),
            b"eXIf" => blocks.push((at + 8, length)),
            _ => {}
        }
        at += length + 12;
    }
    Err(Fault::TooMuch)
}

fn webp(image: &impl ReadAt, blocks: &mut Vec<(u64, u64)>) -> Result<(), Fault> {
    // O que vier depois do fim que ele próprio diz não é dele. O último byte pode ser só enchimento.
    let end = 8 + u64::from(u32::from_le_bytes(bytes(image, 4)?));
    let mut at = 12;
    for _ in 0..MAX_PARTS {
        if at >= end.min(image.size()) {
            // O EXIF é dos últimos: num ficheiro cortado, é o que falta.
            return if end.max(at) > image.size() + 1 {
                Err(Fault::Broken)
            } else {
                Ok(())
            };
        }
        let [kind @ .., a, b, c, d]: [u8; 8] = bytes(image, at)?;
        let length = u64::from(u32::from_le_bytes([a, b, c, d]));
        if kind == *b"EXIF" {
            let block = (at + 8, length);
            blocks.push(marked(image, block.0, length)?.unwrap_or(block));
        }
        at += 8 + length + length % 2;
    }
    Err(Fault::TooMuch)
}

/// Uma caixa: o que é, e onde está o conteúdo. `end` é o fim do que a contém.
fn header(image: &impl ReadAt, at: u64, end: u64) -> Result<([u8; 4], u64, u64), Fault> {
    let [a, b, c, d, kind @ ..]: [u8; 8] = bytes(image, at)?;
    let (start, length) = match u32::from_be_bytes([a, b, c, d]) {
        // Vai até ao fim.
        0 => (at + 8, end - at),
        1 => (at + 16, u64::from_be_bytes(bytes(image, at + 8)?)),
        length => (at + 8, length.into()),
    };
    let close = at
        .checked_add(length)
        .filter(|close| *close <= end && *close >= start);
    Ok((kind, start, close.ok_or(Fault::Broken)?))
}

fn heif(image: &impl ReadAt, blocks: &mut Vec<(u64, u64)>) -> Result<(), Fault> {
    let mut at = 0;
    for _ in 0..MAX_PARTS {
        if at >= image.size() {
            // Sem lista, não há EXIF: um vídeo com o nome de uma imagem, por exemplo.
            return Ok(());
        }
        let (kind, start, end) = header(image, at, image.size())?;
        if kind == *b"meta" {
            if end - start > MAX_META {
                return Err(Fault::TooMuch);
            }
            return items(image, start, end, blocks);
        }
        at = end;
    }
    Err(Fault::TooMuch)
}

/// Procura na lista do ficheiro os itens que são EXIF, e onde está cada um.
fn items(
    image: &impl ReadAt,
    start: u64,
    end: u64,
    blocks: &mut Vec<(u64, u64)>,
) -> Result<(), Fault> {
    let mut at = start + 4;
    let (mut wanted, mut places, mut data) = (Vec::new(), Vec::new(), None);
    let (mut main, mut links) = (None, Vec::new());
    // Cada caixa tem pelo menos oito bytes, e a lista toda cabe em `MAX_META`.
    while at < end {
        let (kind, from, to) = header(image, at, end)?;
        match &kind {
            b"iinf" => wanted = exif_items(image, from, to)?,
            b"iloc" => places = locations(image, from, to)?,
            b"idat" => data = Some((from, to)),
            // Só servem para escolher entre vários: sem eles, conta a ordem.
            b"pitm" => main = main_item(image, from, to).ok(),
            b"iref" => links = descriptions(image, from, to).unwrap_or_default(),
            _ => {}
        }
        at = to;
    }
    // O da imagem principal primeiro: o de outra pode dizer outro sítio e outra hora.
    wanted.sort_by_key(|id| !main.is_some_and(|main| links.contains(&(*id, main))));
    for id in wanted {
        let place = places.iter().find(|place| place.item == id);
        let place = place.ok_or(Fault::Broken)?;
        let (from, to) = match place.inside {
            false => (0, image.size()),
            true => data.ok_or(Fault::Broken)?,
        };
        let from = from.checked_add(place.offset).ok_or(Fault::Broken)?;
        let end = from.checked_add(place.length).filter(|end| *end <= to);
        let end = end.ok_or(Fault::Broken)?;
        // Os primeiros quatro bytes dizem quanto falta até ao cabeçalho do bloco.
        let skip = u64::from(u32::from_be_bytes(bytes(image, from)?));
        let block = from + 4 + skip;
        let length = end.checked_sub(block).ok_or(Fault::Broken)?;
        blocks.push((block, length));
    }
    Ok(())
}

/// Lê números seguidos.
struct Cursor {
    data: Vec<u8>,
    at: usize,
}

impl Cursor {
    fn new(image: &impl ReadAt, start: u64, end: u64) -> Result<Self, Fault> {
        // Quem chama já confirmou que cabe em `MAX_META`.
        let mut data = vec![0; usize::try_from(end - start).map_err(|_| Fault::TooMuch)?];
        fill(image, start, &mut data)?;
        Ok(Self { data, at: 0 })
    }

    fn number(&mut self, size: usize) -> Result<u64, Fault> {
        let bytes = self
            .data
            .get(self.at..self.at + size)
            .ok_or(Fault::Broken)?;
        self.at += size;
        Ok(bytes
            .iter()
            .fold(0, |all, byte| all << 8 | u64::from(*byte)))
    }
}

fn main_item(image: &impl ReadAt, start: u64, end: u64) -> Result<u64, Fault> {
    let mut entry = Cursor::new(image, start, end)?;
    let version = entry.number(1)?;
    entry.number(3)?;
    entry.number(if version == 0 { 2 } else { 4 })
}

/// Que item descreve qual.
fn descriptions(image: &impl ReadAt, start: u64, end: u64) -> Result<Vec<(u64, u64)>, Fault> {
    let [version, ..]: [u8; 4] = bytes(image, start)?;
    let wide = if version == 0 { 2 } else { 4 };
    let mut at = start + 4;
    let mut found = Vec::new();
    // Cada caixa tem pelo menos oito bytes, e a lista toda cabe em `MAX_META`.
    while at < end {
        let (kind, from, to) = header(image, at, end)?;
        at = to;
        if kind == *b"cdsc" {
            let mut entry = Cursor::new(image, from, to)?;
            let item = entry.number(wide)?;
            for _ in 0..entry.number(2)? {
                found.push((item, entry.number(wide)?));
            }
        }
    }
    Ok(found)
}

fn exif_items(image: &impl ReadAt, start: u64, end: u64) -> Result<Vec<u64>, Fault> {
    let [version, ..]: [u8; 4] = bytes(image, start)?;
    let mut at = start + if version == 0 { 6 } else { 8 };
    let mut found = Vec::new();
    for _ in 0..MAX_PARTS {
        if at >= end {
            return Ok(found);
        }
        let (kind, from, to) = header(image, at, end)?;
        at = to;
        if kind != *b"infe" {
            continue;
        }
        let mut entry = Cursor::new(image, from, to.min(from + 16))?;
        let version = entry.number(1)?;
        entry.number(3)?;
        // As versões mais antigas não dizem o tipo.
        let id = match version {
            2 => entry.number(2)?,
            3 => entry.number(4)?,
            _ => continue,
        };
        entry.number(2)?;
        if entry.number(4)? == u64::from(u32::from_be_bytes(*b"Exif")) {
            found.push(id);
            if found.len() > MAX_ITEMS {
                return Err(Fault::TooMuch);
            }
        }
    }
    Err(Fault::TooMuch)
}

struct Place {
    item: u64,
    /// Dentro da própria lista, e não no resto do ficheiro.
    inside: bool,
    offset: u64,
    length: u64,
}

fn locations(image: &impl ReadAt, start: u64, end: u64) -> Result<Vec<Place>, Fault> {
    let mut list = Cursor::new(image, start, end)?;
    let version = list.number(1)?;
    list.number(3)?;
    let sizes = list.number(2)?;
    let size = |shift: u32| match sizes >> shift & 15 {
        size @ (0 | 4 | 8) => Ok(size as usize),
        _ => Err(Fault::Broken),
    };
    let (offset_size, length_size, base_size) = (size(12)?, size(8)?, size(4)?);
    let index_size = if version == 0 { 0 } else { size(0)? };
    let wide = if version < 2 { 2 } else { 4 };
    let count = list.number(wide)?;
    let mut places = Vec::new();
    for _ in 0..count {
        let item = list.number(wide)?;
        let method = if version == 0 {
            0
        } else {
            list.number(2)? & 15
        };
        list.number(2)?;
        let base = list.number(base_size)?;
        // Sem posição nem tamanho, os pedaços são todos o mesmo.
        let empty = index_size + offset_size + length_size == 0;
        let extents = list.number(2)?.min(if empty { 1 } else { u64::MAX });
        for part in 0..extents {
            list.number(index_size)?;
            let offset = list.number(offset_size)?;
            let length = list.number(length_size)?;
            // Um item em vários pedaços só se lê até ao fim do primeiro: ninguém escreve assim o EXIF.
            if part == 0 && method < 2 {
                places.push(Place {
                    item,
                    inside: method == 1,
                    offset: base.checked_add(offset).ok_or(Fault::Broken)?,
                    length,
                });
            }
        }
    }
    Ok(places)
}
