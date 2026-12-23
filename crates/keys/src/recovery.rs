//! Chave de recuperação (ADR-015). A parte privada só existe no código que a pessoa guarda em papel.

use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::user_key::{KeyError, PrivateKey, random};

const INFO: &[u8] = b"forensight/recovery-key/v1";
/// 128 bits, a mesma segurança do X25519, com metade do que haveria para copiar à mão.
const CODE: usize = 16;

/// Chave acabada de gerar. O código não fica guardado em lado nenhum.
pub struct RecoveryKey {
    pub code: Zeroizing<String>,
    pub public_key: [u8; 32],
}

/// Gera uma chave de recuperação, com o código em grupos fáceis de copiar à mão.
///
/// # Errors
/// Se o gerador aleatório do sistema falhar.
pub fn create_recovery_key() -> Result<RecoveryKey, KeyError> {
    let bytes = Zeroizing::new(random::<CODE>()?);
    Ok(RecoveryKey {
        public_key: derive(&bytes)?.public_key(),
        code: crate::grouped(bytes.as_slice()),
    })
}

/// Abre a chave privada a partir do código escrito por uma pessoa: maiúsculas, espaços e hífenes
/// não contam.
///
/// # Errors
/// [`KeyError::Rejected`] se o código não for o de `public_key`.
pub fn open_recovery_key(code: &str, public_key: &[u8; 32]) -> Result<PrivateKey, KeyError> {
    let mut digits = Zeroizing::new(String::with_capacity(code.len()));
    digits.extend(
        code.chars()
            .filter(|letter| *letter != '-' && !letter.is_whitespace()),
    );
    let mut bytes = Zeroizing::new([0; CODE]);
    hex::decode_to_slice(digits.as_bytes(), bytes.as_mut_slice())
        .map_err(|_| KeyError::Rejected)?;
    let key = derive(&bytes)?;
    if key.public_key() == *public_key {
        Ok(key)
    } else {
        Err(KeyError::Rejected)
    }
}

fn derive(bytes: &[u8; CODE]) -> Result<PrivateKey, KeyError> {
    let mut secret = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(None, bytes)
        .expand(INFO, secret.as_mut_slice())
        .map_err(|_| KeyError::Internal)?;
    Ok(PrivateKey::new(StaticSecret::from(*secret)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_opens_only_its_own_key() {
        let one = create_recovery_key().unwrap();
        let other = create_recovery_key().unwrap();
        assert_ne!(one.code, other.code);
        assert_eq!(one.code.len(), 39);
        assert_eq!(one.code.split('-').count(), 8);

        // As duas metades variam: são mesmo 128 bits.
        assert_ne!(one.code[..19], other.code[..19]);
        assert_ne!(one.code[20..], other.code[20..]);

        let opened = open_recovery_key(&one.code, &one.public_key).unwrap();
        assert_eq!(opened.public_key(), one.public_key);
        let refused = |code: &str| open_recovery_key(code, &one.public_key).unwrap_err();
        assert_eq!(refused(&other.code), KeyError::Rejected);
        for code in ["", "x", &one.code[..38], &format!("{}0", *one.code), "ç"] {
            assert_eq!(refused(code), KeyError::Rejected, "{code}");
        }
        // Uma só letra trocada.
        let first = if one.code.starts_with('0') { "1" } else { "0" };
        assert_eq!(
            refused(&format!("{first}{}", &one.code[1..])),
            KeyError::Rejected
        );
    }

    #[test]
    fn a_code_copied_by_hand_is_accepted() {
        let key = create_recovery_key().unwrap();
        for written in [
            key.code.replace('-', ""),
            key.code.replace('-', " \n"),
            key.code.to_uppercase(),
            format!("  {} ", *key.code),
        ] {
            assert!(
                open_recovery_key(&written, &key.public_key).is_ok(),
                "{written}"
            );
        }
    }

    /// Um papel guardado hoje tem de abrir a mesma chave em qualquer versão futura.
    #[test]
    fn the_derivation_never_changes() {
        let key = derive(&[7; CODE]).unwrap();
        assert_eq!(
            hex::encode(key.public_key()),
            "08391253f3af22bfe940141718469caa550321d2c93d530ce00d60b72da2ac10"
        );
    }
}
