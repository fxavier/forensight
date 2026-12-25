//! As chaves de um backup cifrado de iPhone, abertas com a palavra-passe que a pessoa deu.
//!
//! O formato é da Apple: a palavra-passe abre as chaves das classes de proteção, e cada uma delas abre
//! as chaves dos ficheiros dessa classe. Nada aqui tenta adivinhar uma palavra-passe.

use std::fmt;

use aes::{
    Aes256, Block,
    cipher::{BlockCipherDecrypt as _, KeyInit as _},
};
use aes_gcm::{Aes256Gcm, Nonce, aead::AeadInOut as _};
use aes_kw::KwAes256;
use hkdf::Hkdf;
use pbkdf2::pbkdf2_hmac;
use sha1::Sha1;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::user_key::{KeyError, random};

const SEAL: &[u8] = b"forensight/backup-keys/v1";
const SALT: usize = 32;
/// Uma chave de 32 bytes, cifrada com o AES Key Wrap.
const WRAPPED: usize = 40;
/// Ao todo. O iPhone usa 10 milhões, e isto não se cancela a meio: um backup feito para prender o broker
/// não o consegue por mais do que o dobro do tempo de um verdadeiro.
const MAX_ROUNDS: u32 = 20_000_000;
/// As classes de proteção são onze.
const MAX_CLASSES: usize = 64;
/// A chave da classe foi cifrada com a palavra-passe, e só com ela.
const WITH_PASSWORD: u32 = 2;

/// Bytes de um bloco da cifra dos ficheiros.
pub const BACKUP_BLOCK: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupError {
    /// Não é o que um iPhone escreve.
    Malformed,
    /// A palavra-passe não abre nenhuma chave.
    WrongPassword,
}

/// As chaves das classes, em claro. São apagadas ao serem largadas.
pub struct BackupKeys(Vec<(u32, Zeroizing<[u8; 32]>)>);

impl fmt::Debug for BackupKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BackupKeys({})", self.0.len())
    }
}

impl BackupKeys {
    /// Abre a `BackupKeyBag` do `Manifest.plist`. Demora segundos: a Apple fê-la lenta de propósito.
    ///
    /// # Errors
    /// [`BackupError`].
    pub fn unlock(keybag: &[u8], password: &[u8]) -> Result<Self, BackupError> {
        let keybag = Keybag::read(keybag).ok_or(BackupError::Malformed)?;
        let mut stretched = Zeroizing::new([0; 32]);
        let password = match keybag.first {
            Some((salt, rounds)) => {
                pbkdf2_hmac::<Sha256>(password, salt, rounds, stretched.as_mut_slice());
                stretched.as_slice()
            }
            // Antes do iOS 10.2.
            None => password,
        };
        let mut key = Zeroizing::new([0; 32]);
        let (salt, rounds) = keybag.second;
        pbkdf2_hmac::<Sha1>(password, salt, rounds, key.as_mut_slice());
        let classes = keybag.classes.iter();
        let opened: Vec<_> = classes
            .filter_map(|(class, wrapped)| Some((*class, unwrap(&key, wrapped)?)))
            .collect();
        if opened.is_empty() {
            return Err(BackupError::WrongPassword);
        }
        Ok(Self(opened))
    }

    /// A chave de um ficheiro, ou do `Manifest.db`: o número da classe e a chave cifrada com ela.
    /// `None` se a classe não se abriu, ou se a chave foi alterada.
    #[must_use]
    pub fn file_key(&self, wrapped: &[u8]) -> Option<BackupFileKey> {
        let (class, wrapped) = wrapped.split_first_chunk()?;
        let class = u32::from_le_bytes(*class);
        let (_, key) = self.0.iter().find(|(known, _)| *known == class)?;
        Some(BackupFileKey(unwrap(key, wrapped)?))
    }

    /// Cifra as chaves para se guardarem com o caso, para não se voltar a pedir a palavra-passe.
    ///
    /// # Errors
    /// Se o gerador aleatório do sistema falhar.
    pub fn seal(&self, vault_key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
        let salt: [u8; SALT] = random()?;
        let (cipher, nonce) = sealing(vault_key, &salt)?;
        // Com lugar para a etiqueta: crescer deixaria uma cópia por apagar.
        let mut buffer = Zeroizing::new(Vec::with_capacity(self.0.len() * 36 + 16));
        for (class, key) in &self.0 {
            buffer.extend_from_slice(&class.to_le_bytes());
            buffer.extend_from_slice(key.as_slice());
        }
        cipher
            .encrypt_in_place(&nonce, &[], &mut *buffer)
            .map_err(|_| KeyError::Internal)?;
        Ok([salt.as_slice(), &buffer].concat())
    }

    /// # Errors
    /// [`KeyError::Rejected`] se não forem deste caso, ou se foram alteradas.
    pub fn open(vault_key: &[u8; 32], sealed: &[u8]) -> Result<Self, KeyError> {
        let (salt, sealed) = sealed.split_first_chunk().ok_or(KeyError::Rejected)?;
        let (cipher, nonce) = sealing(vault_key, salt)?;
        let mut buffer = Zeroizing::new(sealed.to_vec());
        cipher
            .decrypt_in_place(&nonce, &[], &mut *buffer)
            .map_err(|_| KeyError::Rejected)?;
        let (entries, rest) = buffer.as_chunks::<36>();
        if !rest.is_empty() {
            return Err(KeyError::Rejected);
        }
        let entries = entries.iter().filter_map(|entry| {
            let (class, key) = entry.split_first_chunk()?;
            let key = <[u8; 32]>::try_from(key).ok()?;
            Some((u32::from_le_bytes(*class), Zeroizing::new(key)))
        });
        Ok(Self(entries.collect()))
    }
}

fn sealing(
    vault_key: &[u8; 32],
    salt: &[u8; SALT],
) -> Result<
    (
        Aes256Gcm,
        Nonce<<Aes256Gcm as aes_gcm::aead::AeadCore>::NonceSize>,
    ),
    KeyError,
> {
    let mut derived = Zeroizing::new([0; 44]);
    Hkdf::<Sha256>::new(Some(salt), vault_key)
        .expand(SEAL, derived.as_mut_slice())
        .map_err(|_| KeyError::Internal)?;
    let (key, nonce) = derived.split_at(32);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| KeyError::Internal)?;
    let nonce = Nonce::try_from(nonce).map_err(|_| KeyError::Internal)?;
    Ok((cipher, nonce))
}

/// `None` se a chave não for esta: o AES Key Wrap confirma-o.
fn unwrap(key: &[u8; 32], wrapped: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
    if wrapped.len() != WRAPPED {
        return None;
    }
    let mut opened = Zeroizing::new([0; 32]);
    KwAes256::new(key.into())
        .unwrap_key(wrapped, opened.as_mut_slice())
        .ok()?;
    Some(opened)
}

/// A chave de um ficheiro de um backup.
pub struct BackupFileKey(Zeroizing<[u8; 32]>);

impl From<[u8; 32]> for BackupFileKey {
    fn from(key: [u8; 32]) -> Self {
        Self(Zeroizing::new(key))
    }
}

impl BackupFileKey {
    /// Decifra blocos seguidos (AES-256-CBC). `before` é o bloco cifrado que está antes deles, ou zeros
    /// no princípio do ficheiro. O que sobrar de um bloco incompleto fica como está.
    ///
    /// O formato da Apple não autentica: de que os bytes são os que foram selados sabe o cofre.
    pub fn decrypt(&self, before: &[u8; BACKUP_BLOCK], data: &mut [u8]) {
        let cipher = Aes256::new((&*self.0).into());
        let mut before = *before;
        for block in data.as_chunks_mut::<BACKUP_BLOCK>().0 {
            let current = *block;
            let mut plain = Block::from(current);
            cipher.decrypt_block(&mut plain);
            for ((byte, plain), before) in block.iter_mut().zip(&plain).zip(&before) {
                *byte = plain ^ before;
            }
            before = current;
        }
    }
}

/// O que interessa da lista de chaves.
struct Keybag<'a> {
    /// Sal e repetições com SHA-256, desde o iOS 10.2.
    first: Option<(&'a [u8], u32)>,
    /// Sal e repetições com SHA-1.
    second: (&'a [u8], u32),
    classes: Vec<(u32, &'a [u8])>,
}

/// Uma classe a meio de se ler.
#[derive(Default)]
struct Class<'a> {
    number: Option<u32>,
    wrap: Option<u32>,
    key: Option<&'a [u8]>,
}

impl<'a> Keybag<'a> {
    /// Uma sequência de `nome de 4 letras, tamanho, valor`. Cada `UUID` depois do primeiro começa uma
    /// classe.
    fn read(mut data: &'a [u8]) -> Option<Self> {
        let number = |value: &[u8]| Some(u32::from_be_bytes(value.try_into().ok()?));
        let (mut salt, mut rounds, mut first_salt, mut first_rounds) = (None, None, None, None);
        let mut bags = 0;
        let mut classes: Vec<Class<'a>> = Vec::new();
        while !data.is_empty() {
            let (tag, rest) = data.split_first_chunk::<4>()?;
            let (size, rest) = rest.split_first_chunk::<4>()?;
            let size = usize::try_from(u32::from_be_bytes(*size)).ok()?;
            let (value, rest) = rest.split_at_checked(size)?;
            data = rest;
            match (tag, classes.last_mut()) {
                (b"UUID", _) if bags == 0 => bags = 1,
                (b"UUID", _) => {
                    if classes.len() >= MAX_CLASSES {
                        return None;
                    }
                    classes.push(Class::default());
                }
                (b"CLAS", Some(class)) => class.number = number(value),
                (b"WRAP", Some(class)) => class.wrap = number(value),
                (b"WPKY", Some(class)) => class.key = Some(value),
                (b"SALT", None) => salt = Some(value),
                (b"ITER", None) => rounds = Some(number(value)?),
                (b"DPSL", None) => first_salt = Some(value),
                (b"DPIC", None) => first_rounds = Some(number(value)?),
                _ => {}
            }
        }
        let allowed = |rounds: u32| (1..=MAX_ROUNDS).contains(&rounds).then_some(rounds);
        let first = match (first_salt, first_rounds) {
            (Some(salt), Some(rounds)) => Some((salt, allowed(rounds)?)),
            (None, None) => None,
            _ => return None,
        };
        let second = (salt?, allowed(rounds?)?);
        allowed(
            first
                .map_or(0, |(_, rounds)| rounds)
                .checked_add(second.1)?,
        )?;
        let classes = classes.iter();
        let classes: Vec<_> = classes
            .filter(|class| class.wrap == Some(WITH_PASSWORD))
            .filter_map(|class| Some((class.number?, class.key?)))
            .collect();
        (!classes.is_empty()).then_some(Self {
            first,
            second,
            classes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &[u8] = b"segredo";

    fn field(tag: &[u8; 4], value: &[u8]) -> Vec<u8> {
        let size = u32::try_from(value.len()).unwrap().to_be_bytes();
        [tag, size.as_slice(), value].concat()
    }

    fn wrap(key: &[u8; 32], content: &[u8; 32]) -> Vec<u8> {
        let mut wrapped = [0; WRAPPED];
        KwAes256::new(key.into())
            .wrap_key(content, &mut wrapped)
            .unwrap();
        wrapped.to_vec()
    }

    /// Uma lista de chaves com as classes 1 e 3. A chave de cada uma é o seu número repetido.
    fn keybag(rounds: u32) -> Vec<u8> {
        let (mut first, mut key) = ([0; 32], [0; 32]);
        pbkdf2_hmac::<Sha256>(PASSWORD, &[1; 20], 7, &mut first);
        pbkdf2_hmac::<Sha1>(&first, &[2; 20], 5, &mut key);
        let mut bag = [
            field(b"VERS", &[0, 0, 0, 5]),
            field(b"TYPE", &[0, 0, 0, 1]),
            field(b"UUID", &[9; 16]),
            field(b"WRAP", &[0, 0, 0, 0]),
            field(b"SALT", &[2; 20]),
            field(b"ITER", &5_u32.to_be_bytes()),
            field(b"DPIC", &rounds.to_be_bytes()),
            field(b"DPSL", &[1; 20]),
        ]
        .concat();
        for class in [1, 3_u8] {
            bag.extend(field(b"UUID", &[class; 16]));
            bag.extend(field(b"CLAS", &[0, 0, 0, class]));
            bag.extend(field(b"WRAP", &[0, 0, 0, 2]));
            bag.extend(field(b"WPKY", &wrap(&key, &[class; 32])));
        }
        bag
    }

    #[test]
    fn only_the_password_opens_the_keys_and_only_the_case_reads_them_later() {
        let bag = keybag(7);
        let wrong = BackupKeys::unlock(&bag, b"Segredo").unwrap_err();
        assert_eq!(wrong, BackupError::WrongPassword);
        let keys = BackupKeys::unlock(&bag, PASSWORD).unwrap();
        assert_eq!(format!("{keys:?}"), "BackupKeys(2)");

        let wrapped = [&3_u32.to_le_bytes()[..], &wrap(&[3; 32], &[8; 32])].concat();
        assert_eq!(*keys.file_key(&wrapped).unwrap().0, [8; 32]);
        let other = [&4_u32.to_le_bytes()[..], &wrap(&[3; 32], &[8; 32])].concat();
        let swapped = [&1_u32.to_le_bytes()[..], &wrap(&[3; 32], &[8; 32])].concat();
        for wrapped in [&other[..], &swapped, &wrapped[..43], &[]] {
            assert!(keys.file_key(wrapped).is_none());
        }

        let sealed = keys.seal(&[5; 32]).unwrap();
        assert_ne!(sealed, keys.seal(&[5; 32]).unwrap());
        let opened = BackupKeys::open(&[5; 32], &sealed).unwrap();
        assert_eq!(opened.0, keys.0);
        assert!(BackupKeys::open(&[6; 32], &sealed).is_err());
        for index in 0..sealed.len() {
            let mut altered = sealed.clone();
            altered[index] ^= 1;
            assert!(BackupKeys::open(&[5; 32], &altered).is_err(), "{index}");
        }
    }

    #[test]
    fn a_hostile_keybag_is_refused_without_work() {
        let malformed =
            |bag: &[u8]| BackupKeys::unlock(bag, PASSWORD).unwrap_err() == BackupError::Malformed;
        for rounds in [0, MAX_ROUNDS + 1, u32::MAX] {
            assert!(malformed(&keybag(rounds)));
        }
        let bag = keybag(7);
        for size in 0..bag.len() {
            // Cortada depois da primeira classe, ainda se lê essa.
            let _ = BackupKeys::unlock(&bag[..size], PASSWORD);
        }
        assert!(malformed(&[]) && malformed(&bag[..bag.len() - 1]) && malformed(&[0xff; 64]));
        let many = [bag, field(b"UUID", &[0; 16]).repeat(MAX_CLASSES)].concat();
        assert!(malformed(&many));
    }

    /// NIST SP 800-38A, F.2.6: CBC-AES256.Decrypt.
    #[test]
    fn blocks_are_decrypted_from_any_place() {
        let key = "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4";
        let key = <[u8; 32]>::try_from(hex::decode(key).unwrap()).unwrap();
        let key = BackupFileKey::from(key);
        let iv: [u8; 16] = std::array::from_fn(|index| index as u8);
        let cipher = hex::decode(
            "f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d\
             39f23369a9d9bacfa530e26304231461b2eb05e2c39be9fcda6c19078c6a9d1b",
        )
        .unwrap();
        let plain = "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51\
                     30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710";
        let mut whole = cipher.clone();
        key.decrypt(&iv, &mut whole);
        assert_eq!(hex::encode(&whole), plain);
        let mut part = cipher[32..].to_vec();
        key.decrypt(cipher[16..32].try_into().unwrap(), &mut part);
        assert_eq!(part, whole[32..]);
    }
}
