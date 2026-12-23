//! HPKE (RFC 9180), modo base, uma só mensagem por chave efémera:
//! DHKEM(X25519, HKDF-SHA256), HKDF-SHA256 e AES-256-GCM.

use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::AeadInOut};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::user_key::{KeyError, random};

const VERSION: &[u8] = b"HPKE-v1";
/// `"KEM" || kem_id`.
const KEM: &[u8] = b"KEM\x00\x20";
/// `"HPKE" || kem_id || kdf_id || aead_id`.
const SUITE: &[u8] = b"HPKE\x00\x20\x00\x01\x00\x02";
const MODE_BASE: &[u8] = &[0];
/// Chave pública efémera, que vai antes do texto cifrado.
const ENCAPSULATED: usize = 32;

/// Cifra `message` para `recipient`. `info` tem de ser igual ao abrir.
pub(crate) fn seal(recipient: &[u8; 32], info: &[u8], message: &[u8]) -> Result<Vec<u8>, KeyError> {
    let ephemeral = StaticSecret::from(*Zeroizing::new(random()?));
    seal_with(&ephemeral, recipient, info, &[], message)
}

pub(crate) fn open(
    private: &StaticSecret,
    info: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    open_with(private, info, &[], sealed)
}

fn seal_with(
    ephemeral: &StaticSecret,
    recipient: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, KeyError> {
    let encapsulated = PublicKey::from(ephemeral).to_bytes();
    let (cipher, nonce) = context(ephemeral, recipient, &encapsulated, recipient, info)?;
    let mut buffer = Zeroizing::new(message.to_vec());
    // Para que a etiqueta não obrigue a mudar de sítio o que ainda está em claro.
    buffer.reserve_exact(16);
    cipher
        .encrypt_in_place(&nonce, aad, &mut *buffer)
        .map_err(|_| KeyError::Internal)?;
    Ok([encapsulated.as_slice(), &buffer].concat())
}

fn open_with(
    private: &StaticSecret,
    info: &[u8],
    aad: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    let (encapsulated, sealed) = sealed
        .split_first_chunk::<ENCAPSULATED>()
        .ok_or(KeyError::Rejected)?;
    let own = PublicKey::from(private).to_bytes();
    let (cipher, nonce) = context(private, encapsulated, encapsulated, &own, info)?;
    let mut buffer = Zeroizing::new(sealed.to_vec());
    cipher
        .decrypt_in_place(&nonce, aad, &mut *buffer)
        .map_err(|_| KeyError::Rejected)?;
    Ok(buffer)
}

/// `Encap`/`Decap` e `KeySchedule` do RFC, para a primeira e única mensagem.
fn context(
    own: &StaticSecret,
    other: &[u8; 32],
    encapsulated: &[u8; 32],
    recipient: &[u8; 32],
    info: &[u8],
) -> Result<(Aes256Gcm, Nonce<aes_gcm::aead::consts::U12>), KeyError> {
    let shared = own.diffie_hellman(&PublicKey::from(*other));
    // Uma chave pública de ordem pequena daria um segredo que toda a gente conhece.
    if !shared.was_contributory() {
        return Err(KeyError::Rejected);
    }
    let (_, kem) = extract(&[], KEM, b"eae_prk", shared.as_bytes());
    let kem_context = [encapsulated.as_slice(), recipient].concat();
    let secret: Zeroizing<[u8; 32]> = expand(&kem, KEM, b"shared_secret", &kem_context)?;

    let (psk_id_hash, _) = extract(&[], SUITE, b"psk_id_hash", &[]);
    let (info_hash, _) = extract(&[], SUITE, b"info_hash", info);
    let schedule = [MODE_BASE, &psk_id_hash[..], &info_hash[..]].concat();
    let (_, secret) = extract(secret.as_slice(), SUITE, b"secret", &[]);
    let key: Zeroizing<[u8; 32]> = expand(&secret, SUITE, b"key", &schedule)?;
    let nonce: Zeroizing<[u8; 12]> = expand(&secret, SUITE, b"base_nonce", &schedule)?;
    Ok((Aes256Gcm::new(&(*key).into()), Nonce::from(*nonce)))
}

/// `LabeledExtract`: a chave extraída, e pronta a expandir.
fn extract(salt: &[u8], suite: &[u8], label: &[u8], input: &[u8]) -> ([u8; 32], Hkdf<Sha256>) {
    let input = Zeroizing::new([VERSION, suite, label, input].concat());
    let (bytes, key) = Hkdf::<Sha256>::extract(Some(salt), &input);
    (bytes.into(), key)
}

/// `LabeledExpand`.
fn expand<const N: usize>(
    key: &Hkdf<Sha256>,
    suite: &[u8],
    label: &[u8],
    info: &[u8],
) -> Result<Zeroizing<[u8; N]>, KeyError> {
    let length = u16::try_from(N).map_err(|_| KeyError::Internal)?;
    let mut out = Zeroizing::new([0; N]);
    key.expand_multi_info(
        &[&length.to_be_bytes(), VERSION, suite, label, info],
        out.as_mut_slice(),
    )
    .map_err(|_| KeyError::Internal)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes<const N: usize>(text: &str) -> [u8; N] {
        hex::decode(text).unwrap().try_into().unwrap()
    }

    /// Vetor oficial da RFC 9180 (cfrg/draft-irtf-cfrg-hpke, `test-vectors.json`): modo 0, KEM
    /// 0x0020, KDF 0x0001, AEAD 0x0002, primeira mensagem.
    #[test]
    fn matches_the_official_vector() {
        let info = hex::decode("4f6465206f6e2061204772656369616e2055726e").unwrap();
        let ephemeral = StaticSecret::from(bytes(
            "179d4b53b6365c45b600c4163b61d95cbc2f4d9e36f1695558dce265ab8bab11",
        ));
        let private = StaticSecret::from(bytes(
            "497b4502664cfea5d5af0b39934dac72242a74f8480451e1aee7d6a53320333d",
        ));
        let recipient = bytes("430f4b9859665145a6b1ba274024487bd66f03a2dd577d7753c68d7d7d00c00c");
        let message = b"Beauty is truth, truth beauty";
        let sealed = seal_with(&ephemeral, &recipient, &info, b"Count-0", message).unwrap();
        let expected = [
            "6c93e09869df3402d7bf231bf540fadd35cd56be14f97178f0954db94b7fc256",
            "e5d84cd531cfb583096e7cfa9641bd3079cf3a91cda813c52deb5f512be9931980a41de125a925cdad859d5b7a",
        ];
        assert_eq!(hex::encode(&sealed), expected.concat());
        let opened = open_with(&private, &info, b"Count-0", &sealed).unwrap();
        assert_eq!(opened.as_slice(), message);
    }

    #[test]
    fn a_public_key_of_small_order_is_refused() {
        assert_eq!(seal(&[0; 32], b"", b"x"), Err(KeyError::Rejected));
        let private = StaticSecret::from([7; 32]);
        assert!(open(&private, b"", &[0; 64]).is_err());
    }
}
