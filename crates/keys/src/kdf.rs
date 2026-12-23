//! Da palavra-passe e do segredo do keystore à chave que protege a chave privada (KEK).

use std::fmt;

use argon2::{Algorithm, Argon2, Block, Params, Version};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::user_key::KeyError;

const FORMAT: &str = "v1$argon2id$v=19";
const KEK_INFO: &[u8] = b"forensight/user-key/kek/v1";

/// O mínimo é também o que se usa em chaves novas: menos do que isto seria uma despromoção.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 1;
/// Acima disto, um registo alterado prenderia o broker.
const MAX_MEMORY_KIB: u32 = 256 * 1024;
const MAX_PASSES: u32 = 10;
const MAX_LANES: u32 = 4;

/// Parâmetros do Argon2id e sal. O texto é `v1$argon2id$v=19$m=65536,t=3,p=1$<sal em hexadecimal>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KdfParams {
    memory_kib: u32,
    passes: u32,
    lanes: u32,
    salt: [u8; 16],
}

impl KdfParams {
    pub(crate) fn current(salt: [u8; 16]) -> Self {
        Self {
            memory_kib: MEMORY_KIB,
            passes: PASSES,
            lanes: LANES,
            salt,
        }
    }

    /// `None` se o texto não for exatamente o que [`fmt::Display`] produz, ou se os custos
    /// estiverem fora dos limites.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (costs, salt) = text
            .strip_prefix(FORMAT)?
            .strip_prefix('$')?
            .split_once('$')?;
        let mut costs = costs.split(',');
        let mut cost = |name: &str| costs.next()?.strip_prefix(name)?.parse().ok();
        let params = Self {
            memory_kib: cost("m=")?,
            passes: cost("t=")?,
            lanes: cost("p=")?,
            salt: hex::decode(salt).ok()?.try_into().ok()?,
        };
        let allowed = (MEMORY_KIB..=MAX_MEMORY_KIB).contains(&params.memory_kib)
            && (PASSES..=MAX_PASSES).contains(&params.passes)
            && (LANES..=MAX_LANES).contains(&params.lanes);
        // A comparação recusa sinais, zeros à esquerda, maiúsculas e campos a mais.
        (allowed && params.to_string() == text).then_some(params)
    }

    /// # Errors
    /// Os de [`KdfParams::derive`].
    pub(crate) fn derive_kek(
        &self,
        password: &[u8],
        keystore_secret: &[u8; 32],
    ) -> Result<Zeroizing<[u8; 32]>, KeyError> {
        self.derive(password, keystore_secret, &[KEK_INFO])
    }

    /// 32 bytes para um só uso, dito por `info`.
    ///
    /// # Errors
    /// Só se os parâmetros forem recusados pelas bibliotecas, o que os limites impedem.
    pub(crate) fn derive(
        &self,
        password: &[u8],
        keystore_secret: &[u8; 32],
        info: &[&[u8]],
    ) -> Result<Zeroizing<[u8; 32]>, KeyError> {
        let params = Params::new(self.memory_kib, self.passes, self.lanes, Some(32))
            .map_err(|_| KeyError::Internal)?;
        // Memória própria, porque a que o `argon2` reserva não é apagada.
        let mut memory = Zeroizing::new(vec![Block::new(); params.block_count()]);
        let mut stretched = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into_with_memory(
                password,
                &self.salt,
                stretched.as_mut_slice(),
                memory.as_mut_slice(),
            )
            .map_err(|_| KeyError::Internal)?;

        let mut derived = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(Some(keystore_secret), stretched.as_slice())
            .expand_multi_info(info, derived.as_mut_slice())
            .map_err(|_| KeyError::Internal)?;
        Ok(derived)
    }
}

impl fmt::Display for KdfParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{FORMAT}$m={},t={},p={}${}",
            self.memory_kib,
            self.passes,
            self.lanes,
            hex::encode(self.salt)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: &str = "000102030405060708090a0b0c0d0e0f";

    fn accepts(costs: &str) -> bool {
        KdfParams::parse(&format!("v1$argon2id$v=19${costs}${SALT}")).is_some()
    }

    #[test]
    fn current_params_round_trip() {
        let params = KdfParams::current([7; 16]);
        assert_eq!(KdfParams::parse(&params.to_string()), Some(params));
    }

    #[test]
    fn downgraded_params_are_refused() {
        assert!(accepts("m=65536,t=3,p=1"));
        for costs in [
            "m=65535,t=3,p=1",
            "m=8,t=3,p=1",
            "m=65536,t=2,p=1",
            "m=65536,t=0,p=1",
            "m=65536,t=3,p=0",
        ] {
            assert!(!accepts(costs), "{costs}");
        }
    }

    #[test]
    fn excessive_params_are_refused() {
        assert!(accepts("m=262144,t=10,p=4"));
        for costs in [
            "m=262145,t=3,p=1",
            "m=4294967295,t=3,p=1",
            "m=65536,t=11,p=1",
            "m=65536,t=3,p=5",
            "m=99999999999,t=3,p=1",
        ] {
            assert!(!accepts(costs), "{costs}");
        }
    }

    #[test]
    fn only_the_canonical_text_is_accepted() {
        let valid = format!("v1$argon2id$v=19$m=65536,t=3,p=1${SALT}");
        assert!(KdfParams::parse(&valid).is_some());
        for text in [
            String::new(),
            valid.replace("v1$", "v2$"),
            valid.replace("argon2id", "argon2i"),
            valid.replace("v=19", "v=16"),
            valid.replace("m=65536", "m=+65536"),
            valid.replace("m=65536", "m=065536"),
            valid.replace("m=65536,t=3", "t=3,m=65536"),
            valid.replace("p=1", "p=1,x=1"),
            valid.replace("0a0b", "0A0B"),
            valid.replace("0e0f", "0e"),
            format!("{valid}00"),
            format!("{valid} "),
            format!("{valid}$"),
        ] {
            assert!(KdfParams::parse(&text).is_none(), "{text}");
        }
    }

    /// O keystore e a palavra-passe são ambos precisos, e o sal conta.
    #[test]
    fn every_input_changes_the_kek() {
        let params = KdfParams::current([1; 16]);
        let kek = params.derive_kek(b"password", &[2; 32]).unwrap();
        assert_eq!(kek, params.derive_kek(b"password", &[2; 32]).unwrap());
        assert_ne!(kek, params.derive_kek(b"Password", &[2; 32]).unwrap());
        assert_ne!(kek, params.derive_kek(b"password", &[3; 32]).unwrap());
        let other = KdfParams::current([2; 16]);
        assert_ne!(kek, other.derive_kek(b"password", &[2; 32]).unwrap());
    }
}
