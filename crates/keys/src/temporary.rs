//! Palavras-passe temporárias. Não abrem nenhuma chave: só há o que baste para as reconhecer.

use zeroize::Zeroizing;

use crate::{
    kdf::KdfParams,
    user_key::{KeyError, random},
};

const INFO: &[u8] = b"forensight/temporary-password/v1";

/// Palavra-passe acabada de gerar, e o texto que a reconhece mais tarde.
pub struct IssuedPassword {
    pub password: Zeroizing<String>,
    pub verifier: String,
}

/// Gera uma palavra-passe de 80 bits para `user_id`, em grupos fáceis de copiar à mão.
///
/// # Errors
/// Se o gerador aleatório do sistema falhar.
pub fn issue_password(
    user_id: &str,
    keystore_secret: &[u8; 32],
) -> Result<IssuedPassword, KeyError> {
    let bytes = Zeroizing::new(random::<10>()?);
    // Em hexadecimal não há letras que se confundam com algarismos.
    let mut password = Zeroizing::new(String::with_capacity(24));
    for (index, pair) in bytes.chunks(2).enumerate() {
        if index > 0 {
            password.push('-');
        }
        password.push_str(&Zeroizing::new(hex::encode(pair)));
    }
    let params = KdfParams::current(random()?);
    let tag = params.derive(password.as_bytes(), keystore_secret, &info(user_id))?;
    Ok(IssuedPassword {
        verifier: format!("{params}${}", hex::encode(tag.as_slice())),
        password,
    })
}

/// Confirma uma palavra-passe temporária.
///
/// # Errors
/// [`KeyError::Rejected`] se não for a de `user_id`.
pub fn check_password(
    user_id: &str,
    password: &[u8],
    keystore_secret: &[u8; 32],
    verifier: &str,
) -> Result<(), KeyError> {
    let (params, expected) = verifier.rsplit_once('$').ok_or(KeyError::Unsupported)?;
    let params = KdfParams::parse(params).ok_or(KeyError::Unsupported)?;
    let expected: [u8; 32] = hex::decode(expected)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(KeyError::Unsupported)?;
    let tag = params.derive(password, keystore_secret, &info(user_id))?;
    // Sem parar na primeira diferença.
    let difference = tag
        .iter()
        .zip(expected)
        .fold(0, |sum, (a, b)| sum | (a ^ b));
    if difference == 0 {
        Ok(())
    } else {
        Err(KeyError::Rejected)
    }
}

fn info(user_id: &str) -> [&[u8]; 2] {
    [INFO, user_id.as_bytes()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: [u8; 32] = [9; 32];

    #[test]
    fn only_the_right_password_user_and_machine_are_accepted() {
        let issued = issue_password("ana", &SECRET).unwrap();
        let check = |user: &str, password: &str, secret: &[u8; 32]| {
            check_password(user, password.as_bytes(), secret, &issued.verifier)
        };
        assert_eq!(check("ana", &issued.password, &SECRET), Ok(()));
        let rejected = Err(KeyError::Rejected);
        assert_eq!(check("rui", &issued.password, &SECRET), rejected);
        assert_eq!(check("ana", &issued.password, &[8; 32]), rejected);
        assert_eq!(check("ana", &issued.password[1..], &SECRET), rejected);
        assert_eq!(check("ana", "", &SECRET), rejected);
    }

    #[test]
    fn passwords_are_random_and_not_in_the_verifier() {
        let one = issue_password("ana", &SECRET).unwrap();
        let other = issue_password("ana", &SECRET).unwrap();
        assert_ne!(one.password, other.password);
        assert_eq!(one.password.len(), 24);
        assert_eq!(one.password.split('-').count(), 5);
        assert!(!one.verifier.contains(one.password.as_str()));
    }

    #[test]
    fn altered_verifiers_are_refused_without_work() {
        let issued = issue_password("ana", &SECRET).unwrap();
        for verifier in [
            String::new(),
            "x".to_owned(),
            issued.verifier.replace("m=65536", "m=8"),
            issued.verifier[..issued.verifier.len() - 2].to_owned(),
        ] {
            assert_eq!(
                check_password("ana", issued.password.as_bytes(), &SECRET, &verifier),
                Err(KeyError::Unsupported)
            );
        }
    }
}
