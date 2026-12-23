//! Keystore do SO: Credential Manager, Keychain ou Secret Service.
//!
//! Sem alternativa em ficheiro: se o keystore não responder, a operação falha.

#![forbid(unsafe_code)]

mod native;

use std::{error::Error, fmt};

use zeroize::Zeroizing;

pub use native::NativeKeyStore;

/// Segredo guardado, apagado da memória ao ser largado.
pub type Secret = Zeroizing<[u8; 32]>;

/// O keystore não respondeu, ou o que guarda não serve. Não é o mesmo que um segredo em falta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable(String);

impl Unavailable {
    /// `reason` vai para o stderr: nunca pode conter o segredo.
    #[must_use]
    pub fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "key store unavailable: {}", self.0)
    }
}

impl Error for Unavailable {}

/// Segredos de 32 bytes, cada um com o seu nome.
pub trait KeyStore {
    /// Lê um segredo. `None` só se o keystore respondeu que ele não existe.
    ///
    /// # Errors
    /// Se o keystore não responder ou o valor guardado não tiver 32 bytes.
    fn get(&self, name: &str) -> Result<Option<Secret>, Unavailable>;

    /// Guarda um segredo. Só [`KeyStore::create`] o deve chamar.
    ///
    /// # Errors
    /// Se o keystore não responder.
    fn put(&self, name: &str, secret: &Secret) -> Result<(), Unavailable>;

    /// Gera e guarda um segredo novo, e confirma que ficou guardado. Nunca substitui um existente.
    ///
    /// Limite conhecido: os keystores nativos não têm "criar só se faltar". Dois brokers a criar o
    /// mesmo segredo ao mesmo tempo podem substituí-lo. Só acontece se a aplicação for morta e
    /// reaberta com o broker anterior ainda preso no keystore.
    ///
    /// # Errors
    /// Se o segredo já existir, se o keystore não responder ou se o gerador aleatório falhar.
    fn create(&self, name: &str) -> Result<Secret, Unavailable> {
        if self.get(name)?.is_some() {
            return Err(Unavailable::new("secret already exists"));
        }
        let mut secret = Secret::default();
        getrandom::fill(secret.as_mut_slice())
            .map_err(|_| Unavailable::new("no random generator"))?;
        self.put(name, &secret)?;
        // Um segredo que não volta igual perderia tudo o que fosse cifrado com ele.
        if self.get(name)?.as_ref() == Some(&secret) {
            Ok(secret)
        } else {
            Err(Unavailable::new("secret was not stored"))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::HashMap};

    use super::*;

    #[derive(Default)]
    struct Memory {
        secrets: RefCell<HashMap<String, Secret>>,
        forgets: bool,
    }

    impl KeyStore for Memory {
        fn get(&self, name: &str) -> Result<Option<Secret>, Unavailable> {
            Ok(self.secrets.borrow().get(name).cloned())
        }

        fn put(&self, name: &str, secret: &Secret) -> Result<(), Unavailable> {
            if !self.forgets {
                self.secrets
                    .borrow_mut()
                    .insert(name.to_owned(), secret.clone());
            }
            Ok(())
        }
    }

    #[test]
    fn create_stores_a_new_secret_and_never_replaces_it() {
        let store = Memory::default();
        let secret = store.create("a").unwrap();
        assert_ne!(secret, Secret::default());
        assert_ne!(secret, store.create("b").unwrap());
        assert!(store.create("a").is_err());
        assert_eq!(store.get("a"), Ok(Some(secret)));
    }

    #[test]
    fn a_secret_that_was_not_stored_is_an_error() {
        let store = Memory {
            forgets: true,
            ..Memory::default()
        };
        assert!(store.create("a").is_err());
    }
}
