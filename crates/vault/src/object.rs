//! Formato de um objeto: cabeçalho e segmentos de 1 MiB, cada um com a sua etiqueta.
//!
//! Construção STREAM sobre AES-256-GCM. O número do segmento e a marca de último entram no nonce,
//! por isso trocar, repetir, retirar ou cortar segmentos falha a autenticação. O cabeçalho e o
//! identificador do objeto entram na derivação da chave: alterá-los dá outra chave.

use std::io::{Read, Seek, SeekFrom, Write};

use aead_stream::{NewStream, Nonce, StreamBE32, StreamPrimitive};
use aes_gcm::{Aes256Gcm, KeyInit};
use hkdf::Hkdf;
use protocol::Id;
use sha2::{Digest as _, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::VaultError;

/// Conteúdo em claro de cada segmento, exceto o último, que pode ter menos.
pub(crate) const SEGMENT: usize = protocol::SEGMENT as usize;
pub(crate) const TAG: usize = 16;
const MAGIC: &[u8; 8] = b"FSVOBJ\x00\x01";
const SALT: usize = 32;
pub(crate) const HEADER: usize = MAGIC.len() + SALT;
const LABEL: &str = "forensight/vault/object/v1";

type Stream = StreamBE32<Aes256Gcm>;

/// Hash e tamanho do conteúdo em claro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digest {
    pub sha256: [u8; 32],
    pub size: u64,
}

#[derive(Default)]
struct Hasher {
    hash: Sha256,
    size: u64,
}

impl Hasher {
    fn update(&mut self, data: &[u8]) -> Result<(), VaultError> {
        self.hash.update(data);
        self.size = u64::try_from(data.len())
            .ok()
            .and_then(|length| self.size.checked_add(length))
            .ok_or(VaultError::TooLarge)?;
        Ok(())
    }

    fn finish(self) -> Digest {
        Digest {
            sha256: self.hash.finalize().into(),
            size: self.size,
        }
    }
}

/// O sal é de cada objeto, por isso a chave e o nonce também: nenhum par se repete.
fn stream(vault_key: &[u8; 32], object: Id, header: &[u8; HEADER]) -> Result<Stream, VaultError> {
    let info = [LABEL.as_bytes(), &[0], String::from(object).as_bytes()].concat();
    let mut derived = Zeroizing::new([0; 39]);
    Hkdf::<Sha256>::new(Some(header), vault_key)
        .expand(&info, derived.as_mut_slice())
        .map_err(|_| VaultError::Internal)?;
    let (key, nonce) = derived.split_at(32);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| VaultError::Internal)?;
    let nonce = Nonce::<Aes256Gcm, Stream>::try_from(nonce).map_err(|_| VaultError::Internal)?;
    Ok(Stream::from_aead(cipher, &nonce))
}

// Quem lê e escreve objetos é genérico, e compila-se na crate que o usa. A cifra fica nesta, que `tauri dev` também
// otimiza: sem isso, decifrava a 5 MB/s.

#[inline(never)]
fn encrypt(
    stream: &Stream,
    position: u32,
    last: bool,
    segment: &mut Vec<u8>,
) -> Result<(), VaultError> {
    stream
        .encrypt_in_place(position, last, &[], segment)
        .map_err(|_| VaultError::Internal)
}

#[inline(never)]
fn decrypt(
    stream: &Stream,
    position: u32,
    last: bool,
    segment: &mut Vec<u8>,
) -> Result<(), VaultError> {
    stream
        .decrypt_in_place(position, last, &[], segment)
        .map_err(|_| VaultError::Integrity)
}

/// Cifra um objeto à medida que o conteúdo chega. Usa a memória de um segmento.
pub struct ObjectWriter<W> {
    output: W,
    stream: Stream,
    position: u32,
    /// Nunca cresce: crescer deixaria uma cópia do conteúdo por apagar.
    segment: Zeroizing<Vec<u8>>,
    hasher: Hasher,
}

impl<W: Write> ObjectWriter<W> {
    /// Escreve o cabeçalho de um objeto novo.
    ///
    /// # Errors
    /// Se a escrita ou o gerador aleatório do sistema falharem.
    pub fn new(mut output: W, vault_key: &[u8; 32], object: Id) -> Result<Self, VaultError> {
        let mut header = [0; HEADER];
        let (magic, salt) = header.split_at_mut(MAGIC.len());
        magic.copy_from_slice(MAGIC);
        getrandom::fill(salt).map_err(|_| VaultError::Internal)?;
        output.write_all(&header)?;
        Ok(Self {
            output,
            stream: stream(vault_key, object, &header)?,
            position: 0,
            segment: Zeroizing::new(Vec::with_capacity(SEGMENT + TAG)),
            hasher: Hasher::default(),
        })
    }

    /// # Errors
    /// Se a escrita falhar. O objeto fica então inutilizável.
    pub fn write(&mut self, mut data: &[u8]) -> Result<(), VaultError> {
        self.hasher.update(data)?;
        while !data.is_empty() {
            // Um segmento cheio só sai quando há mais conteúdo: o último leva outra marca.
            if self.segment.len() == SEGMENT {
                self.flush(false)?;
                self.position = self.position.checked_add(1).ok_or(VaultError::TooLarge)?;
            }
            let room = SEGMENT.saturating_sub(self.segment.len()).min(data.len());
            let (now, later) = data.split_at(room);
            self.segment.extend_from_slice(now);
            data = later;
        }
        Ok(())
    }

    /// Fecha o objeto e devolve o hash do conteúdo, com a saída por tornar durável.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn finish(mut self) -> Result<(Digest, W), VaultError> {
        self.flush(true)?;
        self.output.flush()?;
        Ok((self.hasher.finish(), self.output))
    }

    fn flush(&mut self, last: bool) -> Result<(), VaultError> {
        encrypt(&self.stream, self.position, last, &mut self.segment)?;
        self.output.write_all(&self.segment)?;
        self.segment.clear();
        Ok(())
    }
}

/// Decifra um objeto do princípio ao fim, entregando cada segmento já autenticado.
///
/// O conteúdo só está completo se a função devolver sem erro.
///
/// # Errors
/// [`VaultError::Integrity`] se o objeto não for exatamente o que foi escrito, com esta chave e
/// este identificador; os de `sink`; e os de leitura.
pub fn read_object(
    mut input: impl Read,
    vault_key: &[u8; 32],
    object: Id,
    mut sink: impl FnMut(&[u8]) -> Result<(), VaultError>,
) -> Result<Digest, VaultError> {
    let mut header = [0; HEADER];
    if read_full(&mut input, &mut header)? != HEADER || !header.starts_with(MAGIC) {
        return Err(VaultError::Integrity);
    }
    let stream = stream(vault_key, object, &header)?;
    let mut hasher = Hasher::default();
    // Um byte a mais diz se há outro segmento a seguir.
    let mut buffer = Zeroizing::new(vec![0; SEGMENT + TAG + 1]);
    let mut segment = Zeroizing::new(Vec::with_capacity(SEGMENT + TAG));
    let mut carried = 0;
    let mut position: u32 = 0;
    loop {
        let (_, free) = buffer.split_at_mut(carried);
        let filled = carried.saturating_add(read_full(&mut input, free)?);
        let last = filled < buffer.len();
        let length = filled.min(SEGMENT + TAG);
        let (current, extra) = buffer.split_at(length);
        segment.extend_from_slice(current);
        let next = extra.first().copied().unwrap_or_default();
        decrypt(&stream, position, last, &mut segment)?;
        hasher.update(&segment)?;
        sink(&segment)?;
        segment.zeroize();
        if last {
            return Ok(hasher.finish());
        }
        if let Some(first) = buffer.first_mut() {
            *first = next;
        }
        carried = 1;
        position = position.checked_add(1).ok_or(VaultError::Integrity)?;
    }
}

/// Lê segmentos de um objeto por qualquer ordem. Cada um é autenticado antes de se entregar.
pub struct ObjectReader<R> {
    input: R,
    stream: Stream,
    last: u32,
    size: u64,
}

/// O que um segmento ocupa em disco.
const STORED: u64 = (SEGMENT + TAG) as u64;

impl<R: Read + Seek> ObjectReader<R> {
    /// Confirma o último segmento, que é o que diz onde o objeto acaba.
    ///
    /// # Errors
    /// [`VaultError::Integrity`] se o objeto estiver cortado, ou não for deste identificador e
    /// desta chave; e os de leitura.
    pub fn new(mut input: R, vault_key: &[u8; 32], object: Id) -> Result<Self, VaultError> {
        let mut header = [0; HEADER];
        if read_full(&mut input, &mut header)? != HEADER || !header.starts_with(MAGIC) {
            return Err(VaultError::Integrity);
        }
        let stored = input.seek(SeekFrom::End(0))?;
        let body = stored
            .checked_sub(HEADER as u64)
            .filter(|body| *body > 0)
            .ok_or(VaultError::Integrity)?;
        let count = body.div_ceil(STORED);
        let size = count
            .checked_mul(TAG as u64)
            .and_then(|tags| body.checked_sub(tags))
            .ok_or(VaultError::Integrity)?;
        let last = u32::try_from(count.saturating_sub(1)).map_err(|_| VaultError::Integrity)?;
        let mut reader = Self {
            input,
            stream: stream(vault_key, object, &header)?,
            last,
            size,
        };
        reader.segment(last)?;
        Ok(reader)
    }

    /// Bytes do conteúdo em claro.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// O conteúdo do segmento `index`: 1 MiB, ou o que sobrar no último.
    ///
    /// # Errors
    /// [`VaultError::Integrity`] se o segmento não existir ou se não for o que foi escrito; e os de
    /// leitura.
    pub fn segment(&mut self, index: u32) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        if index > self.last {
            return Err(VaultError::Integrity);
        }
        let position = u64::from(index)
            .checked_mul(STORED)
            .and_then(|position| position.checked_add(HEADER as u64))
            .ok_or(VaultError::Integrity)?;
        self.input.seek(SeekFrom::Start(position))?;
        // Só o que ele ocupa: apagar 1 MiB por cada ficheiro pequeno custa mais do que decifrá-lo.
        let before = u64::from(index).saturating_mul(SEGMENT as u64);
        let left = self.size.saturating_sub(before).min(SEGMENT as u64);
        let left = usize::try_from(left).map_err(|_| VaultError::TooLarge)?;
        // No último, um byte a mais: se o ficheiro cresceu depois de aberto, a autenticação falha.
        let spare = usize::from(index == self.last);
        let room = left.saturating_add(TAG).saturating_add(spare);
        let mut segment = Zeroizing::new(vec![0; room]);
        let read = read_full(&mut self.input, &mut segment)?;
        segment.truncate(read);
        decrypt(&self.stream, index, index == self.last, &mut segment)?;
        Ok(segment)
    }
}

/// Enche `buffer` até onde houver conteúdo e diz quanto leu.
fn read_full(input: &mut impl Read, buffer: &mut [u8]) -> Result<usize, VaultError> {
    let mut filled = 0;
    while let Some(free) = buffer.get_mut(filled..).filter(|free| !free.is_empty()) {
        match input.read(free) {
            Ok(0) => break,
            Ok(read) => filled = filled.saturating_add(read),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    fn id(last: u8) -> Id {
        Id::try_from(format!("0194f2c0-7a8a-4b00-a000-0000000000{last:02x}")).unwrap()
    }

    /// Conteúdo em que todos os segmentos são diferentes.
    fn content(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i / 251 + i) as u8).collect()
    }

    fn seal(content: &[u8], piece: usize) -> (Digest, Vec<u8>) {
        let mut writer = ObjectWriter::new(Vec::new(), &KEY, id(1)).unwrap();
        for piece in content.chunks(piece) {
            writer.write(piece).unwrap();
        }
        writer.finish().unwrap()
    }

    fn open(object: &[u8]) -> Result<(Digest, Vec<u8>), VaultError> {
        let mut content = Vec::new();
        let digest = read_object(object, &KEY, id(1), |piece| {
            content.extend_from_slice(piece);
            Ok(())
        })?;
        Ok((digest, content))
    }

    fn is_refused(object: &[u8]) -> bool {
        matches!(open(object), Err(VaultError::Integrity))
    }

    #[test]
    fn every_size_comes_back_equal_with_the_hash_of_the_content() {
        for size in [
            0,
            1,
            SEGMENT - 1,
            SEGMENT,
            SEGMENT + 1,
            3 * SEGMENT,
            3 * SEGMENT + 5,
        ] {
            let content = content(size);
            for piece in [99_991, 2 * SEGMENT] {
                let (digest, object) = seal(&content, piece);
                assert_eq!(digest.size, size as u64);
                assert_eq!(digest.sha256, <[u8; 32]>::from(Sha256::digest(&content)));
                let segments = size.div_ceil(SEGMENT).max(1);
                assert_eq!(object.len(), HEADER + size + segments * TAG);
                assert_eq!(open(&object).unwrap(), (digest, content.clone()), "{size}");
            }
        }
    }

    #[test]
    fn any_changed_bit_is_detected() {
        let (_, object) = seal(&content(200), 200);
        for index in 0..object.len() {
            for bit in 0..8 {
                let mut altered = object.clone();
                altered[index] ^= 1 << bit;
                assert!(is_refused(&altered), "{index}/{bit}");
            }
        }
        let (_, object) = seal(&content(2 * SEGMENT + 9), SEGMENT);
        for index in (HEADER..object.len()).step_by(SEGMENT / 3) {
            let mut altered = object.clone();
            altered[index] ^= 1;
            assert!(is_refused(&altered), "{index}");
        }
    }

    #[test]
    fn a_cut_or_longer_object_is_detected() {
        let (_, short) = seal(&content(50), 50);
        for length in 0..short.len() {
            assert!(is_refused(&short[..length]), "{length}");
        }
        // Os cortes entre segmentos, que deixam todos os restantes intactos.
        for size in [3 * SEGMENT, 3 * SEGMENT + 9] {
            let (_, object) = seal(&content(size), SEGMENT);
            for segments in 0..=3 {
                let cut = HEADER + segments * (SEGMENT + TAG);
                if cut < object.len() {
                    assert!(is_refused(&object[..cut]), "{segments}");
                }
            }
            assert!(is_refused(&[&object[..], &[0]].concat()));
            assert!(is_refused(&[&object[..], &object[HEADER..]].concat()));
        }
    }

    #[test]
    fn swapped_or_repeated_segments_are_detected() {
        let (_, object) = seal(&content(3 * SEGMENT), SEGMENT);
        let (header, body) = object.split_at(HEADER);
        let parts: Vec<_> = body.chunks(SEGMENT + TAG).collect();
        for order in [
            vec![1, 0, 2],
            vec![0, 2, 1],
            vec![2, 1, 0],
            vec![0, 0, 2],
            vec![0, 2],
            vec![0, 1, 1, 2],
        ] {
            let mut altered = header.to_vec();
            for index in &order {
                altered.extend_from_slice(parts[*index]);
            }
            assert!(is_refused(&altered), "{order:?}");
        }
        // Um segmento de outro objeto, com a mesma chave e o mesmo conteúdo.
        let (_, other) = seal(&content(3 * SEGMENT), SEGMENT);
        let mut altered = object.clone();
        altered[HEADER..HEADER + SEGMENT + TAG]
            .copy_from_slice(&other[HEADER..HEADER + SEGMENT + TAG]);
        assert!(is_refused(&altered));
    }

    /// O mesmo que a leitura seguida, por qualquer ordem, e com as mesmas recusas.
    #[test]
    fn segments_are_read_in_any_order_and_each_is_verified() {
        type Reader<'a> = ObjectReader<std::io::Cursor<&'a [u8]>>;
        fn reader(object: &[u8]) -> Result<Reader<'_>, VaultError> {
            Reader::new(std::io::Cursor::new(object), &KEY, id(1))
        }
        for size in [0, 1, SEGMENT, SEGMENT + 1, 3 * SEGMENT, 3 * SEGMENT + 5] {
            let content = content(size);
            let (_, object) = seal(&content, SEGMENT);
            let mut reader = reader(&object).unwrap();
            assert_eq!(reader.size(), size as u64);
            let parts: Vec<&[u8]> = if size == 0 {
                vec![&[]]
            } else {
                content.chunks(SEGMENT).collect()
            };
            for (index, part) in parts.iter().enumerate().rev() {
                assert!(
                    *reader.segment(index as u32).unwrap() == *part,
                    "{size}/{index}"
                );
            }
            let beyond = reader.segment(parts.len() as u32);
            assert!(matches!(beyond, Err(VaultError::Integrity)));
        }
        let (_, object) = seal(&content(2 * SEGMENT + 9), SEGMENT);
        // Cortado, mesmo entre segmentos, ou aumentado: vê-se logo ao abrir.
        for length in [
            0,
            7,
            HEADER,
            HEADER + 3,
            HEADER + SEGMENT + TAG,
            object.len() - 1,
        ] {
            let cut = reader(&object[..length]);
            assert!(matches!(cut, Err(VaultError::Integrity)), "{length}");
        }
        assert!(reader(&[&object[..], &[0]].concat()).is_err());
        // Alterado a meio: só falha esse segmento.
        let mut altered = object.clone();
        altered[HEADER + SEGMENT + TAG + 5] ^= 1;
        let mut damaged = reader(&altered).unwrap();
        assert!(damaged.segment(0).is_ok());
        assert!(matches!(damaged.segment(1), Err(VaultError::Integrity)));
        // Trocado de lugar.
        let mut swapped = object.clone();
        swapped.copy_within(HEADER..HEADER + SEGMENT + TAG, HEADER + SEGMENT + TAG);
        let mut reader = reader(&swapped).unwrap();
        assert!(matches!(reader.segment(1), Err(VaultError::Integrity)));
        for (key, object_id) in [(KEY, id(2)), ([8; 32], id(1))] {
            let wrong = Reader::new(std::io::Cursor::new(&object[..]), &key, object_id);
            assert!(matches!(wrong, Err(VaultError::Integrity)));
        }
    }

    /// Quem já o abriu não lê o último segmento de um ficheiro que entretanto cresceu ou foi cortado.
    #[test]
    fn an_object_that_changes_after_it_is_opened_is_refused() {
        for size in [0, 9, SEGMENT, SEGMENT + 9, 2 * SEGMENT] {
            let (_, object) = seal(&content(size), SEGMENT);
            let open = || {
                let input = std::io::Cursor::new(object.clone());
                ObjectReader::new(input, &KEY, id(1)).unwrap()
            };
            let mut same = open();
            assert!(same.segment(same.last).is_ok(), "{size}");
            for length in [object.len() - 1, object.len() + 1, object.len() + SEGMENT] {
                let mut changed = open();
                changed.input.get_mut().resize(length, 0);
                let last = changed.segment(changed.last);
                assert!(
                    matches!(last, Err(VaultError::Integrity)),
                    "{size}/{length}"
                );
            }
        }
    }

    #[test]
    fn an_object_only_opens_with_its_key_and_its_identifier() {
        let (_, object) = seal(b"prova", 5);
        let refused = |key: &[u8; 32], object_id| {
            matches!(
                read_object(&object[..], key, object_id, |_| Ok(())),
                Err(VaultError::Integrity)
            )
        };
        assert!(!refused(&KEY, id(1)));
        assert!(refused(&KEY, id(2)));
        assert!(refused(&[8; 32], id(1)));
        // O mesmo conteúdo nunca dá o mesmo objeto.
        assert_ne!(seal(b"prova", 5).1, object);
    }

    /// Um objeto selado hoje tem de abrir em qualquer versão futura. O valor foi confirmado com
    /// outra implementação de HKDF e AES-GCM.
    #[test]
    fn the_format_is_fixed() {
        let mut object = [&MAGIC[..], &[9; SALT]].concat();
        let header: [u8; HEADER] = object[..].try_into().unwrap();
        let mut segment = b"prova".to_vec();
        stream(&KEY, id(1), &header)
            .unwrap()
            .encrypt_in_place(0, true, &[], &mut segment)
            .unwrap();
        assert_eq!(
            hex::encode(&segment),
            "0f95b52a32756104e2e1cc62ea99dd9f2d618948e5"
        );
        object.extend(segment);
        assert_eq!(open(&object).unwrap().1, b"prova");
    }

    #[test]
    fn the_buffers_never_grow() {
        let mut writer = ObjectWriter::new(std::io::sink(), &KEY, id(1)).unwrap();
        let before = (writer.segment.as_ptr(), writer.segment.capacity());
        for _ in 0..5 {
            writer.write(&content(SEGMENT + 3)).unwrap();
        }
        assert_eq!((writer.segment.as_ptr(), writer.segment.capacity()), before);
    }
}
