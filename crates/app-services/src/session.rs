//! Conta, sessão e auditoria: tudo o que os comandos fazem.

use std::{
    collections::HashMap,
    fs::{self, File, TryLockError},
    hash::{BuildHasher, RandomState},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use domain_identity::{
    DisplayName, Role, Throttle, Username, is_acceptable_password, may_be_password,
};
use protocol::{Id, Secret};
use serde_json::{Value, json};
use storage_sqlite::{Account, AppDb, AuditEvent, NewAccount, StorageError};
use uuid::Uuid;

use crate::{
    broker::{BrokerState, Channel, RequestError},
    clock::{Clock, Moment},
    command::{
        AppStatus, BootstrapInput, Command, CommandError, CommandErrorCode, LoginInput,
        ReauthenticateInput, Reply, SessionState, SessionStatus, StorageState,
    },
    keys,
};

/// Sem comandos durante este tempo, a sessão bloqueia.
const INACTIVITY: Duration = Duration::from_secs(10 * 60);
/// Durante quanto tempo conta uma prova da palavra-passe, para as ações sensíveis.
const RECENT_AUTHENTICATION: Duration = Duration::from_secs(5 * 60);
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
}

#[derive(Debug, Clone)]
struct Session {
    user_id: String,
    display_name: String,
    locked: bool,
    last_activity: Moment,
    authenticated_at: Moment,
}

/// O que `get_app_status` mostra. Nunca fica preso durante um pedido ao broker.
struct View {
    storage: StorageState,
    session: Option<Session>,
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
}

pub(crate) struct Core {
    broker: Arc<dyn Channel>,
    clock: Box<dyn Clock>,
    folder: PathBuf,
    // Ordem: primeiro `work`, depois `view`. A morte do broker também pede `work`, mas antes disso
    // já fez falhar o pedido de quem o tiver.
    work: Mutex<Work>,
    view: Mutex<View>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Core {
    pub fn new(broker: Arc<dyn Channel>, clock: Box<dyn Clock>, folder: PathBuf) -> Self {
        Self {
            broker,
            clock,
            folder,
            work: Mutex::new(Work {
                instance: None,
                db: None,
                unknown: HashMap::new(),
                hasher: RandomState::new(),
            }),
            view: Mutex::new(View {
                storage: StorageState::Starting,
                session: None,
            }),
        }
    }

    pub fn dispatch(&self, command: Command) -> Result<Reply, CommandError> {
        // Não espera pelos outros comandos nem conta como atividade.
        if matches!(command, Command::GetAppStatus) {
            return Ok(Reply::AppStatus(self.status()));
        }
        let mut work = lock(&self.work);
        self.lock_if_idle(&mut work);
        if let Some(session) = &mut lock(&self.view).session {
            session.last_activity = self.clock.now();
        }
        command.check(self.session_state())?;
        match command {
            Command::GetAppStatus => return Ok(Reply::AppStatus(self.status())),
            Command::Bootstrap(input) => self.bootstrap(&mut work, input)?,
            Command::Login(input) => self.login(&mut work, input)?,
            Command::Logout => self.logout(&mut work)?,
            Command::Lock => self.lock_session(&mut work, "MANUAL")?,
            Command::Reauthenticate(input) => self.reauthenticate(&mut work, input)?,
        }
        Ok(Reply::Done)
    }

    /// Trabalho periódico: abre a `app.db` logo que possa e bloqueia por inatividade.
    pub fn tick(&self) {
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
    }

    /// O broker morreu, e com ele as chaves. `false` se não ficou na auditoria.
    pub fn broker_lost(&self, detail: &str) -> bool {
        let mut work = lock(&self.work);
        let locked = self.mark_locked();
        self.audit_broker_lost(&mut work, locked.as_deref(), detail)
            .is_ok()
    }

    /// A aplicação vai fechar, já sem broker. Sem isto, na auditoria uma entrada ficaria sem fim,
    /// como quando o processo é morto.
    pub fn close(&self) {
        let mut work = lock(&self.work);
        if let Err(error) = self.end_session(&mut work, "APP_CLOSED") {
            let code = error.code;
            let _ = writeln!(io::stderr(), "forensight: close not audited: {code:?}");
        }
    }

    /// Para as ações sensíveis: a palavra-passe tem de ter sido confirmada há pouco, ao entrar ou
    /// ao reautenticar.
    pub fn require_recent_authentication(&self) -> Result<(), CommandError> {
        let view = lock(&self.view);
        let code = match &view.session {
            None => CommandErrorCode::NotAuthenticated,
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
            session: view.session.as_ref().map(|session| SessionStatus {
                display_name: session.display_name.clone(),
                locked: session.locked,
            }),
        }
    }

    fn session_state(&self) -> SessionState {
        match &lock(&self.view).session {
            None => SessionState::None,
            Some(session) if session.locked => SessionState::Locked,
            Some(_) => SessionState::Active,
        }
    }

    /// Estado seguinte da base. `None` se falta o broker: fica para a próxima vez.
    fn open_storage(&self, work: &mut Work) -> Option<StorageState> {
        // Antes de pedir a chave: duas primeiras instalações não podem criá-la ao mesmo tempo.
        if work.instance.is_none() {
            match claim(&self.folder) {
                Ok(file) => work.instance = Some(file),
                Err(TryLockError::WouldBlock) => return Some(StorageState::InUse),
                Err(TryLockError::Error(_)) => return Some(StorageState::Unavailable),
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
        let event = self.event(Some(&id), action::BOOTSTRAP, Some(&id), json!({}))?;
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
        lock(&self.view).storage = StorageState::Ready;
        Ok(())
    }

    fn login(&self, work: &mut Work, input: LoginInput) -> Result<(), CommandError> {
        let db = self.db(&mut work.db)?;
        if !may_be_password(input.password.expose()) {
            return Err(CommandErrorCode::InvalidCredentials.into());
        }
        let account = match Username::parse(&input.username) {
            Some(name) => db.account_by_username(&name)?,
            None => None,
        };
        let Some(account) = account else {
            self.count_unknown(work, &input.username)?;
            return Err(CommandErrorCode::InvalidCredentials.into());
        };
        // Já aqui: depois de abrir as chaves, só a escrita pode falhar.
        let mut events = Vec::new();
        let previous = lock(&self.view).session.clone();
        if let Some(previous) = previous {
            let user = Some(previous.user_id.as_str());
            events.push(self.event(None, action::LOGOUT, user, json!({"reason": "REPLACED"}))?);
        }
        let user = Some(account.id.as_str());
        events.push(self.event(user, action::LOGIN_SUCCEEDED, user, json!({}))?);

        self.authenticate(db, &account, input.password, action::LOGIN_FAILED)?;
        self.accept(db, &account.id, &events)?;

        let now = self.clock.now();
        lock(&self.view).session = Some(Session {
            user_id: account.id,
            display_name: account.display_name,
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
        let user = Some(account.id.as_str());
        let detail = json!({"unlocked": session.locked});
        let event = self.event(user, action::REAUTHENTICATED, user, detail)?;

        let failed = action::REAUTHENTICATION_FAILED;
        self.authenticate(db, &account, input.password, failed)?;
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

    /// Confirma a palavra-passe, respeitando e contando as falhas da conta. Só uma palavra-passe
    /// errada conta como falha; um problema do broker não.
    fn authenticate(
        &self,
        db: &mut AppDb,
        account: &Account,
        password: Secret,
        failed: &'static str,
    ) -> Result<(), CommandError> {
        let now = self.clock.now().unix_ms();
        let stored = db.throttle(&account.id)?;
        let throttle = stored.at(now);
        if throttle != stored {
            db.set_throttle(&account.id, throttle, &[])?;
        }
        refuse_throttled(throttle, now)?;
        if keys::unlock(&*self.broker, &account.id, &account.key, password)? {
            return Ok(());
        }
        let throttle = throttle.after_failure(self.clock.now().unix_ms());
        let event = self.event(None, failed, Some(&account.id), json!({}))?;
        db.set_throttle(&account.id, throttle, &[event])?;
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

    /// Conta a falha de um nome sem conta, no tempo que demora uma palavra-passe errada.
    fn count_unknown(&self, work: &mut Work, username: &str) -> Result<(), CommandError> {
        let name = work.hasher.hash_one(username.trim().to_ascii_lowercase());
        let now = self.clock.now().unix_ms();
        let known = work.unknown.get(&name).copied().unwrap_or_default();
        let throttle = known.at(now);
        work.unknown.insert(name, throttle);
        refuse_throttled(throttle, now)?;

        let db = self.db(&mut work.db)?;
        // Uma palavra-passe impossível contra uma conta verdadeira: o broker faz o mesmo trabalho.
        if let Some(account) = db.any_account()? {
            let password = Secret::from(String::from(Id::random()));
            keys::unlock(&*self.broker, &account.id, &account.key, password)?;
        }
        // Nunca o nome escrito.
        let detail = json!({"unknownAccount": true});
        db.append(&[self.event(None, action::LOGIN_FAILED, None, detail)?])?;

        if work.unknown.len() > UNKNOWN_NAMES {
            work.unknown.clear();
        }
        let failed = throttle.after_failure(self.clock.now().unix_ms());
        work.unknown.insert(name, failed);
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
        let session = view.session.as_mut().filter(|session| !session.locked)?;
        session.locked = true;
        Some(session.user_id.clone())
    }

    fn is_idle(&self) -> bool {
        lock(&self.view).session.as_ref().is_some_and(|session| {
            !session.locked && self.clock.now().since(session.last_activity) >= INACTIVITY
        })
    }

    fn lock_if_idle(&self, work: &mut Work) {
        if self.is_idle()
            && let Err(error) = self.lock_session(work, "INACTIVITY")
        {
            let code = error.code;
            let _ = writeln!(io::stderr(), "forensight: lock not audited: {code:?}");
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
fn claim(folder: &Path) -> Result<File, TryLockError> {
    fs::create_dir_all(folder).map_err(TryLockError::Error)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join("app.lock"))
        .map_err(TryLockError::Error)?;
    file.try_lock()?;
    Ok(file)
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
