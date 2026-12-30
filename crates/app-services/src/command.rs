//! Comandos da interface, o que devolvem e quando podem correr.

use std::path::PathBuf;

use domain_acquisition::SessionStatus as IngestStatus;
use domain_cases::CaseStatus;
use domain_identity::Role;
use protocol::{DeviceArea, ErrorCode, Secret};
use serde::{Deserialize, Serialize};
use storage_sqlite::StorageError;

use crate::broker::{BrokerState, RequestError};

/// Comando pedido pela interface.
#[derive(Debug)]
pub enum Command {
    GetAppStatus,
    Bootstrap(BootstrapInput),
    Login(LoginInput),
    Logout,
    Lock,
    Reauthenticate(ReauthenticateInput),
    SetPassword(SetPasswordInput),
    ListUsers,
    CreateUser(CreateUserInput),
    SetUserRole(SetUserRoleInput),
    DisableUser(UserInput),
    ResetUser(UserInput),
    VerifyUserKey(VerifyUserKeyInput),
    GetRecoveryKey,
    CreateRecoveryKey,
    TestRecoveryKey(TestRecoveryKeyInput),
    ListCases,
    CreateCase(CreateCaseInput),
    GetCase(CaseInput),
    ListCustody(CustodyInput),
    SetCaseMember(SetCaseMemberInput),
    RestoreCaseMember(RestoreCaseMemberInput),
    CloseCase(CaseInput),
    ReopenCase(ReopenCaseInput),
    ArchiveCase(CaseInput),
    /// O caminho vem do diálogo nativo, aberto pelo host, e nunca da interface.
    SelectImportSource(PathBuf),
    /// O telefone ligado por USB.
    SelectDevice,
    PrepareImport(PrepareImportInput),
    StartImport(StartImportInput),
    CancelImport(CaseInput),
    ListEvidence(CaseInput),
    ListImportItems(ImportItemsInput),
    ListFiles(FilesInput),
    /// O ficheiro vem do diálogo nativo, como em `SaveCheckpoint`.
    AddHashList(AddHashListInput, PathBuf),
    UseHashList(UseHashListInput),
    ListHashLists(CaseInput),
    VerifyEvidence(VerifyEvidenceInput),
    CancelVerification(CaseInput),
    StartProcessing(StartProcessingInput),
    /// Analisa, uma a uma, as respostas de telefones de que ainda não se leu nada.
    AnalyseAnswers(CaseInput),
    ReadImages(ReadImagesInput),
    /// Diz o que é cada ficheiro de uma importação, pelos bytes, até não faltar nenhum.
    IdentifyFiles(ImportInput),
    /// Lê o texto dos documentos já identificados de uma importação, e a lista do que há nos ZIP, até não faltar
    /// nenhum.
    ReadDocuments(ImportInput),
    /// Resume cada imagem do caso, para se compararem, até não faltar nenhuma.
    CompareImages(CaseInput),
    CancelJob(CaseInput),
    ListJobs(CaseInput),
    GetJob(JobInput),
    ListJobRows(RowsInput),
    ListArtifacts(ArtifactsInput),
    CompareArtifacts(CompareInput),
    ListConversations(ConversationsInput),
    SearchArtifacts(SearchInput),
    ListLinks(LinksInput),
    Bookmark(BookmarkInput),
    BookmarkFile(BookmarkFileInput),
    GetConversation(ConversationInput),
    ListBackupFiles(BackupFilesInput),
    ListImages(ImagesInput),
    /// O texto de um documento, ou a lista de um ZIP, aos poucos.
    GetDocument(DocumentInput),
    ListSimilarImages(SimilarInput),
    PreviewMedia(MediaInput),
    OpenMedia(MediaInput),
    /// Um pedaço do ficheiro, a partir deste byte. Só o pede o host, para o que a janela está a tocar.
    ReadMedia(MediaInput, u64),
    CreateCheckpoint(CaseInput),
    AnchorCheckpoint(AnchorCheckpointInput),
    /// A pasta vem do diálogo nativo, aberto pelo host, e nunca da interface.
    SaveCheckpoint(CheckpointInput, PathBuf),
    /// O ficheiro vem do diálogo nativo, como em `SaveCheckpoint`.
    VerifyCustody(CaseInput, PathBuf),
    PreviewExport(PreviewExportInput),
    /// A pasta vem do diálogo nativo, como em `SaveCheckpoint`.
    ExportPackage(ExportPackageInput, PathBuf),
    CancelExport(CaseInput),
    VoidImport(VoidImportInput),
    /// Tira do iPhone a palavra-passe temporária que lá pode ter ficado.
    RemoveBackupPassword(ImportInput),
    RestoreVoidedImport(ImportInput),
    ListRecoverableCases,
    RecoverCaseAccess(RecoverCaseInput),
    /// O ficheiro vem do diálogo nativo, como em `SaveCheckpoint`.
    InstallLicence(PathBuf),
}

/// Primeira conta, sempre de administrador.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BootstrapInput {
    pub username: String,
    pub display_name: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub password: Secret,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LoginInput {
    pub username: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub password: Secret,
}

/// Palavra-passe do utilizador da sessão.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReauthenticateInput {
    #[cfg_attr(test, ts(type = "string"))]
    pub password: Secret,
}

/// Palavra-passe definitiva, de quem entrou com uma temporária.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SetPasswordInput {
    #[cfg_attr(test, ts(type = "string"))]
    pub password: Secret,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CreateUserInput {
    pub username: String,
    pub display_name: String,
    #[cfg_attr(test, ts(type = "Role"))]
    pub role: Role,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SetUserRoleInput {
    pub user_id: String,
    #[cfg_attr(test, ts(type = "Role"))]
    pub role: Role,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UserInput {
    pub user_id: String,
}

/// Credenciais de quem verifica. A chave verificada é a do dono da sessão, que está presente.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VerifyUserKeyInput {
    pub username: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub password: Secret,
}

/// O código, copiado do papel.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TestRecoveryKeyInput {
    #[cfg_attr(test, ts(type = "string"))]
    pub code: Secret,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CreateCaseInput {
    pub reference: String,
    pub title: String,
    pub classification: String,
    /// Vazio se não houver.
    pub process_number: String,
    /// Quem cria é sempre o primeiro membro.
    pub second_member_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaseInput {
    pub case_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustodyInput {
    pub case_id: String,
    /// Só os eventos anteriores a este. `null` para os mais recentes.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub before: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportItemsInput {
    pub case_id: String,
    pub session_id: String,
    /// Quantos já se têm.
    pub offset: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VerifyEvidenceInput {
    pub case_id: String,
    /// `null` para todo o caso.
    pub object_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportInput {
    pub case_id: String,
    pub session_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VoidImportInput {
    pub case_id: String,
    pub session_id: String,
    pub reason: String,
}

/// O que se exporta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ExportKind {
    Report,
    /// Também com os ficheiros, a custódia e a sua assinatura.
    EvidencePackage,
}

/// O que se escolheu exportar.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PreviewExportInput {
    pub case_id: String,
    pub kind: ExportKind,
    /// As importações a incluir. Uma anulada fica sempre de fora.
    pub session_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ExportPackageInput {
    pub case_id: String,
    pub kind: ExportKind,
    pub session_ids: Vec<String>,
    /// O da pré-visualização: se o caso mudou depois dela, tem de se ver outra vez.
    #[cfg_attr(test, ts(type = "number"))]
    pub custody_seq: i64,
    /// O mesmo, para as marcas, que não estão na custódia.
    #[cfg_attr(test, ts(type = "number"))]
    pub marks: i64,
    /// A pessoa confirmou que o pacote sai sem cifra. Um relatório sai sempre em claro.
    pub clear: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CheckpointInput {
    pub case_id: String,
    pub checkpoint_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AnchorCheckpointInput {
    pub case_id: String,
    pub checkpoint_id: String,
    /// Onde ficou guardado, em texto livre.
    pub location: String,
}

/// O que o diálogo nativo deixa escolher.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SelectSourceInput {
    pub folder: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SetCaseMemberInput {
    pub case_id: String,
    pub user_id: String,
    /// `true` para incluir, `false` para retirar.
    pub member: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RestoreCaseMemberInput {
    pub case_id: String,
    pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RecoverCaseInput {
    pub case_id: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub code: Secret,
    /// Como num caso novo: quem recupera nunca fica sozinho com ele.
    pub second_member_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReopenCaseInput {
    pub case_id: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PrepareImportInput {
    pub case_id: String,
    /// O que `select_import_source` devolveu.
    pub selection_id: String,
    pub source_description: String,
    /// Texto livre, ou vazio.
    pub purpose: String,
    /// Texto livre, ou vazio.
    pub authorization_reference: String,
    /// As partes do telefone que se extraem. Vazio nas outras importações.
    #[cfg_attr(test, ts(type = "Array<DeviceArea>"))]
    pub areas: Vec<DeviceArea>,
    /// Pôr no iPhone, só durante o backup, uma palavra-passe gerada pelo programa. Só num que não tenha nenhuma.
    pub temporary_password: bool,
}

/// A confirmação: vale só para o plano com este hash.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StartImportInput {
    pub case_id: String,
    pub plan_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionState {
    None,
    /// Entrou com uma palavra-passe temporária e ainda não definiu a sua.
    PasswordRequired,
    Locked,
    Active(Role),
}

impl Command {
    /// Se cria um caso ou traz evidência nova, o que sem licença não se faz (ADR-024). Um comando de
    /// extração tem de entrar aqui.
    pub(crate) fn needs_licence(&self) -> bool {
        matches!(
            self,
            Self::CreateCase(_)
                | Self::SelectImportSource(_)
                | Self::SelectDevice
                | Self::PrepareImport(_)
                | Self::StartImport(_)
        )
    }

    /// Única decisão sobre o que corre em cada estado da sessão e com que perfil (`docs/07`,
    /// tabela de permissões). Sem `_`, para que um comando novo não compile sem ser classificado.
    pub(crate) fn check(&self, session: SessionState) -> Result<(), CommandError> {
        let active = matches!(session, SessionState::Active(_));
        let only = |roles: &[Role]| match session {
            SessionState::Active(own) if !roles.contains(&own) => Err(CommandErrorCode::Forbidden),
            _ => Ok(active),
        };
        let allowed = match self {
            Self::GetAppStatus => true,
            Self::Bootstrap(_) => session == SessionState::None,
            // Com a sessão bloqueada, outra pessoa pode entrar em vez de quem a tinha.
            Self::Login(_) => matches!(session, SessionState::None | SessionState::Locked),
            Self::Logout => session != SessionState::None,
            Self::Reauthenticate(_) => active || session == SessionState::Locked,
            Self::SetPassword(_) => session == SessionState::PasswordRequired,
            Self::Lock
            | Self::ListUsers
            | Self::VerifyUserKey(_)
            | Self::GetRecoveryKey
            | Self::ListCases => active,
            Self::CreateUser(_)
            | Self::SetUserRole(_)
            | Self::DisableUser(_)
            | Self::ResetUser(_) => only(&[Role::Admin])?,
            Self::InstallLicence(_) => only(&[Role::LabManager, Role::Admin])?,
            Self::CreateRecoveryKey
            | Self::TestRecoveryKey(_)
            | Self::SetCaseMember(_)
            | Self::CloseCase(_)
            | Self::ReopenCase(_)
            | Self::ArchiveCase(_)
            | Self::VoidImport(_)
            | Self::ListRecoverableCases
            | Self::RecoverCaseAccess(_)
            | Self::RestoreVoidedImport(_) => only(&[Role::LabManager])?,
            Self::CreateCase(_)
            | Self::SelectImportSource(_)
            | Self::SelectDevice
            | Self::PrepareImport(_)
            | Self::StartImport(_)
            | Self::CancelImport(_)
            // Só repõe o telefone como estava: também sem licença.
            | Self::RemoveBackupPassword(_) => only(&[Role::Operator, Role::LabManager])?,
            Self::CreateCheckpoint(_)
            | Self::AnchorCheckpoint(_)
            | Self::SaveCheckpoint(..)
            | Self::PreviewExport(PreviewExportInput {
                kind: ExportKind::Report,
                ..
            })
            | Self::ExportPackage(
                ExportPackageInput {
                    kind: ExportKind::Report,
                    ..
                },
                _,
            ) => only(&[Role::Operator, Role::Examiner, Role::LabManager])?,
            // Um pacote leva os ficheiros.
            Self::PreviewExport(PreviewExportInput {
                kind: ExportKind::EvidencePackage,
                ..
            })
            | Self::ExportPackage(
                ExportPackageInput {
                    kind: ExportKind::EvidencePackage,
                    ..
                },
                _,
            )
            | Self::CancelExport(_)
            | Self::StartProcessing(_)
            | Self::AnalyseAnswers(_)
            | Self::ReadImages(_)
            | Self::IdentifyFiles(_)
            | Self::ReadDocuments(_)
            | Self::CompareImages(_)
            | Self::Bookmark(_)
            | Self::BookmarkFile(_)
            // Uma lista é um meio de análise, e não evidência: não a traz quem importa, e não precisa de licença.
            | Self::AddHashList(..)
            | Self::UseHashList(_)
            | Self::CancelJob(_) => only(&[Role::Examiner, Role::LabManager])?,
            // A pertença ao caso é verificada a seguir, pela cópia da chave.
            Self::GetCase(_)
            | Self::ListCustody(_)
            | Self::ListEvidence(_)
            | Self::ListImportItems(_)
            | Self::ListFiles(_)
            | Self::ListHashLists(_)
            | Self::VerifyEvidence(_)
            | Self::CancelVerification(_)
            | Self::ListJobs(_)
            | Self::GetJob(_)
            | Self::ListJobRows(_)
            | Self::ListArtifacts(_)
            | Self::CompareArtifacts(_)
            | Self::ListConversations(_)
            | Self::SearchArtifacts(_)
            | Self::ListLinks(_)
            | Self::GetConversation(_)
            | Self::ListBackupFiles(_)
            | Self::ListImages(_)
            | Self::GetDocument(_)
            | Self::ListSimilarImages(_)
            | Self::PreviewMedia(_)
            | Self::OpenMedia(_)
            | Self::ReadMedia(..)
            | Self::VerifyCustody(..)
            | Self::RestoreCaseMember(_) => only(&[
                Role::Operator,
                Role::Examiner,
                Role::LabManager,
                Role::Reviewer,
            ])?,
        };
        if allowed {
            return Ok(());
        }
        Err(match session {
            SessionState::None => CommandErrorCode::NotAuthenticated,
            SessionState::PasswordRequired => CommandErrorCode::PasswordRequired,
            SessionState::Locked => CommandErrorCode::SessionLocked,
            SessionState::Active(_) => CommandErrorCode::SessionActive,
        }
        .into())
    }
}

/// Resposta a um comando, serializada sem invólucro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Reply {
    AppStatus(AppStatus),
    Users(Vec<UserSummary>),
    PasswordIssued(PasswordIssued),
    UserDisabled(UserDisabled),
    RecoveryKey(Option<RecoveryKeyStatus>),
    RecoveryKeyCreated(RecoveryKeyCreated),
    Cases(Vec<CaseSummary>),
    CaseCreated(CaseCreated),
    RecoverableCases(RecoverableCases),
    Case(CaseView),
    Custody(CustodyView),
    ImportSource(ImportSource),
    ImportPlan(ImportPlanView),
    Evidence(Vec<ImportView>),
    ImportItems(Vec<ImportItemView>),
    Files(FilesView),
    HashList(HashListView),
    HashLists(Vec<HashListView>),
    Jobs(Vec<JobView>),
    Job(Box<ParsedView>),
    JobRows(Vec<RowView>),
    Artifacts(Vec<ArtifactView>),
    Conversations(ConversationsView),
    Search(SearchView),
    Links(LinksView),
    Bookmark(Option<BookmarkView>),
    Comparison(ComparisonView),
    BackupFiles(BackupFilesView),
    Images(Vec<ImageView>),
    Document(Box<DocumentView>),
    Similar(SimilarView),
    Preview(PreviewView),
    OpenedMedia(OpenedMedia),
    MediaPart(MediaPart),
    SavedCheckpoint(SavedCheckpoint),
    CustodyComparison(CustodyComparison),
    ExportPreview(ExportPreview),
    Exported(Exported),
    /// Feito, sem mais nada a dizer.
    Done,
}

/// Estado da aplicação, visível sem sessão iniciada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AppStatus {
    pub version: &'static str,
    pub broker: BrokerState,
    pub storage: StorageState,
    pub session: Option<SessionStatus>,
    /// O que está a correr no cofre, em qualquer caso. `null` se não houver nada.
    pub activity: Option<Activity>,
    /// `null` enquanto não houver contas, ou a base não abrir.
    pub licence: Option<LicenceStatus>,
}

/// Até quando se pode criar casos e importar (ADR-024).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LicenceStatus {
    /// O que se dá a quem passa a licença.
    pub installation: String,
    /// O nome que está na licença, ou `null` no período experimental.
    pub client: Option<String>,
    /// O primeiro instante em que já não serve.
    #[cfg_attr(test, ts(type = "number"))]
    pub ends_ms: i64,
    /// `0` se já acabou. Um dia começado conta.
    pub days_left: u32,
    /// O relógio do computador está atrás da hora mais tardia que se viu, que é esta e que conta.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub clock_behind_ms: Option<i64>,
}

/// Um trabalho demorado. Só corre um de cada vez.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Activity {
    pub kind: ActivityKind,
    pub percent: u8,
    /// De que caso é. `None` a quem não é membro dele.
    pub case_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ActivityKind {
    Import,
    /// Apurar o que uma importação interrompida deixou.
    Recovery,
    Verification,
    /// Um pacote a sair.
    Export,
    Analysis,
    /// Ver o que são os ficheiros de uma importação. A percentagem é do pedido todo.
    Identification,
    /// Ler os documentos de uma importação. O mesmo.
    Documents,
    /// Resumir as imagens de um caso, para se compararem. A percentagem é do pedido todo.
    Comparison,
}

/// Estado da `app.db`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum StorageState {
    /// Ainda por abrir: falta o broker.
    Starting,
    /// Outra instância da aplicação está a usar a mesma pasta.
    InUse,
    /// Aberta, sem nenhuma conta.
    SetupRequired,
    /// Aberta e com contas.
    Ready,
    /// O keystore do SO não deu a chave. Nada foi criado nem apagado.
    KeyUnavailable,
    /// Está danificada ou foi cifrada com outra chave.
    Unreadable,
    /// Foi escrita por uma versão mais recente da aplicação.
    Newer,
    /// O disco não a deixa abrir.
    Unavailable,
}

/// Sessão iniciada, ativa ou bloqueada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SessionStatus {
    pub display_name: String,
    #[cfg_attr(test, ts(type = "Role"))]
    pub role: Role,
    pub locked: bool,
    /// Entrou com uma palavra-passe temporária: só pode definir a sua ou sair.
    pub password_required: bool,
    /// Chave do dono da sessão. `None` até definir a palavra-passe.
    pub key: Option<KeyStatus>,
}

/// O que se mostra da chave de um utilizador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct KeyStatus {
    /// Para duas pessoas compararem.
    pub code: String,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct KeyVerification {
    /// Nome da pessoa e, entre parênteses, o nome de utilizador, que é único.
    pub by: String,
    /// RFC 3339, em UTC.
    pub at: String,
}

/// Uma conta na lista. Só o administrador recebe as desativadas e o prazo das temporárias.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UserSummary {
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[cfg_attr(test, ts(type = "Role"))]
    pub role: Role,
    pub enabled: bool,
    pub key: Option<KeyStatus>,
    /// Quem verificou a chave em uso, para que uma verificação estranha dê nas vistas.
    pub verification: Option<KeyVerification>,
    /// Milissegundos desde 1970. `None` se não houver palavra-passe temporária por usar.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub temporary_password_expires_at: Option<i64>,
}

/// A única vez que a palavra-passe temporária é mostrada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PasswordIssued {
    #[cfg_attr(test, ts(type = "string"))]
    pub temporary_password: Secret,
}

/// Resultado de desativar uma conta. Pode ser urgente: avisa-se, mas não se impede.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UserDisabled {
    /// Números dos casos que ficaram sem um responsável que os consiga abrir.
    pub cases_without_manager: Vec<String>,
}

/// Quem gerou a chave de recuperação, quando, e se já se provou que a cópia guardada funciona.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RecoveryKeyStatus {
    /// Nome da pessoa e, entre parênteses, o nome de utilizador.
    pub created_by: String,
    /// RFC 3339, em UTC.
    pub created_at: String,
    pub tested_at: Option<String>,
}

/// A única vez que o código de recuperação é mostrado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RecoveryKeyCreated {
    #[cfg_attr(test, ts(type = "string"))]
    pub code: Secret,
}

/// Casos cuja pasta está cá, mas que ninguém consegue abrir nesta instalação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RecoverableCases {
    /// Onde se põe a cópia da pasta dos casos de outra máquina. Só para mostrar.
    pub folder: String,
    pub cases: Vec<RecoverableCase>,
    /// Outros que também ninguém abre, mas cuja cópia da chave falta ou não se percebe.
    pub unreadable: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RecoverableCase {
    pub id: String,
    pub number: String,
}

/// Um caso na lista.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaseSummary {
    pub id: String,
    /// Neutro: visível a quem não é membro.
    pub number: String,
    #[cfg_attr(test, ts(type = "CaseStatus"))]
    pub status: CaseStatus,
    /// `None` para o administrador, ou se o caso não se conseguir abrir.
    pub header: Option<CaseHeader>,
}

/// O que identifica um caso para os seus membros.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaseHeader {
    pub reference: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaseCreated {
    pub id: String,
    pub number: String,
}

/// Um caso, como os membros o veem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaseView {
    pub id: String,
    pub number: String,
    #[cfg_attr(test, ts(type = "CaseStatus"))]
    pub status: CaseStatus,
    pub reference: String,
    pub title: String,
    pub classification: String,
    pub process_number: Option<String>,
    /// RFC 3339, em UTC.
    pub created_at: String,
    pub members: Vec<CaseMember>,
    /// Objetos no cofre que não se conseguiram apurar depois de uma interrupção. `null` se nem se
    /// conseguiu ver se os há, ou se há outro trabalho a correr.
    pub unresolved: Option<u32>,
    /// Objetos selados que já falharam alguma verificação, mesmo que depois tenham passado.
    pub incidents: u32,
    /// Se há uma verificação deste caso a correr.
    pub verifying: bool,
    /// Se há um pacote deste caso a sair.
    pub exporting: bool,
    /// Objetos que não passaram numa verificação que não se conseguiu registar. `null` se todas o
    /// ficaram.
    pub unrecorded: Option<u32>,
    /// As últimas, da mais recente para a mais antiga.
    pub verifications: Vec<VerificationView>,
}

/// Uma verificação que acabou, seja como for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VerificationView {
    /// De onde veio o único objeto verificado. `null` se foi todo o caso.
    pub path: Option<String>,
    pub result: VerificationResult,
    /// Objetos a verificar.
    pub total: u32,
    pub checked: u32,
    /// Dos verificados, os que não estavam como foram selados.
    pub failed: u32,
    /// Os que ficaram de fora por estarem em quarentena.
    pub quarantined: u32,
    pub verified_by: String,
    /// RFC 3339, em UTC.
    pub started_at: String,
    pub finished_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum VerificationResult {
    /// Chegou a todos os objetos. Não diz se passaram: ver `failed`.
    Completed,
    Cancelled,
    /// A aplicação ou o broker pararam antes do fim.
    Interrupted,
}

impl VerificationResult {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "COMPLETED",
            Self::Cancelled => "CANCELLED",
            Self::Interrupted => "INTERRUPTED",
        }
    }

    /// O inverso de [`VerificationResult::as_str`].
    pub(crate) fn parse(text: &str) -> Option<Self> {
        [Self::Completed, Self::Cancelled, Self::Interrupted]
            .into_iter()
            .find(|result| result.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaseMember {
    pub id: String,
    /// Nome da pessoa e, entre parênteses, o nome de utilizador.
    pub name: String,
    #[cfg_attr(test, ts(type = "Role"))]
    pub role: Role,
    pub access: MemberAccess,
}

/// Se um membro consegue abrir o caso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum MemberAccess {
    Active,
    /// A conta foi reposta e a chave nova já está verificada: outro membro pode restaurá-lo.
    Restorable,
    /// A conta está desativada, ou foi reposta e ainda não tem uma chave verificada.
    None,
}

/// A custódia de um caso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustodyView {
    /// Uma página, por ordem.
    pub events: Vec<CustodyEntry>,
    /// Eventos da cadeia inteira, que é toda verificada de cada vez.
    pub total: u32,
    /// Se há outros antes destes.
    pub earlier: bool,
    /// Primeiro ponto em que a cadeia não bate certo. `None` não prova que não faltem os últimos.
    pub broken: Option<CustodyBreak>,
    pub anchoring: AnchoringView,
}

/// Até onde a custódia está protegida contra quem controla a máquina.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AnchoringView {
    /// Eventos depois do último checkpoint que alguém declarou ter guardado fora da máquina.
    pub unanchored: u32,
    /// Quando aconteceu o primeiro deles. RFC 3339, em UTC.
    pub since: Option<String>,
    pub signed: SignedStanding,
    /// Do mais avançado para o mais antigo.
    pub checkpoints: Vec<CheckpointView>,
}

/// Se a custódia ainda tem o último ponto que o broker assinou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum SignedStanding {
    /// Tem, ou ainda não se assinou nenhum.
    Consistent,
    /// Já não tem: perdeu eventos, ou tem outros no lugar deles.
    Regressed,
    /// O registo do broker está danificado, ou falta-lhe um que o caso tem.
    Damaged,
    /// Não se conseguiu perguntar.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CheckpointView {
    pub id: String,
    /// Último evento que cobre.
    #[cfg_attr(test, ts(type = "number"))]
    pub seq: i64,
    pub event_hash: String,
    /// RFC 3339, em UTC.
    pub created_at: String,
    /// `null` enquanto ninguém declarar que o guardou fora da máquina.
    pub anchor: Option<AnchorView>,
}

/// Uma declaração, e não um facto que o sistema tenha confirmado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AnchorView {
    pub location: String,
    pub by: String,
    /// RFC 3339, em UTC.
    pub at: String,
}

/// O nome do ficheiro que se escreveu na pasta escolhida.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SavedCheckpoint {
    pub file: String,
}

/// O que sai e o que fica de fora, antes de sair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ExportPreview {
    /// Último evento da custódia que se incluiu.
    #[cfg_attr(test, ts(type = "number"))]
    pub custody_seq: i64,
    /// Mudanças de marcas, de registos e de ficheiros, até agora: cresce com cada uma.
    #[cfg_attr(test, ts(type = "number"))]
    pub marks: i64,
    pub included: Vec<ExportImport>,
    pub excluded: Vec<ExportImport>,
    /// Eventos que o relatório vai declarar por ancorar.
    pub unanchored: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ExportImport {
    pub session_id: String,
    pub source_description: String,
    /// RFC 3339, em UTC.
    pub created_at: String,
    pub total: u32,
    pub acquired: u32,
    /// Registos marcados nas bases desta importação, e quantos deles foram recuperados.
    pub marked: u32,
    pub marked_lost: u32,
    /// Ficheiros marcados desta importação.
    pub marked_files: u32,
    /// Porque fica de fora. `null` se é incluída.
    pub exclusion: Option<ExclusionReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ExclusionReason {
    NotSelected,
    Running,
    Voided,
}

/// O relatório que se escreveu na pasta escolhida, ou o pacote que se começou a escrever nela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Exported {
    pub file: String,
    /// Do relatório, ou do manifesto do pacote, que cobre tudo o que ele tem.
    pub sha256: String,
    /// O mesmo relatório para ler ou imprimir. `null` num pacote.
    pub pdf: Option<ExportedPdf>,
    /// Se ficou assinado um checkpoint que cobre a exportação.
    pub signed: bool,
    /// O que abre um pacote cifrado. É a única vez que é mostrado.
    #[cfg_attr(test, ts(type = "string | null"))]
    pub code: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ExportedPdf {
    pub file: String,
    pub sha256: String,
}

/// A custódia comparada com um checkpoint guardado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustodyComparison {
    pub result: ComparisonResult,
    /// Último evento que o checkpoint cobre.
    #[cfg_attr(test, ts(type = "number"))]
    pub seq: i64,
    /// Eventos que a custódia tem agora.
    pub total: u32,
    /// Se o caso tem algum checkpoint assinado com a mesma chave. Sem isso, qualquer pessoa pode ter
    /// feito o ficheiro, e o resultado não prova nada por si.
    pub known_signer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ComparisonResult {
    Matches,
    /// A custódia acaba antes do checkpoint.
    Truncated,
    /// Tem outros eventos no lugar dos que ele cobre.
    Different,
}

/// Um evento. Se tiver sido alterado, pode faltar qualquer campo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustodyEntry {
    #[cfg_attr(test, ts(type = "number"))]
    pub seq: i64,
    pub action: Option<String>,
    pub actor: Option<String>,
    pub occurred_at: Option<String>,
    /// A pessoa incluída, retirada ou restaurada, ou o motivo de reabrir.
    pub detail: Option<String>,
    /// O objeto a que diz respeito, se for só um.
    pub object_id: Option<String>,
    /// Só no fim de uma verificação.
    pub coverage: Option<Coverage>,
    /// Uma exportação falhou e pode ter ficado um ficheiro no destino.
    pub file_left: bool,
}

/// Quanto uma verificação chegou a ver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Coverage {
    pub checked: u32,
    pub total: u32,
    /// Os que ficaram de fora por estarem em quarentena.
    pub quarantined: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustodyBreak {
    #[cfg_attr(test, ts(type = "number"))]
    pub seq: i64,
    pub kind: BreakKind,
}

/// O que há de errado no evento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum BreakKind {
    Missing,
    Inserted,
    Altered,
    Unlinked,
}

impl From<domain_custody::BreakKind> for BreakKind {
    fn from(kind: domain_custody::BreakKind) -> Self {
        match kind {
            domain_custody::BreakKind::Missing => Self::Missing,
            domain_custody::BreakKind::Inserted => Self::Inserted,
            domain_custody::BreakKind::Altered => Self::Altered,
            domain_custody::BreakKind::Unlinked => Self::Unlinked,
        }
    }
}

/// O ficheiro ou a pasta que se escolheu no diálogo. O caminho só aparece no plano, já guardado do lado de cá.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportSource {
    pub selection_id: String,
    pub name: String,
    /// Ficheiros que se podem importar.
    pub files: u32,
    #[cfg_attr(test, ts(type = "number"))]
    pub size_bytes: u64,
    pub device: Option<DeviceView>,
}

/// O que um telefone diz de si, e o que há nele.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeviceView {
    pub manufacturer: String,
    pub model: String,
    pub android_version: String,
    pub security_patch: String,
    pub serial: String,
    /// O relógio do telefone, em milissegundos desde 1970.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub clock_ms: Option<i64>,
    /// O deste computador, no mesmo momento.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub workstation_clock_ms: Option<i64>,
    /// Utilizadores ou perfis de um Android além do principal, que não se leem. `null` se não se sabe.
    pub other_users: Option<u32>,
    pub bare_folders: Option<BareFoldersView>,
    pub areas: Vec<DeviceAreaView>,
    /// Só de um iPhone, que não tem versão de Android nem partes: extrai-se o backup inteiro.
    pub iphone: Option<IphoneView>,
}

/// As pastas de um Android que vieram sem nada: vazias, ou que ele não conseguiu ler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BareFoldersView {
    #[cfg_attr(test, ts(type = "number"))]
    pub count: u64,
    /// As primeiras. Nenhuma, se só se escolheram as mensagens, as chamadas e os contactos.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IphoneView {
    pub ios_version: String,
    /// Se já tem uma palavra-passe do backup. `null` se ele não o disse.
    pub encrypts_backup: Option<bool>,
    /// Bytes ocupados no telefone.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub used_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeviceAreaView {
    #[cfg_attr(test, ts(type = "DeviceArea"))]
    pub area: DeviceArea,
    #[cfg_attr(test, ts(type = "number"))]
    pub files: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub size_bytes: u64,
    /// Ficheiros e pastas que não se podem ler. Num plano, os de uma parte por escolher são só os
    /// que não entram nele.
    #[cfg_attr(test, ts(type = "number"))]
    pub rejected: u64,
    /// Se se vai extrair.
    pub chosen: bool,
}

/// O plano, tal como vai ser confirmado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportPlanView {
    pub plan_hash: String,
    /// Aceitou-se pôr no iPhone uma palavra-passe temporária.
    pub temporary_password: bool,
    pub path: String,
    /// Ficheiros que se vão tentar ler.
    pub files: u32,
    #[cfg_attr(test, ts(type = "number"))]
    pub size_bytes: u64,
    /// Bases SQLite com ficheiros auxiliares.
    pub groups: u32,
    /// Ficheiros e pastas que já se sabe que não vão ser importados.
    pub rejected: u32,
    /// Os primeiros desses. Os outros veem-se na lista de evidência.
    pub rejected_items: Vec<RejectedItem>,
    pub source_description: String,
    pub purpose: Option<String>,
    pub authorization_reference: Option<String>,
    pub device: Option<DeviceView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RejectedItem {
    pub path: String,
    pub reason_code: &'static str,
}

/// Quantos itens de uma importação falharam pela mesma razão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemView {
    /// `None` se não ficou registada.
    pub reason_code: Option<String>,
    #[cfg_attr(test, ts(type = "number"))]
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportView {
    pub session_id: String,
    pub status: ImportStatus,
    pub source_description: String,
    pub purpose: Option<String>,
    pub authorization_reference: Option<String>,
    /// Quem confirmou o plano e o executou.
    pub operator: String,
    /// RFC 3339, em UTC.
    pub created_at: String,
    pub finished_at: Option<String>,
    pub plan_hash: String,
    /// Itens do plano.
    pub total: u32,
    pub acquired: u32,
    /// Itens que se tentaram, ou recusaram, e não foram adquiridos.
    pub failed: u32,
    /// Os `failed`, juntos por razão, a mais frequente primeiro.
    pub problems: Vec<ProblemView>,
    /// Os primeiros itens: antes de todos, os que não foram adquiridos.
    pub items: Vec<ImportItemView>,
    /// `null` se não veio nenhuma, se a extração é de antes de se registarem, ou se não se escolheu nenhuma parte
    /// com ficheiros: aí só fica o número, na custódia.
    pub bare_folders: Option<BareFoldersView>,
    /// Os backups de iPhone que vieram nela. Nenhum, se foi anulada.
    pub backups: Vec<BackupSource>,
    /// As bases em cópias cifradas do WhatsApp, e os ficheiros que podem ser a chave delas.
    pub copies: Vec<BackupSource>,
    pub key_files: Vec<BackupSource>,
    /// Os contactos, as SMS e as chamadas que um Android respondeu, por esta ordem.
    pub answers: Vec<BackupSource>,
    /// Imagens seladas, pelo nome do ficheiro.
    #[cfg_attr(test, ts(type = "number"))]
    pub images: u64,
    /// Imagens de que falta ler a data, o local e a câmara, com `ReadImages`.
    #[cfg_attr(test, ts(type = "number"))]
    pub unread_images: u64,
    /// O que são os ficheiros, pelo conteúdo. `None` se foi anulada.
    pub files: Option<FileTotalsView>,
    /// O que se leu dos documentos. `None` se foi anulada.
    pub documents: Option<DocumentTotalsView>,
    /// Foi anulada: o conteúdo não se abre nem sai do caso. O estado continua a ser o do que
    /// aconteceu.
    pub voided: Option<VoidView>,
    /// Só se se aceitou pôr uma no iPhone.
    pub backup_password: Option<BackupPasswordView>,
}

/// O que se sabe dos documentos de uma importação, com `ReadDocuments`. Só conta os ficheiros já identificados.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentTotalsView {
    /// De que se leu o texto, com os `empty`.
    #[cfg_attr(test, ts(type = "number"))]
    pub read: u64,
    /// Os ZIP de que se fez a lista.
    #[cfg_attr(test, ts(type = "number"))]
    pub listed: u64,
    /// Leram-se por inteiro, e não têm texto nenhum.
    #[cfg_attr(test, ts(type = "number"))]
    pub empty: u64,
    /// Precisam de uma palavra-passe, que nunca se tenta.
    #[cfg_attr(test, ts(type = "number"))]
    pub encrypted: u64,
    /// Chegou-se a um limite, e falta o resto.
    #[cfg_attr(test, ts(type = "number"))]
    pub cut: u64,
    /// Uma parte não se percebeu.
    #[cfg_attr(test, ts(type = "number"))]
    pub damaged: u64,
    /// Os que se podem pedir agora, com os `unreadable`.
    #[cfg_attr(test, ts(type = "number"))]
    pub pending: u64,
    /// Já se tentaram, e o cofre não os deu.
    #[cfg_attr(test, ts(type = "number"))]
    pub unreadable: u64,
    /// Ainda não se leem.
    #[cfg_attr(test, ts(type = "number"))]
    pub pdf: u64,
    /// DOC, XLS, PPT, RTF e ODF, que não se leem.
    #[cfg_attr(test, ts(type = "number"))]
    pub unsupported: u64,
    /// Arquivos que não são ZIP, e aplicações: não se lista o que têm.
    #[cfg_attr(test, ts(type = "number"))]
    pub archives: u64,
    /// Não se reconheceram: podem ser texto numa codificação que não se lê, como Windows-1252.
    #[cfg_attr(test, ts(type = "number"))]
    pub unrecognised: u64,
    /// JSON, XML, listas de propriedades e bases SQLite: têm texto, e não se leem como documentos.
    #[cfg_attr(test, ts(type = "number"))]
    pub structured: u64,
}

impl DocumentTotalsView {
    /// Junta os de outra importação.
    pub(crate) const fn add(&mut self, other: &Self) {
        // Sem `..`: um número novo tem de vir aqui parar.
        let Self {
            read,
            listed,
            empty,
            encrypted,
            cut,
            damaged,
            pending,
            unreadable,
            pdf,
            unsupported,
            archives,
            unrecognised,
            structured,
        } = other;
        self.read += *read;
        self.listed += *listed;
        self.empty += *empty;
        self.encrypted += *encrypted;
        self.cut += *cut;
        self.damaged += *damaged;
        self.pending += *pending;
        self.unreadable += *unreadable;
        self.pdf += *pdf;
        self.unsupported += *unsupported;
        self.archives += *archives;
        self.unrecognised += *unrecognised;
        self.structured += *structured;
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentInput {
    pub case_id: String,
    pub object_id: String,
    /// O `more` da página anterior, ou zero.
    #[cfg_attr(test, ts(type = "number"))]
    pub after: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum DocumentState {
    /// Ainda não se sabe o que é.
    #[default]
    NotIdentified,
    /// Pode ler-se, e ainda não se leu.
    Pending,
    Read,
    /// Precisa de uma palavra-passe.
    Encrypted,
    /// O cofre não o deu.
    Unreadable,
    /// É um PDF, que ainda não se lê.
    PdfNotRead,
    /// Um documento de um formato que não se lê.
    Unsupported,
    /// Um arquivo que não é um ZIP.
    ArchiveNotListed,
    /// Não se reconheceu o formato: pode ser texto numa codificação que não se lê.
    Unrecognised,
    NotADocument,
}

/// Um ficheiro como documento, e uma página do que se leu dele.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentView {
    pub state: DocumentState,
    /// O que os bytes dizem que é.
    pub format: Option<String>,
    /// A análise de onde veio isto.
    pub job_id: Option<String>,
    pub cut: bool,
    pub damaged: bool,
    /// Há entradas do ZIP a ocupar os mesmos bytes, o que nenhum programa faz.
    pub overlaps: bool,
    /// Leu-se por inteiro, e não tem texto nenhum.
    pub empty: bool,
    /// Páginas, folhas ou diapositivos. `None` se não os há, ou se o documento não diz onde as páginas acabam.
    pub parts: Option<u32>,
    /// Quantas entradas de um ZIP se listaram.
    pub entries: u32,
    /// Só na primeira página.
    pub metadata: Vec<DocumentMetadataView>,
    pub text: Vec<TextPieceView>,
    pub listed: Vec<ArchiveEntryView>,
    /// Para pedir a página seguinte. `None` se não há mais.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub more: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentMetadataView {
    /// Um código do parser, como `TITLE`.
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TextPieceView {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    /// `PAGE`, `SHEET`, `SLIDE`, `SLIDE_NOTES`, `HEADER`, `FOOTER`, `NOTE`, `COMMENT`, `DELETED` ou `LINE`.
    pub kind: String,
    /// O número da página, da folha, do diapositivo ou da primeira linha.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub part: Option<u64>,
    /// O nome da folha, ou de quem comentou.
    pub name: Option<String>,
    /// Tal como está no documento.
    pub text: String,
}

/// O que um ZIP diz de um ficheiro que tem dentro. No nome, o que não se vê fica à vista, como `[U+202E]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ArchiveEntryView {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    pub name: String,
    /// O ZIP não diz em que codificação está o nome.
    pub guessed: bool,
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub packed: u64,
    /// Como lá está, sem fuso.
    pub modified: String,
    pub encrypted: bool,
}

/// O que se sabe dos ficheiros selados de uma importação, com `IdentifyFiles`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FileTotalsView {
    /// Também os vazios e os que não se reconheceram.
    #[cfg_attr(test, ts(type = "number"))]
    pub identified: u64,
    /// Os que se podem pedir agora, com os `unreadable`.
    #[cfg_attr(test, ts(type = "number"))]
    pub pending: u64,
    /// Já se tentaram, e o cofre não os deu.
    #[cfg_attr(test, ts(type = "number"))]
    pub unreadable: u64,
    /// De backups de iPhone por abrir: antes disso não se sabe se estão cifrados.
    #[cfg_attr(test, ts(type = "number"))]
    pub not_opened: u64,
    /// De um backup cifrado já aberto, sem a chave deles.
    #[cfg_attr(test, ts(type = "number"))]
    pub no_key: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub empty: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub no_extension: u64,
    /// O nome diz uma coisa e o conteúdo outra.
    #[cfg_attr(test, ts(type = "number"))]
    pub mismatched: u64,
    /// Provado pela estrutura do ficheiro.
    #[cfg_attr(test, ts(type = "number"))]
    pub encrypted: u64,
    /// Só parece cifrado, por não ter forma nenhuma.
    #[cfg_attr(test, ts(type = "number"))]
    pub possible: u64,
    /// Reconheceram-se, mas falta-lhes uma parte.
    #[cfg_attr(test, ts(type = "number"))]
    pub partial: u64,
    /// Só as que têm ficheiros.
    pub categories: Vec<FileCategoryView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FileCategoryView {
    /// `IMAGE`, `VIDEO`, `AUDIO`, `DOCUMENT`, `ARCHIVE`, `DATABASE`, `TEXT`, `APP`, `UNKNOWN` ou `EMPTY`.
    pub category: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub count: u64,
}

/// A palavra-passe temporária do backup de um iPhone. Mostra-se para se poder tirar do telefone, se lá ficou, e para abrir
/// o backup com outro programa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BackupPasswordView {
    #[cfg_attr(test, ts(type = "string"))]
    pub password: Secret,
    pub state: BackupPasswordState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum BackupPasswordState {
    /// Tirou-se.
    Off,
    /// A extração ainda corre: está posta, ou vai ser.
    On,
    /// Pode ter ficado no telefone.
    MaybeOn,
}

/// Um backup ou uma cópia que se pode abrir com `StartProcessing`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BackupSource {
    /// Num backup de iPhone, o do `Manifest.db`.
    pub object_id: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VoidView {
    pub by: String,
    /// RFC 3339, em UTC.
    pub at: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ImportStatus {
    Running,
    Completed,
    Partial,
    Failed,
    /// Alguém a mandou parar, e ainda não parou.
    Cancelling,
    /// O que já estava selado fica.
    Cancelled,
    /// Parou a meio: falta apurar o que ficou.
    Interrupted,
}

impl From<IngestStatus> for ImportStatus {
    fn from(status: IngestStatus) -> Self {
        match status {
            IngestStatus::Ready | IngestStatus::Running => Self::Running,
            IngestStatus::Completed => Self::Completed,
            IngestStatus::Partial => Self::Partial,
            IngestStatus::Failed => Self::Failed,
            IngestStatus::Cancelling => Self::Cancelling,
            IngestStatus::Cancelled => Self::Cancelled,
            IngestStatus::Interrupted => Self::Interrupted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportItemView {
    pub path: String,
    /// O nome que tinha no telefone, se é de um backup de iPhone já aberto.
    pub original: Option<String>,
    #[cfg_attr(test, ts(type = "number"))]
    pub size_bytes: u64,
    /// Um dos valores de `PLAN_ITEM.outcome` (`docs/04-ERD.md`).
    pub outcome: String,
    pub reason_code: Option<String>,
    pub evidence: Option<EvidenceView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct EvidenceView {
    pub object_id: String,
    /// Falhou a verificação: não é evidência selada.
    pub quarantined: bool,
    pub sha256: Option<String>,
    /// RFC 3339, em UTC.
    pub acquired_at: String,
    /// A última vez que não passou numa verificação.
    pub incident: Option<IncidentView>,
    /// O que é, pelo conteúdo. `null` se ainda não se identificou, ou se não se conseguiu ler.
    pub identity: Option<FileIdentityView>,
    /// Tentou-se identificar, e nunca se conseguiu ler.
    pub unreadable: bool,
    /// De quem examina, e não da evidência. `null` se não está marcado.
    pub bookmark: Option<BookmarkView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FileIdentityView {
    /// Como em [`FileCategoryView`].
    pub category: String,
    /// `UNKNOWN` se não se reconheceu, e `EMPTY` se não tem nada.
    pub format: String,
    pub mime: String,
    /// Falta-lhe uma parte.
    pub partial: bool,
    /// `ENCRYPTED`, provado pela estrutura; `POSSIBLE`, se só parece; ou `NOT_SEEN`.
    pub encryption: String,
    /// O que prova que está cifrado.
    pub proof: Option<String>,
    /// `MATCH`, `MISMATCH`, `NO_EXTENSION` ou `UNKNOWN`: a extensão comparada com o conteúdo.
    pub name_match: String,
}

/// Os ficheiros selados do caso. O que fica por dizer não filtra, e o resto tem de servir tudo.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FilesInput {
    pub case_id: String,
    /// `null` procura em todas as importações que não se anularam.
    pub session_id: Option<String>,
    /// Como em [`FileCategoryView`].
    pub category: Option<String>,
    /// Palavras que o nome ou o caminho têm. É o do telefone, se se conhece.
    pub name: String,
    /// Só os que têm uma extensão que não condiz com o conteúdo.
    pub mismatched: bool,
    /// `ENCRYPTED` ou `POSSIBLE`.
    pub encryption: Option<String>,
    /// Só os que têm outro igual no caso.
    pub copied: bool,
    /// Só os que são iguais a este objeto, e ele.
    pub copies_of: Option<String>,
    /// Só os que estão numa destas listas de hashes, pelo `id` delas. As que já não se usam não contam.
    pub hash_lists: Option<Vec<String>>,
    /// O `entry` do último que já se tem, ou zero.
    #[cfg_attr(test, ts(type = "number"))]
    pub after: i64,
    /// Quantos se querem. Dão-se pelo menos 50 e no máximo 1000, se os houver.
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FilesView {
    /// Os que servem ao todo.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    /// Ficheiros da importação, ou do caso, por identificar: a categoria, a extensão e a cifra não os encontram.
    #[cfg_attr(test, ts(type = "number"))]
    pub unidentified: u64,
    /// Ficheiros da importação, ou do caso, que não se podem comparar com os outros nem com uma lista: `copied` e
    /// `hashLists` não os encontram. Só vem com um desses filtros.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub incomparable: Option<u64>,
    /// Pela ordem em que entraram no caso.
    pub files: Vec<FileView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FileView {
    #[cfg_attr(test, ts(type = "number"))]
    pub entry: i64,
    /// A importação de onde veio.
    pub session_id: String,
    pub item: ImportItemView,
    /// Quantos outros têm o mesmo SHA-256 e o mesmo tamanho, no caso todo.
    #[cfg_attr(test, ts(type = "number"))]
    pub copies: u64,
    /// Porque o hash dele não serve para o comparar, se não serve.
    pub incomparable: Option<Incomparable>,
    /// As listas de hashes em uso onde está. Não diz o que o ficheiro é, e vazio não diz nada dele.
    pub hash_lists: Vec<ListedInView>,
}

/// Uma lista de hashes onde um ficheiro está.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListedInView {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
}

/// Uma lista de SHA-256 trazida de fora. O ficheiro escolhe-se no diálogo.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AddHashListInput {
    pub case_id: String,
    pub name: String,
    /// Vazia se não tiver nenhuma.
    pub version: String,
    /// De quem veio. Texto livre.
    pub origin: String,
}

/// Deixar de usar uma lista, ou voltar a usá-la. Nenhuma se apaga.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UseHashListInput {
    pub case_id: String,
    pub list_id: String,
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HashListView {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub origin: String,
    /// O do ficheiro da lista.
    pub sha256: String,
    /// Hashes diferentes.
    #[cfg_attr(test, ts(type = "number"))]
    pub hashes: u64,
    /// Linhas com um hash que já lá estava.
    #[cfg_attr(test, ts(type = "number"))]
    pub repeated: u64,
    /// Linhas que não são um SHA-256, e que não se guardaram.
    #[cfg_attr(test, ts(type = "number"))]
    pub invalid: u64,
    pub added_by: String,
    pub added_at: String,
    /// Falso se já não se usa.
    pub used: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum Incomparable {
    /// Cada ficheiro de um backup cifrado de iPhone tem a sua chave: dois iguais ficam com bytes diferentes.
    EncryptedBackup,
    /// O backup de iPhone ainda não se abriu, e não se sabe se está cifrado.
    UnopenedBackup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IncidentView {
    /// `ALTERED`, `MISSING` ou `UNREADABLE`.
    pub reason_code: String,
    pub detected_by: String,
    /// RFC 3339, em UTC.
    pub detected_at: String,
}

/// Analisar um objeto selado. O WAL que veio com ele vai junto.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StartProcessingInput {
    pub case_id: String,
    pub object_id: String,
    /// A de um backup de iPhone cifrado, para o seu `Manifest.db`, ou os 64 algarismos de uma cópia do
    /// WhatsApp. Não se guarda.
    #[cfg_attr(test, ts(type = "string | null"))]
    pub password: Option<Secret>,
    /// O ficheiro da chave de uma cópia do WhatsApp, selado neste caso.
    pub key_object_id: Option<String>,
}

/// Ler a data, o local e a câmara das imagens de uma importação que ainda não se leram.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReadImagesInput {
    pub case_id: String,
    pub session_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImagesInput {
    pub case_id: String,
    pub job_id: String,
    /// Quantas já se têm.
    pub skip: u32,
}

/// As imagens do caso parecidas com esta. A pergunta não fica na custódia, como as outras leituras.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SimilarInput {
    pub case_id: String,
    pub object_id: String,
    /// Quantas já se têm.
    pub skip: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SimilarView {
    /// O que se percebeu da escolhida: `READ`, ou porque não se compara (`FLAT`, `UNSUPPORTED`, `DAMAGED`,
    /// `TOO_LARGE`, `FAILED`, `UNREADABLE`, `NO_KEY`, `NOT_AN_IMAGE`). `null` se ainda não se tentou.
    pub state: Option<String>,
    /// Imagens do caso que se podem comparar, com a escolhida. Se mudar entre duas páginas, a lista já é outra.
    #[cfg_attr(test, ts(type = "number"))]
    pub compared: u64,
    /// As que não se compararam. Só com a primeira página, porque contá-las demora: `null` nas outras.
    pub missing: Option<NotComparedView>,
    /// Bits diferentes, no máximo, entre duas que se dizem parecidas.
    pub limit: u32,
    /// Quantas são parecidas ao todo.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    /// Das mais parecidas para as menos.
    pub images: Vec<SimilarImageView>,
}

/// As imagens do caso que não se compararam, e porquê: entre elas pode haver outras parecidas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NotComparedView {
    /// Quase todas da mesma cor, ou com pouca coisa sobre um fundo liso: pareciam-se umas com as outras.
    #[cfg_attr(test, ts(type = "number"))]
    pub flat: u64,
    /// De um formato que não se sabe abrir, como o HEIC.
    #[cfg_attr(test, ts(type = "number"))]
    pub unsupported: u64,
    /// Estragadas, grandes demais, ou que fizeram falhar quem as lê.
    #[cfg_attr(test, ts(type = "number"))]
    pub failed: u64,
    /// As que se podem pedir agora, com as `unreadable`.
    #[cfg_attr(test, ts(type = "number"))]
    pub pending: u64,
    /// Já se tentaram, e o cofre não as deu.
    #[cfg_attr(test, ts(type = "number"))]
    pub unreadable: u64,
    /// De um backup cifrado de iPhone que não tem a chave delas.
    #[cfg_attr(test, ts(type = "number"))]
    pub no_key: u64,
    /// Ficheiros do caso por identificar: podem ser imagens com outro nome.
    #[cfg_attr(test, ts(type = "number"))]
    pub unidentified: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SimilarImageView {
    pub object_id: String,
    pub path: String,
    /// O domínio e o caminho que tinha no telefone, se é de um backup já aberto.
    pub original: Option<String>,
    pub session_id: String,
    /// A descrição e a data da importação.
    pub source: String,
    pub imported_at: String,
    /// Bits diferentes, de 64.
    pub distance: u32,
    /// O mesmo SHA-256 e o mesmo tamanho. Só isto diz que é a mesma.
    pub identical: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobInput {
    pub case_id: String,
    pub job_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RowsInput {
    pub case_id: String,
    pub job_id: String,
    /// `null` para as linhas que não se sabe de que tabela são.
    pub table: Option<u32>,
    /// As que já não estão vivas, em vez das que estão. Nunca vêm juntas.
    pub lost: bool,
    /// O `id` da última que já se tem, ou zero.
    #[cfg_attr(test, ts(type = "number"))]
    pub after: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ArtifactsInput {
    pub case_id: String,
    pub job_id: String,
    pub kind: ArtifactKind,
    /// As que já não estão na base, em vez das que estão. Nunca vêm juntas.
    pub lost: bool,
    /// Quantas já se têm.
    pub skip: u32,
}

/// O que se pode juntar numa pesquisa. `person` e `application` só são dos registos: com um deles, o resto não se
/// procura.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum Included {
    /// As mensagens, as chamadas e os contactos, como `kind` disser.
    Records,
    /// As imagens já lidas em que se sabe quando foram tiradas, ou a hora dos satélites.
    Images,
    /// As que têm uma hora sem fuso, e não têm a dos satélites: não se sabe onde ficam na ordem, e vêm no fim.
    ImagesWithoutZone,
    /// Os ficheiros selados, pela data de modificação. Com palavras, pelo nome e pelo texto dos documentos.
    Files,
}

/// O que se procura em todas as análises do caso. O que fica vazio não filtra.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(Clone, ts_rs::TS))]
pub struct SearchInput {
    pub case_id: String,
    /// Palavras, ou partes delas, que têm de aparecer todas.
    pub text: String,
    /// Um número, uma parte dele, ou um nome.
    pub person: String,
    /// Milissegundos desde 1970, em UTC.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub from_ms: Option<i64>,
    /// O primeiro instante que já não conta.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub until_ms: Option<i64>,
    /// `ANDROID`, `IPHONE` ou `WHATSAPP`.
    pub application: Option<String>,
    /// Só o que veio nesta importação.
    pub session_id: Option<String>,
    /// `null` para as mensagens e as chamadas.
    pub kind: Option<ArtifactKind>,
    /// As que não estão vivas na base, em vez das que estão. Nunca vêm juntas.
    pub lost: bool,
    /// Só o que está marcado: os registos de qualquer tipo, se `kind` for `null`.
    pub marked: bool,
    /// O que se procura. Sem nada, só os registos.
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<Vec<Included>>", optional))]
    pub include: Vec<Included>,
    /// Quantas já se têm.
    pub skip: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BookmarkInput {
    pub case_id: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub artifact_id: i64,
    /// Falso para lhe tirar a marca.
    pub marked: bool,
    /// Vazia se não tiver nenhuma.
    pub note: String,
}

/// Como em [`BookmarkInput`].
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BookmarkFileInput {
    pub case_id: String,
    pub object_id: String,
    /// Falso para lhe tirar a marca.
    pub marked: bool,
    /// Vazia se não tiver nenhuma.
    pub note: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ConversationsInput {
    pub case_id: String,
    pub job_id: String,
    /// Quantas já se têm.
    pub skip: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ConversationInput {
    pub case_id: String,
    pub job_id: String,
    /// O `key` de `ConversationView`.
    pub key: Option<String>,
    /// As que já não estão na base, em vez das que estão. Nunca vêm juntas.
    pub lost: bool,
    /// Quantas já se têm.
    pub skip: u32,
}

/// Um ficheiro selado, para o ver.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MediaInput {
    pub case_id: String,
    pub object_id: String,
}

/// Uma cópia reduzida de uma imagem, ou porque não há uma.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PreviewView {
    pub image: Option<PreviewPicture>,
    /// Um `PreviewFailure` do broker.
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PreviewPicture {
    /// As medidas do original.
    pub width: u32,
    pub height: u32,
    /// Em base64.
    pub jpeg: String,
}

/// Um vídeo ou um áudio que a janela pode tentar tocar, ou porque não.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OpenedMedia {
    /// O formato, pelo conteúdo e não pelo nome. É um dos que [`media_type`](crate::media_type) conhece.
    pub format: Option<String>,
    /// Um `PreviewFailure` do broker.
    pub failure: Option<String>,
}

/// Um pedaço de um ficheiro, tal como veio. Nunca responde a um comando da janela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MediaPart {
    /// O tamanho do ficheiro todo.
    pub size: u64,
    pub bytes: Vec<u8>,
}

/// O que está na base de uma cópia e falta na de outra.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CompareInput {
    pub case_id: String,
    /// A análise da cópia onde se vai buscar o que se mostra.
    pub job_id: String,
    /// A análise da cópia onde se procura.
    pub other_job_id: String,
    pub kind: ArtifactKind,
    /// Quantas já se têm.
    pub skip: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BackupFilesInput {
    pub case_id: String,
    /// A análise do `Manifest.db`.
    pub job_id: String,
    /// Uma parte do nome. Vazio para todos.
    pub search: String,
    /// Os que já não estavam na lista do backup, em vez dos que estão. Nunca vêm juntos.
    pub lost: bool,
    /// Quantos já se têm.
    pub skip: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ArtifactKind {
    Message,
    Call,
    /// Uma pessoa de um grupo.
    Member,
    Contact,
}

/// Uma análise e como acabou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobView {
    pub id: String,
    pub object_id: String,
    pub path: String,
    /// O nome que tinha no telefone, se é de um backup de iPhone já aberto.
    pub original: Option<String>,
    /// Quantas imagens recebeu, e `path` é a primeira. Zero se não era de imagens.
    pub images: u32,
    /// Quantos ficheiros recebeu para identificar, e `path` é o primeiro. Zero se não era isso.
    pub files: u32,
    pub status: JobStatus,
    /// Porque ficou incompleta.
    pub stop_reason: Option<String>,
    pub parser: String,
    pub parser_version: String,
    pub module_sha256: String,
    pub wal: BesideState,
    /// O mesmo para o `-journal`.
    pub journal: BesideState,
    /// Procurou nas versões antigas das páginas. As análises de versões anteriores do programa não o faziam.
    pub versions_searched: bool,
    /// Há avisos de que não se leu tudo, mesmo que tenha chegado ao fim.
    pub gaps: bool,
    /// O que se reconheceu até agora.
    pub artifacts: ArtifactCounts,
    pub started_by: String,
    /// RFC 3339, em UTC.
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum JobStatus {
    Running,
    Completed,
    /// Parou antes do fim: pode faltar muita coisa.
    Incomplete,
    /// A aplicação foi morta a meio.
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum BesideState {
    /// Não veio, ou veio vazio.
    None,
    Included,
    /// Veio, mas não se leu: no caso do WAL, faltam as alterações mais recentes.
    Unavailable,
}

/// O que uma análise encontrou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ParsedView {
    pub job: JobView,
    pub tables: Vec<TableView>,
    pub warnings: Vec<WarningView>,
    pub artifacts: ArtifactCounts,
    pub artifact_notes: Vec<ArtifactNoteView>,
    /// Só na análise do `Manifest.db` de um backup de iPhone que se abriu.
    pub backup: Option<BackupView>,
    /// Só numa análise de imagens.
    pub images: Option<ImageCountsView>,
}

/// Quantas imagens uma análise leu, e quantas dizem cada coisa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImageCountsView {
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub dated: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub placed: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub with_camera: u64,
    /// Lidas, e sem nenhum campo de EXIF.
    #[cfg_attr(test, ts(type = "number"))]
    pub bare: u64,
    /// Não se leram, ou só em parte.
    #[cfg_attr(test, ts(type = "number"))]
    pub damaged: u64,
}

/// O que uma imagem diz de si própria. `null` é sempre «não o diz, ou não se percebe».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImageView {
    pub object_id: String,
    pub path: String,
    /// O nome que tinha no telefone, se é de um backup de iPhone já aberto.
    pub original: Option<String>,
    /// O número dela nas tabelas da análise.
    pub number: u32,
    /// `READ`, `PARTIAL`, `UNKNOWN` ou `UNREADABLE`.
    pub state: String,
    pub format: Option<String>,
    /// Quantos campos tem o EXIF.
    pub tags: u32,
    /// A hora do relógio da câmara, como está na imagem.
    pub taken_raw: Option<String>,
    /// De que campo veio: `ORIGINAL`, `DIGITIZED` ou `MODIFIED`.
    pub taken_kind: Option<String>,
    /// Sem o fuso não se sabe a hora em UTC, que são milissegundos desde 1970.
    pub taken_offset: Option<String>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub taken_ms: Option<i64>,
    /// A hora dos satélites, em UTC.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub gps_ms: Option<i64>,
    pub place: Option<PlaceView>,
    /// Metros.
    pub altitude: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub software: Option<String>,
}

/// Graus, com o sul e o oeste negativos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PlaceView {
    pub latitude: String,
    pub longitude: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BackupView {
    pub encrypted: bool,
    #[cfg_attr(test, ts(type = "number"))]
    pub files: u64,
    /// Os que já não estavam na lista.
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BackupFilesView {
    /// Quantos há com este nome, e não só nesta página.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    pub files: Vec<BackupFileView>,
}

/// Um ficheiro como estava no telefone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BackupFileView {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    /// A aplicação, ou a parte do telefone, a que pertence.
    pub domain: String,
    pub path: String,
    /// `null` se o ficheiro não está selado na mesma importação.
    pub object_id: Option<String>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub size_bytes: Option<u64>,
    /// Milissegundos desde 1970, em UTC.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub modified_ms: Option<i64>,
    /// Como em `RowView`: de onde veio a linha da lista.
    pub origin: String,
}

/// Mensagens e chamadas na base, e as que já não estão lá.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ArtifactCounts {
    #[cfg_attr(test, ts(type = "number"))]
    pub messages: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_messages: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub calls: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_calls: u64,
    /// Pessoas de grupos.
    #[cfg_attr(test, ts(type = "number"))]
    pub members: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_members: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub contacts: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_contacts: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ConversationsView {
    /// Quantas há, e não só nesta página.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    pub conversations: Vec<ConversationView>,
}

/// Uma conversa com uma pessoa ou um grupo, numa análise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ConversationView {
    /// Para a abrir. `null` junta as mensagens e chamadas sem conversa nem número.
    pub key: Option<String>,
    /// O endereço da pessoa ou do grupo, se se sabe.
    pub address: Option<String>,
    /// Não se sabe que conversa é: pode ser a dois ou de um grupo.
    pub uncertain: bool,
    pub name: Option<String>,
    /// Os outros números que lá aparecem, só os primeiros, e quantos são.
    pub people: Vec<String>,
    /// Os nomes que os contactos dão a estes números.
    pub names: Vec<KnownName>,
    #[cfg_attr(test, ts(type = "number"))]
    pub people_total: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub messages: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub calls: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_messages: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_calls: u64,
    /// Milissegundos desde 1970, em UTC, do que está na base. Se já não está lá nada, do resto, e o
    /// nome e os números também.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub first_ms: Option<i64>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub last_ms: Option<i64>,
}

/// Um nome que os contactos da mesma importação dão a um número.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct KnownName {
    pub number: String,
    pub name: String,
    /// É o que a pessoa deu a si própria, e não o que lhe deu o dono do telefone.
    pub own: bool,
    /// O contacto foi apagado, ou não se sabe ao certo se o nome é deste número.
    pub uncertain: bool,
    /// A base de contactos de onde veio: uma importação pode ter mais do que um telefone.
    pub path: String,
    /// Outra base da mesma importação dá-lhe o mesmo nome.
    pub elsewhere: bool,
    /// O número tem mais nomes, que não se mostram.
    pub more: bool,
}

/// O que não se conseguiu mostrar como mensagem ou chamada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ArtifactNoteView {
    pub code: String,
    /// O nome da tabela, ou vazio.
    pub subject: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub count: u64,
}

/// O ficheiro de uma mensagem. `null` é sempre «não se sabe».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MediaView {
    /// `IMAGE`, `VIDEO`, `AUDIO`, `DOCUMENT`, `GIF`, `STICKER` ou `OTHER`.
    pub kind: String,
    /// Onde a aplicação diz que está. `null` se o telefone não o guardou.
    pub path: Option<String>,
    pub name: Option<String>,
    /// O que se escreveu com ele.
    pub caption: Option<String>,
    pub mime: Option<String>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub size: Option<u64>,
    /// Tudo o que está acima veio de uma linha apagada, e pode não ser desta mensagem.
    pub recovered: bool,
    pub state: MediaState,
    /// O ficheiro selado, e o seu nome. Só se `state` for `PRESENT`.
    pub object_id: Option<String>,
    pub file: Option<String>,
    /// Se o conteúdo é o que a mensagem diz.
    pub confirmed: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum MediaState {
    Present,
    /// Não está selado neste caso.
    Missing,
    /// Há vários com este nome, e são diferentes.
    Ambiguous,
}

/// A marca que alguém pôs num registo. Não faz parte da evidência.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BookmarkView {
    pub note: Option<String>,
    pub by: String,
    /// RFC 3339, em UTC.
    pub at: String,
}

/// Uma mensagem, uma chamada ou uma pessoa de um grupo. `null` é sempre «não se sabe».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ArtifactView {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    pub kind: ArtifactKind,
    /// `INCOMING` ou `OUTGOING`.
    pub direction: Option<String>,
    pub state: Option<String>,
    /// Apagada no telefone, que ainda a guarda por uns dias.
    pub recently_deleted: bool,
    pub number: Option<String>,
    /// O número veio de uma linha apagada, e pode não ser o certo.
    pub number_recovered: bool,
    pub service: Option<String>,
    /// A data como está na base.
    pub time_raw: Option<String>,
    /// Milissegundos desde 1970, em UTC.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub time_ms: Option<i64>,
    /// Segundos.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub duration: Option<i64>,
    pub text: Option<String>,
    /// Há um texto, mas num formato que não se conseguiu ler.
    pub text_unreadable: bool,
    /// Há mais texto do que se mostra: tem `size` bytes.
    pub cut: bool,
    pub size: u32,
    /// O endereço da conversa ou do grupo, se a aplicação o distingue do da pessoa.
    pub chat: Option<String>,
    pub chat_name: Option<String>,
    /// O nome da pessoa, como a aplicação o guarda.
    pub name: Option<String>,
    /// Os nomes que os contactos dão a `number` e a `recipients`.
    pub names: Vec<KnownName>,
    /// Só nas chamadas.
    pub video: Option<bool>,
    pub media: Option<MediaView>,
    /// Os outros ficheiros, numa mensagem com vários.
    pub more: Vec<MediaView>,
    /// O assunto de uma MMS.
    pub subject: Option<String>,
    /// As pessoas que a receberam, se foram várias. Uma delas pode ser a do telefone.
    pub recipients: Option<String>,
    /// `RECOVERED`: o texto veio de uma linha apagada. `PARTIAL`: falta uma parte. `UNKNOWN`: não se
    /// sabe se tinha texto.
    pub text_note: Option<String>,
    pub table: String,
    /// Como em `RowView`, e o mesmo para o que se segue.
    pub origin: String,
    pub row_number: Option<String>,
    pub page: u32,
    pub offset: u32,
    pub truncated: bool,
    pub version: Option<VersionView>,
    pub still_live: Option<bool>,
    pub bookmark: Option<BookmarkView>,
}

/// A unidade em que a base conta a data. Não diz se quem a escreveu a sabia com esse rigor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum TimePrecision {
    Second,
    Millisecond,
}

/// Um registo que se encontrou, e de onde veio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FoundRecordView {
    /// A base, com o nome que tinha no telefone se se souber.
    pub path: String,
    /// Como em `SearchInput`.
    pub application: Option<String>,
    /// `null` se não há uma data.
    pub time_precision: Option<TimePrecision>,
    pub artifact: ArtifactView,
}

/// Um resultado da pesquisa. `timeMs` é a data que lhe dá o lugar na ordem, em milissegundos desde 1970, em UTC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "SCREAMING_SNAKE_CASE",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum FoundView {
    Record(Box<FoundRecordView>),
    /// Quando foi tirada, segundo ela própria: a hora da câmara, se diz o fuso, ou a dos satélites. `image` tem as duas:
    /// uma hora da câmara sem fuso só está em `takenRaw`, e tem de se mostrar.
    Image {
        file: FileView,
        #[cfg_attr(test, ts(type = "number | null"))]
        time_ms: Option<i64>,
        image: Box<ImageView>,
    },
    /// Um ficheiro selado, na data de modificação. De um backup de iPhone já aberto, é a que ele diz.
    File {
        file: FileView,
        #[cfg_attr(test, ts(type = "number | null"))]
        time_ms: Option<i64>,
    },
    /// O mesmo, mas com palavras que estão no texto dele.
    Document {
        file: FileView,
        #[cfg_attr(test, ts(type = "number | null"))]
        time_ms: Option<i64>,
        place: TextPlaceView,
        /// À volta da primeira palavra que se encontrou. O que não se vê está à vista, como `[U+202E]`.
        excerpt: String,
    },
}

impl FoundView {
    /// O registo, se é um.
    #[must_use]
    pub fn record(&self) -> Option<&FoundRecordView> {
        match self {
            Self::Record(record) => Some(record),
            _ => None,
        }
    }
}

/// Em que parte de um documento está um texto. Como em [`TextPieceView`], ou `ENTRY` se é o nome do que um ZIP tem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TextPlaceView {
    pub kind: String,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub part: Option<u64>,
    pub name: Option<String>,
}

impl TextPlaceView {
    pub(crate) fn entry() -> Self {
        Self {
            kind: "ENTRY".to_owned(),
            part: None,
            name: None,
        }
    }
}

/// As imagens e os ficheiros de uma pesquisa, e o que neles não se pôde ver.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SearchedFilesView {
    /// Quantos se encontraram, sem os registos.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    /// As imagens que servem, com uma hora sem fuso e sem a dos satélites. As quatro primeiras são zero se não se pediram
    /// imagens.
    #[cfg_attr(test, ts(type = "number"))]
    pub without_zone: u64,
    /// As que servem, e não dizem quando foram tiradas.
    #[cfg_attr(test, ts(type = "number"))]
    pub without_date: u64,
    /// As que ainda não se leram.
    #[cfg_attr(test, ts(type = "number"))]
    pub images_unread: u64,
    /// As que não têm uma data que se saiba ler: GIF, BMP, e as que o leitor não reconheceu.
    #[cfg_attr(test, ts(type = "number"))]
    pub images_unsupported: u64,
    /// Os ficheiros que ainda não se tentaram identificar: podem ser documentos ou imagens. Este e o seguinte só se
    /// contam quando se procura no texto deles, ou se pedem imagens.
    #[cfg_attr(test, ts(type = "number"))]
    pub unidentified: u64,
    /// Os que já se tentaram identificar, e o cofre não deu.
    #[cfg_attr(test, ts(type = "number"))]
    pub unreadable: u64,
    /// O que se leu e o que não se leu dos documentos. `null` se não se procurou no texto deles.
    pub documents: Option<DocumentTotalsView>,
}

/// Uma página do que se encontrou, e o que não se pôde ver.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SearchView {
    /// Quantas estão na base, e quantas não. Os números que se seguem são das duas juntas.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_total: u64,
    /// Ficaram de fora porque se pediram datas e estas não têm uma.
    #[cfg_attr(test, ts(type = "number"))]
    pub undated: u64,
    /// Não têm o que se procurou, mas falta-lhes texto, ou não se conseguiu ler.
    #[cfg_attr(test, ts(type = "number"))]
    pub unread: u64,
    /// Procurou-se uma pessoa, e não se sabe de quem são estas.
    #[cfg_attr(test, ts(type = "number"))]
    pub anonymous: u64,
    /// As bases que não se leram todas: pode lá haver mais, ou nomes que não se encontraram.
    pub partial: Vec<String>,
    /// As outras em que pode faltar alguma coisa do que foi apagado, ou um valor.
    pub gaps: Vec<String>,
    /// Análises de uma base de que se usou outra, mais completa ou mais recente.
    pub repeated: u32,
    /// `null` se não se pediram, ou se se pediu uma pessoa ou uma aplicação, que os ficheiros não têm.
    pub files: Option<SearchedFilesView>,
    /// Uma marca do que já se analisou e muda a ordem, e do que está anulado. Se mudar entre duas páginas, a ordem dos ficheiros já pode
    /// ser outra, mesmo com os mesmos totais: volta-se a pedir do princípio. `null` se `files` o for.
    pub revision: Option<String>,
    pub found: Vec<FoundView>,
}

/// Uma ligação entre dois, numa aplicação e numa importação: outra pode ser outro telefone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LinkRef {
    pub session_id: String,
    /// Como em `SearchInput`.
    pub application: Option<String>,
    /// `null` é o telefone. Uma pessoa só está aqui se `other` for um grupo.
    pub person: Option<String>,
    /// A outra pessoa, ou o grupo.
    pub other: String,
}

/// Que registos contam para as ligações, os dias e as horas. O que fica vazio não filtra.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LinksInput {
    pub case_id: String,
    /// Como em `SearchInput`, e o mesmo para o que se segue.
    pub session_id: Option<String>,
    pub application: Option<String>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub from_ms: Option<i64>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub until_ms: Option<i64>,
    /// Só esta, com os registos que a provam. A importação e a aplicação são as dela.
    pub link: Option<LinkRef>,
    /// Quantas ligações já se têm; com `link`, quantos registos dela.
    pub skip: u32,
}

/// Quantas mensagens e quantas chamadas estão na base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CountsView {
    #[cfg_attr(test, ts(type = "number"))]
    pub messages: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub calls: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DayView {
    /// Dias desde 1970, em UTC.
    #[cfg_attr(test, ts(type = "number"))]
    pub day: i64,
    pub counts: CountsView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LinkView {
    pub link: LinkRef,
    pub group: bool,
    /// O nome do grupo.
    pub name: Option<String>,
    /// Os que os contactos da mesma importação dão aos dois.
    pub names: Vec<KnownName>,
    pub counts: CountsView,
    /// Destas, as que saíram do telefone e as que chegaram a ele. As que faltam não o dizem.
    #[cfg_attr(test, ts(type = "number"))]
    pub outgoing: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub incoming: u64,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub first_ms: Option<i64>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub last_ms: Option<i64>,
}

/// Quem comunicou com quem e quando, e o que não se pôde contar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LinksView {
    /// Quantas ligações há, e não só nesta página.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    /// Os registos que contaram, cada um uma vez. Um pode provar várias ligações, se foi para várias pessoas.
    pub counts: CountsView,
    /// Destes, os que não se sabe ao certo de quem são: não estão em nenhuma ligação.
    #[cfg_attr(test, ts(type = "number"))]
    pub nobody: u64,
    /// Dos que contaram, os que não são uma comunicação: não chegaram a sair do telefone, ou são avisos da conversa.
    #[cfg_attr(test, ts(type = "number"))]
    pub no_contact: u64,
    /// Os que não têm data. Não estão nos dias nem nas horas e, se se pediram datas, não contaram.
    #[cfg_attr(test, ts(type = "number"))]
    pub undated: u64,
    /// Os que não estão na base. Nunca contam com os outros.
    #[cfg_attr(test, ts(type = "number"))]
    pub lost_total: u64,
    /// Os que têm um igual noutra base do caso, e por isso contaram mais do que uma vez.
    #[cfg_attr(test, ts(type = "number"))]
    pub copies: u64,
    /// Só os dias que têm alguma coisa, por ordem.
    pub days: Vec<DayView>,
    /// Registos de dias mais antigos, que já não couberam.
    #[cfg_attr(test, ts(type = "number"))]
    pub days_left: u64,
    /// As 24 horas do dia, em UTC.
    pub hours: Vec<CountsView>,
    pub links: Vec<LinkView>,
    /// Uma página dos registos da ligação que se escolheu, do mais recente para o mais antigo.
    pub found: Vec<FoundRecordView>,
    /// Como em `SearchView`, e o mesmo para o que se segue.
    pub partial: Vec<String>,
    pub gaps: Vec<String>,
    pub repeated: u32,
}

/// O que se encontrou ao comparar duas cópias.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ComparisonView {
    /// Quantas faltam na outra, e não só nesta página.
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
    /// Quantas há na base da outra. Se nenhuma, pode ser de outra aplicação.
    #[cfg_attr(test, ts(type = "number"))]
    pub other_total: u64,
    /// Das que faltam, quantas têm na outra uma com a mesma data, sentido, texto e tipo de ficheiro, mas com
    /// outro número ou conversa. O WhatsApp muda o endereço de conversas inteiras.
    #[cfg_attr(test, ts(type = "number"))]
    pub readdressed_total: u64,
    /// O `id` de cada uma dessas, nesta página.
    #[cfg_attr(test, ts(type = "Array<number>"))]
    pub readdressed: Vec<i64>,
    /// A outra cópia leu-se toda. Se não, o que falta pode estar lá na mesma.
    pub other_read: bool,
    pub artifacts: Vec<ArtifactView>,
}

/// A versão antiga de uma página de onde se recuperou uma linha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VersionView {
    /// `BASE_REPLACED`, `WAL_OLD`, `WAL_UNCOMMITTED` ou `JOURNAL`.
    pub place: String,
    /// O byte desse ficheiro onde a página começa.
    #[cfg_attr(test, ts(type = "number"))]
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TableView {
    /// `null` para as linhas que não se sabe de que tabela são.
    pub position: Option<u32>,
    pub name: Option<String>,
    /// Como a tabela era antes do WAL.
    pub previous: bool,
    /// `null` se não se percebeu a declaração.
    pub columns: Option<Vec<String>>,
    pub hidden_columns: u32,
    /// Linhas na base, tal como estava.
    #[cfg_attr(test, ts(type = "number"))]
    pub live: u64,
    /// As que já não estão na base: versões que o WAL substituiu ou apagou, e o que se encontrou em
    /// espaço livre.
    #[cfg_attr(test, ts(type = "number"))]
    pub lost: u64,
}

/// Avisos iguais, juntos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WarningView {
    pub code: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub count: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub detail: u64,
    /// Diz que pode faltar alguma coisa. Os outros são normais numa base em uso.
    pub gap: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RowView {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    /// `LIVE`, `WAL_ONLY`, `WAL_MODIFIED`, `SUPERSEDED` ou `RECOVERED`.
    pub origin: String,
    /// O número da linha na tabela.
    pub number: Option<String>,
    pub page: u32,
    pub offset: u32,
    /// Falta uma parte.
    pub truncated: bool,
    /// `null` se estava nas páginas da base tal como ela se abre.
    pub version: Option<VersionView>,
    /// Há uma linha viva com o mesmo número: esta pode ser uma versão antiga dela. `null` se não se
    /// pode saber, ou se a linha está viva.
    pub still_live: Option<bool>,
    pub values: Vec<CellView>,
    pub hidden_values: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CellView {
    pub kind: CellKind,
    pub text: String,
    /// Há mais do que se mostra.
    pub cut: bool,
    /// Bytes, num texto ou num valor binário.
    pub size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum CellKind {
    Null,
    /// Coluna que não está gravada nesta linha.
    Absent,
    Integer,
    Real,
    Text,
    Blob,
}

/// Porque um comando falhou. A interface traduz o código; nunca há texto livre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CommandError {
    pub code: CommandErrorCode,
    /// Só com `THROTTLED`.
    pub retry_after_seconds: Option<u32>,
}

/// Códigos estáveis para a interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum CommandErrorCode {
    /// O comando exige sessão.
    NotAuthenticated,
    SessionLocked,
    /// O comando só corre sem uma sessão ativa.
    SessionActive,
    ReauthenticationRequired,
    /// Falta definir a palavra-passe definitiva.
    PasswordRequired,
    /// O perfil não permite o comando.
    Forbidden,
    /// Utilizador ou palavra-passe errados, sem dizer qual.
    InvalidCredentials,
    Throttled,
    AlreadyInitialised,
    InvalidUsername,
    InvalidDisplayName,
    InvalidPassword,
    /// A palavra-passe definitiva é igual à temporária.
    PasswordReused,
    UsernameTaken,
    /// Ninguém muda o perfil nem desativa a sua própria conta.
    OwnAccount,
    /// Um administrador com a chave verificada não muda de perfil.
    VerifiedAdministrator,
    /// A conta não existe, está desativada ou mudou entretanto.
    AccountChanged,
    /// Quem verifica é o dono da chave, quem lhe criou a conta, ou alguém com a própria chave por
    /// verificar quando já há quem a tenha verificada.
    VerifierNotAllowed,
    KeyAlreadyVerified,
    /// O comando exige que o dono da sessão tenha a chave verificada.
    KeyNotVerified,
    /// Já há uma chave de recuperação testada, ou não há nenhuma por testar.
    RecoveryKeyChanged,
    /// O código escrito não é o da chave de recuperação.
    RecoveryCodeWrong,
    /// Não há chave de recuperação testada, e sem ela não se criam casos.
    RecoveryKeyMissing,
    /// Falta um texto obrigatório do caso, ou um deles não serve.
    InvalidCaseDetails,
    /// O membro é quem cria o caso, um administrador, ou uma conta que não está ativa.
    MemberNotEligible,
    /// A chave do novo membro está por verificar.
    MemberNotVerified,
    /// Nenhum responsável de laboratório ficaria a conseguir abrir o caso.
    ManagerRequired,
    /// Um caso não pode ficar só com um membro.
    TwoMembersRequired,
    /// O estado ou os membros do caso mudaram entretanto, ou não permitem esta mudança.
    CaseChanged,
    /// Falta o motivo, ou não serve.
    InvalidReason,
    InvalidNote,
    /// É o único responsável de laboratório que consegue abrir algum caso.
    LastManager,
    /// Um administrador não pode ter a chave de nenhum caso.
    MemberOfCases,
    /// O caso não existe, ou quem pergunta não é membro.
    CaseNotFound,
    /// A base ou a chave do caso está danificada.
    CaseUnreadable,
    /// O que se escolheu não tem nenhum ficheiro que se possa importar.
    SourceNotUsable,
    /// A pasta, ou o telefone, tem mais ficheiros do que cabem numa importação.
    TooManyFiles,
    /// Não há nenhum Android ligado com a depuração USB ativa, nem nenhum iPhone.
    DeviceNotFound,
    /// Não há nenhum Android ligado, e falta o serviço da Apple para saber se há um iPhone.
    AppleServiceMissing,
    SeveralDevices,
    /// Ninguém aceitou no ecrã do telefone.
    DeviceNotAuthorised,
    /// Outro programa está a usar o telefone.
    DeviceBusy,
    /// Falta a permissão ou o controlador USB.
    DeviceNoAccess,
    /// O telefone desligou-se ou deixou de responder.
    DeviceLost,
    /// O iPhone da extração não está ligado.
    IphoneNotFound,
    /// O iPhone não tirou a palavra-passe, ou não se sabe.
    PasswordNotRemoved,
    /// Falta a descrição da origem, ou um texto é grande de mais.
    InvalidImportDetails,
    /// O plano já não é o que foi mostrado: tem de ser preparado outra vez.
    PlanChanged,
    /// Já há uma importação, ou uma verificação, a correr.
    ImportRunning,
    /// O caso não tem evidência selada, ou o objeto não é evidência selada deste caso.
    NothingToVerify,
    /// O objeto não é evidência selada deste caso, ou a importação de que veio foi anulada.
    NothingToAnalyse,
    /// Deu-se uma palavra-passe, mas isto não é o `Manifest.db` de um backup de iPhone, ou falta o
    /// `Manifest.plist`.
    NotABackup,
    /// A custódia já não tem o que o broker assinou: não se assina por cima.
    CustodyRegressed,
    /// A cadeia de custódia está partida: não se assina.
    CustodyBroken,
    /// O registo do que o broker assinou está danificado.
    CheckpointsDamaged,
    /// Falta dizer onde ficou guardado, ou o texto não serve.
    InvalidLocation,
    /// O ficheiro não é um checkpoint, ou foi alterado.
    InvalidCheckpoint,
    CheckpointOfAnotherCase,
    /// Não se conseguiu escrever na pasta escolhida, ou já lá está outro ficheiro com esse nome.
    FileNotSaved,
    /// O ficheiro exportado ficou escrito, sem registo na custódia, e não se conseguiu apagar.
    ExportLeftBehind,
    /// O caso tem mais objetos do que cabem numa verificação.
    TooManyObjects,
    /// As importações escolhidas não têm nenhum ficheiro selado.
    NothingToExport,
    /// Alguém cancelou a exportação antes de o pacote começar a ser escrito.
    ExportCancelled,
    /// O período experimental ou a licença acabou: não se cria nada de novo.
    LicenceRequired,
    /// O ficheiro não é uma licença, ou foi alterado.
    InvalidLicence,
    LicenceOfAnotherInstallation,
    LicenceExpired,
    /// Acaba antes da que já está instalada.
    LicenceShorter,
    /// Falta o nome ou a origem da lista de hashes, ou um texto não serve.
    InvalidHashListDetails,
    /// Já há no caso uma lista com este nome e esta versão, mesmo que não se use.
    HashListNameTaken,
    /// O ficheiro não se consegue ler, ou não tem nenhum SHA-256.
    InvalidHashList,
    /// Basta uma linha com o tamanho de um hash de outro tipo, como MD5 ou SHA-1.
    HashListOfAnotherKind,
    /// Tem mais linhas, ou mais bytes, do que cabem. Nunca se corta.
    HashListTooLarge,
    BrokerUnavailable,
    KeyUnavailable,
    AppInUse,
    StorageUnavailable,
    StorageFull,
    DatabaseUnreadable,
    DatabaseNewer,
    InternalError,
}

impl From<CommandErrorCode> for CommandError {
    fn from(code: CommandErrorCode) -> Self {
        Self {
            code,
            retry_after_seconds: None,
        }
    }
}

impl From<StorageError> for CommandError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Unreadable => CommandErrorCode::DatabaseUnreadable,
            StorageError::NewerSchema => CommandErrorCode::DatabaseNewer,
            StorageError::AlreadyInitialised => CommandErrorCode::AlreadyInitialised,
            StorageError::UsernameTaken => CommandErrorCode::UsernameTaken,
            StorageError::Conflict => CommandErrorCode::AccountChanged,
            StorageError::Full => CommandErrorCode::StorageFull,
            StorageError::Failed(_) => CommandErrorCode::StorageUnavailable,
        }
        .into()
    }
}

impl From<RequestError> for CommandError {
    fn from(error: RequestError) -> Self {
        match error {
            RequestError::Unavailable | RequestError::TimedOut => {
                CommandErrorCode::BrokerUnavailable
            }
            RequestError::Refused(ErrorCode::KeyUnavailable) => CommandErrorCode::KeyUnavailable,
            RequestError::Refused(_) | RequestError::Malformed => CommandErrorCode::InternalError,
        }
        .into()
    }
}
