//! Pedidos de chaves ao broker (`protocol::session`).

use protocol::{
    CreateKeyRequest, ErrorCode, Id, Payload, STORAGE_UNLOCK, Secret, StorageUnlockRequest,
    StorageUnlockResponse, USER_CREATE_KEY, UserKey, VAULT_LOCK, VAULT_UNLOCK, VaultUnlockRequest,
    from_payload, to_payload,
};
use serde::{Serialize, de::DeserializeOwned};
use storage_sqlite::StoredKey;

use crate::broker::{Channel, RequestError};

fn ask<T: DeserializeOwned>(
    broker: &dyn Channel,
    message_type: &str,
    request: &impl Serialize,
) -> Result<T, RequestError> {
    let payload = to_payload(request).map_err(|_| RequestError::Malformed)?;
    let answer = broker.request(message_type, payload)?;
    from_payload(answer).map_err(|_| RequestError::Malformed)
}

fn id(text: &str) -> Result<Id, RequestError> {
    Id::try_from(text.to_owned()).map_err(|_| RequestError::Malformed)
}

/// Chave da `app.db`.
pub(crate) fn unlock_storage(
    broker: &dyn Channel,
    create_if_missing: bool,
) -> Result<Secret, RequestError> {
    let request = StorageUnlockRequest { create_if_missing };
    ask(broker, STORAGE_UNLOCK, &request)
        .map(|response: StorageUnlockResponse| response.database_key)
}

/// Par de chaves novo para um utilizador.
pub(crate) fn create(
    broker: &dyn Channel,
    user_id: &str,
    version: u32,
    password: Secret,
) -> Result<StoredKey, RequestError> {
    let request = CreateKeyRequest {
        user_id: id(user_id)?,
        key_version: version,
        password,
    };
    ask(broker, USER_CREATE_KEY, &request).map(|key: UserKey| StoredKey {
        version,
        public_key: key.public_key,
        wrapped_private_key: key.wrapped_private_key,
        kdf_params: key.kdf_params,
    })
}

/// Abre a chave de um utilizador. `false` se a palavra-passe não for a dele.
pub(crate) fn unlock(
    broker: &dyn Channel,
    user_id: &str,
    key: &StoredKey,
    password: Secret,
) -> Result<bool, RequestError> {
    let request = VaultUnlockRequest {
        user_id: id(user_id)?,
        key_version: key.version,
        password,
        key: UserKey {
            public_key: key.public_key.clone(),
            wrapped_private_key: key.wrapped_private_key.clone(),
            kdf_params: key.kdf_params.clone(),
        },
    };
    match ask::<Payload>(broker, VAULT_UNLOCK, &request) {
        Ok(_) => Ok(true),
        Err(RequestError::Refused(ErrorCode::NotAuthenticated)) => Ok(false),
        Err(error) => {
            // Ainda pode abrir a chave mais tarde, sem que ninguém a use ou feche.
            if error == RequestError::TimedOut {
                broker.replace();
            }
            Err(error)
        }
    }
}

/// Descarta as chaves abertas. Se o broker não o confirmar, é substituído.
pub(crate) fn discard(broker: &dyn Channel) {
    match broker.request(VAULT_LOCK, Payload::new()) {
        // Sem broker não há chaves.
        Ok(_) | Err(RequestError::Unavailable) => {}
        Err(_) => broker.replace(),
    }
}
