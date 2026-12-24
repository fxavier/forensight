//! Pedidos de chaves ao broker (`protocol::session`).

use protocol::{
    CASE_CREATE_KEY, CASE_GRANT, CASE_OPEN, CaseKeyRecipient, CheckPasswordRequest,
    CheckRecoveryKeyRequest, CreateCaseKeyRequest, CreateCaseKeyResponse, CreateKeyRequest,
    CreateRecoveryKeyResponse, ErrorCode, GrantCaseRequest, GrantCaseResponse, Id,
    IssuePasswordRequest, IssuePasswordResponse, OpenCaseRequest, OpenCaseResponse, Payload,
    RECOVERY_CHECK_KEY, RECOVERY_CREATE_KEY, RECOVERY_OPEN_CASE, RecoverCaseRequest,
    STORAGE_UNLOCK, Secret, StorageUnlockRequest, StorageUnlockResponse, USER_CHECK_PASSWORD,
    USER_CREATE_KEY, USER_ISSUE_PASSWORD, UserKey, VAULT_CHECK, VAULT_LOCK, VAULT_UNLOCK,
    VaultUnlockRequest, from_payload, to_payload,
};
use serde::{Serialize, de::DeserializeOwned};
use storage_sqlite::StoredKey;

use crate::{
    broker::{Channel, RequestError},
    command::{CommandError, CommandErrorCode},
};

pub(crate) fn ask<T: DeserializeOwned>(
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
    let answer = accepted(broker, VAULT_UNLOCK, &opening(user_id, key, password)?);
    // Ainda pode abrir a chave mais tarde, sem que ninguém a use ou feche.
    if answer == Err(RequestError::TimedOut) {
        broker.replace();
    }
    answer
}

/// Confirma a palavra-passe de um utilizador, sem mudar as chaves abertas.
pub(crate) fn check(
    broker: &dyn Channel,
    user_id: &str,
    key: &StoredKey,
    password: Secret,
) -> Result<bool, RequestError> {
    accepted(broker, VAULT_CHECK, &opening(user_id, key, password)?)
}

/// Palavra-passe temporária nova, e o verificador a guardar.
pub(crate) fn issue_temporary(
    broker: &dyn Channel,
    user_id: &str,
) -> Result<IssuePasswordResponse, RequestError> {
    let request = IssuePasswordRequest {
        user_id: id(user_id)?,
    };
    ask(broker, USER_ISSUE_PASSWORD, &request)
}

/// Confirma uma palavra-passe temporária.
pub(crate) fn check_temporary(
    broker: &dyn Channel,
    user_id: &str,
    verifier: &str,
    password: Secret,
) -> Result<bool, RequestError> {
    let request = CheckPasswordRequest {
        user_id: id(user_id)?,
        password,
        verifier: verifier.to_owned(),
    };
    accepted(broker, USER_CHECK_PASSWORD, &request)
}

/// Chave de recuperação nova. O código só existe nesta resposta.
pub(crate) fn create_recovery(
    broker: &dyn Channel,
) -> Result<CreateRecoveryKeyResponse, RequestError> {
    ask(broker, RECOVERY_CREATE_KEY, &Payload::new())
}

/// Confirma o código de recuperação.
pub(crate) fn check_recovery(
    broker: &dyn Channel,
    public_key: String,
    code: Secret,
) -> Result<bool, RequestError> {
    let request = CheckRecoveryKeyRequest { public_key, code };
    accepted(broker, RECOVERY_CHECK_KEY, &request)
}

/// Chave nova de um caso: a da sua base e uma cópia por destinatário, pela mesma ordem.
pub(crate) struct NewCaseKey<const N: usize> {
    pub database_key: Secret,
    pub wrapped_keys: [String; N],
}

pub(crate) fn create_case<const N: usize>(
    broker: &dyn Channel,
    case_id: &str,
    recipients: [CaseKeyRecipient; N],
) -> Result<NewCaseKey<N>, RequestError> {
    let request = CreateCaseKeyRequest {
        case_id: id(case_id)?,
        recipients: recipients.into(),
    };
    let created: CreateCaseKeyResponse = ask(broker, CASE_CREATE_KEY, &request)?;
    // Com uma cópia a menos, alguém ficava sem acesso ao caso.
    let wrapped_keys = created.wrapped_keys.try_into();
    Ok(NewCaseKey {
        database_key: created.database_key,
        wrapped_keys: wrapped_keys.map_err(|_| RequestError::Malformed)?,
    })
}

/// A chave de um caso, com o código de recuperação. `None` se o código estiver errado.
pub(crate) fn recover_case<const N: usize>(
    broker: &dyn Channel,
    request: &RecoverCaseRequest,
) -> Result<Option<NewCaseKey<N>>, CommandError> {
    let opened: CreateCaseKeyResponse = match ask(broker, RECOVERY_OPEN_CASE, request) {
        Ok(opened) => opened,
        Err(RequestError::Refused(ErrorCode::NotAuthenticated)) => return Ok(None),
        // O que está no disco é que está estragado, e não o código.
        Err(RequestError::Refused(
            ErrorCode::IntegrityCheckFailed | ErrorCode::ProtocolViolation,
        )) => return Err(CommandErrorCode::CaseUnreadable.into()),
        Err(error) => return Err(error.into()),
    };
    let wrapped_keys = opened.wrapped_keys.try_into();
    Ok(Some(NewCaseKey {
        database_key: opened.database_key,
        wrapped_keys: wrapped_keys.map_err(|_| RequestError::Malformed)?,
    }))
}

/// Chave da base de um caso, com a cópia do dono da sessão.
pub(crate) fn open_case(
    broker: &dyn Channel,
    case_id: &str,
    case_key_version: u32,
    wrapped_key: &str,
) -> Result<Secret, RequestError> {
    let request = OpenCaseRequest {
        case_id: id(case_id)?,
        case_key_version,
        wrapped_key: wrapped_key.to_owned(),
    };
    ask(broker, CASE_OPEN, &request).map(|response: OpenCaseResponse| response.database_key)
}

/// Cópia da chave de um caso para mais um membro, a partir da do dono da sessão.
pub(crate) fn grant_case(
    broker: &dyn Channel,
    case_id: &str,
    case_key_version: u32,
    wrapped_key: &str,
    recipient: CaseKeyRecipient,
) -> Result<String, RequestError> {
    let request = GrantCaseRequest {
        case_id: id(case_id)?,
        case_key_version,
        wrapped_key: wrapped_key.to_owned(),
        recipient,
    };
    ask(broker, CASE_GRANT, &request).map(|response: GrantCaseResponse| response.wrapped_key)
}

fn opening(
    user_id: &str,
    key: &StoredKey,
    password: Secret,
) -> Result<VaultUnlockRequest, RequestError> {
    Ok(VaultUnlockRequest {
        user_id: id(user_id)?,
        key_version: key.version,
        password,
        key: UserKey {
            public_key: key.public_key.clone(),
            wrapped_private_key: key.wrapped_private_key.clone(),
            kdf_params: key.kdf_params.clone(),
        },
    })
}

/// `false` se o broker recusar a palavra-passe.
fn accepted(
    broker: &dyn Channel,
    message_type: &str,
    request: &impl Serialize,
) -> Result<bool, RequestError> {
    match ask::<Payload>(broker, message_type, request) {
        Ok(_) => Ok(true),
        Err(RequestError::Refused(ErrorCode::NotAuthenticated)) => Ok(false),
        Err(error) => Err(error),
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
