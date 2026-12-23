//! Conteúdo dos pedidos de chaves e sessão (`docs/06-INTEGRATION-CONTRACTS.md`, secção 3).

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::values::Id;

/// Pede a chave da `app.db`, guardada no keystore do SO.
pub const STORAGE_UNLOCK: &str = "storage.unlock";
/// Gera o par de chaves de um utilizador, protegido pela sua palavra-passe.
pub const USER_CREATE_KEY: &str = "user.create_key";
/// Abre a chave privada de um utilizador: é isto a autenticação.
pub const VAULT_UNLOCK: &str = "vault.unlock";
/// Descarta as chaves abertas.
pub const VAULT_LOCK: &str = "vault.lock";

/// Pedidos cuja resposta ou conteúdo tem segredos: nunca entram na `ResponseCache`.
#[must_use]
pub fn carries_secrets(message_type: &str) -> bool {
    matches!(
        message_type,
        STORAGE_UNLOCK | USER_CREATE_KEY | VAULT_UNLOCK
    )
}

/// Texto secreto. Não aparece em mensagens de depuração e é apagado da memória ao ser largado.
// ponytail: as cópias feitas pelo JSON e pelo pipe não são apagadas; ver docs/07, secção 4.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Secret(Zeroizing<String>);

impl Secret {
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(Zeroizing::new(text))
    }
}

impl From<Secret> for String {
    fn from(secret: Secret) -> Self {
        secret.0.as_str().to_owned()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageUnlockRequest {
    /// Só `true` quando ainda não existe `app.db`. Com uma base existente, uma chave em falta é
    /// um erro: criar outra esconderia a perda.
    pub create_if_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUnlockResponse {
    /// 32 bytes em hexadecimal minúsculo.
    pub database_key: Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateKeyRequest {
    pub user_id: Id,
    pub key_version: u32,
    pub password: Secret,
}

/// Par de chaves de um utilizador, como a `app.db` o guarda em `USER_KEY`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserKey {
    /// Chave pública X25519, em hexadecimal minúsculo.
    pub public_key: String,
    /// Chave privada cifrada, em hexadecimal minúsculo. Opaca para a aplicação.
    pub wrapped_private_key: String,
    /// Algoritmo, parâmetros e sal. Opaco para a aplicação.
    pub kdf_params: String,
}

/// Uma palavra-passe errada tem a resposta `NOT_AUTHENTICATED`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VaultUnlockRequest {
    pub user_id: Id,
    pub key_version: u32,
    pub password: Secret,
    pub key: UserKey,
}
