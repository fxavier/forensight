use std::{sync::mpsc, thread};

use domain_custody::Checkpoint;
use protocol::{
    BeginPackageRequest, BeginPackageResponse, CASE_CREATE_KEY, CASE_GRANT, CASE_OPEN,
    CHECKPOINT_LAST, CHECKPOINT_SIGN, CancelIngestRequest, CaseKeyRecipient, CheckPasswordRequest,
    CheckRecoveryKeyRequest, CommitObjectRequest, CreateCaseKeyRequest, CreateCaseKeyResponse,
    CreateKeyRequest, CreateRecoveryKeyResponse, DEVICE_PART, DEVICE_SCAN, DeviceFailure,
    ErrorCode, GrantCaseRequest, GrantCaseResponse, INGEST_CANCEL, INGEST_PLAN_PART, INGEST_REFUSE,
    INGEST_START, IssuePasswordRequest, IssuePasswordResponse, JOURNAL_PENDING, JOURNAL_RESUME,
    LastCheckpointRequest, LastCheckpointResponse, OBJECT_COMMIT, OBJECT_VERIFY, OpenCaseRequest,
    OpenCaseResponse, PACKAGE_BEGIN, PACKAGE_PART, PACKAGE_WRITE, PARSE_START, PackagePartRequest,
    Payload, PendingObject, PendingObjects, PendingRequest, PlanPartRequest, RECOVERY_CHECK_KEY,
    RECOVERY_CREATE_KEY, RECOVERY_OPEN_CASE, RecoverCaseRequest, RemovePassword, ResumeRequest,
    STORAGE_UNLOCK, ScanPart, ScanPartRequest, ScanRequest, Sha256Hex, SignCheckpointRequest,
    SignCheckpointResponse, SignedPosition, StartIngestRequest, StartParseRequest,
    StartParseResponse, StorageUnlockRequest, StorageUnlockResponse, USER_CHECK_PASSWORD,
    USER_CREATE_KEY, USER_ISSUE_PASSWORD, UserKey, VAULT_CHECK, VAULT_LOCK, VAULT_UNLOCK,
    VaultUnlockRequest, VerifyRequest, WritePackageRequest, from_payload, to_payload,
};
use tempfile::TempDir;
use time::OffsetDateTime;

use super::*;
use crate::command::{
    AddHashListInput, AnchorCheckpointInput, ArtifactKind, ArtifactsInput, BackupFilesInput,
    BookmarkFileInput, BookmarkInput, CaseCreated, CaseInput, CheckpointInput, CompareInput,
    ConversationInput, ConversationsInput, CreateCaseInput, CustodyInput, DocumentInput,
    ExportKind, ExportPackageInput, FilesInput, ImagesInput, ImportInput, ImportItemsInput,
    JobInput, LinksInput, MediaInput, PrepareImportInput, PreviewExportInput, ReadImagesInput,
    RecoverCaseInput, ReopenCaseInput, RestoreCaseMemberInput, RowsInput, SearchInput,
    SetCaseMemberInput, SimilarInput, StartImportInput, StartProcessingInput, UseHashListInput,
    VerifyEvidenceInput,
};

mod analyses;
mod cases;
mod checkpoints;
mod device;
mod documents;
mod exports;
mod files;
mod found;
mod hash_lists;
mod imports;
mod index;
mod licence;
mod likeness;
mod packages;
mod recovery;
mod search;
mod verifications;

const PASSWORD: &str = "uma frase bem comprida";
const DATABASE_KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

type Hook = Box<dyn Fn() + Send>;

/// Uma cópia da chave de um caso, que no broker verdadeiro não fica guardada.
struct FakeCopy {
    wrapped: String,
    case_id: Id,
    recipient: Id,
    database_key: String,
}

/// Broker em memória, com o mesmo contrato do verdadeiro.
#[derive(Default)]
struct FakeBroker {
    down: bool,
    /// Chave da `app.db` no keystore do SO.
    database_key: Option<String>,
    /// Chave pública, utilizador e palavra-passe de cada par criado.
    users: Vec<(String, Id, Secret)>,
    /// Verificador, utilizador e palavra-passe temporária.
    temporary: Vec<(String, Id, Secret)>,
    /// Chave pública e código de cada chave de recuperação. O broker verdadeiro não os guarda.
    recovery: Vec<(String, Secret)>,
    cases: Vec<FakeCopy>,
    /// Responde com uma cópia a menos do que as pedidas.
    loses_a_copy: bool,
    vault_open: Option<Id>,
    /// Partes do plano, e a sessão a que pertencem.
    plan: (Option<Id>, String),
    ingests: Vec<(StartIngestRequest, String)>,
    cancelled: Vec<Id>,
    refused: Vec<Id>,
    committed: Vec<Id>,
    /// O journal do cofre.
    pending: Vec<PendingObject>,
    resumed: Vec<ResumeRequest>,
    /// Verificações pedidas, e a lista de cada uma.
    verifies: Vec<(VerifyRequest, String)>,
    parses: Vec<StartParseRequest>,
    /// O que já assinou, por ordem.
    signed: Vec<SignCheckpointRequest>,
    /// Pacotes começados: o pedido, o que veio nas partes e a lista dos objetos.
    packages: Vec<(BeginPackageRequest, String, Option<String>)>,
    /// O que o broker vê do telefone ligado. Sem nada, não há telefone.
    phone: Option<String>,
    /// As palavras-passe que se pediu para tirar de um iPhone.
    removals: Vec<RemovePassword>,
    /// Falha de todos os pedidos deste tipo.
    failure: Option<(&'static str, RequestError)>,
    /// Corre durante cada pedido, com o broker ocupado.
    during: Option<Hook>,
    requests: Vec<String>,
    replaced: u32,
}

impl FakeBroker {
    /// Se é mesmo a chave pública desta versão desta pessoa.
    fn has_key(&self, recipient: &CaseKeyRecipient) -> bool {
        let mut own = self.users.iter().filter(|(_, id, _)| *id == recipient.id);
        own.nth(recipient.key_version as usize - 1)
            .is_some_and(|(key, ..)| *key == recipient.public_key)
    }
}

type Shared = Arc<Mutex<FakeBroker>>;

impl Channel for Mutex<FakeBroker> {
    fn state(&self) -> BrokerState {
        if lock(self).down {
            BrokerState::Starting
        } else {
            BrokerState::Active
        }
    }

    fn request(&self, message_type: &str, payload: Payload) -> Result<Payload, RequestError> {
        let mut fake = lock(self);
        if fake.down {
            return Err(RequestError::Unavailable);
        }
        fake.requests.push(message_type.to_owned());
        if let Some(during) = &fake.during {
            during();
        }
        match fake.failure {
            Some((kind, error)) if kind == message_type => return Err(error),
            _ => {}
        }
        let refused = |code| Err(RequestError::Refused(code));
        match message_type {
            STORAGE_UNLOCK => {
                let request: StorageUnlockRequest = from_payload(payload).unwrap();
                if request.create_if_missing && fake.database_key.is_none() {
                    fake.database_key = Some(DATABASE_KEY.to_owned());
                }
                let Some(key) = fake.database_key.clone() else {
                    return refused(ErrorCode::KeyUnavailable);
                };
                let database_key = Secret::from(key);
                Ok(to_payload(&StorageUnlockResponse { database_key }).unwrap())
            }
            USER_CREATE_KEY => {
                let request: CreateKeyRequest = from_payload(payload).unwrap();
                let public_key = String::from(Id::random());
                fake.users
                    .push((public_key.clone(), request.user_id, request.password));
                Ok(to_payload(&UserKey {
                    public_key,
                    wrapped_private_key: "00".to_owned(),
                    kdf_params: "{}".to_owned(),
                })
                .unwrap())
            }
            VAULT_UNLOCK | VAULT_CHECK => {
                let request: VaultUnlockRequest = from_payload(payload).unwrap();
                let opened = (request.key.public_key, request.user_id, request.password);
                if !fake.users.contains(&opened) {
                    return refused(ErrorCode::NotAuthenticated);
                }
                if message_type == VAULT_UNLOCK {
                    fake.vault_open = Some(request.user_id);
                }
                Ok(Payload::new())
            }
            USER_ISSUE_PASSWORD => {
                let request: IssuePasswordRequest = from_payload(payload).unwrap();
                let password = Secret::from(format!("temporária {}", String::from(Id::random())));
                let verifier = String::from(Id::random());
                fake.temporary
                    .push((verifier.clone(), request.user_id, password.clone()));
                Ok(to_payload(&IssuePasswordResponse { password, verifier }).unwrap())
            }
            USER_CHECK_PASSWORD => {
                let request: CheckPasswordRequest = from_payload(payload).unwrap();
                let checked = (request.verifier, request.user_id, request.password);
                if fake.temporary.contains(&checked) {
                    Ok(Payload::new())
                } else {
                    refused(ErrorCode::NotAuthenticated)
                }
            }
            RECOVERY_CREATE_KEY => {
                assert!(payload.is_empty());
                let public_key = String::from(Id::random());
                let code = Secret::from(format!("código {}", String::from(Id::random())));
                fake.recovery.push((public_key.clone(), code.clone()));
                Ok(to_payload(&CreateRecoveryKeyResponse { public_key, code }).unwrap())
            }
            RECOVERY_CHECK_KEY => {
                let request: CheckRecoveryKeyRequest = from_payload(payload).unwrap();
                if fake.recovery.contains(&(request.public_key, request.code)) {
                    Ok(Payload::new())
                } else {
                    refused(ErrorCode::NotAuthenticated)
                }
            }
            RECOVERY_OPEN_CASE => {
                let request: RecoverCaseRequest = from_payload(payload).unwrap();
                let recovery = request.recovery_key;
                if !fake.recovery.contains(&(recovery.public_key, request.code)) {
                    return refused(ErrorCode::NotAuthenticated);
                }
                let own = fake.cases.iter().find(|copy| {
                    copy.wrapped == request.wrapped_key
                        && copy.case_id == request.case_id
                        && copy.recipient == recovery.id
                });
                let Some(own) = own else {
                    return refused(ErrorCode::IntegrityCheckFailed);
                };
                let database_key = own.database_key.clone();
                let mut wrapped_keys = Vec::new();
                for recipient in request.recipients {
                    assert!(fake.has_key(&recipient));
                    let wrapped = String::from(Id::random());
                    fake.cases.push(FakeCopy {
                        wrapped: wrapped.clone(),
                        case_id: request.case_id,
                        recipient: recipient.id,
                        database_key: database_key.clone(),
                    });
                    wrapped_keys.push(wrapped);
                }
                Ok(to_payload(&CreateCaseKeyResponse {
                    database_key: database_key.into(),
                    wrapped_keys,
                })
                .unwrap())
            }
            CASE_CREATE_KEY => {
                let request: CreateCaseKeyRequest = from_payload(payload).unwrap();
                let half = || String::from(Id::random()).replace('-', "");
                let database_key = half() + &half();
                let mut wrapped_keys = Vec::new();
                for recipient in request.recipients {
                    // A cópia é para a chave pública da pessoa, e não só para o seu nome.
                    let known = fake.has_key(&recipient);
                    let recovery = fake
                        .recovery
                        .iter()
                        .any(|(key, _)| *key == recipient.public_key);
                    assert!(known || recovery && recipient.key_version == 1);
                    let wrapped = String::from(Id::random());
                    fake.cases.push(FakeCopy {
                        wrapped: wrapped.clone(),
                        case_id: request.case_id,
                        recipient: recipient.id,
                        database_key: database_key.clone(),
                    });
                    wrapped_keys.push(wrapped);
                }
                if fake.loses_a_copy {
                    wrapped_keys.pop();
                }
                Ok(to_payload(&CreateCaseKeyResponse {
                    database_key: database_key.into(),
                    wrapped_keys,
                })
                .unwrap())
            }
            CASE_OPEN => {
                let request: OpenCaseRequest = from_payload(payload).unwrap();
                assert_eq!(request.case_key_version, 1);
                let Some(user) = &fake.vault_open else {
                    return refused(ErrorCode::NotAuthenticated);
                };
                let copy = fake.cases.iter().find(|copy| {
                    copy.wrapped == request.wrapped_key
                        && copy.case_id == request.case_id
                        && copy.recipient == *user
                });
                let Some(copy) = copy else {
                    return refused(ErrorCode::IntegrityCheckFailed);
                };
                let database_key = copy.database_key.clone().into();
                Ok(to_payload(&OpenCaseResponse { database_key }).unwrap())
            }
            CASE_GRANT => {
                let request: GrantCaseRequest = from_payload(payload).unwrap();
                let Some(user) = fake.vault_open else {
                    return refused(ErrorCode::NotAuthenticated);
                };
                let recipient = request.recipient;
                assert!(fake.has_key(&recipient));
                let own = fake.cases.iter().find(|copy| {
                    copy.wrapped == request.wrapped_key
                        && copy.case_id == request.case_id
                        && copy.recipient == user
                });
                let Some(own) = own else {
                    return refused(ErrorCode::IntegrityCheckFailed);
                };
                let wrapped_key = String::from(Id::random());
                let copy = FakeCopy {
                    wrapped: wrapped_key.clone(),
                    case_id: own.case_id,
                    recipient: recipient.id,
                    database_key: own.database_key.clone(),
                };
                fake.cases.push(copy);
                Ok(to_payload(&GrantCaseResponse { wrapped_key }).unwrap())
            }
            INGEST_START => {
                let request: StartIngestRequest = from_payload(payload).unwrap();
                let (session, plan) = std::mem::take(&mut fake.plan);
                assert_eq!(session, Some(request.grant.session_id));
                fake.ingests.push((request, plan));
                Ok(Payload::new())
            }
            INGEST_PLAN_PART => {
                let part: PlanPartRequest = from_payload(payload).unwrap();
                if part.offset == 0 {
                    fake.plan = (Some(part.session_id), String::new());
                }
                assert_eq!(fake.plan.0, Some(part.session_id));
                assert_eq!(fake.plan.1.len(), part.offset);
                fake.plan.1 += &part.text;
                Ok(Payload::new())
            }
            INGEST_REFUSE => {
                let request: CancelIngestRequest = from_payload(payload).unwrap();
                fake.refused.push(request.session_id);
                Ok(Payload::new())
            }
            INGEST_CANCEL => {
                let request: CancelIngestRequest = from_payload(payload).unwrap();
                fake.cancelled.push(request.session_id);
                Ok(Payload::new())
            }
            OBJECT_COMMIT => {
                let request: CommitObjectRequest = from_payload(payload).unwrap();
                fake.pending
                    .retain(|object| !request.object_ids.contains(&object.object_id));
                fake.committed.extend(request.object_ids);
                Ok(Payload::new())
            }
            CHECKPOINT_LAST => {
                let request: LastCheckpointRequest = from_payload(payload).unwrap();
                let last = fake
                    .signed
                    .iter()
                    .rfind(|last| last.case_id == request.case_id);
                let last = last.map(|last| SignedPosition {
                    seq: last.seq,
                    event_hash: last.event_hash.clone(),
                });
                Ok(to_payload(&LastCheckpointResponse { last }).unwrap())
            }
            CHECKPOINT_SIGN => {
                let request: SignCheckpointRequest = from_payload(payload).unwrap();
                let mut signed = fake.signed.iter();
                let last = signed.rfind(|last| last.case_id == request.case_id);
                if last.is_some_and(|last| last.seq >= request.seq && *last != request) {
                    return refused(ErrorCode::CheckpointRegression);
                }
                let case_id = String::from(request.case_id);
                let hash = request.event_hash.as_str();
                let signed = Checkpoint::sign(&[7; 32], &case_id, request.seq, hash);
                fake.signed.push(request);
                Ok(to_payload(&SignCheckpointResponse {
                    public_key: signed.public_key,
                    signature: signed.signature,
                })
                .unwrap())
            }
            JOURNAL_PENDING => {
                let _: PendingRequest = from_payload(payload).unwrap();
                let pending = PendingObjects {
                    more: fake.pending.len() > 3,
                    objects: fake.pending.iter().take(3).cloned().collect(),
                    unreadable: 0,
                };
                Ok(to_payload(&pending).unwrap())
            }
            OBJECT_VERIFY => {
                let request: VerifyRequest = from_payload(payload).unwrap();
                let (id, list) = std::mem::take(&mut fake.plan);
                assert_eq!(id, Some(request.verify_id));
                fake.verifies.push((request, list));
                Ok(Payload::new())
            }
            PARSE_START => {
                fake.parses.push(from_payload(payload).unwrap());
                let started = StartParseResponse {
                    parser_version: env!("CARGO_PKG_VERSION").to_owned(),
                    module_sha256: Sha256Hex::from_digest(&[9; 32]),
                };
                Ok(to_payload(&started).unwrap())
            }
            PACKAGE_BEGIN => {
                let request: BeginPackageRequest = from_payload(payload).unwrap();
                if fs::File::create_new(&request.path).is_err() {
                    return refused(ErrorCode::StorageUnavailable);
                }
                let code = request.sealed.then(|| Secret::from("CODIGO".to_owned()));
                fake.packages.push((request, String::new(), None));
                Ok(to_payload(&BeginPackageResponse { code }).unwrap())
            }
            PACKAGE_PART => {
                let part: PackagePartRequest = from_payload(payload).unwrap();
                let (request, text, _) = fake.packages.last_mut().unwrap();
                assert_eq!(request.package_id, part.package_id);
                *text += &part.text;
                Ok(Payload::new())
            }
            PACKAGE_WRITE => {
                let request: WritePackageRequest = from_payload(payload).unwrap();
                let (id, list) = std::mem::take(&mut fake.plan);
                assert_eq!(id, Some(request.package_id));
                fake.packages.last_mut().unwrap().2 = Some(list);
                Ok(Payload::new())
            }
            JOURNAL_RESUME => {
                fake.resumed.push(from_payload(payload).unwrap());
                Ok(Payload::new())
            }
            VAULT_LOCK => {
                assert!(payload.is_empty());
                fake.vault_open = None;
                Ok(Payload::new())
            }
            DEVICE_SCAN => {
                let request: ScanRequest = from_payload(payload).unwrap();
                fake.removals.extend(request.remove);
                Ok(Payload::new())
            }
            DEVICE_PART => {
                let ScanPartRequest { offset, .. } = from_payload(payload).unwrap();
                let part = match &fake.phone {
                    // Aos bocados. Se acabar numa mudança de linha, ainda falta alguma.
                    Some(text) => ScanPart {
                        text: text[offset..].chars().take(50).collect(),
                        done: text.len() <= offset + 50 && !text.ends_with('\n'),
                        failure: None,
                    },
                    None => ScanPart {
                        text: String::new(),
                        done: true,
                        failure: Some(DeviceFailure::NotFound),
                    },
                };
                Ok(to_payload(&part).unwrap())
            }
            other => panic!("unexpected request {other}"),
        }
    }

    fn replace(&self) {
        let mut fake = lock(self);
        fake.replaced += 1;
        fake.vault_open = None;
    }
}

struct TestClock(Mutex<Moment>);

impl Clock for Arc<TestClock> {
    fn now(&self) -> Moment {
        *lock(&self.0)
    }
}

/// Aplicação com broker e relógio a fingir, e uma pasta verdadeira.
struct App {
    core: Core,
    broker: Shared,
    clock: Arc<TestClock>,
    folder: TempDir,
}

impl App {
    /// Por instalar.
    fn new() -> Self {
        Self::start(tempfile::tempdir().unwrap(), Shared::default())
    }

    fn start(folder: TempDir, broker: Shared) -> Self {
        let now = Moment {
            monotonic: Duration::from_secs(1000),
            wall: OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap(),
        };
        Self::start_at(folder, broker, now)
    }

    fn start_at(folder: TempDir, broker: Shared, now: Moment) -> Self {
        let clock = Arc::new(TestClock(Mutex::new(now)));
        let core = Core::new(
            Arc::clone(&broker) as _,
            Box::new(Arc::clone(&clock)),
            folder.path().join("data"),
            Some(licence::public_key()),
        );
        core.tick();
        Self {
            core,
            broker,
            clock,
            folder,
        }
    }

    /// Com a conta `ana`.
    fn installed() -> Self {
        let app = Self::new();
        app.core.dispatch(bootstrap("ana")).unwrap();
        app
    }

    /// Com `ana` lá dentro.
    fn logged_in() -> Self {
        let app = Self::installed();
        app.core.dispatch(login("ana", PASSWORD)).unwrap();
        app
    }

    /// Fecha e volta a abrir, à mesma hora.
    fn restart(self) -> Self {
        let now = self.clock.now();
        let Self {
            core,
            broker,
            folder,
            ..
        } = self;
        drop(core);
        Self::start_at(folder, broker, now)
    }

    fn advance(&self, time: Duration) {
        let mut now = lock(&self.clock.0);
        now.monotonic += time;
        now.wall += time;
    }

    fn code(&self, command: Command) -> Option<CommandErrorCode> {
        self.core.dispatch(command).err().map(|error| error.code)
    }

    fn storage(&self) -> StorageState {
        self.core.status().storage
    }

    /// Ação e conteúdo de cada evento, com a cadeia confirmada.
    fn audit(&self) -> Vec<(String, Value)> {
        let work = lock(&self.core.work);
        let db = work.db.as_ref().unwrap();
        assert_eq!(db.verify_audit().unwrap(), Ok(()));
        let events = db.audit_events().unwrap().into_iter();
        events
            .map(|event| {
                let action = event.payload["action"].as_str().unwrap().to_owned();
                (action, event.payload)
            })
            .collect()
    }

    fn actions(&self) -> Vec<String> {
        self.audit().into_iter().map(|(action, _)| action).collect()
    }

    fn vault_open(&self) -> bool {
        lock(&self.broker).vault_open.is_some()
    }

    fn session(&self) -> SessionStatus {
        self.core.status().session.unwrap()
    }

    fn users(&self) -> Vec<UserSummary> {
        match self.core.dispatch(Command::ListUsers).unwrap() {
            Reply::Users(users) => users,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn id_of(&self, username: &str) -> String {
        let users = self.users().into_iter();
        let mut found = users.filter(|user| user.username == username);
        found.next().unwrap().id
    }

    /// Cria uma conta, como administrador, e devolve a palavra-passe temporária.
    fn create(&self, username: &str, role: Role) -> String {
        match self.core.dispatch(create_user(username, role)).unwrap() {
            Reply::PasswordIssued(created) => created.temporary_password.expose().to_owned(),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Cria contas que já definiram a palavra-passe, e volta a entrar com `ana`.
    fn with_users(users: &[(&str, Role)]) -> Self {
        let app = Self::logged_in();
        for (username, role) in users {
            let temporary = app.create(username, *role);
            app.enter(username, &temporary);
            app.core.dispatch(set_password(PASSWORD)).unwrap();
            app.enter("ana", PASSWORD);
        }
        app
    }

    /// Com `rui`, responsável de laboratório com a chave verificada, lá dentro.
    fn with_manager() -> Self {
        let app = Self::with_users(&[("rui", Role::LabManager), ("eva", Role::LabManager)]);
        app.enter("rui", PASSWORD);
        app.core.dispatch(verify("eva", PASSWORD)).unwrap();
        app
    }

    fn create_recovery(&self) -> String {
        match self.core.dispatch(Command::CreateRecoveryKey).unwrap() {
            Reply::RecoveryKeyCreated(created) => created.code.expose().to_owned(),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn recovery(&self) -> Option<RecoveryKeyStatus> {
        match self.core.dispatch(Command::GetRecoveryKey).unwrap() {
            Reply::RecoveryKey(key) => key,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Se já há com que cifrar a chave de um caso para a recuperação.
    fn cases_allowed(&self) -> bool {
        let work = lock(&self.core.work);
        work.db
            .as_ref()
            .unwrap()
            .case_recovery_key()
            .unwrap()
            .is_some()
    }

    /// Sai, se houver sessão, e entra com outra conta.
    fn enter(&self, username: &str, password: &str) {
        let _ = self.core.dispatch(Command::Logout);
        self.core.dispatch(login(username, password)).unwrap();
    }
}

fn bootstrap(username: &str) -> Command {
    Command::Bootstrap(BootstrapInput {
        username: username.to_owned(),
        display_name: "Ana Sitoe".to_owned(),
        password: PASSWORD.to_owned().into(),
    })
}

fn login(username: &str, password: &str) -> Command {
    Command::Login(LoginInput {
        username: username.to_owned(),
        password: password.to_owned().into(),
    })
}

fn reauthenticate(password: &str) -> Command {
    Command::Reauthenticate(ReauthenticateInput {
        password: password.to_owned().into(),
    })
}

fn set_password(password: &str) -> Command {
    Command::SetPassword(SetPasswordInput {
        password: password.to_owned().into(),
    })
}

fn create_user(username: &str, role: Role) -> Command {
    Command::CreateUser(CreateUserInput {
        username: username.to_owned(),
        display_name: "Rui Tembe".to_owned(),
        role,
    })
}

fn set_role(user_id: &str, role: Role) -> Command {
    Command::SetUserRole(SetUserRoleInput {
        user_id: user_id.to_owned(),
        role,
    })
}

fn disable(user_id: &str) -> Command {
    Command::DisableUser(UserInput {
        user_id: user_id.to_owned(),
    })
}

fn reset(user_id: &str) -> Command {
    Command::ResetUser(UserInput {
        user_id: user_id.to_owned(),
    })
}

fn test_recovery(code: &str) -> Command {
    Command::TestRecoveryKey(TestRecoveryKeyInput {
        code: code.to_owned().into(),
    })
}

fn verify(username: &str, password: &str) -> Command {
    Command::VerifyUserKey(VerifyUserKeyInput {
        username: username.to_owned(),
        password: password.to_owned().into(),
    })
}

fn create_case() -> Command {
    Command::CreateCase(CreateCaseInput {
        reference: String::new(),
        title: String::new(),
        classification: String::new(),
        process_number: String::new(),
        second_member_id: String::new(),
    })
}

fn set_member(case_id: &str, user_id: &str, member: bool) -> Command {
    Command::SetCaseMember(SetCaseMemberInput {
        case_id: case_id.to_owned(),
        user_id: user_id.to_owned(),
        member,
    })
}

fn restore(case_id: &str, user_id: &str) -> Command {
    Command::RestoreCaseMember(RestoreCaseMemberInput {
        case_id: case_id.to_owned(),
        user_id: user_id.to_owned(),
    })
}

fn reopen(case_id: &str, reason: &str) -> Command {
    Command::ReopenCase(ReopenCaseInput {
        case_id: case_id.to_owned(),
        reason: reason.to_owned(),
    })
}

fn void(case_id: &str, session_id: &str, reason: &str) -> Command {
    Command::VoidImport(VoidImportInput {
        case_id: case_id.to_owned(),
        session_id: session_id.to_owned(),
        reason: reason.to_owned(),
    })
}

fn restore_import(case_id: &str, session_id: &str) -> Command {
    Command::RestoreVoidedImport(ImportInput {
        case_id: case_id.to_owned(),
        session_id: session_id.to_owned(),
    })
}

fn custody(case_id: &str, before: Option<i64>) -> CustodyInput {
    CustodyInput {
        case_id: case_id.to_owned(),
        before,
    }
}

fn case(case_id: &str) -> CaseInput {
    CaseInput {
        case_id: case_id.to_owned(),
    }
}

/// Todos os comandos, um a seguir ao outro. Um comando novo não compila sem entrar aqui.
fn every_command() -> Vec<Command> {
    let after = |command: &Command| match command {
        Command::GetAppStatus => Some(bootstrap("rui")),
        Command::Bootstrap(_) => Some(login("ana", PASSWORD)),
        Command::Login(_) => Some(Command::Logout),
        Command::Logout => Some(Command::Lock),
        Command::Lock => Some(reauthenticate(PASSWORD)),
        Command::Reauthenticate(_) => Some(set_password(PASSWORD)),
        Command::SetPassword(_) => Some(Command::ListUsers),
        Command::ListUsers => Some(create_user("eva", Role::Operator)),
        Command::CreateUser(_) => Some(set_role("x", Role::Reviewer)),
        Command::SetUserRole(_) => Some(disable("x")),
        Command::DisableUser(_) => Some(verify("rui", PASSWORD)),
        Command::VerifyUserKey(_) => Some(Command::GetRecoveryKey),
        Command::GetRecoveryKey => Some(Command::CreateRecoveryKey),
        Command::CreateRecoveryKey => Some(test_recovery("x")),
        Command::TestRecoveryKey(_) => Some(Command::ListCases),
        Command::ListCases => Some(create_case()),
        Command::CreateCase(_) => Some(Command::GetCase(case("x"))),
        Command::GetCase(_) => Some(Command::ListCustody(custody("x", None))),
        Command::ListCustody(_) => Some(set_member("x", "x", true)),
        Command::SetCaseMember(_) => Some(Command::CloseCase(case("x"))),
        Command::CloseCase(_) => Some(reopen("x", "x")),
        Command::ReopenCase(_) => Some(Command::ArchiveCase(case("x"))),
        Command::ArchiveCase(_) => Some(reset("x")),
        Command::ResetUser(_) => Some(restore("x", "x")),
        Command::RestoreCaseMember(_) => Some(Command::SelectImportSource("x".into())),
        Command::SelectImportSource(_) => Some(Command::SelectDevice),
        Command::SelectDevice => Some(Command::PrepareImport(PrepareImportInput {
            case_id: "x".to_owned(),
            selection_id: "x".to_owned(),
            source_description: "x".to_owned(),
            purpose: String::new(),
            authorization_reference: String::new(),
            areas: Vec::new(),
            temporary_password: false,
        })),
        Command::PrepareImport(_) => Some(Command::StartImport(StartImportInput {
            case_id: "x".to_owned(),
            plan_hash: "x".to_owned(),
        })),
        Command::StartImport(_) => Some(Command::ListEvidence(case("x"))),
        Command::ListEvidence(_) => Some(Command::ListImportItems(ImportItemsInput {
            case_id: "x".to_owned(),
            session_id: "x".to_owned(),
            offset: 0,
        })),
        Command::ListImportItems(_) => Some(Command::ListFiles(FilesInput {
            case_id: "x".to_owned(),
            ..FilesInput::default()
        })),
        Command::ListFiles(_) => Some(Command::ListHashLists(case("x"))),
        Command::ListHashLists(_) => Some(Command::AddHashList(
            AddHashListInput {
                case_id: "x".to_owned(),
                name: "x".to_owned(),
                version: String::new(),
                origin: "x".to_owned(),
            },
            "x".into(),
        )),
        Command::AddHashList(..) => Some(Command::UseHashList(UseHashListInput {
            case_id: "x".to_owned(),
            list_id: "x".to_owned(),
            used: false,
        })),
        Command::UseHashList(_) => Some(Command::CancelImport(case("x"))),
        Command::CancelImport(_) => Some(Command::RemoveBackupPassword(ImportInput {
            case_id: "x".to_owned(),
            session_id: "x".to_owned(),
        })),
        Command::RemoveBackupPassword(_) => Some(Command::VerifyEvidence(VerifyEvidenceInput {
            case_id: "x".to_owned(),
            object_id: None,
        })),
        Command::VerifyEvidence(_) => Some(Command::CancelVerification(case("x"))),
        Command::CancelVerification(_) => Some(Command::StartProcessing(StartProcessingInput {
            case_id: "x".to_owned(),
            object_id: "x".to_owned(),
            password: None,
            key_object_id: None,
        })),
        Command::StartProcessing(_) => Some(Command::AnalyseAnswers(case("x"))),
        Command::AnalyseAnswers(_) => Some(Command::ReadImages(ReadImagesInput {
            case_id: "x".to_owned(),
            session_id: "x".to_owned(),
        })),
        Command::ReadImages(_) => Some(Command::IdentifyFiles(ImportInput {
            case_id: "x".to_owned(),
            session_id: "x".to_owned(),
        })),
        Command::IdentifyFiles(_) => Some(Command::ReadDocuments(ImportInput {
            case_id: "x".to_owned(),
            session_id: "x".to_owned(),
        })),
        Command::ReadDocuments(_) => Some(Command::CompareImages(case("x"))),
        Command::CompareImages(_) => Some(Command::CancelJob(case("x"))),
        Command::CancelJob(_) => Some(Command::ListJobs(case("x"))),
        Command::ListJobs(_) => Some(Command::GetJob(JobInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
        })),
        Command::GetJob(_) => Some(Command::ListJobRows(RowsInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            table: None,
            lost: false,
            after: 0,
        })),
        Command::ListJobRows(_) => Some(Command::ListArtifacts(ArtifactsInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            kind: ArtifactKind::Message,
            lost: false,
            skip: 0,
        })),
        Command::ListArtifacts(_) => Some(Command::CompareArtifacts(CompareInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            other_job_id: "x".to_owned(),
            kind: ArtifactKind::Message,
            skip: 0,
        })),
        Command::CompareArtifacts(_) => Some(Command::ListConversations(ConversationsInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            skip: 0,
        })),
        Command::ListConversations(_) => Some(Command::SearchArtifacts(SearchInput {
            case_id: "x".to_owned(),
            text: String::new(),
            person: String::new(),
            from_ms: None,
            until_ms: None,
            application: None,
            session_id: None,
            kind: None,
            lost: false,
            marked: false,
            include: Vec::new(),
            skip: 0,
        })),
        Command::SearchArtifacts(_) => Some(Command::ListLinks(LinksInput {
            case_id: "x".to_owned(),
            session_id: None,
            application: None,
            from_ms: None,
            until_ms: None,
            link: None,
            skip: 0,
        })),
        Command::ListLinks(_) => Some(Command::Bookmark(BookmarkInput {
            case_id: "x".to_owned(),
            artifact_id: 1,
            marked: true,
            note: String::new(),
        })),
        Command::Bookmark(_) => Some(Command::BookmarkFile(BookmarkFileInput {
            case_id: "x".to_owned(),
            object_id: "x".to_owned(),
            marked: true,
            note: String::new(),
        })),
        Command::BookmarkFile(_) => Some(Command::GetConversation(ConversationInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            key: None,
            lost: false,
            skip: 0,
        })),
        Command::GetConversation(_) => Some(Command::ListBackupFiles(BackupFilesInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            search: String::new(),
            lost: false,
            skip: 0,
        })),
        Command::ListBackupFiles(_) => Some(Command::ListImages(ImagesInput {
            case_id: "x".to_owned(),
            job_id: "x".to_owned(),
            skip: 0,
        })),
        Command::ListImages(_) => Some(Command::GetDocument(DocumentInput {
            case_id: "x".to_owned(),
            object_id: "x".to_owned(),
            after: 0,
        })),
        Command::GetDocument(_) => Some(Command::ListSimilarImages(SimilarInput {
            case_id: "x".to_owned(),
            object_id: "x".to_owned(),
            skip: 0,
        })),
        Command::ListSimilarImages(_) => Some(Command::PreviewMedia(MediaInput {
            case_id: "x".to_owned(),
            object_id: "x".to_owned(),
        })),
        Command::PreviewMedia(_) => Some(Command::OpenMedia(MediaInput {
            case_id: "x".to_owned(),
            object_id: "x".to_owned(),
        })),
        Command::OpenMedia(input) => Some(Command::ReadMedia(
            MediaInput {
                case_id: input.case_id.clone(),
                object_id: input.object_id.clone(),
            },
            0,
        )),
        Command::ReadMedia(..) => Some(Command::CreateCheckpoint(case("x"))),
        Command::CreateCheckpoint(_) => Some(Command::AnchorCheckpoint(AnchorCheckpointInput {
            case_id: "x".to_owned(),
            checkpoint_id: "x".to_owned(),
            location: "x".to_owned(),
        })),
        Command::AnchorCheckpoint(_) => Some(Command::SaveCheckpoint(
            CheckpointInput {
                case_id: "x".to_owned(),
                checkpoint_id: "x".to_owned(),
            },
            "x".into(),
        )),
        Command::SaveCheckpoint(..) => Some(Command::VerifyCustody(case("x"), "x".into())),
        Command::VerifyCustody(..) => Some(void("x", "x", "x")),
        Command::VoidImport(_) => Some(restore_import("x", "x")),
        Command::RestoreVoidedImport(_) => Some(Command::ListRecoverableCases),
        Command::ListRecoverableCases => Some(Command::RecoverCaseAccess(RecoverCaseInput {
            case_id: "x".to_owned(),
            code: "x".to_owned().into(),
            second_member_id: "x".to_owned(),
        })),
        Command::RecoverCaseAccess(_) => Some(Command::PreviewExport(PreviewExportInput {
            case_id: "x".to_owned(),
            kind: ExportKind::Report,
            session_ids: Vec::new(),
        })),
        Command::PreviewExport(_) => Some(Command::ExportPackage(
            ExportPackageInput {
                case_id: "x".to_owned(),
                kind: ExportKind::Report,
                session_ids: Vec::new(),
                custody_seq: 1,
                marks: 0,
                clear: false,
            },
            "x".into(),
        )),
        Command::ExportPackage(..) => Some(Command::CancelExport(case("x"))),
        Command::CancelExport(_) => Some(Command::InstallLicence("x".into())),
        Command::InstallLicence(_) => None,
    };
    let mut commands = vec![Command::GetAppStatus];
    while let Some(next) = after(commands.last().unwrap()) {
        commands.push(next);
    }
    commands
}

/// AUTH-001, com a sessão ausente, bloqueada e ativa.
#[test]
fn each_state_only_runs_its_commands() {
    use CommandErrorCode::{
        AccountChanged, CaseNotFound, Forbidden, InvalidCredentials, KeyNotVerified,
        NotAuthenticated, PasswordRequired, SessionActive, SessionLocked, VerifierNotAllowed,
    };

    let run = |prepare: fn() -> App| -> Vec<_> {
        let commands = every_command().into_iter();
        commands.map(|command| prepare().code(command)).collect()
    };
    let locked = || {
        let app = App::logged_in();
        app.core.dispatch(Command::Lock).unwrap();
        app
    };
    let examiner = || {
        let app = App::with_users(&[("rui", Role::Examiner)]);
        app.enter("rui", PASSWORD);
        app
    };
    let temporary = || {
        let app = App::logged_in();
        let password = app.create("rui", Role::Admin);
        app.enter("rui", &password);
        app
    };
    // Pela ordem: get_app_status, bootstrap, login, logout, lock, reauthenticate, set_password,
    // list_users, create_user, set_user_role, disable_user, verify_user_key, get_recovery_key,
    // create_recovery_key, test_recovery_key, list_cases, create_case, get_case, list_custody,
    // set_case_member, close_case, reopen_case, archive_case, reset_user, restore_case_member,
    // select_import_source, select_device, prepare_import, start_import, list_evidence, list_import_items, list_files, list_hash_lists, add_hash_list, use_hash_list,
    // cancel_import, remove_backup_password, verify_evidence, cancel_verification, start_processing, analyse_answers, read_images, identify_files, read_documents, compare_images, cancel_job, list_jobs,
    // get_job, list_job_rows, list_artifacts, compare_artifacts, list_conversations, search_artifacts, list_links, bookmark, bookmark_file, get_conversation, list_backup_files, list_images, get_document, list_similar_images, preview_media, open_media, read_media, create_checkpoint, anchor_checkpoint, save_checkpoint, verify_custody, void_import, restore_voided_import,
    // list_recoverable_cases, recover_case_access, preview_export, export_package, cancel_export, install_licence.
    let no = Some(NotAuthenticated);
    assert_eq!(run(App::new)[1..2], [None]);
    assert_eq!(
        run(App::installed),
        [
            None,
            Some(CommandErrorCode::AlreadyInitialised),
            None,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no,
            no
        ]
    );
    let no = Some(SessionLocked);
    assert_eq!(
        run(locked),
        [
            None, no, None, None, no, None, no, no, no, no, no, no, no, no, no, no, no, no, no, no,
            no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no,
            no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no,
            no, no, no, no, no, no, no, no, no, no, no, no
        ]
    );
    let no = Some(SessionActive);
    let missing = Some(AccountChanged);
    let unknown = Some(InvalidCredentials);
    let never = Some(Forbidden);
    assert_eq!(
        run(App::logged_in),
        [
            None,
            no,
            no,
            None,
            None,
            None,
            no,
            None,
            None,
            missing,
            missing,
            unknown,
            None,
            never,
            never,
            None,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            missing,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            never,
            Some(CommandErrorCode::InvalidLicence)
        ]
    );
    let own = Some(VerifierNotAllowed);
    let absent = Some(CaseNotFound);
    assert_eq!(
        run(examiner),
        [
            None,
            no,
            no,
            None,
            None,
            None,
            no,
            None,
            never,
            never,
            never,
            own,
            None,
            never,
            never,
            None,
            never,
            absent,
            absent,
            never,
            never,
            never,
            never,
            never,
            absent,
            never,
            never,
            never,
            never,
            absent,
            absent,
            absent,
            absent,
            Some(CommandErrorCode::InvalidHashList),
            absent,
            never,
            never,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            Some(CommandErrorCode::InvalidCheckpoint),
            never,
            never,
            never,
            never,
            absent,
            absent,
            absent,
            never
        ]
    );
    let manager = || {
        let app = App::with_users(&[("rui", Role::LabManager)]);
        app.enter("rui", PASSWORD);
        app
    };
    let unverified = Some(KeyNotVerified);
    assert_eq!(
        run(manager)[8..],
        [
            never,
            never,
            never,
            own,
            None,
            unverified,
            unverified,
            None,
            unverified,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            never,
            absent,
            Some(CommandErrorCode::SourceNotUsable),
            Some(CommandErrorCode::DeviceNotFound),
            Some(CommandErrorCode::PlanChanged),
            absent,
            absent,
            absent,
            absent,
            absent,
            Some(CommandErrorCode::InvalidHashList),
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            absent,
            Some(CommandErrorCode::InvalidCheckpoint),
            absent,
            absent,
            None,
            unverified,
            absent,
            absent,
            absent,
            Some(CommandErrorCode::InvalidLicence)
        ]
    );
    let no = Some(PasswordRequired);
    assert_eq!(
        run(temporary),
        [
            None, no, no, None, no, no, None, no, no, no, no, no, no, no, no, no, no, no, no, no,
            no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no,
            no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no, no,
            no, no, no, no, no, no, no, no, no, no, no, no
        ]
    );
}

#[test]
fn a_new_installation_has_no_accounts() {
    let app = App::new();
    assert_eq!(app.storage(), StorageState::SetupRequired);
    for (username, password) in [("admin", "admin"), ("ana", PASSWORD), ("", "")] {
        assert_eq!(
            app.code(login(username, password)),
            Some(CommandErrorCode::InvalidCredentials)
        );
    }
}

#[test]
fn the_first_administrator_can_enter() {
    let app = App::new();
    app.core.dispatch(bootstrap(" Ana ")).unwrap();
    assert_eq!(app.storage(), StorageState::Ready);
    assert_eq!(app.core.status().session, None);

    app.core.dispatch(login("ANA", PASSWORD)).unwrap();
    let session = app.core.status().session.unwrap();
    assert_eq!(session.display_name, "Ana Sitoe");
    assert!(!session.locked);
    assert!(app.vault_open());
    assert_eq!(app.actions(), ["BOOTSTRAP", "LOGIN_SUCCEEDED"]);
}

#[test]
fn invalid_accounts_are_refused_before_creating_a_key() {
    let app = App::new();
    let refused = |username: &str, display_name: &str, password: &str| {
        app.code(Command::Bootstrap(BootstrapInput {
            username: username.to_owned(),
            display_name: display_name.to_owned(),
            password: password.to_owned().into(),
        }))
    };
    let username = Some(CommandErrorCode::InvalidUsername);
    let display_name = Some(CommandErrorCode::InvalidDisplayName);
    let password = Some(CommandErrorCode::InvalidPassword);
    assert_eq!(refused("a b", "Ana", PASSWORD), username);
    assert_eq!(refused("ana", " ", PASSWORD), display_name);
    assert_eq!(refused("ana", "Ana", ""), password);
    assert_eq!(refused("ana", "Ana", "onze letras"), password);
    assert_eq!(refused("ana", "Ana", &"a".repeat(257)), password);
    assert!(lock(&app.broker).users.is_empty());
    assert_eq!(app.storage(), StorageState::SetupRequired);
}

#[test]
fn only_one_of_two_concurrent_bootstraps_succeeds() {
    let app = App::new();
    let results: Vec<_> = thread::scope(|scope| {
        let attempts = ["ana", "rui"].map(|name| {
            let app = &app;
            scope.spawn(move || app.code(bootstrap(name)))
        });
        attempts.map(|attempt| attempt.join().unwrap()).into()
    });
    assert!(results.contains(&None), "{results:?}");
    assert!(
        results.contains(&Some(CommandErrorCode::AlreadyInitialised)),
        "{results:?}"
    );
    assert_eq!(app.actions(), ["BOOTSTRAP"]);
}

#[test]
fn a_wrong_password_and_an_unknown_name_look_the_same() {
    let app = App::installed();
    let typed = "palavra-passe-no-campo-errado";
    let mut answers = Vec::new();
    for username in ["ana", typed] {
        lock(&app.broker).requests.clear();
        // Seis tentativas: a última já encontra a espera.
        let results: Vec<_> = (0..6)
            .map(|_| app.core.dispatch(login(username, "errada")).unwrap_err())
            .collect();
        answers.push((results, lock(&app.broker).requests.clone()));
    }
    assert_eq!(answers[0], answers[1]);
    let (results, requests) = &answers[0];
    assert_eq!(results[4], CommandErrorCode::InvalidCredentials.into());
    assert_eq!(results[5].code, CommandErrorCode::Throttled);
    assert_eq!(results[5].retry_after_seconds, Some(30));
    assert_eq!(requests, &vec![VAULT_UNLOCK; 5]);

    let audit = app.audit();
    assert_eq!(audit.len(), 1 + 5 + 5);
    let text = format!("{audit:?}");
    assert!(!text.contains(typed) && !text.contains("errada"));
    // Quem falhou não está identificado; a conta visada está, se existir.
    assert_eq!(audit[1].1["actorId"], Value::Null);
    assert!(audit[1].1["targetId"].is_string());
    assert_eq!(audit[6].1["targetId"], Value::Null);
}

#[test]
fn unknown_names_are_counted_in_bounded_memory() {
    let app = App::installed();
    lock(&app.core.work)
        .unknown
        .extend((0..=UNKNOWN_NAMES as u64).map(|name| (name, Throttle::default())));
    app.core.dispatch(login("rui", "errada")).unwrap_err();
    assert_eq!(lock(&app.core.work).unknown.len(), 1);
}

#[test]
fn the_wait_doubles_and_survives_a_restart() {
    let mut app = App::installed();
    let wrong = || login("ana", "errada");
    for _ in 0..5 {
        app.core.dispatch(wrong()).unwrap_err();
    }
    app = app.restart();
    // Nem a palavra-passe certa passa durante a espera.
    let error = app.core.dispatch(login("ana", PASSWORD)).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(30));

    app.advance(Duration::from_secs(30));
    assert_eq!(
        app.code(wrong()),
        Some(CommandErrorCode::InvalidCredentials)
    );
    let error = app.core.dispatch(wrong()).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(60));

    app.advance(Duration::from_secs(60));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    app.core.dispatch(Command::Logout).unwrap();
    // Entrar limpa a contagem.
    for _ in 0..5 {
        assert_eq!(
            app.code(wrong()),
            Some(CommandErrorCode::InvalidCredentials)
        );
    }
}

#[test]
fn setting_the_clock_back_restarts_the_wait_once() {
    let app = App::installed();
    for _ in 0..5 {
        app.core.dispatch(login("ana", "errada")).unwrap_err();
    }
    lock(&app.clock.0).wall -= Duration::from_secs(365 * 24 * 3600);
    let app = app.restart();
    let error = app.core.dispatch(login("ana", PASSWORD)).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(30));
    app.advance(Duration::from_secs(30));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
}

#[test]
fn broker_problems_do_not_count_as_wrong_passwords() {
    let app = App::installed();
    for (error, code) in [
        (
            RequestError::Refused(ErrorCode::KeyUnavailable),
            CommandErrorCode::KeyUnavailable,
        ),
        (
            RequestError::Refused(ErrorCode::ProtocolViolation),
            CommandErrorCode::InternalError,
        ),
        (
            RequestError::Unavailable,
            CommandErrorCode::BrokerUnavailable,
        ),
        (RequestError::TimedOut, CommandErrorCode::BrokerUnavailable),
    ] {
        lock(&app.broker).failure = Some((VAULT_UNLOCK, error));
        for _ in 0..6 {
            assert_eq!(app.code(login("ana", PASSWORD)), Some(code));
        }
    }
    // Um pedido sem resposta pode ainda abrir chaves: só substituir o broker o impede.
    assert_eq!(lock(&app.broker).replaced, 6);
    lock(&app.broker).failure = None;
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert_eq!(app.actions(), ["BOOTSTRAP", "LOGIN_SUCCEEDED"]);
}

#[test]
fn locking_and_leaving_discard_the_keys() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    assert!(!app.vault_open());
    assert!(app.core.status().session.unwrap().locked);

    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert!(app.vault_open());
    assert!(!app.core.status().session.unwrap().locked);

    app.core.dispatch(Command::Logout).unwrap();
    assert!(!app.vault_open());
    assert_eq!(app.core.status().session, None);

    let audit = app.audit();
    let actions: Vec<_> = audit.iter().map(|(action, _)| action.as_str()).collect();
    let expected = ["SESSION_LOCKED", "REAUTHENTICATED", "LOGOUT"];
    assert_eq!(actions[2..], expected);
    assert_eq!(audit[2].1["payload"]["reason"], "MANUAL");
    assert_eq!(audit[2].1["actorId"], audit[2].1["targetId"]);
    assert_eq!(audit[3].1["payload"]["unlocked"], true);
}

/// Sair não pede palavra-passe: com a sessão bloqueada, não se sabe quem saiu.
#[test]
fn leaving_a_locked_session_is_not_attributed_to_its_owner() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    app.core.dispatch(Command::Logout).unwrap();
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    app.core.dispatch(Command::Logout).unwrap();

    let audit = app.audit();
    let exits: Vec<_> = audit
        .iter()
        .filter(|(action, _)| action == "LOGOUT")
        .map(|(_, content)| content)
        .collect();
    assert_eq!(exits.len(), 2);
    assert_eq!(exits[0]["actorId"], Value::Null);
    assert!(exits[0]["targetId"].is_string());
    assert_eq!(exits[0]["payload"]["locked"], true);
    assert_eq!(exits[1]["actorId"], exits[0]["targetId"]);
    assert_eq!(exits[1]["payload"]["locked"], false);
}

#[test]
fn closing_the_app_ends_the_session_once() {
    for lock_first in [false, true] {
        let app = App::logged_in();
        if lock_first {
            app.core.dispatch(Command::Lock).unwrap();
        }
        app.core.close();
        app.core.close();
        assert_eq!(app.core.status().session, None);
        let mut audit = app.audit();
        let (action, content) = audit.pop().unwrap();
        assert_eq!(action, "LOGOUT");
        assert_eq!(content["payload"]["reason"], "APP_CLOSED");
        assert_eq!(content["payload"]["locked"], lock_first);
        assert_eq!(content["actorId"], Value::Null);
        assert!(content["targetId"].is_string());
        assert_ne!(audit.last().unwrap().0, "LOGOUT");
    }
    // Sem sessão não há nada a registar.
    let app = App::installed();
    app.core.close();
    assert_eq!(app.actions(), ["BOOTSTRAP"]);
}

/// O que não fica na auditoria não pode deixar sessão nem chaves abertas.
#[test]
fn a_change_that_cannot_be_recorded_leaves_nothing_open() {
    type Case = (fn() -> App, Command, Option<bool>);
    let cases: [Case; 4] = [
        (App::installed, login("ana", PASSWORD), None),
        (App::logged_in, reauthenticate(PASSWORD), Some(true)),
        (App::logged_in, Command::Lock, Some(true)),
        (App::logged_in, Command::Logout, None),
    ];
    for (prepare, command, locked) in cases {
        let app = prepare();
        let path = app.folder.path().join("data/app.db");
        rusqlite::Connection::open(path)
            .unwrap()
            .execute_batch(&format!(
                "PRAGMA key = \"x'{DATABASE_KEY}'\";
                 CREATE TRIGGER broken BEFORE INSERT ON audit_event
                 BEGIN SELECT RAISE(ABORT, 'broken'); END;"
            ))
            .unwrap();

        let failed = Some(CommandErrorCode::StorageUnavailable);
        assert_eq!(app.code(command), failed);
        assert_eq!(lock(&app.broker).requests.last().unwrap(), VAULT_LOCK);
        assert!(!app.vault_open());
        let session = app.core.status().session;
        assert_eq!(session.map(|session| session.locked), locked);
    }
}

#[test]
fn a_broker_that_does_not_lock_is_replaced() {
    let app = App::logged_in();
    lock(&app.broker).failure = Some((VAULT_LOCK, RequestError::TimedOut));
    app.core.dispatch(Command::Lock).unwrap();
    assert!(app.core.status().session.unwrap().locked);
    assert_eq!(lock(&app.broker).replaced, 1);
    assert!(!app.vault_open());
}

#[test]
fn a_wrong_password_does_not_unlock() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(
        app.code(reauthenticate("errada")),
        Some(CommandErrorCode::InvalidCredentials)
    );
    assert!(app.core.status().session.unwrap().locked);
    assert_eq!(app.actions().last().unwrap(), "REAUTHENTICATION_FAILED");
    // As falhas contam em conjunto com as de entrada.
    for _ in 0..4 {
        app.core.dispatch(login("ana", "errada")).unwrap_err();
    }
    assert_eq!(
        app.code(reauthenticate(PASSWORD)),
        Some(CommandErrorCode::Throttled)
    );
}

#[test]
fn entering_over_a_locked_session_ends_it() {
    let app = App::logged_in();
    app.core.dispatch(Command::Lock).unwrap();
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert!(!app.core.status().session.unwrap().locked);
    let audit = app.audit();
    let (action, content) = &audit[audit.len() - 2];
    assert_eq!(action, "LOGOUT");
    assert_eq!(content["payload"]["reason"], "REPLACED");
    assert_eq!(audit.last().unwrap().0, "LOGIN_SUCCEEDED");
}

#[test]
fn ten_minutes_without_commands_lock_the_session() {
    let app = App::logged_in();
    app.advance(INACTIVITY.checked_sub(Duration::from_secs(1)).unwrap());
    app.core.tick();
    assert!(app.vault_open());
    // Um comando recusado também é atividade.
    app.core.dispatch(bootstrap("rui")).unwrap_err();
    app.advance(INACTIVITY.checked_sub(Duration::from_secs(1)).unwrap());
    app.core.dispatch(Command::GetAppStatus).unwrap();
    let preview = MediaInput {
        case_id: "x".to_owned(),
        object_id: "x".to_owned(),
    };
    app.core
        .dispatch(Command::PreviewMedia(preview))
        .unwrap_err();
    let playing = MediaInput {
        case_id: "x".to_owned(),
        object_id: "x".to_owned(),
    };
    app.core
        .dispatch(Command::ReadMedia(playing, 0))
        .unwrap_err();
    app.core.tick();
    assert!(!app.core.status().session.unwrap().locked);

    // Consultar o estado não é, nem o ecrã a pedir as imagens que faltam.
    app.advance(Duration::from_secs(1));
    app.core.tick();
    assert!(app.core.status().session.unwrap().locked);
    assert!(!app.vault_open());
    let (action, content) = app.audit().pop().unwrap();
    assert_eq!(action, "SESSION_LOCKED");
    assert_eq!(content["payload"]["reason"], "INACTIVITY");
    assert_eq!(content["actorId"], Value::Null);

    app.core.tick();
    assert_eq!(app.actions().last().unwrap(), "SESSION_LOCKED");
    assert_eq!(app.actions().len(), 3);
}

#[test]
fn a_command_after_the_limit_finds_the_session_locked() {
    let app = App::logged_in();
    app.advance(INACTIVITY);
    assert_eq!(
        app.code(Command::Lock),
        Some(CommandErrorCode::SessionLocked)
    );
}

#[test]
fn time_asleep_counts_as_inactivity() {
    let app = App::logged_in();
    lock(&app.clock.0).wall += INACTIVITY;
    app.core.tick();
    assert!(app.core.status().session.unwrap().locked);

    // E atrasar as horas não prolonga a sessão.
    let app = App::logged_in();
    app.advance(INACTIVITY);
    lock(&app.clock.0).wall -= Duration::from_secs(3600);
    app.core.tick();
    assert!(app.core.status().session.unwrap().locked);
}

#[test]
fn a_password_check_is_recent_for_five_minutes() {
    let app = App::installed();
    let check = || {
        let result = app.core.require_recent_authentication();
        result.err().map(|error| error.code)
    };
    let required = Some(CommandErrorCode::ReauthenticationRequired);
    assert_eq!(check(), Some(CommandErrorCode::NotAuthenticated));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert_eq!(check(), None);
    app.advance(RECENT_AUTHENTICATION);
    assert_eq!(check(), required);

    app.core.dispatch(reauthenticate("errada")).unwrap_err();
    assert_eq!(check(), required);
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    app.advance(
        RECENT_AUTHENTICATION
            .checked_sub(Duration::from_secs(1))
            .unwrap(),
    );
    assert_eq!(check(), None);
    app.core.dispatch(Command::Lock).unwrap();
    assert_eq!(check(), Some(CommandErrorCode::SessionLocked));
}

#[test]
fn losing_the_broker_locks_the_session() {
    let app = App::new();
    app.core.dispatch(bootstrap("ana")).unwrap();
    assert!(app.core.broker_lost("sem sessão"));
    app.core.dispatch(login("ana", PASSWORD)).unwrap();
    assert!(app.core.broker_lost("broker closed the channel"));
    assert!(app.core.status().session.unwrap().locked);

    let audit = app.audit();
    let actions: Vec<_> = audit.iter().map(|(action, _)| action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "BOOTSTRAP",
            "BROKER_LOST",
            "LOGIN_SUCCEEDED",
            "BROKER_LOST",
            "SESSION_LOCKED"
        ]
    );
    let detail = &audit[3].1["payload"]["detail"];
    assert_eq!(detail, "broker closed the channel");
    assert_eq!(audit[4].1["payload"]["reason"], "BROKER_LOST");
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
}

/// O broker morre depois de aceitar a palavra-passe e antes de a sessão existir.
#[test]
fn losing_the_broker_during_a_login_leaves_the_session_locked() {
    let app = App::installed();
    let (entered, waiting) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    lock(&app.broker).during = Some(Box::new(move || {
        entered.send(()).unwrap();
        released.recv().unwrap();
    }));
    thread::scope(|scope| {
        let login = scope.spawn(|| app.core.dispatch(login("ana", PASSWORD)));
        waiting.recv().unwrap();
        let lost = scope.spawn(|| app.core.broker_lost("x"));
        // Tempo para a morte ser notada com a entrada ainda a meio.
        thread::sleep(Duration::from_millis(100));
        release.send(()).unwrap();
        login.join().unwrap().unwrap();
        assert!(lost.join().unwrap());
    });
    assert!(app.core.status().session.unwrap().locked);
}

#[test]
fn losing_the_broker_before_there_is_a_database_is_not_audited() {
    let broker = Shared::default();
    lock(&broker).down = true;
    let app = App::start(tempfile::tempdir().unwrap(), Arc::clone(&broker));
    assert!(!app.core.broker_lost("x"));
    assert_eq!(app.storage(), StorageState::Starting);
    assert_eq!(
        app.code(login("ana", PASSWORD)),
        Some(CommandErrorCode::BrokerUnavailable)
    );
    // Fica pronta sozinha quando houver broker.
    lock(&broker).down = false;
    app.core.tick();
    assert_eq!(app.storage(), StorageState::SetupRequired);
}

/// Sem keystore, nem instalada nem por instalar se consegue entrar, e nada muda no disco.
#[test]
fn without_a_key_there_is_no_session_and_no_reset() {
    for installed in [false, true] {
        let app = if installed {
            App::installed()
        } else {
            App::new()
        };
        let App {
            core,
            broker,
            folder,
            ..
        } = app;
        drop(core);
        let database = folder.path().join("data/app.db");
        if installed {
            // A chave perdeu-se: o broker recusa-se a criar outra.
            lock(&broker).database_key = None;
        } else {
            fs::remove_file(&database).unwrap();
            let refused = RequestError::Refused(ErrorCode::KeyUnavailable);
            lock(&broker).failure = Some((STORAGE_UNLOCK, refused));
        }
        let before = fs::read(&database).ok();
        let key = lock(&broker).database_key.clone();

        let app = App::start(folder, broker);
        assert_eq!(app.storage(), StorageState::KeyUnavailable);
        for command in [bootstrap("rui"), login("ana", PASSWORD)] {
            assert_eq!(app.code(command), Some(CommandErrorCode::KeyUnavailable));
        }
        assert_eq!(fs::read(&database).ok(), before);
        assert_eq!(lock(&app.broker).database_key, key);
    }
}

#[test]
fn another_key_does_not_open_the_database() {
    let app = App::installed();
    lock(&app.broker).database_key = Some("f".repeat(64));
    let app = app.restart();
    assert_eq!(app.storage(), StorageState::Unreadable);
    assert_eq!(
        app.code(bootstrap("rui")),
        Some(CommandErrorCode::DatabaseUnreadable)
    );
}

/// A chave ficou criada, mas a instalação parou antes do ficheiro ou a meio dele.
#[test]
fn an_interrupted_installation_continues() {
    for partial in [None, Some("")] {
        let folder = tempfile::tempdir().unwrap();
        if let Some(content) = partial {
            fs::create_dir(folder.path().join("data")).unwrap();
            fs::write(folder.path().join("data/app.db"), content).unwrap();
        }
        let broker = Shared::default();
        lock(&broker).database_key = Some(DATABASE_KEY.to_owned());
        let app = App::start(folder, broker);
        assert_eq!(app.storage(), StorageState::SetupRequired);
        app.core.dispatch(bootstrap("ana")).unwrap();
        assert_eq!(app.restart().storage(), StorageState::Ready);
    }
}

#[test]
fn a_second_instance_waits_without_asking_for_the_key() {
    let first = App::installed();
    let broker = Shared::default();
    let second = Core::new(
        Arc::clone(&broker) as _,
        Box::new(Arc::clone(&first.clock)),
        first.folder.path().join("data"),
        None,
    );
    second.tick();
    assert_eq!(second.status().storage, StorageState::InUse);
    let error = second.dispatch(bootstrap("rui")).unwrap_err();
    assert_eq!(error.code, CommandErrorCode::AppInUse);
    assert!(lock(&broker).requests.is_empty());

    lock(&broker).database_key = Some(DATABASE_KEY.to_owned());
    let App { core, folder, .. } = first;
    drop(core);
    second.tick();
    assert_eq!(second.status().storage, StorageState::Ready);
    drop(folder);
}

/// O estado continua a responder enquanto um comando espera pelo broker.
#[test]
fn the_status_does_not_wait_for_other_commands() {
    let app = App::installed();
    let (entered, waiting) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    lock(&app.broker).during = Some(Box::new(move || {
        entered.send(()).unwrap();
        released.recv().unwrap();
    }));
    thread::scope(|scope| {
        let login = scope.spawn(|| app.core.dispatch(login("ana", PASSWORD)));
        waiting.recv().unwrap();
        // O broker a fingir está preso no seu próprio mutex: só se consulta o resto.
        assert!(app.core.view.try_lock().is_ok());
        assert!(app.core.work.try_lock().is_err());
        release.send(()).unwrap();
        login.join().unwrap().unwrap();
    });
}

/// DB-001: nada do que foi escrito aparece em claro na pasta de dados.
#[test]
fn nothing_in_the_data_folder_is_in_clear() {
    let app = App::new();
    app.core.dispatch(bootstrap("marcador-nome")).unwrap();
    app.core
        .dispatch(login("marcador-desconhecido", "marcador-senha"))
        .unwrap_err();
    app.core.dispatch(login("marcador-nome", PASSWORD)).unwrap();

    let mut names = Vec::new();
    for entry in fs::read_dir(app.folder.path().join("data")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        // Em Windows, o trinco não deixa ler o seu próprio ficheiro, que está vazio.
        if name == "app.lock" {
            assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        } else {
            let bytes = fs::read(&path).unwrap();
            for marker in ["marcador", "Ana Sitoe", PASSWORD, "LOGIN", DATABASE_KEY] {
                let marker = marker.as_bytes();
                assert!(
                    !bytes.windows(marker.len()).any(|part| part == marker),
                    "{name}"
                );
            }
        }
        names.push(name);
    }
    names.sort();
    assert_eq!(names, ["app.db", "app.db-shm", "app.db-wal", "app.lock"]);
}

/// KEY-007, do princípio ao fim.
#[test]
fn a_new_user_can_only_set_a_password_and_then_gets_a_key() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    let listed = app.users().into_iter().find(|user| user.username == "rui");
    let listed = listed.unwrap();
    assert_eq!((listed.role, listed.key), (Role::Operator, None));
    assert!(listed.temporary_password_expires_at.is_some());
    assert_eq!(lock(&app.broker).users.len(), 1, "no key pair yet");

    app.enter("rui", &temporary);
    let session = app.session();
    assert!(session.password_required && session.key.is_none());
    assert!(!app.vault_open());
    let recent = app.core.require_recent_authentication().unwrap_err();
    assert_eq!(recent.code, CommandErrorCode::PasswordRequired);
    assert_eq!(lock(&app.broker).users.len(), 1);

    // Quem criou a conta conhece a temporária: não pode ficar como definitiva.
    assert_eq!(
        app.code(set_password(&temporary)),
        Some(CommandErrorCode::PasswordReused)
    );
    assert_eq!(
        app.code(set_password("curta")),
        Some(CommandErrorCode::InvalidPassword)
    );
    assert_eq!(lock(&app.broker).users.len(), 1);

    app.core.dispatch(set_password(PASSWORD)).unwrap();
    let session = app.session();
    assert!(!session.password_required && !session.locked);
    assert!(!session.key.unwrap().verified);
    assert!(app.vault_open());
    app.core.require_recent_authentication().unwrap();
    app.enter("rui", PASSWORD);

    let audit = app.audit();
    let actions: Vec<_> = audit.iter().map(|(action, _)| action.as_str()).collect();
    let expected = [
        "BOOTSTRAP",
        "LOGIN_SUCCEEDED",
        "USER_CREATED",
        "LOGOUT",
        "LOGIN_SUCCEEDED",
        "PASSWORD_SET",
        "LOGOUT",
        "LOGIN_SUCCEEDED",
    ];
    assert_eq!(actions, expected);
    assert_eq!(audit[0].1["payload"]["keyVersion"], 1);
    assert_eq!(audit[2].1["actorId"], audit[0].1["targetId"]);
    assert_eq!(audit[4].1["payload"]["temporaryPassword"], true);
    assert_eq!(audit[5].1["payload"]["keyVersion"], 1);
    assert_eq!(audit[5].1["actorId"], audit[2].1["targetId"]);
    let text = format!("{audit:?}");
    assert!(!text.contains(&temporary) && !text.contains(PASSWORD));
}

#[test]
fn a_temporary_password_works_once_even_if_nothing_is_set() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    app.enter("rui", &temporary);
    let app = app.restart();
    assert_eq!(
        app.code(login("rui", &temporary)),
        Some(CommandErrorCode::InvalidCredentials)
    );
    app.enter("ana", PASSWORD);
    let user = app.users().pop().unwrap();
    assert_eq!((user.key, user.temporary_password_expires_at), (None, None));
}

#[test]
fn a_temporary_password_lasts_24_hours() {
    let almost = TEMPORARY_PASSWORD.checked_sub(Duration::from_millis(1));
    for (wait, closed) in [
        (almost.unwrap(), false),
        (TEMPORARY_PASSWORD, false),
        (TEMPORARY_PASSWORD, true),
    ] {
        let mut app = App::logged_in();
        let temporary = app.create("rui", Role::Operator);
        app.core.dispatch(Command::Logout).unwrap();
        if closed {
            app = app.restart();
        }
        app.advance(wait);
        if wait == TEMPORARY_PASSWORD {
            // Apagada sozinha, sem ninguém tentar entrar.
            app.core.tick();
            app.core.tick();
            let audit = app.audit();
            let (action, content) = audit.last().unwrap();
            assert_eq!(action, "TEMPORARY_PASSWORD_EXPIRED");
            assert_eq!(content["actorId"], Value::Null);
            assert!(content["targetId"].is_string());
            assert_ne!(audit[audit.len() - 2].0, "TEMPORARY_PASSWORD_EXPIRED");
            assert_eq!(
                app.code(login("rui", &temporary)),
                Some(CommandErrorCode::InvalidCredentials)
            );
        } else {
            app.core.dispatch(login("rui", &temporary)).unwrap();
        }
    }
    // Entre duas procuras, é a tentativa de entrar que a apaga.
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    app.core.dispatch(Command::Logout).unwrap();
    app.advance(TEMPORARY_PASSWORD);
    assert_eq!(
        app.code(login("rui", &temporary)),
        Some(CommandErrorCode::InvalidCredentials)
    );
}

#[test]
fn guessing_a_temporary_password_is_throttled() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    app.core.dispatch(Command::Logout).unwrap();
    for _ in 0..5 {
        app.core.dispatch(login("rui", "errada")).unwrap_err();
    }
    let error = app.core.dispatch(login("rui", &temporary)).unwrap_err();
    assert_eq!(error.retry_after_seconds, Some(30));
    app.advance(Duration::from_secs(30));
    app.core.dispatch(login("rui", &temporary)).unwrap();
}

/// Sem chave não há como desbloquear: a sessão acaba.
#[test]
fn an_idle_session_without_a_password_ends() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    app.enter("rui", &temporary);
    // Perder o broker não a afeta: ainda não há chaves.
    assert!(app.core.broker_lost("x"));
    assert!(app.session().password_required && !app.session().locked);
    app.advance(INACTIVITY);
    app.core.tick();
    assert_eq!(app.core.status().session, None);
    let (action, content) = app.audit().pop().unwrap();
    assert_eq!(action, "LOGOUT");
    assert_eq!(content["payload"]["reason"], "INACTIVITY");
    assert_eq!(content["actorId"], Value::Null);
}

#[test]
fn a_key_that_does_not_open_after_being_created_leaves_the_session_locked() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    app.enter("rui", &temporary);
    lock(&app.broker).failure = Some((VAULT_UNLOCK, RequestError::Unavailable));
    assert_eq!(
        app.code(set_password(PASSWORD)),
        Some(CommandErrorCode::BrokerUnavailable)
    );
    assert!(app.session().locked && !app.session().password_required);
    lock(&app.broker).failure = None;
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert!(!app.session().locked);
}

/// KEY-006: nem o dono nem quem criou a conta.
#[test]
fn a_key_is_verified_by_a_third_person_in_the_session_of_its_owner() {
    let app = App::with_users(&[("rui", Role::Operator), ("eva", Role::Examiner)]);
    app.enter("rui", PASSWORD);
    let before = app.session().key.unwrap();
    assert!(!before.verified);
    let opened = lock(&app.broker).vault_open;

    let refused = Some(CommandErrorCode::VerifierNotAllowed);
    assert_eq!(app.code(verify("rui", PASSWORD)), refused);
    assert_eq!(app.code(verify("ana", PASSWORD)), refused);
    let (ana, rui, eva) = (app.id_of("ana"), app.id_of("rui"), app.id_of("eva"));
    let (action, content) = app.audit().pop().unwrap();
    assert_eq!(action, "KEY_VERIFICATION_REFUSED");
    assert_eq!(content["actorId"], json!(ana));
    assert_eq!(content["targetId"], json!(rui));

    let wrong = Some(CommandErrorCode::InvalidCredentials);
    for (username, verifier, reason) in [
        ("eva", json!(eva), Value::Null),
        ("ninguém", Value::Null, json!("UNKNOWN_ACCOUNT")),
    ] {
        let events = app.audit().len();
        assert_eq!(app.code(verify(username, "errada")), wrong);
        let mut audit = app.audit();
        assert_eq!(audit.len(), events + 1);
        let (action, content) = audit.pop().unwrap();
        assert_eq!(action, "KEY_VERIFICATION_FAILED");
        assert_eq!(content["actorId"], Value::Null);
        assert_eq!(content["targetId"], json!(rui));
        assert_eq!(content["payload"]["verifier"], verifier);
        assert_eq!(content["payload"]["reason"], reason);
        assert_eq!(content["payload"]["keyVersion"], 1);
    }
    assert!(!app.session().key.unwrap().verified);

    app.core.dispatch(verify("eva", PASSWORD)).unwrap();
    assert_eq!(app.session().display_name, "Rui Tembe");
    assert_eq!(
        lock(&app.broker).vault_open,
        opened,
        "still the owner's key"
    );
    let after = app.session().key.unwrap();
    assert!(after.verified && after.code == before.code);
    let (action, content) = app.audit().pop().unwrap();
    assert_eq!(action, "KEY_VERIFIED");
    assert_eq!(content["payload"]["keyVersion"], 1);
    assert_eq!(content["payload"]["code"], json!(after.code));
    assert_eq!(content["actorId"], json!(app.id_of("eva")));
    assert_eq!(content["targetId"], json!(app.id_of("rui")));
    assert_eq!(
        app.code(verify("eva", PASSWORD)),
        Some(CommandErrorCode::KeyAlreadyVerified)
    );

    let users = app.users();
    let listed = users.iter().find(|user| user.id == rui).unwrap();
    // O nome da pessoa não chega: duas contas podem ter o mesmo.
    assert_eq!(listed.verification.as_ref().unwrap().by, "Rui Tembe (eva)");

    app.enter("rui", PASSWORD);
    assert!(app.session().key.unwrap().verified, "kept in the database");
    // A primeira conta não foi criada por ninguém.
    app.enter("ana", PASSWORD);
    app.core.dispatch(verify("rui", PASSWORD)).unwrap();
}

#[test]
fn a_successful_verification_clears_the_failures_of_the_verifier() {
    let app = App::with_users(&[("rui", Role::Operator)]);
    for _ in 0..4 {
        app.core.dispatch(verify("rui", "errada")).unwrap_err();
    }
    app.core.dispatch(verify("rui", PASSWORD)).unwrap();
    app.core.dispatch(Command::Logout).unwrap();
    let wrong = Some(CommandErrorCode::InvalidCredentials);
    assert_eq!(app.code(login("rui", "errada")), wrong);
    app.core.dispatch(login("rui", PASSWORD)).unwrap();
}

/// ADR-021: se outra pessoa usou a temporária primeiro, a tentativa do dono tem de o mostrar.
#[test]
fn the_audit_says_why_an_existing_account_could_not_be_used() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    let rui = app.id_of("rui");
    app.enter("rui", &temporary);
    app.core.dispatch(Command::Logout).unwrap();
    let last = |app: &App| {
        let (action, content) = app.audit().pop().unwrap();
        assert_eq!(action, "LOGIN_FAILED");
        (
            content["targetId"].clone(),
            content["payload"]["reason"].clone(),
        )
    };
    app.core.dispatch(login("rui", &temporary)).unwrap_err();
    assert_eq!(last(&app), (json!(rui), json!("NO_USABLE_PASSWORD")));
    app.core.dispatch(login("ninguém", "x")).unwrap_err();
    assert_eq!(last(&app), (Value::Null, json!("UNKNOWN_ACCOUNT")));
    app.enter("ana", PASSWORD);
    app.core.dispatch(disable(&rui)).unwrap();
    app.core.dispatch(Command::Logout).unwrap();
    app.core.dispatch(login("rui", &temporary)).unwrap_err();
    assert_eq!(last(&app), (json!(rui), json!("ACCOUNT_DISABLED")));
}

#[test]
fn setting_the_clock_back_does_not_extend_a_temporary_password() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    app.core.dispatch(Command::Logout).unwrap();
    app.advance(TEMPORARY_PASSWORD);
    lock(&app.clock.0).wall -= TEMPORARY_PASSWORD;
    assert_eq!(
        app.code(login("rui", &temporary)),
        Some(CommandErrorCode::InvalidCredentials)
    );
}

#[test]
fn correcting_a_clock_that_was_ahead_leaves_at_most_24_hours() {
    const YEAR: Duration = Duration::from_secs(365 * 24 * 3600);
    // Acertado antes ou depois de criar a conta, com ou sem uma procura antes de fechar.
    for (before, ticked) in [(true, true), (true, false), (false, true), (false, false)] {
        let app = App::logged_in();
        if before {
            lock(&app.clock.0).wall -= YEAR;
        }
        let temporary = app.create("rui", Role::Operator);
        if !before {
            lock(&app.clock.0).wall -= YEAR;
        }
        if ticked {
            app.advance(EXPIRY_CHECK);
            app.core.tick();
            let user = app.users().into_iter().find(|user| user.username == "rui");
            let expires = user.unwrap().temporary_password_expires_at.unwrap();
            let limit = app.clock.now().unix_ms() + millis(TEMPORARY_PASSWORD);
            assert!(expires <= limit, "{before} {ticked}");
            // Ainda serve: acertar o relógio não a deita fora.
            let expired = "TEMPORARY_PASSWORD_EXPIRED".to_owned();
            assert!(!app.actions().contains(&expired));
        }
        let app = app.restart();
        app.advance(TEMPORARY_PASSWORD);
        assert_eq!(
            app.code(login("rui", &temporary)),
            Some(CommandErrorCode::InvalidCredentials),
            "{before} {ticked}"
        );
    }
}

/// Reiniciar não devolve o tempo que passou antes de o relógio ser atrasado.
#[test]
fn a_clock_set_back_before_a_restart_does_not_extend_a_temporary_password() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    let half = TEMPORARY_PASSWORD / 2;
    app.advance(half);
    lock(&app.clock.0).wall -= half;
    app.core.tick();
    let app = app.restart();
    app.advance(half);
    assert_eq!(
        app.code(login("rui", &temporary)),
        Some(CommandErrorCode::InvalidCredentials)
    );
}

/// Um pânico num comando não pode parar o trabalho periódico.
#[test]
fn passwords_still_expire_after_a_panic() {
    let app = App::logged_in();
    app.create("rui", Role::Operator);
    let _ = thread::scope(|scope| {
        let panics = || {
            let _work = app.core.work.lock();
            panic!("on purpose");
        };
        scope.spawn(panics).join()
    });
    app.advance(TEMPORARY_PASSWORD);
    app.core.tick();
    let expired = "TEMPORARY_PASSWORD_EXPIRED".to_owned();
    assert!(app.actions().contains(&expired));
}

#[test]
fn guessing_the_password_of_a_verifier_is_throttled() {
    let app = App::with_users(&[("rui", Role::Operator)]);
    for _ in 0..5 {
        app.core.dispatch(verify("rui", "errada")).unwrap_err();
    }
    let throttled = Some(CommandErrorCode::Throttled);
    assert_eq!(app.code(verify("rui", PASSWORD)), throttled);
    app.core.dispatch(Command::Logout).unwrap();
    assert_eq!(app.code(login("rui", PASSWORD)), throttled);
}

#[test]
fn a_temporary_password_does_not_verify_keys() {
    let app = App::logged_in();
    let temporary = app.create("rui", Role::Operator);
    assert_eq!(
        app.code(verify("rui", &temporary)),
        Some(CommandErrorCode::InvalidCredentials)
    );
    app.enter("rui", &temporary);
}

#[test]
fn accounts_are_managed_by_another_administrator() {
    let app = App::with_users(&[("rui", Role::Operator)]);
    let (ana, rui) = (app.id_of("ana"), app.id_of("rui"));
    let own = Some(CommandErrorCode::OwnAccount);
    assert_eq!(app.code(disable(&ana)), own);
    assert_eq!(app.code(set_role(&ana, Role::Operator)), own);
    let taken = Some(CommandErrorCode::UsernameTaken);
    assert_eq!(app.code(create_user("RUI", Role::Operator)), taken);

    let events = app.audit().len();
    app.core.dispatch(set_role(&rui, Role::Operator)).unwrap();
    assert_eq!(app.audit().len(), events, "nothing changed");
    app.core.dispatch(set_role(&rui, Role::Admin)).unwrap();
    let (action, content) = app.audit().pop().unwrap();
    assert_eq!(action, "USER_ROLE_CHANGED");
    let change = json!({"from": "OPERATOR", "to": "ADMIN"});
    assert_eq!(content["payload"], change);

    app.enter("rui", PASSWORD);
    assert_eq!(app.session().role, Role::Admin);
    app.core.dispatch(disable(&ana)).unwrap();
    assert_eq!(app.actions().last().unwrap(), "USER_DISABLED");
    let changed = Some(CommandErrorCode::AccountChanged);
    assert_eq!(app.code(disable(&ana)), changed);
    assert_eq!(app.code(set_role(&ana, Role::Operator)), changed);
    app.core.dispatch(Command::Logout).unwrap();
    assert_eq!(
        app.code(login("ana", PASSWORD)),
        Some(CommandErrorCode::InvalidCredentials)
    );
}

#[test]
fn only_the_administrator_sees_how_accounts_are_managed() {
    let app = App::with_users(&[("rui", Role::LabManager), ("eva", Role::Operator)]);
    app.create("ivo", Role::Operator);
    app.core.dispatch(disable(&app.id_of("eva"))).unwrap();
    let names = |users: &[UserSummary]| -> Vec<_> {
        let mut names: Vec<_> = users.iter().map(|user| user.username.clone()).collect();
        names.sort();
        names
    };
    let users = app.users();
    assert_eq!(names(&users), ["ana", "eva", "ivo", "rui"]);
    let pending = |users: &[UserSummary]| {
        let mut pending = users.iter().map(|user| user.temporary_password_expires_at);
        pending.any(|expires| expires.is_some())
    };
    assert!(pending(&users));

    app.enter("rui", PASSWORD);
    let users = app.users();
    assert_eq!(names(&users), ["ana", "ivo", "rui"]);
    assert!(!pending(&users));
    let mine = users.iter().find(|user| user.username == "rui").unwrap();
    assert_eq!(mine.key, app.session().key);
}

/// KEY-004, do princípio ao fim.
#[test]
fn the_recovery_key_counts_only_after_its_stored_copy_is_tested() {
    let app = App::with_manager();
    assert_eq!(app.recovery(), None);
    let code = app.create_recovery();
    let key = app.recovery().unwrap();
    assert_eq!(key.created_by, "Rui Tembe (rui)");
    assert_eq!(
        (key.created_at, key.tested_at),
        (app.clock.now().text().unwrap(), None)
    );
    assert!(!app.cases_allowed());

    let wrong = Some(CommandErrorCode::RecoveryCodeWrong);
    assert_eq!(app.code(test_recovery("outro")), wrong);
    assert_eq!(app.code(test_recovery("")), wrong);
    assert!(!app.cases_allowed());
    let (action, failed) = app.audit().pop().unwrap();
    assert_eq!(action, "RECOVERY_KEY_TEST_FAILED");

    // Depois de reiniciar: só a cópia guardada pode responder.
    let app = app.restart();
    app.enter("rui", PASSWORD);
    app.core.dispatch(test_recovery(&code)).unwrap();
    assert!(app.cases_allowed());
    assert!(app.recovery().unwrap().tested_at.is_some());

    // Uma chave testada não se troca, nem por outro responsável.
    app.enter("eva", PASSWORD);
    app.core.dispatch(verify("rui", PASSWORD)).unwrap();
    let changed = Some(CommandErrorCode::RecoveryKeyChanged);
    assert_eq!(app.code(Command::CreateRecoveryKey), changed);
    assert_eq!(app.code(test_recovery(&code)), changed);
    assert_eq!(lock(&app.broker).recovery.len(), 1);

    let rui = json!(app.id_of("rui"));
    let audit = app.audit();
    assert!(!format!("{audit:?}").contains(&code));
    for action in ["RECOVERY_KEY_CREATED", "RECOVERY_KEY_TESTED"] {
        let mut found = audit.iter().filter(|(name, _)| name == action);
        let (_, content) = found.next().unwrap();
        assert_eq!(content["actorId"], rui);
        assert!(content["payload"]["recoveryKeyId"].is_string());
        let id = &content["payload"]["recoveryKeyId"];
        assert_eq!(id, &failed["payload"]["recoveryKeyId"]);
        assert!(found.next().is_none());
    }
}

#[test]
fn a_recovery_key_that_was_never_tested_can_be_replaced() {
    let app = App::with_manager();
    let lost = app.create_recovery();
    let code = app.create_recovery();
    let wrong = Some(CommandErrorCode::RecoveryCodeWrong);
    assert_eq!(app.code(test_recovery(&lost)), wrong);
    app.core.dispatch(test_recovery(&code)).unwrap();
    let audit = app.audit().into_iter();
    let created: Vec<_> = audit
        .filter(|(action, _)| action == "RECOVERY_KEY_CREATED")
        .map(|(_, content)| content["payload"].clone())
        .collect();
    assert_eq!(created[0]["replaces"], Value::Null);
    assert_eq!(created[1]["replaces"], created[0]["recoveryKeyId"]);
    let keys: Vec<_> = lock(&app.broker)
        .recovery
        .iter()
        .map(|(key, _)| json!(key))
        .collect();
    assert_eq!(
        [&created[0]["publicKey"], &created[1]["publicKey"]],
        [&keys[0], &keys[1]]
    );
}

/// Com duas pessoas verificadas, `ana` não chega à chave de recuperação por outras contas suas.
#[test]
fn an_administrator_cannot_become_a_verified_manager_alone() {
    let app = App::with_manager();
    app.enter("eva", PASSWORD);
    app.core.dispatch(verify("rui", PASSWORD)).unwrap();
    app.enter("ana", PASSWORD);
    app.core.dispatch(verify("rui", PASSWORD)).unwrap();
    let ana = app.id_of("ana");
    for (username, role) in [("fantoche", Role::Admin), ("boneco", Role::LabManager)] {
        app.enter("ana", PASSWORD);
        let temporary = app.create(username, role);
        app.enter(username, &temporary);
        app.core.dispatch(set_password(PASSWORD)).unwrap();
    }

    // Promover-se através de outra conta sua.
    let refused = Some(CommandErrorCode::VerifiedAdministrator);
    app.enter("fantoche", PASSWORD);
    let events = app.audit().len();
    for role in [Role::LabManager, Role::Operator] {
        assert_eq!(app.code(set_role(&ana, role)), refused);
    }
    assert_eq!(app.audit().len(), events);
    app.enter("ana", PASSWORD);
    assert!(app.session().key.unwrap().verified);

    // Tirar a verificação a quem a tem, para que uma conta sua possa verificar outra.
    for username in ["rui", "eva"] {
        let id = app.id_of(username);
        app.core.dispatch(set_role(&id, Role::Admin)).unwrap();
        assert_eq!(app.code(set_role(&id, Role::LabManager)), refused);
    }
    app.enter("boneco", PASSWORD);
    let not_allowed = Some(CommandErrorCode::VerifierNotAllowed);
    assert_eq!(app.code(verify("fantoche", PASSWORD)), not_allowed);
    let unverified = Some(CommandErrorCode::KeyNotVerified);
    assert_eq!(app.code(Command::CreateRecoveryKey), unverified);

    // Uma promoção por engano ainda se corrige, antes de a chave ser verificada.
    app.enter("ana", PASSWORD);
    app.core
        .dispatch(set_role(&app.id_of("fantoche"), Role::Reviewer))
        .unwrap();
}

/// Quem encontrasse uma sessão aberta ficaria com uma chave que abre todos os casos.
#[test]
fn a_recovery_key_needs_a_recent_password() {
    let app = App::with_manager();
    app.advance(RECENT_AUTHENTICATION);
    let again = Some(CommandErrorCode::ReauthenticationRequired);
    assert_eq!(app.code(Command::CreateRecoveryKey), again);
    assert!(lock(&app.broker).recovery.is_empty());
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    app.create_recovery();
}

#[test]
fn a_broker_failure_during_the_test_proves_nothing() {
    let app = App::with_manager();
    let code = app.create_recovery();
    let events = app.audit().len();
    lock(&app.broker).failure = Some((RECOVERY_CHECK_KEY, RequestError::Unavailable));
    let unavailable = Some(CommandErrorCode::BrokerUnavailable);
    assert_eq!(app.code(test_recovery(&code)), unavailable);
    assert_eq!(app.audit().len(), events);
    assert!(!app.cases_allowed());
}
