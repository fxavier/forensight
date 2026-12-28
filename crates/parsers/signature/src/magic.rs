//! Os formatos que os primeiros bytes chegam para dizer.

use crate::{
    Found,
    file::{File, Miss, array, be32, find, has, le16, le32},
};

type Check = fn(&[u8], u64) -> Option<bool>;

/// O formato que não está na lista do contrato é `UNKNOWN`, mas sabe-se que é comprimido.
const FORMATS: [(&str, Check); 18] = [
    ("JPEG", jpeg),
    ("PNG", png),
    ("GIF", gif),
    ("WEBP", webp),
    ("TIFF", tiff),
    ("AMR", amr),
    ("OGG", ogg),
    ("WAV", wav),
    ("FLAC", flac),
    ("CAF", caf),
    ("PDF", pdf),
    ("RTF", rtf),
    ("GZIP", gzip),
    ("SQLITE", sqlite),
    ("PLIST", plist),
    ("TAR", tar),
    ("BMP", bmp),
    (Found::OTHER, other),
];

pub(crate) fn read(file: &File) -> Result<Option<Found>, Miss> {
    let (head, size) = (file.head(), file.size());
    let format = FORMATS
        .iter()
        .find(|(_, check)| check(head, size) == Some(true));
    let Some((format, _)) = format else {
        return Ok(None);
    };
    let mut found = Found::of(format);
    match *format {
        "PDF" => crate::pdf::read(file, 0, &mut found)?,
        "PLIST" => found.partial = !plist_ends(file)?,
        _ => {}
    }
    Ok(Some(found))
}

/// ITU T.81, anexo B: SOI, e logo outro marcador, que não pode ser RSTn, SOI, EOI nem SOS.
fn jpeg(head: &[u8], _: u64) -> Option<bool> {
    let [a, b, c, marker] = array(head, 0)?;
    Some([a, b, c] == [0xff, 0xd8, 0xff] && matches!(marker, 0xc0..=0xcf | 0xdb..=0xfe))
}

/// PNG (W3C), 5.2 e 11.2.1: a assinatura, e o IHDR, que tem 13 bytes e é sempre o primeiro. As aplicações de
/// iPhone trazem-nos com um bloco da Apple antes, o `CgBI`, que nenhuma norma descreve.
fn png(head: &[u8], _: u64) -> Option<bool> {
    let first = has(head, 8, b"\0\0\0\x0dIHDR") || has(head, 8, b"\0\0\0\x04CgBI");
    Some(head.starts_with(b"\x89PNG\r\n\x1a\n") && first)
}

/// GIF89a, 17, 18 e apêndice A: o ecrã lógico, a tabela de cores, e um bloco que exista.
fn gif(head: &[u8], size: u64) -> Option<bool> {
    if !head.starts_with(b"GIF87a") && !head.starts_with(b"GIF89a") {
        return Some(false);
    }
    let flags = *head.get(10)?;
    let colors = if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    };
    let block = 13 + colors;
    Some(match head.get(block) {
        Some(kind) => matches!(kind, 0x21 | 0x2c | 0x3b),
        None => size >= 13,
    })
}

/// WebP, RFC 9649, 2.4 a 2.7.
fn webp(head: &[u8], _: u64) -> Option<bool> {
    let kinds = [b"VP8 ", b"VP8L", b"VP8X"];
    let known = kinds.iter().any(|kind| has(head, 12, *kind));
    Some(head.starts_with(b"RIFF") && has(head, 8, b"WEBP") && known)
}

/// TIFF 6.0, secção 2. A primeira lista tem de caber no ficheiro. A norma manda-a começar num byte par, mas há
/// quem não o faça.
fn tiff(head: &[u8], size: u64) -> Option<bool> {
    let little = head.starts_with(b"II\x2a\0");
    if !little && !head.starts_with(b"MM\0\x2a") {
        return Some(false);
    }
    let two = |at| {
        array(head, at).map(if little {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        })
    };
    let four = array(head, 4).map(if little {
        u32::from_le_bytes
    } else {
        u32::from_be_bytes
    });
    let list = four?;
    if list < 8 || u64::from(list) + 6 > size {
        return Some(false);
    }
    let at = list as usize;
    let Some((count, kind)) = two(at).zip(two(at.saturating_add(4))) else {
        return Some(true);
    };
    let fits = u64::from(list) + 2 + 12 * u64::from(count) <= size;
    Some(count > 0 && (1..=13).contains(&kind) && fits)
}

/// RFC 4867, 5.1 a 5.3. No de um canal, os bits de enchimento de cada quadro são 0.
fn amr(head: &[u8], _: u64) -> Option<bool> {
    for one in [&b"#!AMR\n"[..], b"#!AMR-WB\n"] {
        if head.starts_with(one) {
            return Some(head.get(one.len()).is_none_or(|frame| frame & 0x83 == 0));
        }
    }
    Some(head.starts_with(b"#!AMR_MC1.0\n") || head.starts_with(b"#!AMR-WB_MC1.0\n"))
}

/// RFC 3533, 6: a versão é 0, e a primeira página diz que o é.
fn ogg(head: &[u8], size: u64) -> Option<bool> {
    Some(head.starts_with(b"OggS\0") && head.get(5)? & 0xfa == 2 && size >= 27)
}

/// Microsoft, «Resource Interchange File Format (RIFF)». O `fmt ` não tem de ser o primeiro bloco.
fn wav(head: &[u8], _: u64) -> Option<bool> {
    let chunk: [u8; 4] = array(head, 12)?;
    let printable = chunk.iter().all(|byte| (0x20..0x7f).contains(byte));
    Some(head.starts_with(b"RIFF") && has(head, 8, b"WAVE") && printable)
}

/// RFC 9639, 8.1 e 8.2: o STREAMINFO, de 34 bytes, é o primeiro bloco.
fn flac(head: &[u8], _: u64) -> Option<bool> {
    let first = be32(head, 4)?;
    Some(head.starts_with(b"fLaC") && first & 0x7fff_ffff == 34)
}

/// Apple Core Audio Format: a descrição, de 32 bytes, é o primeiro bloco.
fn caf(head: &[u8], _: u64) -> Option<bool> {
    Some(head.starts_with(b"caff\0\x01") && has(head, 8, b"desc\0\0\0\0\0\0\0\x20"))
}

/// ISO 32000-1, 7.5.2.
pub(crate) fn pdf(head: &[u8], _: u64) -> Option<bool> {
    let [major, dot, minor] = array(head, 5)?;
    let version = major.is_ascii_digit() && dot == b'.' && minor.is_ascii_digit();
    Some(head.starts_with(b"%PDF-") && version)
}

/// RTF 1.9.1 (Microsoft), «File Header»: a versão vem logo a seguir.
fn rtf(head: &[u8], _: u64) -> Option<bool> {
    Some(head.starts_with(b"{\\rtf") && head.get(5)?.is_ascii_digit())
}

/// RFC 1952, 2.3, e o primeiro bloco da RFC 1951, 3.2.3, que não pode ser do tipo 3.
fn gzip(head: &[u8], size: u64) -> Option<bool> {
    let flags = *head.get(3)?;
    if !head.starts_with(b"\x1f\x8b\x08") || flags & 0xe0 != 0 || size < 18 {
        return Some(false);
    }
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + usize::from(le16(head, at)?);
    }
    // O nome e o comentário acabam num zero. Se não acabarem no que se lê, não há mais que ver.
    for flag in [8, 16] {
        if flags & flag != 0 {
            let Some(length) = head.get(at..)?.iter().position(|byte| *byte == 0) else {
                return Some(size > head.len() as u64);
            };
            at += length + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    Some(match head.get(at) {
        Some(block) => block & 6 != 6,
        None => size > head.len() as u64,
    })
}

/// SQLite, «Database File Format», 1.3.
fn sqlite(head: &[u8], _: u64) -> Option<bool> {
    let page = u16::from_be_bytes(array(head, 16)?);
    let page = page == 1 || (page >= 512 && page.is_power_of_two());
    Some(head.starts_with(b"SQLite format 3\0") && page && has(head, 21, &[64, 32, 32]))
}

/// A lista de propriedades binária da Apple (CFBinaryPList, só a disposição): a assinatura.
fn plist(head: &[u8], _: u64) -> Option<bool> {
    Some(head.starts_with(b"bplist0") && head.len() >= 8)
}

/// E os 32 bytes do fim, sem os quais não se lê nada dela.
fn plist_ends(file: &File) -> Result<bool, Miss> {
    let Some(at) = file.size().checked_sub(32).filter(|at| *at >= 9) else {
        return Ok(false);
    };
    let [_, _, _, _, _, _, offset, reference] = file.array(at)?;
    let number = |place| file.array(at + place).map(u64::from_be_bytes);
    let (count, top, table) = (number(8)?, number(16)?, number(24)?);
    let sizes = (1..=8).contains(&offset) && (1..=8).contains(&reference);
    let end = count
        .checked_mul(offset.into())
        .and_then(|length| length.checked_add(table));
    Ok(sizes && top < count && table >= 9 && end.is_some_and(|end| end <= at))
}

/// POSIX (pax, «ustar Interchange Format»), e o v7, sem assinatura (GNU tar, «Basic Tar Format»): nos dois
/// a soma do cabeçalho tem de estar certa.
fn tar(head: &[u8], _: u64) -> Option<bool> {
    let block: &[u8; 512] = head.first_chunk()?;
    let octal = |from: usize, to: usize| {
        let text = std::str::from_utf8(block.get(from..to)?).ok()?;
        u64::from_str_radix(text.trim_matches(['\0', ' ']), 8).ok()
    };
    let sum: u64 = block.iter().map(|byte| u64::from(*byte)).sum();
    let field: u64 = block
        .get(148..156)?
        .iter()
        .map(|byte| u64::from(*byte))
        .sum();
    if octal(148, 156)? != sum - field + 8 * u64::from(b' ') {
        return Some(false);
    }
    let old = || Some(block.first()? != &0 && octal(100, 108).zip(octal(124, 136)).is_some());
    Some(has(block, 257, b"ustar") || old()?)
}

/// BITMAPFILEHEADER e os cabeçalhos de «Bitmap Header Types» (Microsoft). `BM` sozinho não prova nada, e o
/// tamanho do ficheiro que lá vem anda muitas vezes errado.
fn bmp(head: &[u8], size: u64) -> Option<bool> {
    if !head.starts_with(b"BM") {
        return Some(false);
    }
    let (reserved, pixels, header) = (le32(head, 6)?, le32(head, 10)?, le32(head, 14)?);
    let at = if header == 12 { 22 } else { 26 };
    let (planes, bits) = (le16(head, at)?, le16(head, at + 2)?);
    let pixels = u64::from(pixels);
    Some(
        reserved == 0
            && matches!(header, 12 | 40 | 52 | 56 | 64 | 108 | 124)
            && planes == 1
            && matches!(bits, 0 | 1 | 4 | 8 | 16 | 24 | 32)
            && pixels >= 14 + u64::from(header)
            && pixels <= size,
    )
}

/// Comprimidos que se conhecem e não estão na lista: dizer «pode estar cifrado» seria falso. O Matroska vê-se
/// com o WebM.
fn other(head: &[u8], size: u64) -> Option<bool> {
    let known = [
        // XZ File Format, 2.1.1.1.
        &b"\xfd7zXZ\0"[..],
        // Zstandard, RFC 8878, 3.1.1.
        b"\x28\xb5\x2f\xfd",
        // JPEG 2000 (ISO 15444-1, anexo I) e JPEG XL (ISO 18181-2): a caixa da assinatura.
        b"\0\0\0\x0cjP  \r\n\x87\n",
        b"\0\0\0\x0cJXL \r\n\x87\n",
    ];
    // BZip2: `BZh`, o nível, e o número com que começa cada bloco.
    let bzip2 = head.starts_with(b"BZh")
        && matches!(head.get(3), Some(b'1'..=b'9'))
        && has(head, 4, b"\x31\x41\x59\x26\x53\x59");
    // Microsoft, «AVI RIFF File Reference».
    let avi = head.starts_with(b"RIFF") && has(head, 8, b"AVI ");
    let more = [asf, flv, program, h264, woff, lz4, cab]
        .iter()
        .any(|check| check(head, size) == Some(true));
    Some(bzip2 || avi || more || known.iter().any(|bytes| head.starts_with(bytes)))
}

/// Advanced Systems Format (Microsoft), 3.1: o WMV e o WMA começam pelo GUID do «Header Object».
fn asf(head: &[u8], _: u64) -> Option<bool> {
    let guid = b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\0\xaa\0\x62\xce\x6c";
    Some(head.starts_with(guid))
}

/// Video File Format 10.1 (Adobe), E.2 e E.3: o cabeçalho de 9 bytes, e o primeiro «PreviousTagSize», que é 0.
fn flv(head: &[u8], _: u64) -> Option<bool> {
    let flags = *head.get(4)?;
    Some(head.starts_with(b"FLV\x01") && flags & 0xfa == 0 && has(head, 5, b"\0\0\0\x09\0\0\0\0"))
}

/// O «program stream» do MPEG-2 (H.222.0, 2.5.3.3) ou do MPEG-1 (ISO 11172-1, que é paga e não se leu): o
/// cabeçalho do primeiro pacote, com os seus bits de marca.
fn program(head: &[u8], _: u64) -> Option<bool> {
    let [a, _, c, _, e, f, _, _, i, _] = array(head, 4)?;
    let second = a & 0xc4 == 0x44 && c & 4 != 0 && e & 4 != 0 && f & 1 != 0 && i & 3 == 3;
    let first = a & 0xf1 == 0x21 && c & 1 != 0 && e & 1 != 0 && f & 0x80 != 0;
    Some(head.starts_with(b"\0\0\x01\xba") && (first || second))
}

/// O «transport stream» do MPEG-2 (H.222.0, 2.4.3.2): pacotes de 188 bytes que começam por `G`. As câmaras
/// põem mais quatro antes de cada um. Um só byte não prova nada: são precisos dez seguidos.
pub(crate) fn transport(file: &File) -> Result<Option<Found>, Miss> {
    let head = file.head();
    let packets = |start: usize, length: usize| {
        (0..10).all(|index| {
            let packet: Option<[u8; 4]> = array(head, start + index * length);
            // Nenhum com erro, e todos com alguma coisa dentro.
            packet.is_some_and(|[sync, a, _, b]| sync == 0x47 && a & 0x80 == 0 && b & 0x30 != 0)
        })
    };
    let found = packets(0, 188) || packets(4, 192);
    Ok(found.then(|| Found::of(Found::OTHER)))
}

/// H.264, anexo B: um conjunto de parâmetros da sequência (7.3.2.1.1), que pode vir depois de um
/// delimitador (7.3.2.4), e a seguir o da imagem (7.3.1).
fn h264(head: &[u8], _: u64) -> Option<bool> {
    let sequence = match head.strip_prefix(b"\0\0\0\x01\x09") {
        Some(rest) => rest.get(1..)?,
        None => head,
    };
    let [nal, profile, limits] = array(sequence.strip_prefix(b"\0\0\0\x01")?, 0)?;
    // O tipo é o dos últimos cinco bits, e tem de servir de referência a outros.
    let is = |nal: u8, kind: u8| nal & 0x9f == kind && nal & 0x60 != 0;
    let known = matches!(
        profile,
        44 | 66 | 77 | 83 | 86 | 88 | 100 | 110 | 118 | 122 | 128 | 244
    );
    if !is(nal, 7) || !known || limits & 3 != 0 {
        return Some(false);
    }
    // Um destes conjuntos tem poucas dezenas de bytes.
    let rest = sequence.get(4..)?;
    let next = find(rest.get(..rest.len().min(256))?, 0, b"\0\0\x01")?;
    Some(is(*rest.get(next + 3)?, 8))
}

/// WOFF 1.0 e 2.0 (W3C): os tipos de letra da Web dizem o seu tamanho.
fn woff(head: &[u8], size: u64) -> Option<bool> {
    let length = u64::from(be32(head, 8)?);
    let signed = head.starts_with(b"wOF2") || head.starts_with(b"wOFF");
    Some(signed && length == size && has(head, 14, &[0, 0]))
}

/// LZ4 Frame Format: a versão é 1, e os bits reservados são 0.
fn lz4(head: &[u8], _: u64) -> Option<bool> {
    let [flags, block] = array(head, 4)?;
    let sizes = matches!(block, 0x40 | 0x50 | 0x60 | 0x70);
    Some(head.starts_with(b"\x04\x22\x4d\x18") && flags & 0xc2 == 0x40 && sizes)
}

/// Microsoft Cabinet Format, CFHEADER: a versão é 1.3, e há três campos reservados.
fn cab(head: &[u8], _: u64) -> Option<bool> {
    let empty = [4, 12, 20].iter().all(|at| has(head, *at, &[0; 4]));
    Some(head.starts_with(b"MSCF") && empty && has(head, 24, &[3, 1]))
}
