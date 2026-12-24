//! O subconjunto do ZIP que o pacote usa: sem compressão, sem datas, por uma só ordem.
//!
//! Quem lê volta a gerar os cabeçalhos a partir do nome, do tamanho e do CRC, e compara todos os
//! bytes. Por isso não há duas formas de escrever o mesmo pacote, nem sítio onde esconder nada.

use std::{
    fmt,
    io::{self, Read, Write},
};

const LOCAL: usize = 30;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
/// 1 de janeiro de 1980, a primeira data do formato. O pacote não diz quando foi feito.
const DATE: u16 = 0x0021;
/// A partir daqui, o valor vai num campo ZIP64.
const LIMIT: u64 = 0xffff_ffff;
const PIECE: usize = 1024 * 1024;

/// Um ficheiro já escrito ou já lido.
#[derive(Debug)]
struct Entry {
    name: String,
    size: u64,
    crc: u32,
    offset: u64,
}

/// O campo de 32 bits, que não chega para tudo.
fn short(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn put16(out: &mut Vec<u8>, values: &[u16]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

fn put32(out: &mut Vec<u8>, values: &[u32]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

fn put64(out: &mut Vec<u8>, values: &[u64]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

const fn version(large: bool) -> u16 {
    if large { 45 } else { 20 }
}

/// Os nomes são constantes ou identificadores: cabem sempre em 16 bits.
fn length(bytes: usize) -> u16 {
    u16::try_from(bytes).unwrap_or(u16::MAX)
}

fn local_header(name: &str, size: u64, crc: u32) -> Vec<u8> {
    let large = size >= LIMIT;
    let size32 = if large { u32::MAX } else { short(size) };
    let mut out = Vec::with_capacity(LOCAL + name.len() + 20);
    put32(&mut out, &[LOCAL_SIGNATURE]);
    put16(&mut out, &[version(large), 0, 0, 0, DATE]);
    put32(&mut out, &[crc, size32, size32]);
    put16(&mut out, &[length(name.len()), if large { 20 } else { 0 }]);
    out.extend(name.as_bytes());
    if large {
        put16(&mut out, &[1, 16]);
        put64(&mut out, &[size, size]);
    }
    out
}

/// O índice no fim do ficheiro, que começa em `start`.
fn directory(entries: &[Entry], start: u64) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        let (large, far) = (entry.size >= LIMIT, entry.offset >= LIMIT);
        let mut extra = Vec::new();
        if large {
            put64(&mut extra, &[entry.size, entry.size]);
        }
        if far {
            put64(&mut extra, &[entry.offset]);
        }
        let size32 = short(entry.size);
        let extra_length = if extra.is_empty() { 0 } else { extra.len() + 4 };
        put32(&mut out, &[0x0201_4b50]);
        put16(&mut out, &[45, version(large || far), 0, 0, 0, DATE]);
        put32(&mut out, &[entry.crc, size32, size32]);
        put16(&mut out, &[length(entry.name.len()), length(extra_length)]);
        put16(&mut out, &[0, 0, 0]);
        put32(&mut out, &[0, short(entry.offset)]);
        out.extend(entry.name.as_bytes());
        if !extra.is_empty() {
            put16(&mut out, &[1, length(extra.len())]);
            out.extend(extra);
        }
    }
    let size = out.len() as u64;
    let count = entries.len() as u64;
    let count16 = u16::try_from(count).unwrap_or(u16::MAX);
    if count16 == u16::MAX || size >= LIMIT || start >= LIMIT {
        put32(&mut out, &[0x0606_4b50]);
        put64(&mut out, &[44]);
        put16(&mut out, &[45, 45]);
        put32(&mut out, &[0, 0]);
        put64(&mut out, &[count, count, size, start]);
        put32(&mut out, &[0x0706_4b50, 0]);
        put64(&mut out, &[start.saturating_add(size)]);
        put32(&mut out, &[1]);
    }
    put32(&mut out, &[0x0605_4b50]);
    put16(&mut out, &[0, 0, count16, count16]);
    put32(&mut out, &[short(size), short(start)]);
    put16(&mut out, &[0]);
    out
}

/// Escreve os ficheiros uns a seguir aos outros. O CRC só se sabe no fim de cada um: fica a zero no
/// cabeçalho local, e [`ZipWriter::finish`] devolve o que falta corrigir.
pub(crate) struct ZipWriter<W> {
    pub(crate) output: W,
    position: u64,
    entries: Vec<Entry>,
    current: Option<(crc32fast::Hasher, u64)>,
}

fn misuse(text: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, text)
}

impl<W: Write> ZipWriter<W> {
    pub(crate) fn new(output: W) -> Self {
        Self {
            output,
            position: 0,
            entries: Vec::new(),
            current: None,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.output.write_all(bytes)?;
        self.position = self.position.saturating_add(bytes.len() as u64);
        Ok(())
    }

    /// Começa um ficheiro. O anterior tem de estar completo.
    pub(crate) fn start(&mut self, name: &str, size: u64) -> io::Result<()> {
        self.close()?;
        self.entries.push(Entry {
            name: name.to_owned(),
            size,
            crc: 0,
            offset: self.position,
        });
        self.current = Some((crc32fast::Hasher::new(), size));
        self.put(&local_header(name, size, 0))
    }

    /// O que falta escrever do ficheiro atual.
    pub(crate) fn missing(&self) -> u64 {
        self.current.as_ref().map_or(0, |(_, missing)| *missing)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let (crc, missing) = self.current.as_mut().ok_or_else(|| misuse("no file"))?;
        *missing = missing
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| misuse("file longer than declared"))?;
        crc.update(bytes);
        self.put(bytes)
    }

    fn close(&mut self) -> io::Result<()> {
        if let Some((crc, missing)) = self.current.take() {
            if missing > 0 {
                return Err(misuse("file shorter than declared"));
            }
            if let Some(entry) = self.entries.last_mut() {
                entry.crc = crc.finalize();
            }
        }
        Ok(())
    }

    /// Escreve o índice. Devolve a saída e, para cada ficheiro, onde está o CRC por corrigir.
    pub(crate) fn finish(mut self) -> io::Result<(W, Vec<(u64, u32)>)> {
        self.close()?;
        let directory = directory(&self.entries, self.position);
        self.put(&directory)?;
        let crcs = self.entries.iter();
        let crcs = crcs.map(|entry| (entry.offset.saturating_add(14), entry.crc));
        Ok((self.output, crcs.collect()))
    }
}

/// Porque um pacote não se conseguiu ler.
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    /// Acaba antes do que devia.
    Truncated,
    /// Não é um ZIP como o que o produto escreve.
    Malformed,
    /// O conteúdo de um ficheiro não é o que foi escrito.
    Altered(String),
    /// Tem mais alguma coisa depois do fim.
    Trailing,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "read failed: {error}"),
            Self::Truncated => f.write_str("package is truncated"),
            Self::Malformed => f.write_str("not a package written by the product"),
            Self::Altered(name) => write!(f, "{name} is not what was written"),
            Self::Trailing => f.write_str("unexpected content after the end"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Self::Truncated
        } else {
            Self::Io(error)
        }
    }
}

/// Lê um pacote do princípio ao fim, sem voltar atrás.
pub struct ZipReader<R> {
    input: R,
    /// Num pacote cifrado não se pode voltar atrás para corrigir o CRC do cabeçalho local.
    local_crc: bool,
    position: u64,
    entries: Vec<Entry>,
}

impl<R: Read> ZipReader<R> {
    /// `sealed` se o ZIP vinha cifrado.
    pub fn new(input: R, sealed: bool) -> Self {
        Self {
            input,
            local_crc: !sealed,
            position: 0,
            entries: Vec::new(),
        }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], ReadError> {
        let mut bytes = [0; N];
        self.input.read_exact(&mut bytes)?;
        self.position = self.position.saturating_add(N as u64);
        Ok(bytes)
    }

    /// Lê o ficheiro seguinte, que tem de se chamar `name`, e entrega-o aos poucos. Só está
    /// confirmado se a função devolver sem erro. Devolve o tamanho.
    ///
    /// # Errors
    /// Se não for exatamente o que o produto escreveria, se a leitura falhar, ou os de `sink`.
    pub fn read<E: From<ReadError>>(
        &mut self,
        name: &str,
        mut sink: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<u64, E> {
        let offset = self.position;
        let (size, stored) = self.header(name)?;
        let mut crc = crc32fast::Hasher::new();
        let mut left = size;
        let mut buffer = vec![0; PIECE.min(usize::try_from(size).unwrap_or(PIECE))];
        while left > 0 {
            let wanted = usize::try_from(left).unwrap_or(usize::MAX);
            let wanted = wanted.min(buffer.len());
            let piece = buffer.get_mut(..wanted).ok_or(ReadError::Malformed)?;
            self.input.read_exact(piece).map_err(ReadError::from)?;
            crc.update(piece);
            sink(piece)?;
            left = left.saturating_sub(wanted as u64);
        }
        self.position = self.position.saturating_add(size);
        let crc = crc.finalize();
        if stored != if self.local_crc { crc } else { 0 } {
            return Err(ReadError::Altered(name.to_owned()).into());
        }
        self.entries.push(Entry {
            name: name.to_owned(),
            size,
            crc,
            offset,
        });
        Ok(size)
    }

    /// Devolve o tamanho e o CRC que o cabeçalho local diz.
    fn header(&mut self, name: &str) -> Result<(u64, u32), ReadError> {
        let fixed: [u8; LOCAL] = self.take()?;
        let field = |at: usize| {
            let bytes = fixed.get(at..at.saturating_add(4));
            let bytes = bytes.and_then(|bytes| bytes.try_into().ok());
            bytes.map(u32::from_le_bytes).ok_or(ReadError::Malformed)
        };
        let (crc, size) = (field(14)?, field(18)?);
        let mut found = fixed.to_vec();
        // Só se lê o nome que se espera: um maior falha na comparação.
        let mut rest = vec![0; name.len()];
        self.input.read_exact(&mut rest)?;
        found.append(&mut rest);
        let mut size = u64::from(size);
        if size == LIMIT {
            let extra: [u8; 20] = self.take()?;
            found.extend(extra);
            let [_, _, _, _, rest @ ..] = extra;
            let (first, _) = rest.split_at(8);
            size = u64::from_le_bytes(first.try_into().map_err(|_| ReadError::Malformed)?);
        }
        self.position = self.position.saturating_add(name.len() as u64);
        if found == local_header(name, size, crc) {
            Ok((size, crc))
        } else {
            Err(ReadError::Malformed)
        }
    }

    /// Confirma o índice e que não há mais nada.
    ///
    /// # Errors
    /// Se o índice não for o dos ficheiros lidos, ou se a leitura falhar.
    pub fn finish(mut self) -> Result<(), ReadError> {
        let expected = directory(&self.entries, self.position);
        let mut found = vec![0; expected.len()];
        self.input.read_exact(&mut found)?;
        if found != expected {
            return Err(ReadError::Malformed);
        }
        let mut more = Vec::new();
        self.input.take(1).read_to_end(&mut more)?;
        if more.is_empty() {
            Ok(())
        } else {
            Err(ReadError::Trailing)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_offsets_above_four_gigabytes_use_zip64() {
        let entry = |name: &str, size, offset| Entry {
            name: name.to_owned(),
            size,
            crc: 7,
            offset,
        };
        // Um só byte abaixo do limite não precisa.
        assert_eq!(local_header("a", LIMIT - 1, 7).len(), LOCAL + 1);
        let header = local_header("a", LIMIT, 7);
        assert_eq!(header.len(), LOCAL + 1 + 20);
        let mut reader = ZipReader::new(header.as_slice(), false);
        assert_eq!(reader.header("a").unwrap(), (LIMIT, 7));
        assert_eq!(reader.position, header.len() as u64);

        let plain = directory(&[entry("a", 1, 0)], 40).len();
        assert_eq!(directory(&[entry("a", LIMIT, 0)], 40).len(), plain + 20);
        assert_eq!(directory(&[entry("a", 1, LIMIT)], 40).len(), plain + 12);
        assert_eq!(directory(&[entry("a", LIMIT, LIMIT)], 40).len(), plain + 28);
        // O registo final alargado e o seu localizador.
        assert_eq!(directory(&[entry("a", 1, 0)], LIMIT).len(), plain + 56 + 20);
        let many = |count| {
            let entries: Vec<_> = (0..count).map(|_| entry("a", 1, 0)).collect();
            directory(&entries, 40).len() - count * 47
        };
        assert_eq!(many(65_534), 22);
        assert_eq!(many(65_535), 22 + 56 + 20);
    }
}
