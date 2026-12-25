//! As cópias cifradas que o WhatsApp do Android guarda (`crypt14` e `crypt15`), abertas com a chave que a
//! pessoa deu.
//!
//! O formato não está publicado: é o que o `wa-crypt-tools` e o `WhatsApp-Chat-Exporter` abrem. Um cabeçalho
//! em Protocol Buffers, com o vetor inicial, e depois AES-256-GCM. O vetor tem 16 bytes e a cópia pode ter
//! centenas de MB, por isso não serve o `aes-gcm`, que quer tudo na memória. Nada aqui tenta adivinhar
//! uma chave.

use std::fmt;

use aes::{Aes256, Block, cipher::BlockCipherEncrypt as _};
use ctr::{
    Ctr32BE,
    cipher::{KeyIvInit as _, StreamCipher as _},
};
use ghash::{GHash, universal_hash::UniversalHash as _};
use hkdf::hmac::{Hmac, Mac as _};
use sha2::Sha256;
use zeroize::Zeroizing;

const BLOCK: usize = 16;
/// O que o Java põe antes de uma lista de bytes. Depois vem o tamanho, em 4 bytes, e os bytes.
const JAVA_BYTES: &[u8] =
    b"\xac\xed\x00\x05ur\x00\x02[B\xac\xf3\x17\xf8\x06\x08T\xe0\x02\x00\x00xp";

/// O princípio de uma cópia: diz com que se decifra o resto, e onde ele começa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyHeader {
    iv: [u8; BLOCK],
    /// Só numa `crypt14`: diz qual é a sua chave.
    salt: Option<[u8; 32]>,
    /// Bytes que ocupa.
    pub length: usize,
}

impl CopyHeader {
    /// `None` se não for o de uma `crypt14` ou `crypt15`.
    #[must_use]
    pub fn read(data: &[u8]) -> Option<Self> {
        let (&first, &second) = (data.first()?, data.get(1)?);
        let mut length = usize::from(first);
        let mut start = 1;
        // Até 255 o tamanho está num só byte, e as mensagens têm a seguir um byte a 1. Escrito como o
        // Protocol Buffers o faz dá o mesmo, menos para tamanhos maiores.
        if first >= 0x80 && !matches!(second, 1 | 8) {
            length = usize::from(first & 0x7f) | usize::from(second) << 7;
            start = 2;
        }
        if data.get(start) == Some(&1) {
            start += 1;
        }
        let end = start.checked_add(length)?;
        let mut header = data.get(start..end)?;
        let (mut found, mut salt) = (None, None);
        while let Some((field, value)) = field(&mut header)? {
            // `C14Cipher` e `C15IV`. O resto diz a versão da aplicação e outras coisas que não se usam.
            if !matches!(field, 2 | 3) {
                continue;
            }
            let mut inner = value;
            while let Some((number, value)) = self::field(&mut inner)? {
                match (field, number) {
                    (2, 3) => salt = Some(value.try_into().ok()?),
                    (2, 5) | (3, 1) => found = Some((field, value.try_into().ok()?)),
                    _ => {}
                }
            }
        }
        let (field, iv) = found?;
        Some(Self {
            iv,
            salt: if field == 2 { Some(salt?) } else { None },
            length: end,
        })
    }
}

/// Tira um campo de `data`, com o conteúdo vazio se for um número. `Some(None)` no fim, `None` se não se
/// percebe.
#[allow(clippy::option_option)]
fn field<'a>(data: &mut &'a [u8]) -> Option<Option<(u64, &'a [u8])>> {
    if data.is_empty() {
        return Some(None);
    }
    let tag = varint(data)?;
    let size = match tag & 7 {
        0 => {
            varint(data)?;
            0
        }
        1 => 8,
        2 => usize::try_from(varint(data)?).ok()?,
        5 => 4,
        _ => return None,
    };
    let (value, rest) = data.split_at_checked(size)?;
    *data = rest;
    Some(Some((tag >> 3, value)))
}

fn varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// A chave que a pessoa deu.
pub enum CopyKey {
    /// Do ficheiro `key`, para `crypt14`. O sal diz de que cópias é.
    Crypt14 {
        salt: [u8; 32],
        key: Zeroizing<[u8; 32]>,
    },
    /// A de 64 algarismos, ou o ficheiro `encrypted_backup.key`, para `crypt15`.
    Crypt15(Zeroizing<[u8; 32]>),
}

impl fmt::Debug for CopyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Crypt14 { .. } => "CopyKey(crypt14)",
            Self::Crypt15(_) => "CopyKey(crypt15)",
        })
    }
}

impl CopyKey {
    /// Os 64 algarismos hexadecimais que o WhatsApp mostra, com ou sem espaços. `None` se não o forem.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let digits = Zeroizing::new(
            text.bytes()
                .filter(|byte| !byte.is_ascii_whitespace() && *byte != b'-')
                .collect::<Vec<_>>(),
        );
        let mut key = Zeroizing::new([0; 32]);
        hex::decode_to_slice(&*digits, key.as_mut_slice()).ok()?;
        Some(Self::Crypt15(key))
    }

    /// Um dos dois ficheiros de chave que o WhatsApp guarda. `None` se não for nenhum.
    #[must_use]
    pub fn from_file(file: &[u8]) -> Option<Self> {
        let (size, content) = file.strip_prefix(JAVA_BYTES)?.split_first_chunk()?;
        if usize::try_from(u32::from_be_bytes(*size)).ok()? != content.len() {
            return None;
        }
        if let Ok(key) = <[u8; 32]>::try_from(content) {
            return Some(Self::Crypt15(Zeroizing::new(key)));
        }
        // Versão (2 e 1), sal (32), outro sal (16), um hash (32), zeros (16) e a chave (32).
        let content: &[u8; 131] = content.try_into().ok()?;
        Some(Self::Crypt14 {
            salt: content.get(3..35)?.try_into().ok()?,
            key: Zeroizing::new(*content.last_chunk()?),
        })
    }

    /// A chave com que se cifrou uma cópia com este cabeçalho. `None` se é de outra.
    fn for_copy(&self, header: &CopyHeader) -> Option<Zeroizing<[u8; 32]>> {
        match (self, header.salt) {
            (Self::Crypt14 { salt, key }, Some(expected)) if *salt == expected => Some(key.clone()),
            (Self::Crypt15(root), None) => {
                let first = Zeroizing::new(hmac(&[0; 32], root.as_slice())?);
                Some(Zeroizing::new(hmac(&first, b"backup encryption\x01")?))
            }
            _ => None,
        }
    }
}

fn hmac(key: &[u8; 32], message: &[u8]) -> Option<[u8; 32]> {
    let mut mac = <Hmac<Sha256> as ghash::universal_hash::KeyInit>::new_from_slice(key).ok()?;
    mac.update(message);
    Some(mac.finalize().into_bytes().into())
}

/// Decifra uma cópia por partes. O que sai só é de confiança depois de [`CopyCipher::confirms`].
pub struct CopyCipher {
    stream: Ctr32BE<Aes256>,
    hash: GHash,
    /// O que ainda não enche um bloco.
    pending: Vec<u8>,
    /// Bytes já decifrados.
    size: u64,
    /// Com que a etiqueta está cifrada.
    mask: [u8; BLOCK],
}

impl CopyCipher {
    /// `None` se a chave não for desta cópia. Numa `crypt15`, isso só se sabe no fim.
    #[must_use]
    pub fn new(header: &CopyHeader, key: &CopyKey) -> Option<Self> {
        let key = key.for_copy(header)?;
        let cipher = <Aes256 as aes::cipher::KeyInit>::new((&*key).into());
        let mut subkey = Block::default();
        cipher.encrypt_block(&mut subkey);
        let hash = GHash::new(&subkey);
        // Um vetor que não tem 12 bytes passa antes pelo GHASH, com o seu tamanho em bits.
        let mut first = hash.clone();
        first.update(&[header.iv.into(), lengths(BLOCK as u64)]);
        let first = first.finalize();
        let mut mask = first;
        cipher.encrypt_block(&mut mask);
        let mut counter: [u8; BLOCK] = first.into();
        if let Some(last) = counter.last_chunk_mut::<4>() {
            *last = u32::from_be_bytes(*last).wrapping_add(1).to_be_bytes();
        }
        Some(Self {
            stream: Ctr32BE::new((&*key).into(), (&counter).into()),
            hash,
            pending: Vec::with_capacity(BLOCK),
            size: 0,
            mask: mask.into(),
        })
    }

    /// Decifra o pedaço seguinte.
    pub fn decrypt(&mut self, data: &mut [u8]) {
        let mut rest = &*data;
        if !self.pending.is_empty() {
            let missing = BLOCK.saturating_sub(self.pending.len()).min(rest.len());
            let (now, later) = rest.split_at(missing);
            self.pending.extend_from_slice(now);
            rest = later;
            if self.pending.len() == BLOCK {
                self.hash.update_padded(&self.pending);
                self.pending.clear();
            }
        }
        let (whole, left) = rest.split_at(rest.len() - rest.len() % BLOCK);
        self.hash.update_padded(whole);
        self.pending.extend_from_slice(left);
        self.size = self.size.saturating_add(data.len() as u64);
        self.stream.apply_keystream(data);
    }

    /// Se esta é a etiqueta de tudo o que se decifrou até agora: a chave é a certa, e nada foi alterado.
    #[must_use]
    pub fn confirms(&self, tag: &[u8; BLOCK]) -> bool {
        let mut hash = self.hash.clone();
        hash.update_padded(&self.pending);
        hash.update(&[lengths(self.size)]);
        let found: [u8; BLOCK] = hash.finalize().into();
        let found = found.iter().zip(&self.mask).map(|(byte, mask)| byte ^ mask);
        found.eq(tag.iter().copied())
    }
}

/// O último bloco do GHASH: nenhum dado só autenticado, e `size` bytes cifrados.
fn lengths(size: u64) -> ghash::Block {
    (u128::from(size) * 8).to_be_bytes().into()
}

#[cfg(test)]
mod tests {
    use aes_gcm::{
        AesGcm, KeyInit as _,
        aead::{AeadInOut as _, consts::U16},
    };

    use super::*;

    const IV: [u8; 16] = [0xf1; 16];

    fn java(content: &[u8]) -> Vec<u8> {
        let size = u32::try_from(content.len()).unwrap().to_be_bytes();
        [JAVA_BYTES, &size, content].concat()
    }

    fn message(field: u8, content: &[u8]) -> Vec<u8> {
        let tag = [field << 3 | 2, u8::try_from(content.len()).unwrap()];
        [&tag, content].concat()
    }

    fn crypt14(salt: u8) -> Vec<u8> {
        let cipher = [
            message(1, &[0, 1]),
            message(2, &[2]),
            message(3, &[salt; 32]),
            message(4, &[5; 16]),
            message(5, &IV),
        ]
        .concat();
        let info = message(4, &[b'x'; 100]);
        let body = [&[8, 1][..], &message(2, &cipher), &info].concat();
        [&[u8::try_from(body.len()).unwrap(), 1][..], &body].concat()
    }

    fn crypt15() -> Vec<u8> {
        let body = [&[8, 1][..], &message(3, &message(1, &IV))].concat();
        [&[u8::try_from(body.len()).unwrap(), 1][..], &body].concat()
    }

    #[test]
    fn the_headers_have_the_places_that_other_tools_know() {
        let data = [crypt14(7), vec![0xaa; 40]].concat();
        // As posições que o `WhatsApp-Chat-Exporter` usa.
        assert_eq!((&data[15..47], &data[67..83]), (&[7; 32][..], &IV[..]));
        let header = CopyHeader::read(&data).unwrap();
        assert_eq!((header.iv, header.salt), (IV, Some([7; 32])));
        assert_eq!(header.length, data.len() - 40);

        let data = [crypt15(), vec![0xaa; 40]].concat();
        assert_eq!(data[8..24], IV);
        let header = CopyHeader::read(&data).unwrap();
        assert_eq!((header.iv, header.salt), (IV, None));
        assert_eq!(header.length, usize::from(data[0]) + 2);
        // A `wa.db` não tem o byte a 1.
        let contacts = [&data[..1], &data[2..]].concat();
        assert_eq!(
            CopyHeader::read(&contacts).unwrap().length,
            header.length - 1
        );

        // Um cabeçalho maior do que 255 bytes.
        let body = [
            &[8, 1][..],
            &message(3, &message(1, &IV)),
            &message(4, &[1; 127]),
        ]
        .concat();
        let body = [body, message(5, &[1; 127])].concat();
        let size = [(body.len() & 0x7f) as u8 | 0x80, (body.len() >> 7) as u8, 1];
        let header = CopyHeader::read(&[&size[..], &body].concat()).unwrap();
        assert_eq!(header.length, 3 + body.len());

        for cut in 0..data.len() - 40 {
            assert_eq!(CopyHeader::read(&data[..cut]), None, "{cut}");
        }
        assert_eq!(
            CopyHeader::read(b"SQLite format 3\0 e o resto da base"),
            None
        );
    }

    #[test]
    fn keys_come_from_the_digits_or_from_the_files() {
        let digits = "00112233 44556677-8899AABB ccddeeff 00112233 44556677 8899aabb ccddeeff";
        assert!(matches!(
            CopyKey::from_text(digits),
            Some(CopyKey::Crypt15(_))
        ));
        for bad in ["", "0011", &digits[1..], &digits.replace('0', "g")] {
            assert!(CopyKey::from_text(bad).is_none(), "{bad}");
        }
        let file = java(&[&[0, 1, 2][..], &[7; 32], &[0; 64], &[9; 32]].concat());
        // O ficheiro verdadeiro tem 158 bytes, e o sal e a chave aqui.
        assert_eq!(
            (file.len(), &file[30..62], &file[126..]),
            (158, &[7; 32][..], &[9; 32][..])
        );
        assert!(matches!(
            CopyKey::from_file(&file),
            Some(CopyKey::Crypt14 { .. })
        ));
        let root = java(&[3; 32]);
        assert!(matches!(
            CopyKey::from_file(&root),
            Some(CopyKey::Crypt15(_))
        ));
        for bad in [&file[1..], &file[..157], &java(&[1; 40]), &[]] {
            assert!(CopyKey::from_file(bad).is_none());
        }
        let other = CopyHeader::read(&crypt14(8)).unwrap();
        let key = CopyKey::from_file(&file).unwrap();
        assert!(CopyCipher::new(&other, &key).is_none());
        // Uma chave de um formato não serve o outro.
        let fifteen = CopyHeader::read(&crypt15()).unwrap();
        assert!(CopyCipher::new(&fifteen, &key).is_none());
        assert_eq!(format!("{key:?}"), "CopyKey(crypt14)");
    }

    /// Contra o `aes-gcm`, que é outra implementação do mesmo modo.
    #[test]
    fn what_was_encrypted_comes_back_in_any_pieces_and_only_with_the_key() {
        let root = CopyKey::from_file(&java(&[3; 32])).unwrap();
        let header = CopyHeader::read(&crypt15()).unwrap();
        // Calculada à parte, com o `hmac` do Python.
        let key = root.for_copy(&header).unwrap();
        assert_eq!(
            hex::encode(key.as_slice()),
            "44fb36039fcd7d6b0f3dece88e2053732f3415cae14d384769acb3f2ac667535"
        );
        let cipher = AesGcm::<Aes256, U16>::new((&*key).into());
        for size in [0, 1, 15, 16, 17, 1000] {
            let plain: Vec<_> = (0..size).map(|i| i as u8).collect();
            let mut sealed = plain.clone();
            let tag = cipher.encrypt_inout_detached(&IV.into(), &[], sealed.as_mut_slice().into());
            let tag: [u8; 16] = tag.unwrap().into();
            for step in [1, 7, 16, 33, 1000] {
                let mut opening = CopyCipher::new(&header, &root).unwrap();
                let mut found = sealed.clone();
                for part in found.chunks_mut(step) {
                    opening.decrypt(part);
                }
                assert_eq!(found, plain);
                assert!(opening.confirms(&tag), "{size} {step}");
                assert!(!opening.confirms(&[0; 16]));
                opening.decrypt(&mut [0]);
                assert!(!opening.confirms(&tag));
            }
        }
        let other = CopyKey::Crypt15(Zeroizing::new([4; 32]));
        let mut opening = CopyCipher::new(&header, &other).unwrap();
        opening.decrypt(&mut [0; 16]);
        assert!(!opening.confirms(&[0; 16]));
    }
}
