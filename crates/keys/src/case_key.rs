//! Chave de um caso: uma cópia cifrada por cada pessoa que o pode abrir, e outra para a recuperação.

use std::fmt;

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::{
    hpke,
    user_key::{KeyError, PrivateKey, random},
};

const WRAP: &str = "forensight/case-key/wrap/v1";
const DATABASE: &str = "forensight/case-key/database/v1";
const VAULT: &str = "forensight/case-key/vault/v1";

/// A que se refere uma cópia. Uma cópia não abre com outro caso, outra versão ou outro dono.
/// Os identificadores são UUID.
#[derive(Debug, Clone, Copy)]
pub struct CaseCopy<'a> {
    pub case_id: &'a str,
    pub case_key_version: u32,
    /// Utilizador ou chave de recuperação.
    pub recipient_id: &'a str,
    pub recipient_key_version: u32,
}

impl CaseCopy<'_> {
    fn info(self) -> String {
        // O zero separa os campos: nenhum deles o contém.
        format!(
            "{WRAP}\0{}\0{}\0{}\0{}",
            self.case_id, self.case_key_version, self.recipient_id, self.recipient_key_version
        )
    }
}

/// Chave de um caso, em claro. É apagada ao ser largada.
pub struct CaseKey(Zeroizing<[u8; 32]>);

impl fmt::Debug for CaseKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CaseKey(…)")
    }
}

impl CaseKey {
    /// # Errors
    /// Se o gerador aleatório do sistema falhar.
    pub fn generate() -> Result<Self, KeyError> {
        Ok(Self(Zeroizing::new(random()?)))
    }

    /// Cifra a chave para uma chave pública.
    ///
    /// # Errors
    /// [`KeyError::Rejected`] se a chave pública não servir.
    pub fn wrap(&self, copy: CaseCopy<'_>, public_key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
        hpke::seal(public_key, copy.info().as_bytes(), self.0.as_slice())
    }

    /// # Errors
    /// [`KeyError::Rejected`] se a cópia não for para esta chave privada ou tiver sido alterada.
    pub fn unwrap(
        private_key: &PrivateKey,
        copy: CaseCopy<'_>,
        wrapped: &[u8],
    ) -> Result<Self, KeyError> {
        let bytes = hpke::open(private_key.secret(), copy.info().as_bytes(), wrapped)?;
        let bytes = bytes
            .as_slice()
            .try_into()
            .map_err(|_| KeyError::Rejected)?;
        Ok(Self(Zeroizing::new(bytes)))
    }

    /// Chave da `case.db`. Não permite chegar à chave do caso, nem portanto ao cofre.
    ///
    /// # Errors
    /// Se a biblioteca falhar.
    pub fn database_key(&self, case_id: &str) -> Result<Zeroizing<[u8; 32]>, KeyError> {
        self.derive(DATABASE, case_id)
    }

    /// Chave de onde saem as dos objetos do cofre. Nunca sai do broker.
    ///
    /// # Errors
    /// Se a biblioteca falhar.
    pub fn vault_key(&self, case_id: &str) -> Result<Zeroizing<[u8; 32]>, KeyError> {
        self.derive(VAULT, case_id)
    }

    fn derive(&self, label: &str, case_id: &str) -> Result<Zeroizing<[u8; 32]>, KeyError> {
        let mut key = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(None, self.0.as_slice())
            .expand(format!("{label}\0{case_id}").as_bytes(), key.as_mut_slice())
            .map_err(|_| KeyError::Internal)?;
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{create_recovery_key, open_recovery_key};

    const COPY: CaseCopy<'_> = CaseCopy {
        case_id: "caso",
        case_key_version: 1,
        recipient_id: "ana",
        recipient_key_version: 1,
    };

    fn person() -> PrivateKey {
        let key = create_recovery_key().unwrap();
        open_recovery_key(&key.code, &key.public_key).unwrap()
    }

    #[test]
    fn only_the_recipient_opens_its_copy_and_only_for_what_it_was_made() {
        let (ana, rui) = (person(), person());
        let key = CaseKey::generate().unwrap();
        let wrapped = key.wrap(COPY, &ana.public_key()).unwrap();
        let opened = CaseKey::unwrap(&ana, COPY, &wrapped).unwrap();
        assert_eq!(opened.0, key.0);

        let refused = |private: &PrivateKey, copy, wrapped: &[u8]| {
            CaseKey::unwrap(private, copy, wrapped).unwrap_err() == KeyError::Rejected
        };
        assert!(refused(&rui, COPY, &wrapped));
        for other in [
            CaseCopy {
                case_id: "outro",
                ..COPY
            },
            CaseCopy {
                case_key_version: 2,
                ..COPY
            },
            CaseCopy {
                recipient_id: "rui",
                ..COPY
            },
            CaseCopy {
                recipient_key_version: 2,
                ..COPY
            },
        ] {
            assert!(refused(&ana, other, &wrapped), "{other:?}");
        }
        for index in 0..wrapped.len() {
            let mut altered = wrapped.clone();
            altered[index] ^= 1;
            assert!(refused(&ana, COPY, &altered), "{index}");
        }
        assert!(refused(&ana, COPY, &wrapped[..31]));
    }

    #[test]
    fn keys_and_copies_are_never_repeated() {
        let ana = person();
        let (one, other) = (CaseKey::generate().unwrap(), CaseKey::generate().unwrap());
        assert_ne!(one.0, other.0);
        let wrap = || one.wrap(COPY, &ana.public_key()).unwrap();
        assert_ne!(wrap(), wrap());
        assert_eq!(format!("{one:?}"), "CaseKey(…)");
    }

    /// Uma base ou um cofre criado hoje tem de abrir em qualquer versão futura.
    #[test]
    fn the_derived_keys_are_fixed_and_belong_to_the_case() {
        let key = CaseKey(Zeroizing::new([7; 32]));
        let database = key.database_key("caso").unwrap();
        assert_eq!(
            hex::encode(database.as_slice()),
            "1ef55ad3cee2390787d422cd69771db7d2370de9e319bee386720616195b6747"
        );
        assert_ne!(database, key.database_key("outro").unwrap());
        assert_ne!(database, key.0);
        let vault = key.vault_key("caso").unwrap();
        assert_eq!(
            hex::encode(vault.as_slice()),
            "9c36760c8c87e4551fdd72ffd66bfe217f122cd31c0dbaf70f55405bf740c2ac"
        );
        assert_ne!(vault, key.vault_key("outro").unwrap());
    }
}
