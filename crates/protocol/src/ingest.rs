//! Importação: plano, resultado de cada item e pedidos ao worker
//! (`docs/06-INTEGRATION-CONTRACTS.md`, secções 3, 4 e 6).

use std::{
    fmt::Write as _,
    io::{self, ErrorKind},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256 as Hasher};

use crate::{
    device::DevicePlan,
    grant::ExecutionGrant,
    session::Secret,
    values::{Id, ProviderId, Sha256, Sha256Hex},
};

/// Começa uma importação. Responde logo; o resto chega em eventos com a mesma correlação.
pub const INGEST_START: &str = "ingest.start";
/// Uma parte do plano: por inteiro não cabe numa mensagem.
pub const INGEST_PLAN_PART: &str = "ingest.plan_part";
/// Pára depois do que já está selado. Responde logo; a sessão acaba com `ingest.finished`.
pub const INGEST_CANCEL: &str = "ingest.cancel";
/// A aplicação não conseguiu pôr no caso os ficheiros de um [`INGEST_ITEMS_FOUND`]. Vem antes da confirmação do evento:
/// o broker não os sela, e pára.
pub const INGEST_REFUSE: &str = "ingest.refuse";
/// A aplicação já registou o resultado destes objetos na `case.db`.
pub const OBJECT_COMMIT: &str = "object.commit";

/// Relê objetos selados e compara-os com o que o caso diz deles. A lista já foi enviada com
/// [`INGEST_PLAN_PART`], com `verifyId` no lugar da sessão. Responde logo; pára-se com
/// [`INGEST_CANCEL`], e `ingest.finished` leva o `verifyId`.
pub const OBJECT_VERIFY: &str = "object.verify";

/// O que ficou por confirmar no cofre de um caso, depois de uma interrupção.
pub const JOURNAL_PENDING: &str = "journal.pending";
/// Acaba e confirma objetos completos que ficaram por registar. Responde logo; cada resultado chega
/// como numa importação, e `ingest.finished` leva o identificador deste pedido.
pub const JOURNAL_RESUME: &str = "journal.resume";

/// Evento: estes objetos estão no cofre, relidos e com o hash confirmado. Selam-se em lotes.
pub const INGEST_OBJECTS_READY: &str = "ingest.objects_ready";
/// Evento: ficheiros de que só se soube ao recebê-los, como os de um backup de iPhone. O broker só os sela
/// depois de a aplicação confirmar o evento, com eles já no caso.
pub const INGEST_ITEMS_FOUND: &str = "ingest.items_found";
/// Evento: pôs-se ou tirou-se a palavra-passe temporária do backup de um iPhone.
pub const INGEST_PASSWORD: &str = "ingest.password";
/// Evento: um item acabou sem dar um objeto selado.
pub const INGEST_ITEM_FINISHED: &str = "ingest.item_finished";
/// Evento: um objeto foi relido, e como estava. Um por cada objeto a que se chegou.
pub const OBJECT_VERIFIED: &str = "object.verified";
/// Evento: quanto já se fez. No máximo quatro por segundo.
pub const INGEST_PROGRESS: &str = "ingest.progress";
/// Evento: não há mais nada a esperar desta sessão.
pub const INGEST_FINISHED: &str = "ingest.finished";

/// Pedido do broker ao worker. A resposta vem depois dos bytes do ficheiro.
pub const ITEM_READ: &str = "item.read";

/// `providerId` reservado às importações (ADR-022).
pub const IMPORT_PROVIDER: &str = "import.local";

/// Tamanho máximo do texto de um plano. O broker não guarda mais do que isto.
pub const MAX_PLAN: usize = 256 * 1024 * 1024;

/// O que se vai importar e porquê. O seu hash é o que o operador confirma: mudar um campo dá outro
/// plano.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportPlan {
    pub plan_version: PlanVersion,
    pub case_id: Id,
    pub session_id: Id,
    pub provider_id: ProviderId,
    pub provider_version: String,
    /// O ficheiro ou a pasta que o operador escolheu.
    pub source_path: String,
    pub source_description: String,
    /// Texto livre, nunca interpretado (ADR-020). `null` se não foi indicado.
    pub purpose: Option<String>,
    pub authorization_reference: Option<String>,
    /// Só na extração de um telefone. Falta nos outros planos, que assim mantêm o hash que tinham.
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub device: Option<DevicePlan>,
    pub items: Vec<PlanItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanVersion {
    #[serde(rename = "1.0")]
    V1,
}

/// Um ficheiro, como estava quando foi escolhido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanItem {
    pub plan_item_id: Id,
    /// Caminho absoluto, escolhido no diálogo nativo. Num telefone, o caminho nele, ou a pergunta que se faz
    /// ao seu sistema ([`crate::is_query`]).
    pub path: String,
    pub size_bytes: u64,
    /// Milissegundos desde 1970. `null` se o sistema de ficheiros não o souber.
    pub modified_at_ms: Option<i64>,
    /// O mesmo nos ficheiros que só fazem sentido juntos: uma base SQLite e os seus `-wal`, `-shm`
    /// e `-journal`.
    pub group_id: Option<Id>,
    /// Porque não vai ser lido, se já se sabe ao planear. Fica no plano para nunca ser omitido.
    pub rejected: Option<ReasonCode>,
}

/// Um pedaço do [`ImportPlan`] em JSON canónico.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanPartRequest {
    pub session_id: Id,
    /// Bytes já enviados. Zero começa um plano novo.
    pub offset: usize,
    pub text: String,
}

/// O plano já foi enviado, em partes, com a mesma sessão: `planHash` é o SHA-256 dos seus bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartIngestRequest {
    pub grant: ExecutionGrant,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
    /// A palavra-passe temporária do backup, se o plano a pede. Já está guardada no caso.
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub backup_password: Option<Secret>,
}

/// O que aconteceu à palavra-passe temporária do backup de um iPhone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupPasswordChanged {
    pub session_id: Id,
    pub state: BackupPassword,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BackupPassword {
    Set,
    /// O iPhone recusou-a, e ficou como estava.
    NotSet,
    Removed,
    /// Não se conseguiu tirar, ou não se sabe se saiu.
    Left,
}

impl BackupPassword {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Set => "SET",
            Self::NotSet => "NOT_SET",
            Self::Removed => "REMOVED",
            Self::Left => "LEFT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelIngestRequest {
    pub session_id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitObjectRequest {
    pub case_id: Id,
    pub object_ids: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerifyRequest {
    pub verify_id: Id,
    pub case_id: Id,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
}

/// Um elemento da lista de [`OBJECT_VERIFY`]: um objeto selado, como o caso o registou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExpectedObject {
    pub object_id: Id,
    /// Do conteúdo em claro.
    pub sha256: Sha256Hex,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectVerified {
    pub verify_id: Id,
    pub object_id: Id,
    /// `null` se é exatamente o que foi selado.
    pub failure: Option<VerifyFailure>,
}

/// Porque um objeto selado não passou na verificação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerifyFailure {
    /// Foi alterado, cortado ou trocado: não é o que o caso registou.
    Altered,
    /// Não está no cofre.
    Missing,
    /// O disco não o deixou ler até ao fim: não se sabe se foi alterado.
    Unreadable,
}

impl VerifyFailure {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Altered => "ALTERED",
            Self::Missing => "MISSING",
            Self::Unreadable => "UNREADABLE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PendingRequest {
    pub case_id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingObjects {
    pub objects: Vec<PendingObject>,
    /// Há mais: pedem-se depois de tratar destes.
    pub more: bool,
    /// Registos do cofre que não se conseguem ler.
    pub unreadable: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingObject {
    pub session_id: Id,
    pub plan_item_id: Id,
    pub object_id: Id,
    /// `false` se a escrita não chegou ao fim: não há nada a aproveitar.
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeRequest {
    /// Volta em `ingest.finished`, no lugar da sessão.
    pub resume_id: Id,
    pub case_id: Id,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
    pub object_ids: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectsReady {
    pub objects: Vec<ObjectReady>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectReady {
    pub session_id: Id,
    pub plan_item_id: Id,
    pub object_id: Id,
    /// Do conteúdo em claro.
    pub sha256: Sha256Hex,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemsFound {
    pub session_id: Id,
    /// O item do plano de onde vieram.
    pub plan_item_id: Id,
    pub items: Vec<FoundFile>,
}

/// Um ficheiro que passa a ser um item, com o identificador que o broker lhe deu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundFile {
    pub plan_item_id: Id,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemFinished {
    pub session_id: Id,
    pub plan_item_id: Id,
    pub reason_code: ReasonCode,
    /// Só com [`ReasonCode::IntegrityCheckFailed`]: o objeto que ficou em quarentena.
    pub quarantined_object_id: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestFinished {
    pub session_id: Id,
}

/// Numa importação, cada byte conta duas vezes: ao ser lido da origem e ao ser confirmado no cofre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestProgress {
    pub session_id: Id,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// Porque um item não foi adquirido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReasonCode {
    SourceNotFound,
    /// Um link simbólico, uma pasta ou um dispositivo.
    SourceNotAFile,
    /// Já não é o ficheiro que foi confirmado, ou mudou durante a leitura.
    SourceChanged,
    SourceUnreadable,
    PermissionDenied,
    /// O nome não se consegue guardar sem o mudar.
    InvalidPath,
    /// O operador cancelou a meio deste ficheiro.
    Cancelled,
    /// A aplicação, o broker ou a máquina pararam antes de este ficheiro, ou o lote dele, estar completo.
    Interrupted,
    StorageFull,
    StorageUnavailable,
    /// O que ficou no disco não é o que foi escrito.
    IntegrityCheckFailed,
    /// O telefone desligou-se ou deixou de responder.
    DeviceUnavailable,
    /// O iPhone parou o backup antes do fim, ou alguém o recusou no ecrã dele.
    DeviceStopped,
    /// O iPhone bloqueou-se.
    DeviceLocked,
    /// O iPhone enviou mais ficheiros do que se aceita.
    TooManyFiles,
    /// O iPhone acabou, mas não veio, ou não veio inteira, a lista dos ficheiros.
    BackupListMissing,
    /// Não se conseguiu pôr a palavra-passe temporária, e não se pediu o backup.
    PasswordNotSet,
    /// O worker acabou antes de responder, ou não cumpriu o contrato.
    WorkerFailed,
}

impl ReasonCode {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SourceNotFound => "SOURCE_NOT_FOUND",
            Self::SourceNotAFile => "SOURCE_NOT_A_FILE",
            Self::SourceChanged => "SOURCE_CHANGED",
            Self::SourceUnreadable => "SOURCE_UNREADABLE",
            Self::PermissionDenied => "PERMISSION_DENIED",
            Self::InvalidPath => "INVALID_PATH",
            Self::Cancelled => "CANCELLED",
            Self::Interrupted => "INTERRUPTED",
            Self::StorageFull => "STORAGE_FULL",
            Self::StorageUnavailable => "STORAGE_UNAVAILABLE",
            Self::IntegrityCheckFailed => "INTEGRITY_CHECK_FAILED",
            Self::DeviceUnavailable => "DEVICE_UNAVAILABLE",
            Self::DeviceStopped => "DEVICE_STOPPED",
            Self::DeviceLocked => "DEVICE_LOCKED",
            Self::TooManyFiles => "TOO_MANY_FILES",
            Self::BackupListMissing => "BACKUP_LIST_MISSING",
            Self::PasswordNotSet => "PASSWORD_NOT_SET",
            Self::WorkerFailed => "WORKER_FAILED",
        }
    }
}

/// O que um erro ao ler a origem diz do item.
impl From<&io::Error> for ReasonCode {
    fn from(error: &io::Error) -> Self {
        match error.kind() {
            ErrorKind::NotFound => Self::SourceNotFound,
            ErrorKind::PermissionDenied => Self::PermissionDenied,
            _ => Self::SourceUnreadable,
        }
    }
}

/// Resposta do worker a [`ITEM_READ`], depois de enviar os bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemRead {
    /// `null` se o ficheiro foi lido por inteiro e não mudou.
    pub failure: Option<ReasonCode>,
}

/// Milissegundos desde 1970, como o plano os guarda. `None` fora do que cabe.
///
/// A aplicação e o worker têm de fazer a mesma conta: é o que confirma que o ficheiro é o mesmo.
#[must_use]
pub fn unix_ms(at: SystemTime) -> Option<i64> {
    match at.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).ok(),
        Err(before) => i64::try_from(before.duration().as_millis())
            .ok()?
            .checked_neg(),
    }
}

impl Sha256 {
    /// Hash de `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self::from_digest(&Hasher::digest(bytes).into())
    }

    /// Dos 32 bytes de um hash já calculado.
    #[must_use]
    pub fn from_digest(digest: &[u8; 32]) -> Self {
        Self::from_hex(&Sha256Hex::from_digest(digest))
    }
}

impl Sha256Hex {
    /// Dos 32 bytes de um hash já calculado.
    #[must_use]
    pub fn from_digest(digest: &[u8; 32]) -> Self {
        let mut text = String::with_capacity(64);
        for byte in digest {
            // Escrever numa `String` não falha.
            let _ = write!(text, "{byte:02x}");
        }
        Self::trusted(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_have_the_text_of_the_contract() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(Sha256::of(b"").as_str(), format!("sha256:{empty}"));
        let digest: [u8; 32] = Hasher::digest(b"").into();
        assert_eq!(Sha256Hex::from_digest(&digest).as_str(), empty);
        assert!(Sha256Hex::try_from(empty.to_owned()).is_ok());
    }

    #[test]
    fn reasons_are_written_as_the_contract_names_them() {
        use ReasonCode as R;
        for reason in [
            R::SourceNotFound,
            R::SourceNotAFile,
            R::SourceChanged,
            R::SourceUnreadable,
            R::PermissionDenied,
            R::InvalidPath,
            R::Cancelled,
            R::Interrupted,
            R::StorageFull,
            R::StorageUnavailable,
            R::IntegrityCheckFailed,
            R::DeviceUnavailable,
            R::DeviceStopped,
            R::DeviceLocked,
            R::TooManyFiles,
            R::BackupListMissing,
            R::PasswordNotSet,
            R::WorkerFailed,
        ] {
            assert_eq!(serde_json::to_value(reason).unwrap(), reason.as_str());
        }
        use BackupPassword as P;
        for state in [P::Set, P::NotSet, P::Removed, P::Left] {
            assert_eq!(serde_json::to_value(state).unwrap(), state.as_str());
        }
        use VerifyFailure as V;
        for failure in [V::Altered, V::Missing, V::Unreadable] {
            assert_eq!(serde_json::to_value(failure).unwrap(), failure.as_str());
        }
    }
}
