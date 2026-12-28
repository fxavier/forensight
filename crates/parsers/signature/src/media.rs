//! Vídeo e áudio em que é preciso seguir a estrutura: a família do MP4, o WebM, o MP3 e o AAC.

use crate::{
    Found,
    file::{File, Miss, array, be32, has},
};

pub(crate) fn read(file: &File) -> Result<Option<Found>, Miss> {
    let (head, size) = (file.head(), file.size());
    let start = first_box(head);
    let boxes = head.get(start..).unwrap_or_default();
    if let Some(format) = brands(boxes, size - start as u64, b"ftyp")
        .or_else(|| webm(head))
        .or_else(|| raw_audio(head, size))
    {
        return Ok(Some(Found::of(format)));
    }
    if fragment(boxes, size - start as u64) == Some(true) {
        return Ok(Some(Found::part("MP4")));
    }
    match tagged(file) {
        Ok(None) | Err(Miss::Unseen) => movie(file),
        found => found,
    }
}

/// Onde está a primeira caixa que diz alguma coisa: antes dela pode haver espaço vazio.
fn first_box(head: &[u8]) -> usize {
    let mut at = 0;
    for _ in 0..16 {
        let empty: [&[u8]; 3] = [b"free", b"skip", b"wide"];
        let length = be32(head, at).and_then(|length| usize::try_from(length).ok());
        match length.filter(|length| (8..=head.len() - at).contains(length)) {
            Some(length) if empty.iter().any(|kind| has(head, at + 4, kind)) => at += length,
            _ => break,
        }
    }
    at
}

/// Um pedaço de um vídeo que se recebe aos poucos (W3C, «ISO BMFF Byte Stream Format», 4): o `styp`, que é como
/// o `ftyp`, ou logo o `moof`, com o `mfhd` à cabeça. O que diz como se lê ficou noutro ficheiro.
fn fragment(head: &[u8], size: u64) -> Option<bool> {
    let length = u64::from(be32(head, 0)?);
    let moof = has(head, 4, b"moof") && has(head, 8, b"\0\0\0\x10mfhd");
    let whole = length >= 24 && length <= size;
    Some(moof && whole || brands(head, size, b"styp").is_some())
}

/// ISO 14496-12, 4.3 (`ftyp`); as marcas, de mp4ra.org, do HEIF (ISO 23008-12) e do AVIF (AOM).
fn brands(head: &[u8], size: u64, kind: &[u8; 4]) -> Option<&'static str> {
    let length = be32(head, 0)?;
    let fits = (16..=4096).contains(&length) && length % 4 == 0 && u64::from(length) <= size;
    if !has(head, 4, kind) || !fits {
        return None;
    }
    let brands = head.get(8..length as usize)?;
    let main: [u8; 4] = array(brands, 0)?;
    // Depois da principal vem a versão dela, que não é uma marca.
    let others = || {
        brands
            .get(8..)
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
    };
    let alone = brand(main);
    // As de uma imagem qualquer: só as outras dizem com que foi comprimida.
    if alone == Some("HEIF") && matches!(&main, b"mif1" | b"mif2" | b"msf1") {
        let avif = others().any(|other| brand(other) == Some("AVIF"));
        return Some(if avif { "AVIF" } else { "HEIF" });
    }
    // Um ficheiro 3GP ou M4A também traz as marcas do MP4: manda a principal.
    alone
        .or_else(|| {
            ["AVIF", "HEIF", "MOV", "MP4", "3GP"]
                .into_iter()
                .find(|format| others().any(|other| brand(other) == Some(format)))
        })
        .or(Some(Found::OTHER))
}

fn brand(brand: [u8; 4]) -> Option<&'static str> {
    Some(match &brand {
        b"avif" | b"avis" => "AVIF",
        b"mif1" | b"mif2" | b"msf1" => "HEIF",
        b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"hevm" | b"hevs" => "HEIF",
        b"avci" | b"avcs" => "HEIF",
        b"qt  " => "MOV",
        [b'3', b'g', _, _] => "3GP",
        b"isom" | [b'i', b's', b'o', b'2'..=b'9'] | b"mp41" | b"mp42" | b"avc1" | b"dash" => "MP4",
        b"mmp4" | b"MSNV" | b"M4A " | b"M4B " | b"M4P " | b"M4V " => "MP4",
        _ => return None,
    })
}

/// EBML, RFC 8794, 4 a 8 e 11.2: o `DocType`, em qualquer lugar do cabeçalho, diz se é WebM ou outro Matroska
/// (RFC 9559).
fn webm(head: &[u8]) -> Option<&'static str> {
    let rest = head.strip_prefix(b"\x1a\x45\xdf\xa3")?;
    let (length, rest) = ebml_size(rest)?;
    let mut rest = rest.get(..length)?;
    while !rest.is_empty() {
        let id = rest.first()?.leading_zeros() as usize + 1;
        let (name, after) = rest.split_at_checked(id)?;
        let (length, content) = ebml_size(after)?;
        let (content, after) = content.split_at_checked(length)?;
        if name == b"\x42\x82" {
            let end = content.iter().rposition(|byte| *byte != 0)?;
            return Some(match content.get(..=end)? {
                b"webm" => "WEBM",
                _ => Found::OTHER,
            });
        }
        rest = after;
    }
    None
}

/// Um tamanho de EBML, e o que vem depois dele.
fn ebml_size(data: &[u8]) -> Option<(usize, &[u8])> {
    let first = *data.first()?;
    let length = first.leading_zeros() as usize + 1;
    let (bytes, rest) = data.split_at_checked(length)?;
    let start = u64::from(first) & (0x7f_u64 >> (length - 1));
    let rest_of = bytes.iter().skip(1);
    let size = rest_of.fold(start, |size, byte| size << 8 | u64::from(*byte));
    Some((usize::try_from(size).ok()?, rest))
}

type Frame = fn(&[u8]) -> Option<(u16, u64)>;

/// O princípio de um quadro de MP3 (ISO 11172-3, 2.4.1.3, e 13818-3): o que é igual em todos, e o tamanho.
/// A norma é paga, e não se leu; as tabelas são as que todos os leitores usam.
fn mp3_frame(data: &[u8]) -> Option<(u16, u64)> {
    const FIRST: [u64; 14] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const SECOND: [u64; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    const RATES: [u64; 3] = [44_100, 48_000, 32_000];
    let [sync, kind, rate, _] = array(data, 0)?;
    let version = (kind >> 3) & 3;
    // A camada 3 é 01. A versão 01 não existe.
    if sync != 0xff || kind & 0xe6 != 0xe2 || version == 1 {
        return None;
    }
    let index = usize::from(rate >> 4).checked_sub(1)?;
    let hertz = RATES.get(usize::from((rate >> 2) & 3))?;
    let (table, factor, hertz) = match version {
        3 => (&FIRST, 144_000, *hertz),
        2 => (&SECOND, 72_000, hertz / 2),
        _ => (&SECOND, 72_000, hertz / 4),
    };
    let length = factor * table.get(index)? / hertz + u64::from((rate >> 1) & 1);
    Some((u16::from_be_bytes([kind & 0xfe, rate & 0x0c]), length))
}

/// O princípio de um quadro de AAC em ADTS (ISO 14496-3, 1.A.2). Também é paga, e também não se leu.
fn adts_frame(data: &[u8]) -> Option<(u16, u64)> {
    let [sync, kind, rate, a, b, c, _] = array(data, 0)?;
    if sync != 0xff || kind & 0xf6 != 0xf0 || (rate >> 2) & 15 > 12 {
        return None;
    }
    let length = u64::from(a & 3) << 11 | u64::from(b) << 3 | u64::from(c) >> 5;
    let least = if kind & 1 == 0 { 9 } else { 7 };
    (length >= least).then_some((u16::from_be_bytes([kind, rate & 0xfc]), length))
}

/// Uma marca de quadro aparece por acaso em dados quaisquer: são precisos três seguidos, ou dois que
/// acabem mesmo no fim do ficheiro.
fn chained(head: &[u8], size: u64, frame: Frame) -> bool {
    let (mut at, mut first) = (0, None);
    for count in 0..3 {
        if at == size {
            return count == 2;
        }
        let data = usize::try_from(at).ok().and_then(|at| head.get(at..));
        let Some((same, length)) = data.and_then(frame) else {
            return false;
        };
        at += length;
        if *first.get_or_insert(same) != same || at > size {
            return false;
        }
    }
    true
}

fn raw_audio(head: &[u8], size: u64) -> Option<&'static str> {
    if chained(head, size, adts_frame) {
        Some("AAC")
    } else if chained(head, size, mp3_frame) {
        Some("MP3")
    } else {
        None
    }
}

/// ID3v2, 3.1: o que vem depois dele é que é o áudio. Com uma capa grande, isso fica fora do que se lê.
fn tagged(file: &File) -> Result<Option<Found>, Miss> {
    let head = file.head();
    let [version, revision, flags, a, b, c, d] = file.array(3)?;
    let sizes = [a, b, c, d];
    let valid = (2..=4).contains(&version) && revision != 0xff && sizes.iter().all(|b| *b < 0x80);
    if !head.starts_with(b"ID3") || !valid {
        return Ok(None);
    }
    let length = sizes
        .iter()
        .fold(0, |length, byte| length << 7 | u64::from(*byte));
    let end = 10 + length + if flags & 0x10 == 0 { 0 } else { 10 };
    let after = match usize::try_from(end).ok().and_then(|end| head.get(end..)) {
        Some(after) => after,
        None => match file.get(end, 1).and_then(|_| file.from(end)) {
            Ok(after) => after,
            Err(Miss::Unseen) => &[],
            Err(miss) => return Err(miss),
        },
    };
    // Pode haver enchimento a mais entre os dois.
    let start = after.iter().position(|byte| *byte != 0);
    let audio = after
        .get(start.unwrap_or(after.len())..)
        .unwrap_or_default();
    let left = file.size().saturating_sub(end + start.unwrap_or(0) as u64);
    Ok(Some(if audio.starts_with(b"fLaC") {
        Found::of("FLAC")
    } else if chained(audio, left, adts_frame) {
        Found::of("AAC")
    } else if mp3_frame(audio).is_some() {
        Found::of("MP3")
    } else if audio.is_empty() && left > after.len() as u64 {
        // Só não se vê: quase todos são MP3.
        Found::part("MP3")
    } else {
        // Há outros áudios comprimidos que levam um ID3.
        Found::of(Found::OTHER)
    }))
}

/// Um filme do QuickTime de antes do `ftyp` (QuickTime File Format, «Movie Atoms»). O `moov` diz o que ele
/// tem; se só se vir o `mdat`, falta uma parte.
fn movie(file: &File) -> Result<Option<Found>, Miss> {
    let (mut at, mut media) = (0, false);
    // Antes do filme vêm poucos: um ficheiro hostil não pode pedir muitos.
    for _ in 0..16 {
        let (kind, content, end) = match atom(file, at) {
            Ok(Some(atom)) => atom,
            Ok(None) => return Ok(None),
            Err(Miss::Unseen) => break,
            Err(miss) => return Err(miss),
        };
        if &kind == b"moov" {
            let child = file.get(content.saturating_add(4), 4)?;
            let known: [&[u8]; 3] = [b"mvhd", b"cmov", b"rmra"];
            return Ok(known.contains(&child).then(|| Found::of("MOV")));
        }
        media |= &kind == b"mdat";
        at = end;
    }
    Ok(media.then(|| Found::part("MOV")))
}

/// O nome de um átomo, onde começa o que tem dentro, e onde acaba. `None` se não for um dos de um filme.
fn atom(file: &File, at: u64) -> Result<Option<([u8; 4], u64, u64)>, Miss> {
    const ATOMS: [&[u8; 4]; 6] = [b"moov", b"mdat", b"wide", b"free", b"skip", b"pnot"];
    let [a, b, c, d, kind @ ..] = file.array::<8>(at)?;
    if !ATOMS.contains(&&kind) {
        return Ok(None);
    }
    let (header, length) = match u32::from_be_bytes([a, b, c, d]) {
        0 => (8, file.size() - at),
        1 => (16, u64::from_be_bytes(file.array(at + 8)?)),
        length => (8, length.into()),
    };
    let end = at.checked_add(length).filter(|end| *end <= file.size());
    let end = end.filter(|_| length >= header);
    Ok(end.map(|end| (kind, at + header, end)))
}
