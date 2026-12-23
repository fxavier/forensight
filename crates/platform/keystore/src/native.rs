//! O keystore do sistema onde o programa corre.

use std::collections::HashMap;

use keyring_core::{Entry, Error, api::CredentialStoreApi};
use zeroize::Zeroizing;

use crate::{KeyStore, Secret, Unavailable};

#[cfg(target_os = "macos")]
use apple_native_keyring_store::keychain::Store;
#[cfg(target_os = "windows")]
use windows_native_keyring_store::Store;
#[cfg(target_os = "linux")]
use zbus_secret_service_keyring_store::Store;

/// Keystore do SO, na conta do utilizador atual. `service` separa os segredos dos de outros programas.
#[derive(Debug, Clone, Copy)]
pub struct NativeKeyStore {
    service: &'static str,
}

impl NativeKeyStore {
    /// Não contacta o keystore: um que falte só se nota no primeiro pedido.
    #[must_use]
    pub fn new(service: &'static str) -> Self {
        Self { service }
    }

    fn entry(&self, name: &str) -> Result<Entry, Error> {
        // Por omissão, o Windows levaria o segredo para outras máquinas num perfil móvel.
        let modifiers = if cfg!(target_os = "windows") {
            HashMap::from([("persistence", "Local")])
        } else {
            HashMap::new()
        };
        Store::new()?.build(self.service, name, Some(&modifiers))
    }
}

impl KeyStore for NativeKeyStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, Unavailable> {
        match self.entry(name).and_then(|entry| entry.get_secret()) {
            Ok(bytes) => <[u8; 32]>::try_from(Zeroizing::new(bytes).as_slice())
                .map(|secret| Some(Zeroizing::new(secret)))
                .map_err(|_| Unavailable::new("stored secret has the wrong size")),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(unavailable(&error)),
        }
    }

    fn put(&self, name: &str, secret: &Secret) -> Result<(), Unavailable> {
        self.entry(name)
            .and_then(|entry| entry.set_secret(secret.as_slice()))
            .map_err(|error| unavailable(&error))
    }
}

/// Só passam os erros do sistema; os restantes podem levar consigo o valor guardado.
fn unavailable(error: &Error) -> Unavailable {
    match error {
        Error::PlatformFailure(reason) | Error::NoStorageAccess(reason) => {
            Unavailable::new(reason.to_string())
        }
        _ => Unavailable::new("unexpected answer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apaga o segredo mesmo que o teste falhe.
    struct Cleanup(NativeKeyStore, &'static str);

    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = self
                .0
                .entry(self.1)
                .and_then(|entry| entry.delete_credential());
        }
    }

    #[test]
    #[ignore = "uses the real key store of this account"]
    fn native_round_trip() {
        let service = format!("mz.forensight.test.{}", std::process::id());
        let store = NativeKeyStore::new(service.leak());
        assert_eq!(store.get("secret"), Ok(None));

        let cleanup = Cleanup(store, "secret");
        let secret = store.create("secret").unwrap();
        assert_eq!(store.get("secret"), Ok(Some(secret)));
        assert!(store.create("secret").is_err());

        drop(cleanup);
        assert_eq!(store.get("secret"), Ok(None));
    }

    #[test]
    fn errors_that_carry_the_stored_value_are_not_repeated() {
        let error = Error::BadEncoding(b"hunter2".to_vec());
        assert!(!format!("{:?}", unavailable(&error)).contains("hunter2"));
    }
}
