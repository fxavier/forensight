//! Conta, sessão e auditoria: tudo o que os comandos fazem.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
    time::Duration,
};

use domain_cases::{CaseStatus, reason};
use domain_identity::{
    DisplayName, Role, Throttle, Username, is_acceptable_password, key_code, may_be_password,
};
use protocol::{Id, Secret};
use serde_json::{Value, json};
use storage_sqlite::{
    Account, AppDb, AuditEvent, Credential, NewAccount, NewUser, StorageError, TemporaryPassword,
};
use uuid::Uuid;

use crate::{
    broker::{BrokerState, Channel, RequestError},
    clock::{Clock, Moment},
    command::{
        AppStatus, BootstrapInput, Command, CommandError, CommandErrorCode, CreateUserInput,
        ExportKind, KeyStatus, KeyVerification, LoginInput, PasswordIssued, ReauthenticateInput,
        RecoveryKeyCreated, RecoveryKeyStatus, Reply, SessionState, SessionStatus,
        SetPasswordInput, SetUserRoleInput, StorageState, TestRecoveryKeyInput, UserDisabled,
        UserInput, UserSummary, VerifyUserKeyInput, VoidImportInput,
    },
    keys,
};

/// Sem comandos durante este tempo, a sessão bloqueia.
const INACTIVITY: Duration = Duration::from_secs(10 * 60);
/// Durante quanto tempo conta uma prova da palavra-passe, para as ações sensíveis.
const RECENT_AUTHENTICATION: Duration = Duration::from_secs(5 * 60);
/// Prazo de uma palavra-passe temporária (KEY-007).
const TEMPORARY_PASSWORD: Duration = Duration::from_secs(24 * 3600);
/// Intervalo entre procuras de palavras-passe temporárias fora de prazo.
const EXPIRY_CHECK: Duration = Duration::from_secs(60);
/// Nomes desconhecidos cujas falhas são contadas.
const UNKNOWN_NAMES: usize = 1024;

/// Ações que ficam na auditoria.
mod action {
    pub const BOOTSTRAP: &str = "BOOTSTRAP";
    pub const LOGIN_SUCCEEDED: &str = "LOGIN_SUCCEEDED";
    pub const LOGIN_FAILED: &str = "LOGIN_FAILED";
    pub const LOGOUT: &str = "LOGOUT";
    pub const SESSION_LOCKED: &str = "SESSION_LOCKED";
    pub const REAUTHENTICATED: &str = "REAUTHENTICATED";
    pub const REAUTHENTICATION_FAILED: &str = "REAUTHENTICATION_FAILED";
    pub const BROKER_LOST: &str = "BROKER_LOST";
    pub const USER_CREATED: &str = "USER_CREATED";
    pub const USER_ROLE_CHANGED: &str = "USER_ROLE_CHANGED";
    pub const USER_DISABLED: &str = "USER_DISABLED";
    pub const USER_RESET: &str = "USER_RESET";
    pub const TEMPORARY_PASSWORD_EXPIRED: &str = "TEMPORARY_PASSWORD_EXPIRED";
    pub const PASSWORD_SET: &str = "PASSWORD_SET";
    pub const KEY_VERIFIED: &str = "KEY_VERIFIED";
    pub const KEY_VERIFICATION_FAILED: &str = "KEY_VERIFICATION_FAILED";
    pub const KEY_VERIFICATION_REFUSED: &str = "KEY_VERIFICATION_REFUSED";
    pub const RECOVERY_KEY_CREATED: &str = "RECOVERY_KEY_CREATED";
    pub const RECOVERY_KEY_TESTED: &str = "RECOVERY_KEY_TESTED";
    pub const RECOVERY_KEY_TEST_FAILED: &str = "RECOVERY_KEY_TEST_FAILED";
    /// Também na custódia do caso.
    pub const CASE_CREATED: &str = "CASE_CREATED";
    pub const CASE_MEMBER_ADDED: &str = "CASE_MEMBER_ADDED";
    pub const CASE_MEMBER_REMOVED: &str = "CASE_MEMBER_REMOVED";
    pub const CASE_MEMBER_RESTORED: &str = "CASE_MEMBER_RESTORED";
    pub const CASE_CLOSED: &str = "CASE_CLOSED";
    pub const CASE_REOPENED: &str = "CASE_REOPENED";
    pub const CASE_ARCHIVED: &str = "CASE_ARCHIVED";
    /// Só na auditoria: a `app.db` foi acertada pelo que está no caso, depois de uma interrupção.
    pub const CASE_RECONCILED: &str = "CASE_RECONCILED";
    /// Voltou a abrir-se com a chave de recuperação.
    pub const CASE_RECOVERED: &str = "CASE_RECOVERED";
    pub const CASE_RECOVERY_FAILED: &str = "CASE_RECOVERY_FAILED";
    /// Os seguintes, só na custódia.
    pub const IMPORT_CONFIRMED: &str = "IMPORT_CONFIRMED";
    pub const IMPORT_STARTED: &str = "IMPORT_STARTED";
    pub const IMPORT_CANCEL_REQUESTED: &str = "IMPORT_CANCEL_REQUESTED";
    pub const EVIDENCE_SEALED: &str = "EVIDENCE_SEALED";
    pub const IMPORT_ITEMS_FOUND: &str = "IMPORT_ITEMS_FOUND";
    /// O que aconteceu à palavra-passe temporária do backup de um iPhone.
    pub const BACKUP_PASSWORD_SET: &str = "BACKUP_PASSWORD_SET";
    pub const BACKUP_PASSWORD_NOT_SET: &str = "BACKUP_PASSWORD_NOT_SET";
    pub const BACKUP_PASSWORD_REMOVED: &str = "BACKUP_PASSWORD_REMOVED";
    pub const BACKUP_PASSWORD_ABSENT: &str = "BACKUP_PASSWORD_ABSENT";
    pub const BACKUP_PASSWORD_LEFT: &str = "BACKUP_PASSWORD_LEFT";
    pub const IMPORT_ITEM_FAILED: &str = "IMPORT_ITEM_FAILED";
    pub const IMPORT_FINISHED: &str = "IMPORT_FINISHED";
    pub const IMPORT_INTERRUPTED: &str = "IMPORT_INTERRUPTED";
    /// Já se apurou o que ficou no cofre de uma importação interrompida.
    pub const IMPORT_RECONCILED: &str = "IMPORT_RECONCILED";
    /// Um objeto selado não passou numa verificação. Um evento por objeto.
    pub const INTEGRITY_INCIDENT: &str = "INTEGRITY_INCIDENT";
    pub const VERIFICATION_PASSED: &str = "VERIFICATION_PASSED";
    pub const VERIFICATION_FAILED: &str = "VERIFICATION_FAILED";
    pub const VERIFICATION_CANCELLED: &str = "VERIFICATION_CANCELLED";
    pub const VERIFICATION_INTERRUPTED: &str = "VERIFICATION_INTERRUPTED";
    /// O parser, a sua versão e o SHA-256 do módulo, e os objetos que vai ler.
    pub const ANALYSIS_STARTED: &str = "ANALYSIS_STARTED";
    pub const ANALYSIS_COMPLETED: &str = "ANALYSIS_COMPLETED";
    /// Parou antes do fim, e porquê. O que já tinha lido fica no caso.
    pub const ANALYSIS_INCOMPLETE: &str = "ANALYSIS_INCOMPLETE";
    pub const IMPORT_VOIDED: &str = "IMPORT_VOIDED";
    pub const IMPORT_RESTORED: &str = "IMPORT_RESTORED";
    /// Alguém declarou onde guardou um checkpoint, fora da máquina.
    pub const CHECKPOINT_ANCHORED: &str = "CHECKPOINT_ANCHORED";
    /// O nome, a origem, o SHA-256 do ficheiro e as contagens. Nunca quantos ficheiros do caso estão nela.
    pub const HASH_LIST_ADDED: &str = "HASH_LIST_ADDED";
    /// Deixou de se usar, ou voltou a usar-se.
    pub const HASH_LIST_RETIRED: &str = "HASH_LIST_RETIRED";
    pub const HASH_LIST_RESTORED: &str = "HASH_LIST_RESTORED";
    pub const REPORT_EXPORTED: &str = "REPORT_EXPORTED";
    /// O hash do manifesto do pacote. A assinatura deste evento vai dentro dele.
    pub const PACKAGE_EXPORT_STARTED: &str = "PACKAGE_EXPORT_STARTED";
    pub const PACKAGE_EXPORTED: &str = "PACKAGE_EXPORTED";
    /// Não ficou nenhum pacote.
    pub const PACKAGE_EXPORT_FAILED: &str = "PACKAGE_EXPORT_FAILED";
    /// Só na auditoria: o cliente e a validade.
    pub const LICENCE_INSTALLED: &str = "LICENCE_INSTALLED";
}

mod analyses;
mod artifacts;
mod backups;
mod bookmarks;
mod cases;
mod checkpoints;
mod device;
mod documents;
mod exports;
mod files;
mod found;
mod hash_lists;
mod images;
mod imports;
mod index;
mod licence;
mod likeness;
mod links;
mod media;
pub use media::media_type;
mod packages;
mod records;
mod recovery;
mod scan;
mod search;
mod verifications;

/// Para que se está a confirmar uma palavra-passe. Decide o que fica na auditoria se falhar.
#[derive(Clone, Copy)]
enum Purpose<'a> {
    Login,
    Reauthentication,
    /// Verificar a chave deste utilizador, com esta versão.
    KeyVerification(&'a str, u32),
}

#[derive(Debug, Clone)]
struct Session {
    user_id: String,
    display_name: String,
    role: Role,
    access: Access,
    locked: bool,
    last_activity: Moment,
    authenticated_at: Moment,
}

/// Com que se entrou.
#[derive(Debug, Clone)]
enum Access {
    Key {
        version: u32,
        status: KeyStatus,
    },
    /// Verificador da palavra-passe temporária, já apagado da base. Serve só para recusar que a
    /// definitiva seja igual.
    Temporary(String),
}

/// Uma palavra-passe temporária e o fim do seu prazo, nos dois relógios.
struct Issued {
    password: Secret,
    verifier: String,
    /// Milissegundos desde 1970.
    expires_at: i64,
    /// No relógio que não recua.
    deadline: i64,
}

impl Issued {
    fn stored(&self) -> TemporaryPassword<'_> {
        TemporaryPassword {
            verifier: &self.verifier,
            expires_at: self.expires_at,
        }
    }
}

/// O que `get_app_status` mostra. Nunca fica preso durante um pedido ao broker.
struct View {
    storage: StorageState,
    session: Option<Session>,
    activity: Option<imports::Shown>,
    licensing: Option<licence::Licensing>,
}

impl Access {
    fn key(user_id: &str, version: u32, public_key: &str, verified: bool) -> Self {
        let code = key_code(user_id, version, public_key);
        Self::Key {
            version,
            status: KeyStatus { code, verified },
        }
    }
}

impl Session {
    fn password_required(&self) -> bool {
        matches!(self.access, Access::Temporary(_))
    }

    fn key(&self) -> Option<(u32, &KeyStatus)> {
        match &self.access {
            Access::Key { version, status } => Some((*version, status)),
            Access::Temporary(_) => None,
        }
    }
}

/// O que um comando usa do princípio ao fim. Um só comando de cada vez.
struct Work {
    /// Ficheiro com o trinco exclusivo da pasta, até ao fim do processo.
    instance: Option<File>,
    db: Option<AppDb>,
    /// Falhas de nomes sem conta, para que a espera não revele quais existem. Só em memória e só
    /// pelo hash: o que foi escrito pode ser uma palavra-passe.
    unknown: HashMap<u64, Throttle>,
    hasher: RandomState,
    /// Fim do prazo de cada palavra-passe temporária por usar, em milissegundos do relógio que não
    /// recua.
    deadlines: HashMap<String, i64>,
    /// Próxima procura de palavras-passe temporárias fora de prazo, no relógio que não recua.
    next_expiry_check: Duration,
    selection: Option<imports::Selection>,
    draft: Option<imports::Draft>,
    running: Option<imports::Running>,
    /// O que se analisa sozinho a seguir ao que está a correr. O de uma pessoa não apaga o de outra.
    follow: Vec<analyses::Follow>,
    /// O caso cujo índice de pesquisa falta fazer, ou ver se falta.
    indexing: Option<index::Indexing>,
    /// De cada importação, o último ficheiro a que se chegou quando se desistiu de identificar ou de ler.
    // Só em memória: sem isto recomeça-se do princípio, e os maus voltam a contar.
    gave_up: HashMap<(String, files::Task), String>,
    /// Objetos que já se tentou apurar desde que o broker arrancou.
    attempted: HashSet<Id>,
    /// Casos cuja última verificação não se conseguiu registar, e os objetos que não passaram.
    // Só em memória: se o disco deixasse escrever, estaria no caso.
    unrecorded: HashMap<Id, u32>,
}

pub(crate) struct Core {
    broker: Arc<dyn Channel>,
    clock: Box<dyn Clock>,
    folder: PathBuf,
    licence_key: Option<String>,
    // Ordem: primeiro `work`, depois `view`. A morte do broker também pede `work`, mas antes disso
    // já fez falhar o pedido de quem o tiver.
    work: Mutex<Work>,
    view: Mutex<View>,
    /// De quem está a tirar uma palavra-passe a um telefone. Nunca se espera por ele.
    phone: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

impl Core {
    pub fn new(
        broker: Arc<dyn Channel>,
        clock: Box<dyn Clock>,
        folder: PathBuf,
        licence_key: Option<String>,
    ) -> Self {
        Self {
            broker,
            clock,
            folder,
            licence_key,
            phone: Mutex::new(()),
            work: Mutex::new(Work {
                instance: None,
                db: None,
                unknown: HashMap::new(),
                hasher: RandomState::new(),
                deadlines: HashMap::new(),
                next_expiry_check: Duration::ZERO,
                selection: None,
                draft: None,
                running: None,
                follow: Vec::new(),
                indexing: None,
                gave_up: HashMap::new(),
                attempted: HashSet::new(),
                unrecorded: HashMap::new(),
            }),
            view: Mutex::new(View {
                storage: StorageState::Starting,
                session: None,
                activity: None,
                licensing: None,
            }),
        }
    }

    /// Se `command` podia correr agora, sem o correr nem contar como atividade.
    pub fn check(&self, command: &Command) -> Result<(), CommandError> {
        self.permits(command)?;
        match command {
            // Antes de escolher a pasta, e não depois.
            Command::ExportPackage(..) => self.require_recent_authentication(),
            _ => Ok(()),
        }
    }

    fn permits(&self, command: &Command) -> Result<(), CommandError> {
        command.check(self.session_state())?;
        if command.needs_licence() {
            self.require_licence()?;
        }
        Ok(())
    }

    pub fn dispatch(&self, command: Command) -> Result<Reply, CommandError> {
        // Não espera pelos outros comandos nem conta como atividade.
        if matches!(command, Command::GetAppStatus) {
            return Ok(Reply::AppStatus(self.status()));
        }
        // Antes de esperar pela vez: percorrer uma pasta demora, e os outros comandos continuam.
        let source = match &command {
            Command::SelectImportSource(path) => {
                self.check(&command)?;
                Some((self.session()?.user_id, scan::scan(path)?))
            }
            Command::SelectDevice => Some(self.scan_device()?),
            _ => None,
        };
        let change = match &command {
            Command::RemoveBackupPassword(input) => Some(self.take_password_off(&command, input)?),
            _ => None,
        };
        let checkpoint = match &command {
            Command::VerifyCustody(_, path) => {
                self.check(&command)?;
                Some(checkpoints::read(path)?)
            }
            _ => None,
        };
        let licence = match &command {
            Command::InstallLicence(path) => {
                self.check(&command)?;
                Some(licence::read(path)?)
            }
            _ => None,
        };
        let hash_list = match &command {
            Command::AddHashList(_, path) => {
                self.check(&command)?;
                Some((self.session()?.user_id, hash_lists::read(path)?))
            }
            _ => None,
        };
        let mut work = lock(&self.work);
        self.lock_if_idle(&mut work);
        // As imagens, e os pedaços do que está a tocar, pede-os o ecrã sozinho: não provam que haja alguém.
        if !matches!(command, Command::PreviewMedia(_) | Command::ReadMedia(..))
            && let Some(session) = &mut lock(&self.view).session
        {
            session.last_activity = self.clock.now();
        }
        self.permits(&command)?;
        match command {
            Command::GetAppStatus => return Ok(Reply::AppStatus(self.status())),
            Command::Bootstrap(input) => self.bootstrap(&mut work, input)?,
            Command::Login(input) => self.login(&mut work, input)?,
            Command::Logout => self.logout(&mut work)?,
            Command::Lock => self.lock_session(&mut work, "MANUAL")?,
            Command::Reauthenticate(input) => self.reauthenticate(&mut work, input)?,
            Command::SetPassword(input) => self.set_password(&mut work, input)?,
            Command::ListUsers => return Ok(Reply::Users(self.users(&mut work)?)),
            Command::CreateUser(input) => {
                return Ok(Reply::PasswordIssued(self.create_user(&mut work, &input)?));
            }
            Command::SetUserRole(input) => self.set_user_role(&mut work, &input)?,
            Command::DisableUser(input) => {
                return Ok(Reply::UserDisabled(self.disable_user(&mut work, &input)?));
            }
            Command::ResetUser(input) => {
                return Ok(Reply::PasswordIssued(self.reset_user(&mut work, &input)?));
            }
            Command::VerifyUserKey(input) => self.verify_user_key(&mut work, input)?,
            Command::GetRecoveryKey => {
                return Ok(Reply::RecoveryKey(self.recovery_key(&mut work)?));
            }
            Command::CreateRecoveryKey => {
                return Ok(Reply::RecoveryKeyCreated(
                    self.create_recovery_key(&mut work)?,
                ));
            }
            Command::TestRecoveryKey(input) => self.test_recovery_key(&mut work, input)?,
            Command::ListCases => return Ok(Reply::Cases(self.cases(&mut work)?)),
            Command::CreateCase(input) => {
                return Ok(Reply::CaseCreated(self.create_case(&mut work, &input)?));
            }
            Command::GetCase(input) => {
                let case = self.case(&mut work, &input.case_id)?;
                // O de outro caso continua quando ele se voltar a abrir.
                if !work
                    .indexing
                    .as_ref()
                    .is_some_and(|own| own.is_for(&input.case_id))
                {
                    work.indexing = Some(index::Indexing::new(input.case_id));
                }
                return Ok(Reply::Case(case));
            }
            Command::SetCaseMember(input) => self.set_case_member(&mut work, &input)?,
            Command::RestoreCaseMember(input) => self.restore_case_member(&mut work, &input)?,
            Command::CloseCase(input) => {
                self.set_case_status(&mut work, &input.case_id, CaseStatus::Closed, None)?;
            }
            Command::ArchiveCase(input) => {
                self.set_case_status(&mut work, &input.case_id, CaseStatus::Archived, None)?;
            }
            Command::ReopenCase(input) => {
                let reason = reason(&input.reason).ok_or(CommandErrorCode::InvalidReason)?;
                self.set_case_status(&mut work, &input.case_id, CaseStatus::Open, Some(&reason))?;
            }
            Command::SelectImportSource(_) | Command::SelectDevice => {
                let (user_id, source) = source.ok_or(CommandErrorCode::InternalError)?;
                let source = self.select_import_source(&mut work, user_id, source)?;
                return Ok(Reply::ImportSource(source));
            }
            Command::PrepareImport(input) => {
                return Ok(Reply::ImportPlan(self.prepare_import(&mut work, &input)?));
            }
            Command::StartImport(input) => self.start_import(&mut work, &input)?,
            Command::CancelImport(input) => self.cancel_import(&mut work, &input.case_id)?,
            Command::VerifyEvidence(input) => self.verify_evidence(&mut work, &input)?,
            Command::CancelVerification(input) => {
                self.cancel_verification(&mut work, &input.case_id)?;
            }
            Command::StartProcessing(input) => self.start_processing(&mut work, &input)?,
            Command::AnalyseAnswers(input) => self.analyse_answers(&mut work, input)?,
            Command::ReadImages(input) => self.read_images(&mut work, &input)?,
            Command::IdentifyFiles(crate::ImportInput {
                case_id,
                session_id,
            }) => self.start_files(&mut work, files::Task::Identify, case_id, session_id)?,
            Command::ReadDocuments(crate::ImportInput {
                case_id,
                session_id,
            }) => self.start_files(&mut work, files::Task::Read, case_id, session_id)?,
            // São de todas as importações do caso.
            Command::CompareImages(crate::CaseInput { case_id }) => {
                let scope = case_id.clone();
                self.start_files(&mut work, files::Task::Compare, case_id, scope)?;
            }
            Command::GetDocument(input) => {
                let document = self.document(&mut work, &input)?;
                return Ok(Reply::Document(Box::new(document)));
            }
            Command::Bookmark(input) => {
                return Ok(Reply::Bookmark(self.bookmark(&mut work, &input)?));
            }
            Command::BookmarkFile(input) => {
                return Ok(Reply::Bookmark(self.bookmark_file(&mut work, &input)?));
            }
            Command::CancelJob(input) => self.cancel_job(&mut work, &input.case_id)?,
            Command::ListJobs(input) => {
                return Ok(Reply::Jobs(self.jobs(&mut work, &input.case_id)?));
            }
            Command::GetJob(input) => {
                return Ok(Reply::Job(Box::new(self.job(&mut work, &input)?)));
            }
            Command::ListJobRows(input) => {
                return Ok(Reply::JobRows(self.job_rows(&mut work, &input)?));
            }
            Command::ListArtifacts(input) => {
                return Ok(Reply::Artifacts(self.job_artifacts(&mut work, &input)?));
            }
            Command::ListConversations(input) => {
                return Ok(Reply::Conversations(self.conversations(&mut work, &input)?));
            }
            Command::GetConversation(input) => {
                return Ok(Reply::Artifacts(self.conversation(&mut work, &input)?));
            }
            Command::CompareArtifacts(input) => {
                return Ok(Reply::Comparison(
                    self.compare_artifacts(&mut work, &input)?,
                ));
            }
            Command::SearchArtifacts(input) => {
                return Ok(Reply::Search(self.search_artifacts(&mut work, &input)?));
            }
            Command::ListLinks(input) => {
                return Ok(Reply::Links(self.list_links(&mut work, &input)?));
            }
            Command::ListSimilarImages(input) => {
                return Ok(Reply::Similar(self.similar_images(&mut work, &input)?));
            }
            Command::ListBackupFiles(input) => {
                return Ok(Reply::BackupFiles(self.backup_files(&mut work, &input)?));
            }
            Command::ListImages(input) => {
                return Ok(Reply::Images(self.job_images(&mut work, &input)?));
            }
            Command::PreviewMedia(input) => {
                let seen = self.media(work, &input, |request| self.preview_media(request))?;
                return Ok(Reply::Preview(seen));
            }
            Command::OpenMedia(input) => {
                let opened = self.media(work, &input, |request| self.open_media(request))?;
                return Ok(Reply::OpenedMedia(opened));
            }
            Command::ReadMedia(input, offset) => {
                let read = |request: &_| self.read_media(request, offset);
                return Ok(Reply::MediaPart(self.media(work, &input, read)?));
            }
            Command::CreateCheckpoint(input) => {
                self.create_checkpoint(&mut work, &input.case_id)?;
            }
            Command::AnchorCheckpoint(input) => self.anchor_checkpoint(&mut work, &input)?,
            Command::SaveCheckpoint(input, folder) => {
                let (name, content) = self.checkpoint_file(&mut work, &input)?;
                // Uma pen lenta não pode parar o resto.
                drop(work);
                checkpoints::save(&folder.join(&name), content.as_bytes())?;
                return Ok(Reply::SavedCheckpoint(crate::command::SavedCheckpoint {
                    file: name,
                }));
            }
            Command::PreviewExport(input) => {
                return Ok(Reply::ExportPreview(
                    self.preview_export(&mut work, &input)?,
                ));
            }
            Command::ExportPackage(input, folder) => {
                self.require_recent_authentication()?;
                let export = match input.kind {
                    ExportKind::Report => Self::export_package,
                    ExportKind::EvidencePackage => Self::export_evidence,
                };
                return Ok(Reply::Exported(export(self, work, &input, &folder)?));
            }
            Command::CancelExport(input) => self.cancel_export(&mut work, &input.case_id)?,
            Command::VerifyCustody(input, _) => {
                let checkpoint = checkpoint.ok_or(CommandErrorCode::InternalError)?;
                let compared = self.verify_custody(&mut work, &input.case_id, &checkpoint)?;
                return Ok(Reply::CustodyComparison(compared));
            }
            Command::ListRecoverableCases => {
                return Ok(Reply::RecoverableCases(self.recoverable_cases(&mut work)?));
            }
            Command::RecoverCaseAccess(input) => self.recover_case_access(&mut work, input)?,
            Command::InstallLicence(_) => {
                let text = licence.ok_or(CommandErrorCode::InternalError)?;
                self.install_licence(&mut work, &text)?;
            }
            Command::VoidImport(input) => {
                let reason = reason(&input.reason).ok_or(CommandErrorCode::InvalidReason)?;
                let VoidImportInput {
                    case_id,
                    session_id,
                    ..
                } = input;
                self.mark_import(&mut work, &case_id, &session_id, Some(&reason))?;
            }
            Command::RemoveBackupPassword(input) => {
                let change = change.ok_or(CommandErrorCode::InternalError)?;
                self.password_taken_off(&mut work, &input, &change)?;
            }
            Command::RestoreVoidedImport(input) => {
                self.mark_import(&mut work, &input.case_id, &input.session_id, None)?;
            }
            Command::ListImportItems(input) => {
                return Ok(Reply::ImportItems(self.import_items(&mut work, &input)?));
            }
            Command::ListFiles(input) => {
                return Ok(Reply::Files(self.files(&mut work, &input)?));
            }
            Command::AddHashList(input, _) => {
                let (reader, list) = hash_list.ok_or(CommandErrorCode::InternalError)?;
                let added = self.add_hash_list(&mut work, &input, &reader, &list)?;
                return Ok(Reply::HashList(added));
            }
            Command::UseHashList(input) => self.use_hash_list(&mut work, &input)?,
            Command::ListHashLists(input) => {
                return Ok(Reply::HashLists(
                    self.hash_lists(&mut work, &input.case_id)?,
                ));
            }
            Command::ListEvidence(input) => {
                return Ok(Reply::Evidence(self.evidence(&mut work, &input.case_id)?));
            }
            Command::ListCustody(input) => {
                return Ok(Reply::Custody(self.custody(&mut work, &input)?));
            }
        }
        Ok(Reply::Done)
    }

    /// Trabalho periódico: abre a `app.db` logo que possa e bloqueia por inatividade. `true` se fez um pouco do índice
    /// da pesquisa, e ainda pode haver mais.
    pub fn tick(&self) -> bool {
        let storage = lock(&self.view).storage;
        if matches!(storage, StorageState::Starting | StorageState::InUse) {
            let mut work = lock(&self.work);
            if let Some(state) = self.open_storage(&mut work) {
                lock(&self.view).storage = state;
            }
        }
        if self.is_idle() {
            self.lock_if_idle(&mut lock(&self.work));
        }
        // Sem esperar por um comando em curso: fica para a próxima vez.
        let work = match self.work.try_lock() {
            Ok(work) => Some(work),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(mut work) = work {
            let now = self.clock.now().monotonic;
            if work.db.is_some() && now >= work.next_expiry_check {
                work.next_expiry_check = now + EXPIRY_CHECK;
                if let Err(error) = self.expire_passwords(&mut work) {
                    report("temporary passwords not expired", &error);
                }
                self.keep_time(&mut work, false);
            }
            self.follow(&mut work);
            return self.index(&mut work);
        }
        false
    }

    /// O broker morreu, e com ele as chaves. `false` se não ficou na auditoria.
    pub fn broker_lost(&self, detail: &str) -> bool {
        let mut work = lock(&self.work);
        let locked = self.mark_locked();
        self.interrupt_import(&mut work);
        self.audit_broker_lost(&mut work, locked.as_deref(), detail)
            .is_ok()
    }

    /// A aplicação vai fechar, já sem broker. Sem isto, na auditoria uma entrada ficaria sem fim,
    /// como quando o processo é morto.
    pub fn close(&self) {
        let mut work = lock(&self.work);
        self.interrupt_import(&mut work);
        if let Err(error) = self.end_session(&mut work, "APP_CLOSED") {
            report("close not audited", &error);
        }
        self.keep_time(&mut work, true);
    }

    /// Para as ações sensíveis: a palavra-passe tem de ter sido confirmada há pouco, ao entrar ou
    /// ao reautenticar.
    pub fn require_recent_authentication(&self) -> Result<(), CommandError> {
        let view = lock(&self.view);
        let code = match &view.session {
            None => CommandErrorCode::NotAuthenticated,
            Some(session) if session.password_required() => CommandErrorCode::PasswordRequired,
            Some(session) if session.locked => CommandErrorCode::SessionLocked,
            Some(session)
                if self.clock.now().since(session.authenticated_at) < RECENT_AUTHENTICATION =>
            {
                return Ok(());
            }
            Some(_) => CommandErrorCode::ReauthenticationRequired,
        };
        Err(code.into())
    }

    fn status(&self) -> AppStatus {
        let view = lock(&self.view);
        AppStatus {
            version: env!("CARGO_PKG_VERSION"),
            broker: self.broker.state(),
            storage: view.storage,
            activity: view
                .activity
                .as_ref()
                .and_then(|shown| shown.to(view.session.as_ref())),
            licence: view
                .licensing
                .as_ref()
                .and_then(|licensing| licensing.status(self.clock.now())),
            session: view.session.as_ref().map(|session| SessionStatus {
                display_name: session.display_name.clone(),
                role: session.role,
                locked: session.locked,
                password_required: session.password_required(),
                key: session.key().map(|(_, status)| status.clone()),
            }),
        }
    }

    fn session_state(&self) -> SessionState {
        match &lock(&self.view).session {
            None => SessionState::None,
            Some(session) if session.password_required() => SessionState::PasswordRequired,
            Some(session) if session.locked => SessionState::Locked,
            Some(session) => SessionState::Active(session.role),
        }
    }

    /// Estado seguinte da base. `None` se falta o broker: fica para a próxima vez.
    fn open_storage(&self, work: &mut Work) -> Option<StorageState> {
        // Antes de pedir a chave: duas primeiras instalações não podem criá-la ao mesmo tempo.
        if work.instance.is_none() {
            match claim(&self.folder) {
                Ok(file) => work.instance = Some(file),
                Err(fs::TryLockError::WouldBlock) => return Some(StorageState::InUse),
                Err(fs::TryLockError::Error(_)) => return Some(StorageState::Unavailable),
            }
        }
        if self.broker.state() != BrokerState::Active {
            return Some(StorageState::Starting);
        }
        // A chave é criada antes do ficheiro. Se a criação for interrompida, ou ainda não há
        // ficheiro e o broker devolve a mesma chave, ou há e a chave tem de existir.
        let Ok(exists) = AppDb::exists(&self.folder) else {
            return Some(StorageState::Unavailable);
        };
        let key = match keys::unlock_storage(&*self.broker, !exists) {
            Ok(key) => key,
            Err(RequestError::Unavailable | RequestError::TimedOut) => return None,
            Err(RequestError::Refused(_) | RequestError::Malformed) => {
                return Some(StorageState::KeyUnavailable);
            }
        };
        let opened = AppDb::open(&self.folder, key.expose(), !exists)
            .and_then(|db| db.has_accounts().map(|has_accounts| (db, has_accounts)));
        Some(match opened {
            Ok((db, has_accounts)) => {
                if self.load_licensing(&db).is_err() {
                    return Some(StorageState::Unavailable);
                }
                work.db = Some(db);
                if has_accounts {
                    StorageState::Ready
                } else {
                    StorageState::SetupRequired
                }
            }
            Err(StorageError::Unreadable) => StorageState::Unreadable,
            Err(StorageError::NewerSchema) => StorageState::Newer,
            Err(_) => StorageState::Unavailable,
        })
    }

    fn db<'a>(&self, db: &'a mut Option<AppDb>) -> Result<&'a mut AppDb, CommandError> {
        db.as_mut().ok_or_else(|| {
            match lock(&self.view).storage {
                StorageState::Starting => CommandErrorCode::BrokerUnavailable,
                StorageState::InUse => CommandErrorCode::AppInUse,
                StorageState::KeyUnavailable => CommandErrorCode::KeyUnavailable,
                StorageState::Unreadable => CommandErrorCode::DatabaseUnreadable,
                StorageState::Newer => CommandErrorCode::DatabaseNewer,
                StorageState::Unavailable | StorageState::SetupRequired | StorageState::Ready => {
                    CommandErrorCode::StorageUnavailable
                }
            }
            .into()
        })
    }

    fn bootstrap(&self, work: &mut Work, input: BootstrapInput) -> Result<(), CommandError> {
        let db = self.db(&mut work.db)?;
        if db.has_accounts()? {
            return Err(CommandErrorCode::AlreadyInitialised.into());
        }
        let username = Username::parse(&input.username).ok_or(CommandErrorCode::InvalidUsername)?;
        let display_name =
            DisplayName::parse(&input.display_name).ok_or(CommandErrorCode::InvalidDisplayName)?;
        // Só aqui: o broker aceita qualquer palavra-passe.
        if !is_acceptable_password(input.password.expose()) {
            return Err(CommandErrorCode::InvalidPassword.into());
        }
        let id = Uuid::now_v7().to_string();
        let key = keys::create(&*self.broker, &id, 1, input.password)?;
        let detail = json!({"keyVersion": key.version});
        let event = self.event(Some(&id), action::BOOTSTRAP, Some(&id), detail)?;
        db.create_first_account(
            &NewAccount {
                id: &id,
                username: &username,
                display_name: &display_name,
                role: Role::Admin,
                key: &key,
            },
            &event,
        )?;
        self.load_licensing(db)?;
        lock(&self.view).storage = StorageState::Ready;
        Ok(())
    }

    fn login(&self, work: &mut Work, input: LoginInput) -> Result<(), CommandError> {
        self.expire_passwords(work)?;
        if !may_be_password(input.password.expose()) {
            return Err(CommandErrorCode::InvalidCredentials.into());
        }
        let Some(account) = self.account(work, &input.username)? else {
            self.count_unknown(work, &input.username, Purpose::Login)?;
            return Err(CommandErrorCode::InvalidCredentials.into());
        };
        let db = self.db(&mut work.db)?;
        // Já aqui: depois de abrir as chaves, só a escrita pode falhar.
        let mut events = Vec::new();
        let previous = lock(&self.view).session.clone();
        if let Some(previous) = previous {
            let user = Some(previous.user_id.as_str());
            events.push(self.event(None, action::LOGOUT, user, json!({"reason": "REPLACED"}))?);
        }
        let user = Some(account.id.as_str());
        let detail = match &account.credential {
            Credential::Key { key, .. } => json!({"keyVersion": key.version}),
            Credential::Temporary(_) => json!({"temporaryPassword": true}),
        };
        events.push(self.event(user, action::LOGIN_SUCCEEDED, user, detail)?);

        let broker = &*self.broker;
        let access = match &account.credential {
            Credential::Key { key, verified } => {
                self.authenticate(db, &account.id, Purpose::Login, || {
                    keys::unlock(broker, &account.id, key, input.password)
                })?;
                self.accept(db, &account.id, &events)?;
                Access::key(&account.id, key.version, &key.public_key, *verified)
            }
            Credential::Temporary(verifier) => {
                self.authenticate(db, &account.id, Purpose::Login, || {
                    keys::check_temporary(broker, &account.id, verifier, input.password)
                })?;
                // A partir daqui já não serve, mesmo que a pessoa não chegue a definir a sua.
                db.use_temporary_password(&account.id, &events)?;
                Access::Temporary(verifier.clone())
            }
        };

        let now = self.clock.now();
        lock(&self.view).session = Some(Session {
            user_id: account.id,
            display_name: account.display_name,
            role: account.role,
            access,
            locked: false,
            last_activity: now,
            authenticated_at: now,
        });
        Ok(())
    }

    fn reauthenticate(
        &self,
        work: &mut Work,
        input: ReauthenticateInput,
    ) -> Result<(), CommandError> {
        let db = self.db(&mut work.db)?;
        let session = lock(&self.view).session.clone();
        let session = session.ok_or(CommandErrorCode::NotAuthenticated)?;
        if !may_be_password(input.password.expose()) {
            return Err(CommandErrorCode::InvalidCredentials.into());
        }
        let account = db
            .account_by_id(&session.user_id)?
            .ok_or(CommandErrorCode::InvalidCredentials)?;
        let Credential::Key { key, .. } = &account.credential else {
            return Err(CommandErrorCode::InvalidCredentials.into());
        };
        let user = Some(account.id.as_str());
        let detail = json!({"unlocked": session.locked});
        let event = self.event(user, action::REAUTHENTICATED, user, detail)?;

        self.authenticate(db, &account.id, Purpose::Reauthentication, || {
            keys::unlock(&*self.broker, &account.id, key, input.password)
        })?;
        self.accept(db, &account.id, &[event])?;

        let now = self.clock.now();
        lock(&self.view).session = Some(Session {
            locked: false,
            last_activity: now,
            authenticated_at: now,
            ..session
        });
        Ok(())
    }

    /// Apaga as palavras-passe temporárias fora de prazo.
    ///
    /// Acertar o relógio só pode encurtar um prazo: vale o que acabar primeiro entre a hora
    /// guardada, 24 horas a partir de agora e o relógio que não recua.
    // ponytail: atrasar o relógio com a aplicação fechada ainda dá até mais 24 horas; só uma fonte
    // de tempo de confiança o evitava.
    fn expire_passwords(&self, work: &mut Work) -> Result<(), CommandError> {
        let moment = self.clock.now();
        let (now, steady) = (moment.unix_ms(), millis(moment.monotonic));
        let db = self.db(&mut work.db)?;
        let mut deadlines = HashMap::new();
        for (user_id, stored) in db.temporary_passwords()? {
            let mut left = stored.saturating_sub(now).min(millis(TEMPORARY_PASSWORD));
            if let Some(deadline) = work.deadlines.get(&user_id) {
                left = left.min(deadline.saturating_sub(steady));
            }
            let expires = now.saturating_add(left);
            // Os dois relógios nunca andam exatamente a par: não se escreve por tão pouco.
            if left <= 0 || stored.saturating_sub(expires) > millis(EXPIRY_CHECK) {
                db.shorten_temporary_password(&user_id, expires)?;
            }
            deadlines.insert(user_id, steady.saturating_add(left));
        }
        work.deadlines = deadlines;
        let expired = self.event(None, action::TEMPORARY_PASSWORD_EXPIRED, None, json!({}))?;
        self.db(&mut work.db)?
            .expire_temporary_passwords(now, |user_id| AuditEvent {
                target_user: Some(user_id),
                ..expired.clone()
            })?;
        Ok(())
    }

    /// Conta em que se pode entrar com este nome.
    fn account(&self, work: &mut Work, username: &str) -> Result<Option<Account>, CommandError> {
        let db = self.db(&mut work.db)?;
        Ok(match Username::parse(username) {
            Some(name) => db.account_by_username(&name)?,
            None => None,
        })
    }

    /// Sessão com que um comando já autorizado corre.
    fn session(&self) -> Result<Session, CommandError> {
        let session = lock(&self.view).session.clone();
        Ok(session.ok_or(CommandErrorCode::NotAuthenticated)?)
    }

    /// Define a palavra-passe definitiva. Só agora se gera o par de chaves.
    fn set_password(&self, work: &mut Work, input: SetPasswordInput) -> Result<(), CommandError> {
        let db = self.db(&mut work.db)?;
        let session = self.session()?;
        let Access::Temporary(verifier) = &session.access else {
            return Err(CommandErrorCode::SessionActive.into());
        };
        if !is_acceptable_password(input.password.expose()) {
            return Err(CommandErrorCode::InvalidPassword.into());
        }
        let broker = &*self.broker;
        let id = &session.user_id;
        // Quem criou a conta conhece a temporária.
        if keys::check_temporary(broker, id, verifier, input.password.clone())? {
            return Err(CommandErrorCode::PasswordReused.into());
        }
        let key = keys::create(broker, id, db.next_key_version(id)?, input.password.clone())?;
        let detail = json!({"keyVersion": key.version});
        let event = self.event(Some(id), action::PASSWORD_SET, Some(id), detail)?;
        db.add_key(id, &key, &event)?;

        // A conta já está pronta. Se a chave não abrir agora, a sessão fica bloqueada.
        let access = Access::key(id, key.version, &key.public_key, false);
        let now = self.clock.now();
        lock(&self.view).session = Some(Session {
            access,
            locked: true,
            ..session.clone()
        });
        if !keys::unlock(broker, id, &key, input.password)? {
            return Err(CommandErrorCode::InternalError.into());
        }
        if let Some(session) = &mut lock(&self.view).session {
            session.locked = false;
            session.last_activity = now;
            session.authenticated_at = now;
        }
        Ok(())
    }

    fn users(&self, work: &mut Work) -> Result<Vec<UserSummary>, CommandError> {
        let is_admin = self.session()?.role == Role::Admin;
        let users = self.db(&mut work.db)?.users()?.into_iter();
        Ok(users
            .filter(|user| is_admin || user.enabled)
            .map(|user| UserSummary {
                key: user.key.as_ref().map(|key| KeyStatus {
                    code: key_code(&user.id, key.version, &key.public_key),
                    verified: key.verification.is_some(),
                }),
                verification: user
                    .key
                    .and_then(|key| key.verification)
                    .map(|(by, at)| KeyVerification { by, at }),
                id: user.id,
                username: user.username,
                display_name: user.display_name,
                role: user.role,
                enabled: user.enabled,
                temporary_password_expires_at: user
                    .temporary_password_expires_at
                    .filter(|_| is_admin),
            })
            .collect())
    }

    fn create_user(
        &self,
        work: &mut Work,
        input: &CreateUserInput,
    ) -> Result<PasswordIssued, CommandError> {
        let db = self.db(&mut work.db)?;
        let username = Username::parse(&input.username).ok_or(CommandErrorCode::InvalidUsername)?;
        let display_name =
            DisplayName::parse(&input.display_name).ok_or(CommandErrorCode::InvalidDisplayName)?;
        let admin = self.session()?.user_id;
        let id = Uuid::now_v7().to_string();
        let issued = self.issue(&id)?;
        let detail = json!({"role": input.role.as_str()});
        let event = self.event(Some(&admin), action::USER_CREATED, Some(&id), detail)?;
        db.create_user(
            &NewUser {
                id: &id,
                username: &username,
                display_name: &display_name,
                role: input.role,
                password: issued.stored(),
                issued_by: &admin,
            },
            &event,
        )?;
        work.deadlines.insert(id, issued.deadline);
        Ok(PasswordIssued {
            temporary_password: issued.password,
        })
    }

    /// Repõe a conta de quem perdeu a palavra-passe (ADR-021). Não há sessão dessa pessoa para
    /// acabar: só há uma de cada vez, e é a de quem repõe.
    fn reset_user(
        &self,
        work: &mut Work,
        input: &UserInput,
    ) -> Result<PasswordIssued, CommandError> {
        let id = input.user_id.as_str();
        let admin = self.other_user(id)?;
        let db = self.db(&mut work.db)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == id && user.enabled);
        let key = user.ok_or(CommandErrorCode::AccountChanged)?.key.as_ref();
        let detail = json!({"revokedKeyVersion": key.map(|key| key.version)});
        let issued = self.issue(id)?;
        let event = self.event(Some(&admin), action::USER_RESET, Some(id), detail)?;
        db.reset_user(id, &issued.stored(), &admin, &event)?;
        work.deadlines.insert(id.to_owned(), issued.deadline);
        Ok(PasswordIssued {
            temporary_password: issued.password,
        })
    }

    /// Palavra-passe temporária nova, ainda por guardar.
    fn issue(&self, user_id: &str) -> Result<Issued, CommandError> {
        let issued = keys::issue_temporary(&*self.broker, user_id)?;
        let now = self.clock.now();
        let lifetime = millis(TEMPORARY_PASSWORD);
        Ok(Issued {
            password: issued.password,
            verifier: issued.verifier,
            expires_at: now.unix_ms().saturating_add(lifetime),
            deadline: millis(now.monotonic).saturating_add(lifetime),
        })
    }

    /// Quem administra não se tira a si próprio: há sempre um administrador que consegue entrar.
    fn other_user(&self, user_id: &str) -> Result<String, CommandError> {
        let admin = self.session()?.user_id;
        if admin == user_id {
            return Err(CommandErrorCode::OwnAccount.into());
        }
        Ok(admin)
    }

    fn set_user_role(&self, work: &mut Work, input: &SetUserRoleInput) -> Result<(), CommandError> {
        let admin = self.other_user(&input.user_id)?;
        let db = self.db(&mut work.db)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == input.user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let from = user.role;
        if from == input.role {
            return Ok(());
        }
        // Senão, um administrador promovia-se através de outra conta sua e gerava a chave de
        // recuperação (KEY-004). Retirar a verificação não serve: permitia tirá-la a toda a gente,
        // e sem ninguém verificado aplica-se a exceção do ADR-023.
        let verified = user
            .key
            .as_ref()
            .is_some_and(|key| key.verification.is_some());
        if from == Role::Admin && verified {
            return Err(CommandErrorCode::VerifiedAdministrator.into());
        }
        // AUTH-003: senão, ninguém podia incluir membros nem fechar o caso. Só conta quem o consegue
        // abrir: um responsável com a conta reposta depende de outro membro.
        if from == Role::LabManager && !db.cases_without_other_manager(&user.id)?.is_empty() {
            return Err(CommandErrorCode::LastManager.into());
        }
        // KEY-003: um administrador ficava com a chave dos casos de que é membro.
        if input.role == Role::Admin && !db.cases_of(&user.id)?.is_empty() {
            return Err(CommandErrorCode::MemberOfCases.into());
        }
        let detail = json!({"from": from.as_str(), "to": input.role.as_str()});
        let target = Some(input.user_id.as_str());
        let event = self.event(Some(&admin), action::USER_ROLE_CHANGED, target, detail)?;
        Ok(db.set_role(&input.user_id, input.role, &event)?)
    }

    fn disable_user(
        &self,
        work: &mut Work,
        input: &UserInput,
    ) -> Result<UserDisabled, CommandError> {
        let admin = self.other_user(&input.user_id)?;
        let db = self.db(&mut work.db)?;
        let id = input.user_id.as_str();
        let users = db.users()?;
        let is_manager = users
            .iter()
            .any(|user| user.id == id && user.role == Role::LabManager);
        let cases_without_manager = if is_manager {
            db.cases_without_other_manager(id)?
        } else {
            Vec::new()
        };
        let detail = json!({"casesWithoutManager": cases_without_manager});
        let event = self.event(Some(&admin), action::USER_DISABLED, Some(id), detail)?;
        db.disable_user(id, &event)?;
        Ok(UserDisabled {
            cases_without_manager,
        })
    }

    /// Verifica a chave do dono da sessão, que está presente. Quem verifica prova quem é aqui
    /// mesmo, com a sua palavra-passe, e a sessão continua a ser do dono (ADR-021).
    fn verify_user_key(
        &self,
        work: &mut Work,
        input: VerifyUserKeyInput,
    ) -> Result<(), CommandError> {
        let owner = self.session()?;
        let (version, status) = owner.key().ok_or(CommandErrorCode::PasswordRequired)?;
        if status.verified {
            return Err(CommandErrorCode::KeyAlreadyVerified.into());
        }
        if !may_be_password(input.password.expose()) {
            return Err(CommandErrorCode::InvalidCredentials.into());
        }
        let purpose = Purpose::KeyVerification(&owner.user_id, version);
        // Só quem já tem chave: uma palavra-passe temporária é conhecida de quem a emitiu.
        let account = self.account(work, &input.username)?;
        let Some(Account {
            id,
            credential: Credential::Key { key, .. },
            ..
        }) = account
        else {
            self.count_unknown(work, &input.username, purpose)?;
            return Err(CommandErrorCode::InvalidCredentials.into());
        };
        let db = self.db(&mut work.db)?;
        self.authenticate(db, &id, purpose, || {
            keys::check(&*self.broker, &id, &key, input.password)
        })?;
        let detail = json!({"keyVersion": version, "code": status.code});
        let event = self.event(
            Some(&id),
            action::KEY_VERIFIED,
            Some(&owner.user_id),
            detail,
        )?;
        if let Err(error) = db.verify_key(&owner.user_id, version, &id, &event) {
            if error != StorageError::Conflict {
                return Err(error.into());
            }
            // A base recusou esta pessoa. A palavra-passe estava certa: sabe-se quem tentou.
            db.append(&[AuditEvent {
                action: action::KEY_VERIFICATION_REFUSED,
                ..event
            }])?;
            return Err(CommandErrorCode::VerifierNotAllowed.into());
        }
        if let Some(Session {
            access: Access::Key { status, .. },
            ..
        }) = &mut lock(&self.view).session
        {
            status.verified = true;
        }
        Ok(())
    }

    fn recovery_key(&self, work: &mut Work) -> Result<Option<RecoveryKeyStatus>, CommandError> {
        let key = self.db(&mut work.db)?.recovery_key()?;
        Ok(key.map(|key| RecoveryKeyStatus {
            created_by: key.created_by,
            created_at: key.created_at,
            tested_at: key.tested_at,
        }))
    }

    /// Dono da sessão, se tiver a chave verificada.
    fn verified_user(&self) -> Result<String, CommandError> {
        let session = self.session()?;
        match session.key() {
            Some((_, status)) if status.verified => Ok(session.user_id),
            _ => Err(CommandErrorCode::KeyNotVerified.into()),
        }
    }

    /// Gera a chave de recuperação, que abre todos os casos (ADR-015). Uma que nunca foi testada é
    /// substituída: o código pode ter-se perdido.
    fn create_recovery_key(&self, work: &mut Work) -> Result<RecoveryKeyCreated, CommandError> {
        let user = self.verified_user()?;
        self.require_recent_authentication()?;
        let db = self.db(&mut work.db)?;
        let previous = db.recovery_key()?;
        if previous.as_ref().is_some_and(|key| key.tested_at.is_some()) {
            return Err(CommandErrorCode::RecoveryKeyChanged.into());
        }
        let key = keys::create_recovery(&*self.broker)?;
        let id = Uuid::now_v7().to_string();
        let mut detail = json!({"recoveryKeyId": id, "publicKey": key.public_key});
        if let Some(previous) = previous {
            detail["replaces"] = json!(previous.id);
        }
        let event = self.event(Some(&user), action::RECOVERY_KEY_CREATED, None, detail)?;
        db.create_recovery_key(&id, &key.public_key, &user, &event)?;
        Ok(RecoveryKeyCreated { code: key.code })
    }

    /// Prova que a cópia guardada funciona. A aplicação e o broker já não têm o código: só o pode
    /// dar quem o guardou.
    fn test_recovery_key(
        &self,
        work: &mut Work,
        input: TestRecoveryKeyInput,
    ) -> Result<(), CommandError> {
        let user = self.verified_user()?;
        let db = self.db(&mut work.db)?;
        let key = db.recovery_key()?.filter(|key| key.tested_at.is_none());
        let key = key.ok_or(CommandErrorCode::RecoveryKeyChanged)?;
        let right = may_be_password(input.code.expose())
            && keys::check_recovery(&*self.broker, key.public_key, input.code)?;
        let action = if right {
            action::RECOVERY_KEY_TESTED
        } else {
            action::RECOVERY_KEY_TEST_FAILED
        };
        let event = self.event(Some(&user), action, None, json!({"recoveryKeyId": key.id}))?;
        if right {
            return Ok(db.mark_recovery_key_tested(&key.id, &event)?);
        }
        db.append(&[event])?;
        Err(CommandErrorCode::RecoveryCodeWrong.into())
    }

    /// Confirma a palavra-passe, respeitando e contando as falhas da conta. Só uma palavra-passe
    /// errada conta como falha; um problema do broker não.
    fn authenticate(
        &self,
        db: &mut AppDb,
        user_id: &str,
        purpose: Purpose<'_>,
        accepts: impl FnOnce() -> Result<bool, RequestError>,
    ) -> Result<(), CommandError> {
        let now = self.clock.now().unix_ms();
        let stored = db.throttle(user_id)?;
        let throttle = stored.at(now);
        if throttle != stored {
            db.set_throttle(user_id, throttle, &[])?;
        }
        refuse_throttled(throttle, now)?;
        if accepts()? {
            return Ok(());
        }
        let throttle = throttle.after_failure(self.clock.now().unix_ms());
        let event = self.failure(purpose, Some(user_id), None)?;
        db.set_throttle(user_id, throttle, &[event])?;
        Err(CommandErrorCode::InvalidCredentials.into())
    }

    /// Regista uma palavra-passe certa. Sem registo não há sessão, nem chaves abertas.
    fn accept(
        &self,
        db: &mut AppDb,
        user_id: &str,
        events: &[AuditEvent],
    ) -> Result<(), CommandError> {
        let recorded = db.set_throttle(user_id, Throttle::default(), events);
        if recorded.is_err() {
            self.mark_locked();
            keys::discard(&*self.broker);
        }
        Ok(recorded?)
    }

    /// Evento de uma palavra-passe recusada. `account` é a conta em que se tentou entrar, e
    /// `reason` diz porque não podia ser usada. Sem `actor`: quem falhou não está identificado.
    fn failure(
        &self,
        purpose: Purpose<'_>,
        account: Option<&str>,
        reason: Option<&str>,
    ) -> Result<AuditEvent, CommandError> {
        let mut detail = json!({});
        if let Some(reason) = reason {
            detail["reason"] = json!(reason);
        }
        let (action, target) = match purpose {
            Purpose::Login => (action::LOGIN_FAILED, account),
            Purpose::Reauthentication => (action::REAUTHENTICATION_FAILED, account),
            Purpose::KeyVerification(owner, version) => {
                detail["keyVersion"] = json!(version);
                detail["verifier"] = json!(account);
                (action::KEY_VERIFICATION_FAILED, Some(owner))
            }
        };
        self.event(None, action, target, detail)
    }

    /// Conta a falha de um nome em que ninguém pode entrar, no tempo que demora uma palavra-passe errada.
    fn count_unknown(
        &self,
        work: &mut Work,
        username: &str,
        purpose: Purpose<'_>,
    ) -> Result<(), CommandError> {
        let name = work.hasher.hash_one(username.trim().to_ascii_lowercase());
        let now = self.clock.now().unix_ms();
        let known = work.unknown.get(&name).copied().unwrap_or_default();
        let throttle = known.at(now);
        work.unknown.insert(name, throttle);
        refuse_throttled(throttle, now)?;

        let db = self.db(&mut work.db)?;
        // Uma palavra-passe impossível contra uma conta verdadeira: o broker faz o mesmo trabalho.
        if let Some(Account {
            id,
            credential: Credential::Key { key, .. },
            ..
        }) = db.any_account()?
        {
            let password = Secret::from(String::from(Id::random()));
            keys::unlock(&*self.broker, &id, &key, password)?;
        }
        // No ecrã a resposta é a mesma. Na auditoria não: uma palavra-passe temporária que já não
        // serve é o sinal de que outra pessoa a usou primeiro (ADR-021).
        let users = db.users()?;
        let written = Username::parse(username);
        let user = users
            .iter()
            .find(|user| Some(user.username.as_str()) == written.as_ref().map(Username::as_str));
        let reason = match user {
            // Nunca o nome escrito.
            None => "UNKNOWN_ACCOUNT",
            Some(user) if !user.enabled => "ACCOUNT_DISABLED",
            Some(_) => "NO_USABLE_PASSWORD",
        };
        let account = user.map(|user| user.id.as_str());
        db.append(&[self.failure(purpose, account, Some(reason))?])?;

        if work.unknown.len() > UNKNOWN_NAMES {
            work.unknown.clear();
        }
        let throttle = throttle.after_failure(self.clock.now().unix_ms());
        work.unknown.insert(name, throttle);
        Ok(())
    }

    fn logout(&self, work: &mut Work) -> Result<(), CommandError> {
        let ended = self.end_session(work, "MANUAL");
        keys::discard(&*self.broker);
        ended
    }

    /// Acaba a sessão, se houver, e só depois regista: uma falha da base não a pode manter.
    fn end_session(&self, work: &mut Work, reason: &str) -> Result<(), CommandError> {
        let Some(session) = lock(&self.view).session.take() else {
            return Ok(());
        };
        let user = session.user_id.as_str();
        // Com a sessão bloqueada, ninguém provou ser o seu dono.
        let actor = (reason == "MANUAL" && !session.locked).then_some(user);
        let detail = json!({"reason": reason, "locked": session.locked});
        let event = self.event(actor, action::LOGOUT, Some(user), detail)?;
        Ok(self.db(&mut work.db)?.append(&[event])?)
    }

    /// Bloqueia a sessão, se estiver ativa. Bloqueia primeiro e regista depois: uma falha da base
    /// não pode deixar a sessão aberta.
    fn lock_session(&self, work: &mut Work, reason: &str) -> Result<(), CommandError> {
        let Some(user) = self.mark_locked() else {
            return Ok(());
        };
        keys::discard(&*self.broker);
        let actor = (reason == "MANUAL").then_some(user.as_str());
        let detail = json!({"reason": reason});
        let event = self.event(actor, action::SESSION_LOCKED, Some(&user), detail)?;
        Ok(self.db(&mut work.db)?.append(&[event])?)
    }

    fn audit_broker_lost(
        &self,
        work: &mut Work,
        locked: Option<&str>,
        detail: &str,
    ) -> Result<(), CommandError> {
        let detail = json!({"detail": detail});
        let mut events = vec![self.event(None, action::BROKER_LOST, None, detail)?];
        if locked.is_some() {
            let reason = json!({"reason": "BROKER_LOST"});
            events.push(self.event(None, action::SESSION_LOCKED, locked, reason)?);
        }
        Ok(self.db(&mut work.db)?.append(&events)?)
    }

    /// Devolve o utilizador se a sessão estava ativa.
    fn mark_locked(&self) -> Option<String> {
        let mut view = lock(&self.view);
        // Com uma palavra-passe temporária não há chaves abertas, nem forma de desbloquear.
        let session = view
            .session
            .as_mut()
            .filter(|session| !session.locked && !session.password_required())?;
        session.locked = true;
        Some(session.user_id.clone())
    }

    fn is_idle(&self) -> bool {
        lock(&self.view).session.as_ref().is_some_and(|session| {
            !session.locked && self.clock.now().since(session.last_activity) >= INACTIVITY
        })
    }

    fn lock_if_idle(&self, work: &mut Work) {
        if !self.is_idle() {
            return;
        }
        let done = if self.session_state() == SessionState::PasswordRequired {
            self.end_session(work, "INACTIVITY")
        } else {
            self.lock_session(work, "INACTIVITY")
        };
        if let Err(error) = done {
            report("lock not audited", &error);
        }
    }

    /// Evento com a hora atual. Sem `actor` se foi o sistema ou alguém por identificar.
    fn event(
        &self,
        actor: Option<&str>,
        action: &'static str,
        target: Option<&str>,
        payload: Value,
    ) -> Result<AuditEvent, CommandError> {
        let occurred_at = self.clock.now().text();
        Ok(AuditEvent {
            actor_id: actor.map(str::to_owned),
            action,
            target_user: target.map(str::to_owned),
            payload,
            occurred_at: occurred_at.ok_or(CommandErrorCode::InternalError)?,
        })
    }
}

/// Reserva a pasta para este processo. O SO liberta o trinco quando o processo acaba, seja como for.
fn claim(folder: &Path) -> Result<File, fs::TryLockError> {
    fs::create_dir_all(folder).map_err(fs::TryLockError::Error)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join("app.lock"))
        .map_err(fs::TryLockError::Error)?;
    file.try_lock()?;
    Ok(file)
}

fn report(what: &str, error: &CommandError) {
    let _ = writeln!(io::stderr(), "forensight: {what}: {:?}", error.code);
}

fn refuse_throttled(throttle: Throttle, now: i64) -> Result<(), CommandError> {
    let remaining = throttle.remaining(now);
    if remaining.is_zero() {
        return Ok(());
    }
    let seconds = remaining.as_millis().div_ceil(1000);
    Err(CommandError {
        code: CommandErrorCode::Throttled,
        retry_after_seconds: u32::try_from(seconds).ok(),
    })
}

#[cfg(test)]
mod tests;
