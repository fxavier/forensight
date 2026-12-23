//! Par de chaves de um utilizador. A chave privada só existe cifrada, exceto depois de aberta.

use std::fmt;

use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::AeadInOut};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::kdf::KdfParams;

/// Separa este uso da cifra de qualquer outro, e uma versão do formato das seguintes.
const AAD_LABEL: &[u8] = b"forensight/user-key/wrap/v1";
const NONCE: usize = 12;
const TAG: usize = 16;
/// Nonce, chave privada cifrada e etiqueta.
const WRAPPED: usize = NONCE + 32 + TAG;

/// A quem pertence a chave. Uma chave cifrada não abre com outro dono nem com outra versão.
#[derive(Debug, Clone, Copy)]
pub struct Owner<'a> {
    pub user_id: &'a str,
    pub key_version: u32,
}

/// O que se guarda de um par de chaves. Nada aqui é secreto sem a palavra-passe e o keystore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserKey {
    pub public_key: [u8; 32],
    pub wrapped_private_key: Vec<u8>,
    pub kdf_params: String,
}

/// Chave privada aberta. Não aparece em mensagens de depuração e é apagada ao ser largada.
pub struct PrivateKey(StaticSecret);

impl PrivateKey {
    pub(crate) fn new(secret: StaticSecret) -> Self {
        Self(secret)
    }

    pub(crate) fn secret(&self) -> &StaticSecret {
        &self.0
    }

    #[must_use]
    pub fn public_key(&self) -> [u8; 32] {
        PublicKey::from(&self.0).to_bytes()
    }
}

impl fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrivateKey(…)")
    }
}

/// Nunca inclui chaves nem palavras-passe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// O registo não tem o formato esperado ou usa parâmetros recusados.
    Unsupported,
    /// A palavra-passe está errada ou o registo foi alterado: não há como os distinguir.
    Rejected,
    /// O gerador aleatório do sistema ou uma biblioteca falhou.
    Internal,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "unsupported key record",
            Self::Rejected => "wrong password or altered key record",
            Self::Internal => "cryptographic failure",
        })
    }
}

impl std::error::Error for KeyError {}

/// Gera um par de chaves protegido pela palavra-passe e pelo segredo do keystore.
///
/// # Errors
/// Se o gerador aleatório do sistema falhar.
pub fn create(
    owner: Owner<'_>,
    password: &[u8],
    keystore_secret: &[u8; 32],
) -> Result<UserKey, KeyError> {
    let params = KdfParams::current(random()?);
    let nonce: [u8; NONCE] = random()?;
    let private = Zeroizing::new(random::<32>()?);
    let public_key = PublicKey::from(&StaticSecret::from(*private)).to_bytes();
    let kdf_params = params.to_string();

    let kek = params.derive_kek(password, keystore_secret)?;
    // Com esta capacidade o vetor não cresce, e não deixa para trás uma cópia da chave.
    let mut sealed = Zeroizing::new(Vec::with_capacity(32 + TAG));
    sealed.extend_from_slice(private.as_slice());
    Aes256Gcm::new(&(*kek).into())
        .encrypt_in_place(
            &Nonce::from(nonce),
            &aad(owner, &public_key, &kdf_params),
            &mut *sealed,
        )
        .map_err(|_| KeyError::Internal)?;
    Ok(UserKey {
        public_key,
        wrapped_private_key: [nonce.as_slice(), sealed.as_slice()].concat(),
        kdf_params,
    })
}

/// Abre a chave privada.
///
/// # Errors
/// [`KeyError::Rejected`] se a palavra-passe estiver errada ou algo tiver sido alterado.
pub fn unlock(
    owner: Owner<'_>,
    password: &[u8],
    keystore_secret: &[u8; 32],
    key: &UserKey,
) -> Result<PrivateKey, KeyError> {
    // Primeiro o que é barato: nada disto depende da palavra-passe.
    let params = KdfParams::parse(&key.kdf_params).ok_or(KeyError::Unsupported)?;
    let wrapped: &[u8; WRAPPED] = key
        .wrapped_private_key
        .as_slice()
        .try_into()
        .map_err(|_| KeyError::Unsupported)?;

    let kek = params.derive_kek(password, keystore_secret)?;
    let private = PrivateKey(open(
        &kek,
        wrapped,
        &aad(owner, &key.public_key, &key.kdf_params),
    )?);
    if private.public_key() != key.public_key {
        return Err(KeyError::Rejected);
    }
    Ok(private)
}

fn open(kek: &[u8; 32], wrapped: &[u8; WRAPPED], aad: &[u8]) -> Result<StaticSecret, KeyError> {
    let (nonce, sealed) = wrapped
        .split_first_chunk::<NONCE>()
        .ok_or(KeyError::Rejected)?;
    let mut buffer = Zeroizing::new(sealed.to_vec());
    Aes256Gcm::new(&(*kek).into())
        .decrypt_in_place(&Nonce::from(*nonce), aad, &mut *buffer)
        .map_err(|_| KeyError::Rejected)?;
    let private: &[u8; 32] = buffer
        .as_slice()
        .try_into()
        .map_err(|_| KeyError::Rejected)?;
    Ok(StaticSecret::from(*private))
}

/// Dados autenticados com a chave. O único campo variável além do último leva o comprimento, para
/// que dois registos diferentes nunca deem os mesmos bytes.
fn aad(owner: Owner<'_>, public_key: &[u8; 32], kdf_params: &str) -> Vec<u8> {
    [
        AAD_LABEL,
        &(owner.user_id.len() as u64).to_be_bytes(),
        owner.user_id.as_bytes(),
        &owner.key_version.to_be_bytes(),
        public_key,
        kdf_params.as_bytes(),
    ]
    .concat()
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], KeyError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| KeyError::Internal)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &[u8] = b"correct horse";
    const SECRET: [u8; 32] = [9; 32];
    const ANA: Owner<'_> = Owner {
        user_id: "0194f2c0-7a8a-7b00-a000-000000000001",
        key_version: 1,
    };

    fn refused(owner: Owner<'_>, password: &[u8], secret: &[u8; 32], key: &UserKey) -> KeyError {
        unlock(owner, password, secret, key).unwrap_err()
    }

    #[test]
    fn a_created_key_opens_with_its_password() {
        let key = create(ANA, PASSWORD, &SECRET).unwrap();
        let private = unlock(ANA, PASSWORD, &SECRET, &key).unwrap();
        assert_eq!(private.public_key(), key.public_key);
        assert_eq!(format!("{private:?}"), "PrivateKey(…)");
    }

    #[test]
    fn two_keys_share_nothing() {
        let first = create(ANA, PASSWORD, &SECRET).unwrap();
        let second = create(ANA, PASSWORD, &SECRET).unwrap();
        assert_ne!(first.public_key, second.public_key);
        assert_ne!(first.kdf_params, second.kdf_params);
        assert_ne!(
            first.wrapped_private_key[..NONCE],
            second.wrapped_private_key[..NONCE]
        );
    }

    #[test]
    fn a_wrong_password_or_keystore_secret_is_rejected() {
        let key = create(ANA, PASSWORD, &SECRET).unwrap();
        for password in [b"correct hors".as_slice(), b"", b"correct horse "] {
            assert_eq!(refused(ANA, password, &SECRET, &key), KeyError::Rejected);
        }
        assert_eq!(refused(ANA, PASSWORD, &[8; 32], &key), KeyError::Rejected);
    }

    #[test]
    fn a_moved_key_is_rejected() {
        let key = create(ANA, PASSWORD, &SECRET).unwrap();
        let other_user = Owner {
            user_id: "0194f2c0-7a8a-7b00-a000-000000000002",
            ..ANA
        };
        let other_version = Owner {
            key_version: 2,
            ..ANA
        };
        for owner in [other_user, other_version] {
            assert_eq!(refused(owner, PASSWORD, &SECRET, &key), KeyError::Rejected);
        }
    }

    /// Com a KEK certa: prova que é a cifra que recusa, e não a derivação nem a chave pública.
    #[test]
    fn every_authenticated_field_is_bound() {
        let key = create(ANA, PASSWORD, &SECRET).unwrap();
        let params = KdfParams::parse(&key.kdf_params).unwrap();
        let kek = params.derive_kek(PASSWORD, &SECRET).unwrap();
        let wrapped: &[u8; WRAPPED] = key.wrapped_private_key.as_slice().try_into().unwrap();
        let genuine = aad(ANA, &key.public_key, &key.kdf_params);
        assert!(open(&kek, wrapped, &genuine).is_ok());

        let mut public_key = key.public_key;
        public_key[0] ^= 1;
        let other_user = Owner {
            user_id: "0194f2c0-7a8a-7b00-a000-000000000002",
            ..ANA
        };
        let other_version = Owner {
            key_version: 2,
            ..ANA
        };
        let mut label = genuine.clone();
        label[AAD_LABEL.len() - 1] = b'2';
        for (field, altered) in [
            ("label", label),
            ("user", aad(other_user, &key.public_key, &key.kdf_params)),
            (
                "version",
                aad(other_version, &key.public_key, &key.kdf_params),
            ),
            ("public key", aad(ANA, &public_key, &key.kdf_params)),
            (
                "kdf params",
                aad(
                    ANA,
                    &key.public_key,
                    &KdfParams::current([0; 16]).to_string(),
                ),
            ),
        ] {
            assert!(open(&kek, wrapped, &altered).is_err(), "{field}");
        }
    }

    #[test]
    fn a_tampered_record_is_rejected() {
        let key = create(ANA, PASSWORD, &SECRET).unwrap();
        // Um byte do nonce, um da chave cifrada e um da etiqueta.
        for position in [0, NONCE, WRAPPED - 1] {
            let mut tampered = key.clone();
            tampered.wrapped_private_key[position] ^= 1;
            assert_eq!(
                refused(ANA, PASSWORD, &SECRET, &tampered),
                KeyError::Rejected,
                "{position}"
            );
        }
        let mut tampered = key.clone();
        tampered.public_key[31] ^= 1;
        assert_eq!(
            refused(ANA, PASSWORD, &SECRET, &tampered),
            KeyError::Rejected
        );
    }

    /// Um registo cifrado com a KEK certa, mas cuja chave privada não é a da chave pública.
    #[test]
    fn a_private_key_of_another_pair_is_rejected() {
        let mut key = create(ANA, PASSWORD, &SECRET).unwrap();
        let params = KdfParams::parse(&key.kdf_params).unwrap();
        let kek = params.derive_kek(PASSWORD, &SECRET).unwrap();
        key.public_key = [5; 32];
        let nonce = [3; NONCE];
        let mut sealed = vec![4; 32];
        Aes256Gcm::new(&(*kek).into())
            .encrypt_in_place(
                &Nonce::from(nonce),
                &aad(ANA, &key.public_key, &key.kdf_params),
                &mut sealed,
            )
            .unwrap();
        key.wrapped_private_key = [nonce.as_slice(), &sealed].concat();
        assert_eq!(refused(ANA, PASSWORD, &SECRET, &key), KeyError::Rejected);
    }

    #[test]
    fn unsupported_records_are_refused_before_the_password_is_used() {
        let key = create(ANA, PASSWORD, &SECRET).unwrap();
        let weaker = UserKey {
            kdf_params: key.kdf_params.replace("m=65536", "m=1024"),
            ..key.clone()
        };
        let costly = UserKey {
            kdf_params: key.kdf_params.replace("m=65536", "m=4194304"),
            ..key.clone()
        };
        let mut short = key.clone();
        short.wrapped_private_key.pop();
        let mut long = key;
        long.wrapped_private_key.push(0);
        for key in [weaker, costly, short, long] {
            assert_eq!(
                refused(ANA, PASSWORD, &SECRET, &key),
                KeyError::Unsupported,
                "{key:?}"
            );
        }
    }
}
