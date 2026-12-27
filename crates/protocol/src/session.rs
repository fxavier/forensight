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

/// Confirma a palavra-passe de um utilizador sem abrir a sua chave nem fechar a que está aberta.
pub const VAULT_CHECK: &str = "vault.check";
/// Gera a palavra-passe temporária de uma conta que ainda não tem chave.
pub const USER_ISSUE_PASSWORD: &str = "user.issue_password";
/// Confirma uma palavra-passe temporária.
pub const USER_CHECK_PASSWORD: &str = "user.check_password";
/// Gera a chave de recuperação. A privada só existe na resposta.
pub const RECOVERY_CREATE_KEY: &str = "recovery.create_key";
/// Confirma que um código é o da chave de recuperação.
pub const RECOVERY_CHECK_KEY: &str = "recovery.check_key";
/// Cifra a chave de um caso para outras pessoas, com o código de recuperação.
pub const RECOVERY_OPEN_CASE: &str = "recovery.open_case";
/// Gera a chave de um caso, cifrada para cada destinatário.
pub const CASE_CREATE_KEY: &str = "case.create_key";
/// Abre a cópia do utilizador com a sessão aberta, para ler a `case.db`.
pub const CASE_OPEN: &str = "case.open";
/// Cifra a chave de um caso para mais um membro.
pub const CASE_GRANT: &str = "case.grant";

/// Pedidos cuja resposta ou conteúdo tem segredos: nunca entram na `ResponseCache`.
#[must_use]
pub fn carries_secrets(message_type: &str) -> bool {
    matches!(
        message_type,
        STORAGE_UNLOCK
            | USER_CREATE_KEY
            | USER_ISSUE_PASSWORD
            | USER_CHECK_PASSWORD
            | VAULT_UNLOCK
            | VAULT_CHECK
            | RECOVERY_CREATE_KEY
            | RECOVERY_CHECK_KEY
            | RECOVERY_OPEN_CASE
            | CASE_CREATE_KEY
            | CASE_OPEN
            | crate::PACKAGE_BEGIN
            // A palavra-passe de um backup.
            | crate::PARSE_START
            | crate::INGEST_START
            | crate::DEVICE_SCAN
            // Não são segredos, mas são conteúdo do telefone, e muito.
            | crate::MEDIA_PREVIEW
            | crate::MEDIA_READ
            | crate::DEVICE_PART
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IssuePasswordRequest {
    pub user_id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuePasswordResponse {
    pub password: Secret,
    /// O que a `app.db` guarda até ao primeiro uso. Opaco para a aplicação.
    pub verifier: String,
}

/// Uma palavra-passe errada tem a resposta `NOT_AUTHENTICATED`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckPasswordRequest {
    pub user_id: Id,
    pub password: Secret,
    pub verifier: String,
}

/// Conteúdo de `vault.unlock` e de `vault.check`. Uma palavra-passe errada tem a resposta
/// `NOT_AUTHENTICATED`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VaultUnlockRequest {
    pub user_id: Id,
    pub key_version: u32,
    pub password: Secret,
    pub key: UserKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRecoveryKeyResponse {
    /// Chave pública X25519, em hexadecimal minúsculo.
    pub public_key: String,
    /// O que a pessoa guarda fora da máquina: quem o tiver abre todos os casos.
    pub code: Secret,
}

/// Um código errado tem a resposta `NOT_AUTHENTICATED`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckRecoveryKeyRequest {
    pub public_key: String,
    pub code: Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateCaseKeyRequest {
    pub case_id: Id,
    /// Os membros e a chave de recuperação, já escolhidos pela aplicação.
    pub recipients: Vec<CaseKeyRecipient>,
}

/// Quem recebe uma cópia da chave de um caso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaseKeyRecipient {
    /// Utilizador ou chave de recuperação.
    pub id: Id,
    pub key_version: u32,
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCaseKeyResponse {
    /// Chave da `case.db`, em hexadecimal minúsculo. A chave do caso nunca sai do broker.
    pub database_key: Secret,
    /// Uma cópia cifrada por destinatário, pela mesma ordem. Opacas para a aplicação.
    pub wrapped_keys: Vec<String>,
}

/// Responde como [`CreateCaseKeyRequest`]. Um código errado tem a resposta `NOT_AUTHENTICATED`; uma
/// cópia alterada, ou de outro caso, `INTEGRITY_CHECK_FAILED`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoverCaseRequest {
    pub case_id: Id,
    pub case_key_version: u32,
    /// Para quem a cópia foi cifrada.
    pub recovery_key: CaseKeyRecipient,
    pub code: Secret,
    pub wrapped_key: String,
    pub recipients: Vec<CaseKeyRecipient>,
}

/// Uma cópia para mais um membro, feita a partir da do utilizador da sessão. Recusa como
/// [`OpenCaseRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrantCaseRequest {
    pub case_id: Id,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
    pub recipient: CaseKeyRecipient,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantCaseResponse {
    pub wrapped_key: String,
}

/// Sem sessão aberta, a resposta é `NOT_AUTHENTICATED`; se a cópia não for do utilizador que a
/// abriu, `INTEGRITY_CHECK_FAILED`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenCaseRequest {
    pub case_id: Id,
    pub case_key_version: u32,
    pub wrapped_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCaseResponse {
    pub database_key: Secret,
}
