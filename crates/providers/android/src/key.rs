//! A chave com que o telefone reconhece este computador.
//!
//! Sai sempre a mesma do mesmo segredo: assim quem marca «Permitir sempre» no telefone não tem de o
//! voltar a aceitar. Não abre nada do cofre.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20::{ChaCha20Rng, rand_core::SeedableRng};
use rsa::{Pkcs1v15Sign, PrivateKey, traits::PublicKeyParts};
use sha1::Sha1;

const BITS: usize = 2048;
/// Palavras de 32 bits do módulo.
const WORDS: usize = BITS / 32;

pub struct AdbKey(PrivateKey);

impl AdbKey {
    /// `None` só se a geração falhar, o que não se espera.
    #[must_use]
    pub fn from_seed(seed: [u8; 32]) -> Option<Self> {
        let mut random = ChaCha20Rng::from_seed(seed);
        PrivateKey::new(&mut random, BITS).ok().map(Self)
    }

    /// Assina o desafio do telefone. São 20 bytes, e o telefone trata-os como um SHA-1 já feito.
    pub(crate) fn sign(&self, token: &[u8]) -> Option<Vec<u8>> {
        self.0.sign(Pkcs1v15Sign::new::<Sha1>(), token).ok()
    }

    /// A chave pública, como o telefone a guarda.
    pub(crate) fn public(&self) -> Option<Vec<u8>> {
        let modulus = words(&self.0.n_bytes())?;
        let exponent = words(&self.0.e_bytes())?.first().copied()?;
        let mut bytes = Vec::with_capacity(8 + 8 * WORDS + 4);
        bytes.extend(u32::try_from(WORDS).ok()?.to_le_bytes());
        bytes.extend(negative_inverse(*modulus.first()?).to_le_bytes());
        for word in modulus.iter().chain(&montgomery(&modulus)) {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(exponent.to_le_bytes());
        // Com o zero no fim, como o programa oficial.
        Some(format!("{} forensight\0", STANDARD.encode(bytes)).into_bytes())
    }
}

/// Um número em bytes, do mais para o menos significativo, em palavras ao contrário.
fn words(bytes: &[u8]) -> Option<[u32; WORDS]> {
    let mut words = [0; WORDS];
    for (word, chunk) in words.iter_mut().zip(bytes.rchunks(4)) {
        *word = chunk
            .iter()
            .fold(0, |so_far, byte| so_far << 8 | u32::from(*byte));
    }
    (bytes.len() <= 4 * WORDS).then_some(words)
}

/// `-1/n mod 2^32`, com `n` ímpar.
fn negative_inverse(n: u32) -> u32 {
    // Cada passo de Newton dobra os bits certos; `n` já acerta em três.
    let inverse = (0..4).fold(n, |x, _| {
        x.wrapping_mul(2u32.wrapping_sub(n.wrapping_mul(x)))
    });
    inverse.wrapping_neg()
}

/// `(2^2048)² mod n`: 1 dobrado 4096 vezes.
fn montgomery(modulus: &[u32; WORDS]) -> [u32; WORDS] {
    let mut value = [0; WORDS];
    if let Some(first) = value.first_mut() {
        *first = 1;
    }
    for _ in 0..2 * BITS {
        let mut carry = 0;
        for word in &mut value {
            let next = *word >> 31;
            *word = *word << 1 | carry;
            carry = next;
        }
        let smaller = value.iter().rev().lt(modulus.iter().rev());
        if carry == 1 || !smaller {
            let mut borrow = false;
            for (word, of) in value.iter_mut().zip(modulus) {
                let (less, first) = word.overflowing_sub(*of);
                let (less, second) = less.overflowing_sub(u32::from(borrow));
                *word = less;
                borrow = first || second;
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use rsa::{BoxedUint, PublicKey};

    use super::*;

    /// O mesmo segredo dá a mesma chave, e o telefone confirma com ela o que se assinou.
    #[test]
    fn a_seed_always_gives_the_same_key() {
        let key = AdbKey::from_seed([7; 32]).unwrap();
        let public = key.public().unwrap();
        assert_eq!(
            AdbKey::from_seed([7; 32]).unwrap().public(),
            Some(public.clone())
        );
        assert_ne!(
            AdbKey::from_seed([8; 32]).unwrap().public(),
            Some(public.clone())
        );

        let text = public.strip_suffix(b" forensight\0").unwrap();
        let bytes = STANDARD.decode(text).unwrap();
        assert_eq!(bytes.len(), 524);
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((word(0), word(520)), (64, 65537));
        assert_eq!(word(4).wrapping_mul(word(8)), u32::MAX, "-1/n");
        let number = |at: usize, bits| {
            let mut big_endian = bytes[at..at + 256].to_vec();
            big_endian.reverse();
            BoxedUint::from_be_slice(&big_endian, bits).unwrap()
        };
        let phone = PublicKey::new(number(8, 2048), BoxedUint::from(65537u32)).unwrap();
        let token = [3; 20];
        let signature = key.sign(&token).unwrap();
        let scheme = Pkcs1v15Sign::new::<Sha1>();
        assert!(phone.verify(scheme, &token, &signature).is_ok());

        // r² mod n, por outro caminho: 2^4096 mod n.
        let n = number(8, 8192).to_nz().unwrap();
        let power = BoxedUint::one_with_precision(8192).shl(4096);
        assert_eq!(power.rem(&n), number(264, 8192));
    }
}
