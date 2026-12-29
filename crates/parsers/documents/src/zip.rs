//! O diretório de um ZIP, e os bytes de uma entrada já descomprimidos. As secções são as do APPNOTE da PKWARE.

use std::borrow::Cow;

use miniz_oxide::inflate::{
    TINFLStatus,
    core::{
        DecompressorOxide, decompress,
        inflate_flags::{TINFL_FLAG_HAS_MORE_INPUT, TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY},
    },
};
use parser_api::ReadAt;

use crate::out::{Out, Stop};

const LOCAL: &[u8] = b"PK\x03\x04";
const ENTRY: &[u8] = b"PK\x01\x02";
const END: &[u8] = b"PK\x05\x06";
/// Está cifrado (4.4.4, bit 0), e o nome está em UTF-8 (bit 11).
const ENCRYPTED: u16 = 1;
const UTF8: u16 = 1 << 11;
/// O tamanho sem nome de uma entrada do diretório, e do princípio de um ficheiro.
const FIXED: usize = 46;
const HEADER: usize = 30;
/// O que se lê de cada vez.
const CHUNK: usize = 64 << 10;
/// A janela do DEFLATE (RFC 1951, 2).
const WINDOW: usize = 32 << 10;
/// Abrir uma entrada também é trabalho, mesmo que esteja vazia.
const OPENING: usize = 4 << 10;
/// E começar um bloco do DEFLATE (RFC 1951, 3.2.3): fazer as tabelas dele leva umas 80 mil instruções, mesmo que não
/// traga nada.
const BLOCK: usize = 512;

fn array<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..)?.first_chunk().copied()
}

fn le16(data: &[u8], at: usize) -> Option<u16> {
    array(data, at).map(u16::from_le_bytes)
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    array(data, at).map(u32::from_le_bytes)
}

fn le64(data: &[u8], at: usize) -> Option<u64> {
    array(data, at).map(u64::from_le_bytes)
}

/// Lê dentro do ficheiro. Fora dele, é o ficheiro que está estragado, e não o cofre.
fn fill(file: &dyn ReadAt, at: u64, buffer: &mut [u8]) -> Result<(), Stop> {
    let end = at.checked_add(buffer.len() as u64);
    if end.is_none_or(|end| end > file.size()) {
        return Err(Stop::Broken);
    }
    file.read_at(at, buffer).map_err(|_| Stop::Unreadable)
}

/// Uma parte do ficheiro, lida por ordem e aos bocados.
struct Stream<'f> {
    file: &'f dyn ReadAt,
    at: u64,
    left: u64,
    buffer: Vec<u8>,
    used: usize,
}

impl<'f> Stream<'f> {
    const fn new(file: &'f dyn ReadAt, at: u64, size: u64) -> Self {
        Self {
            file,
            at,
            left: size,
            buffer: Vec::new(),
            used: 0,
        }
    }

    /// O que já está lido e por usar.
    fn ready(&self) -> &[u8] {
        self.buffer.get(self.used..).unwrap_or_default()
    }

    fn done(&self) -> bool {
        self.left == 0 && self.ready().is_empty()
    }

    /// Lê mais um bocado, se o houver, e conta-o.
    fn more(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        let size = usize::try_from(self.left).unwrap_or(CHUNK).min(CHUNK);
        out.work(size)?;
        self.buffer.drain(..self.used);
        self.used = 0;
        let start = self.buffer.len();
        self.buffer.resize(start + size, 0);
        let new = self.buffer.get_mut(start..).unwrap_or_default();
        fill(self.file, self.at, new)?;
        self.at += size as u64;
        self.left -= size as u64;
        Ok(())
    }

    /// Os próximos `size` bytes, que têm de existir.
    fn take(&mut self, size: usize, out: &mut Out<'_>) -> Result<&[u8], Stop> {
        while self.ready().len() < size {
            if self.left == 0 {
                return Err(Stop::Broken);
            }
            self.more(out)?;
        }
        let start = self.used;
        self.used += size;
        self.buffer.get(start..self.used).ok_or(Stop::Broken)
    }
}

/// Uma entrada, como o diretório a descreve.
#[derive(Debug, Clone, Default)]
pub(crate) struct Entry {
    raw_name: Vec<u8>,
    flags: u16,
    method: u16,
    time: u16,
    date: u16,
    crc: u32,
    pub packed: u64,
    pub size: u64,
    /// Onde está, já com o que houver antes do ZIP.
    at: u64,
}

impl Entry {
    pub const fn encrypted(&self) -> bool {
        self.flags & ENCRYPTED != 0
    }

    /// O nome, e se foi preciso adivinhar a codificação. Sem a marca devia ser CP437 (APPNOTE, D.1), mas muitos
    /// programas escrevem UTF-8 sem o dizerem.
    pub fn name(&self) -> (Cow<'_, str>, bool) {
        if self.raw_name.is_ascii() || self.flags & UTF8 != 0 {
            return (String::from_utf8_lossy(&self.raw_name), false);
        }
        let name = match std::str::from_utf8(&self.raw_name) {
            Ok(name) => Cow::Borrowed(name),
            Err(_) => self.raw_name.iter().map(|byte| cp437(*byte)).collect(),
        };
        (name, true)
    }

    /// A data do MS-DOS (4.4.6), tal como lá está: também se não existir.
    pub fn modified(&self) -> String {
        let (date, time) = (self.date, self.time);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            1980 + (date >> 9),
            date >> 5 & 15,
            date & 31,
            time >> 11,
            time >> 5 & 63,
            (time & 31) * 2
        )
    }
}

fn cp437(byte: u8) -> char {
    const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀\
                        αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
    let high = usize::from(byte).checked_sub(128);
    high.map_or(char::from(byte), |index| {
        HIGH.chars()
            .nth(index)
            .unwrap_or(char::REPLACEMENT_CHARACTER)
    })
}

/// Onde está o diretório central, e quanto os sítios que ele dá estão desviados.
pub(crate) struct Directory {
    begin: u64,
    size: u64,
    moved: u64,
}

impl Directory {
    /// Procura o fim (4.3.16), que está nos últimos 64 KiB.
    pub fn find(file: &dyn ReadAt, out: &mut Out<'_>) -> Result<Self, Stop> {
        let size = file.size().min(22 + 0xffff);
        let start = file.size() - size;
        let mut data = vec![0; usize::try_from(size).map_err(|_| Stop::Broken)?];
        out.work(data.len())?;
        fill(file, start, &mut data)?;
        let last = data.len().checked_sub(22).ok_or(Stop::Broken)?;
        // Quanto há a seguir ao fim e ao comentário dele.
        let after = |at: usize| {
            let end = data.get(at..).filter(|data| data.starts_with(END));
            let comment = le16(end?, 20)?;
            (last - at).checked_sub(comment.into())
        };
        let find =
            |good: fn(usize) -> bool| (0..=last).rev().find(|at| after(*at).is_some_and(good));
        let exact = find(|after| after == 0);
        let at = exact.or_else(|| find(|_| true)).ok_or(Stop::Broken)?;
        let field = |place| le32(&data, at + place).map(u64::from).ok_or(Stop::Broken);
        let (mut size, mut offset) = (field(12)?, field(16)?);
        let mut end = start + at as u64;
        let locator = at.checked_sub(20).and_then(|at| data.get(at..at + 20));
        if let Some(locator) = locator.filter(|data| data.starts_with(b"PK\x06\x07")) {
            // Zip64 (4.3.14 e 4.3.15).
            end = le64(locator, 8).ok_or(Stop::Broken)?;
            let mut record = [0; 56];
            fill(file, end, &mut record)?;
            if !record.starts_with(b"PK\x06\x06") {
                return Err(Stop::Broken);
            }
            (size, offset) = le64(&record, 40)
                .zip(le64(&record, 48))
                .ok_or(Stop::Broken)?;
        }
        let begin = end.checked_sub(size).ok_or(Stop::Broken)?;
        let moved = begin.checked_sub(offset).ok_or(Stop::Broken)?;
        // Bytes a mais depois de um ZIP inteiro não o estragam. Se ele não começa no princípio do ficheiro, é outro,
        // guardado dentro deste, a que falta o fim.
        if exact.is_none() && moved != 0 {
            return Err(Stop::Broken);
        }
        Ok(Self { begin, size, moved })
    }

    /// Dá cada entrada (4.3.12) a `each`, pela ordem delas.
    pub fn each(
        &self,
        file: &dyn ReadAt,
        out: &mut Out<'_>,
        mut each: impl FnMut(&mut Out<'_>, &Entry) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        let mut stream = Stream::new(file, self.begin, self.size);
        while !stream.done() {
            let fixed: [u8; FIXED] = array(stream.take(FIXED, out)?, 0).ok_or(Stop::Broken)?;
            if !fixed.starts_with(ENTRY) {
                return Err(Stop::Broken);
            }
            let short = |at| le16(&fixed, at).ok_or(Stop::Broken);
            let long = |at| le32(&fixed, at).ok_or(Stop::Broken);
            let lengths = [short(28)?, short(30)?, short(32)?].map(usize::from);
            let [name, extra, comment] = lengths;
            let rest = stream.take(name + extra + comment, out)?;
            let mut entry = Entry {
                raw_name: rest.get(..name).unwrap_or_default().to_vec(),
                flags: short(8)?,
                method: short(10)?,
                time: short(12)?,
                date: short(14)?,
                crc: long(16)?,
                packed: long(20)?.into(),
                size: long(24)?.into(),
                at: long(42)?.into(),
            };
            zip64(&mut entry, rest.get(name..name + extra).unwrap_or_default());
            entry.at = entry.at.saturating_add(self.moved);
            each(out, &entry)?;
        }
        Ok(())
    }
}

/// Os valores que não cabem em 32 bits vêm num campo à parte, por esta ordem (4.5.3).
fn zip64(entry: &mut Entry, mut extra: &[u8]) {
    while let Some((id, size)) = le16(extra, 0).zip(le16(extra, 2)) {
        let size = usize::from(size);
        if id == 1 {
            let mut data = extra.get(4..4 + size).unwrap_or_default();
            for value in [&mut entry.size, &mut entry.packed, &mut entry.at] {
                if *value == u64::from(u32::MAX) {
                    let Some(whole) = le64(data, 0) else { return };
                    *value = whole;
                    data = data.get(8..).unwrap_or_default();
                }
            }
            return;
        }
        extra = extra.get(4 + size..).unwrap_or_default();
    }
}

/// Os sítios que as entradas ocupam. Nenhum programa põe duas no mesmo; uma bomba, sim.
#[derive(Default)]
pub(crate) struct Spans(Vec<(u64, u64)>);

impl Spans {
    pub fn add(&mut self, entry: &Entry) {
        let size = (HEADER + entry.raw_name.len()) as u64;
        let end = entry.at.saturating_add(size).saturating_add(entry.packed);
        self.0.push((entry.at, end));
    }

    pub fn overlap(mut self) -> bool {
        self.0.sort_unstable();
        self.0
            .windows(2)
            .any(|two| matches!(two, [(_, end), (next, _)] if next < end))
    }
}

/// O conteúdo de uma entrada, aos bocados. Só a memória da janela, por maior que seja.
pub(crate) struct Content<'f> {
    stream: Stream<'f>,
    /// `None` se está guardada sem compressão.
    inflate: Option<Box<DecompressorOxide>>,
    window: Vec<u8>,
    at: usize,
    ended: bool,
    crc: u32,
    expected: u32,
}

impl<'f> Content<'f> {
    pub fn open(file: &'f dyn ReadAt, entry: &Entry, out: &mut Out<'_>) -> Result<Self, Stop> {
        out.work(OPENING)?;
        if entry.encrypted() {
            return Err(Stop::Encrypted);
        }
        let mut header = [0; HEADER];
        fill(file, entry.at, &mut header)?;
        if !header.starts_with(LOCAL) {
            return Err(Stop::Broken);
        }
        let lengths = le16(&header, 26).zip(le16(&header, 28));
        let (name, extra) = lengths.ok_or(Stop::Broken)?;
        let start = entry.at + (HEADER as u64) + u64::from(name) + u64::from(extra);
        let end = start.checked_add(entry.packed);
        if end.is_none_or(|end| end > file.size()) {
            return Err(Stop::Broken);
        }
        let inflate = match entry.method {
            0 => None,
            8 => Some(Box::default()),
            _ => return Err(Stop::Broken),
        };
        Ok(Self {
            stream: Stream::new(file, start, entry.packed),
            inflate,
            window: vec![0; WINDOW],
            at: 0,
            ended: false,
            crc: u32::MAX,
            expected: entry.crc,
        })
    }

    /// Junta o próximo bocado a `to`. `false` no fim, com a soma já confirmada.
    pub fn next(&mut self, to: &mut Vec<u8>, out: &mut Out<'_>) -> Result<bool, Stop> {
        if self.ended {
            return Ok(false);
        }
        let start = to.len();
        match &mut self.inflate {
            None => {
                self.stream.more(out)?;
                to.extend_from_slice(self.stream.ready());
                self.stream.used = self.stream.buffer.len();
                self.ended = self.stream.done();
            }
            Some(inflate) => {
                while to.len() == start && !self.ended {
                    if self.stream.ready().is_empty() {
                        self.stream.more(out)?;
                    }
                    let mut flags = TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY;
                    if self.stream.left > 0 {
                        flags |= TINFL_FLAG_HAS_MORE_INPUT;
                    }
                    let input = self.stream.ready();
                    let window = &mut self.window;
                    let (status, read, written) =
                        decompress(inflate, input, window, self.at, flags);
                    let new = self.window.get(self.at..self.at + written);
                    to.extend_from_slice(new.ok_or(Stop::Broken)?);
                    self.stream.used += read;
                    self.at = (self.at + written) % WINDOW;
                    out.work(written)?;
                    match status {
                        TINFLStatus::Done => self.ended = true,
                        TINFLStatus::BlockBoundary => out.work(BLOCK)?,
                        TINFLStatus::HasMoreOutput => {}
                        TINFLStatus::NeedsMoreInput if self.stream.left > 0 => {}
                        _ => return Err(Stop::Broken),
                    }
                }
            }
        }
        let new = to.get(start..).unwrap_or_default();
        self.crc = crc(self.crc, new);
        if self.ended && !self.crc != self.expected {
            return Err(Stop::Broken);
        }
        Ok(true)
    }
}

/// O CRC-32 do ZIP (4.4.7): diz se o conteúdo é o que lá foi posto.
fn crc(mut crc: u32, bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = value >> 1 ^ if value & 1 == 1 { 0xedb8_8320 } else { 0 };
                bit += 1;
            }
            #[allow(clippy::indexing_slicing)]
            {
                table[index] = value;
            }
            index += 1;
        }
        table
    };
    for byte in bytes {
        let index = usize::from(crc as u8 ^ byte);
        crc = crc >> 8 ^ TABLE.get(index).copied().unwrap_or(0);
    }
    crc
}

/// Se o princípio do ficheiro diz que está cifrado. Para quando o diretório também está, e não se lê.
pub(crate) fn starts_encrypted(file: &dyn ReadAt) -> bool {
    let mut header = [0; HEADER];
    let read = fill(file, 0, &mut header).is_ok() && header.starts_with(LOCAL);
    read && le16(&header, 6).is_some_and(|flags| flags & ENCRYPTED != 0)
}
