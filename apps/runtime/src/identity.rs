//! Pedidos de chaves e sessão (`docs/06-INTEGRATION-CONTRACTS.md`, secção 3).
//!
//! O keystore guarda dois segredos independentes, criados uma só vez, na instalação.

use std::io::{self, Write};

use keys::{CaseCopy, CaseKey, KeyError, Owner, PrivateKey};
use platform_keystore::{KeyStore, Secret, Unavailable};
use protocol::{
    CASE_CREATE_KEY, CASE_GRANT, CASE_OPEN, CheckPasswordRequest, CheckRecoveryKeyRequest,
    CreateCaseKeyRequest, CreateCaseKeyResponse, CreateKeyRequest, CreateRecoveryKeyResponse,
    DecodeError, ErrorCode, GrantCaseRequest, GrantCaseResponse, Id, IssuePasswordRequest,
    IssuePasswordResponse, OpenCaseRequest, OpenCaseResponse, Payload, RECOVERY_CHECK_KEY,
    RECOVERY_CREATE_KEY, RECOVERY_OPEN_CASE, RecoverCaseRequest, STORAGE_UNLOCK,
    StorageUnlockRequest, StorageUnlockResponse, USER_CHECK_PASSWORD, USER_CREATE_KEY,
    USER_ISSUE_PASSWORD, UserKey, VAULT_CHECK, VAULT_LOCK, VAULT_UNLOCK, VaultUnlockRequest,
    from_payload, to_payload,
};

/// Chave da `app.db`.
const DATABASE_KEY: &str = "app-db-key";
/// Entra na KEK de todas as chaves privadas: sem ele, nenhuma palavra-passe abre nada.
const KEK_SALT: &str = "user-kek-salt";
/// Chave Ed25519 com que esta instalação assina checkpoints.
const SIGNING_KEY: &str = "checkpoint-signing-key";
/// De onde sai a chave com que os telefones reconhecem este computador. Não abre nada do cofre.
const ADB_KEY: &str = "adb-key";

/// Utilizador com a chave privada aberta.
#[derive(Debug)]
struct Unlocked {
    user_id: Id,
    key_version: u32,
    private_key: PrivateKey,
}

/// As chaves do broker: o keystore e, no máximo, um utilizador aberto.
pub(crate) struct Identities<S> {
    store: S,
    unlocked: Option<Unlocked>,
}

impl<S: KeyStore> Identities<S> {
    pub(crate) fn new(store: S) -> Self {
        Self {
            store,
            unlocked: None,
        }
    }

    /// Executa um pedido. Um tipo desconhecido ou um conteúdo inválido viola o protocolo.
    pub(crate) fn answer(
        &mut self,
        message_type: &str,
        payload: Payload,
    ) -> Result<Payload, ErrorCode> {
        match message_type {
            STORAGE_UNLOCK => self.unlock_storage(&parse(payload)?),
            USER_CREATE_KEY => self.create_key(&parse(payload)?),
            USER_ISSUE_PASSWORD => self.issue_password(&parse(payload)?),
            USER_CHECK_PASSWORD => self.check_password(&parse(payload)?),
            VAULT_UNLOCK => self.unlock(&parse(payload)?),
            VAULT_CHECK => self.open(&parse(payload)?).map(|_| Payload::new()),
            VAULT_LOCK if payload.is_empty() => {
                self.unlocked = None;
                Ok(Payload::new())
            }
            CASE_CREATE_KEY => create_case_key(&parse(payload)?),
            CASE_OPEN => self.open_case(&parse(payload)?),
            CASE_GRANT => self.grant_case(&parse(payload)?),
            RECOVERY_CREATE_KEY if payload.is_empty() => create_recovery_key(),
            RECOVERY_CHECK_KEY => check_recovery_key(&parse(payload)?),
            RECOVERY_OPEN_CASE => recover_case(&parse(payload)?),
            _ => Err(ErrorCode::ProtocolViolation),
        }
    }

    /// Na instalação, o sal é criado antes da chave da base: se a chave existe, o sal existiu.
    /// Uma falha entre os dois deixa só o sal, que a tentativa seguinte aproveita. O contrário,
    /// a chave sem o sal, é sempre uma perda e nunca se repara em silêncio.
    fn unlock_storage(&self, request: &StorageUnlockRequest) -> Result<Payload, ErrorCode> {
        let salt = self.read(KEK_SALT)?;
        let database_key = match (self.read(DATABASE_KEY)?, salt) {
            (Some(key), Some(_)) => key,
            (None, salt) if request.create_if_missing => {
                if salt.is_none() {
                    self.create(KEK_SALT)?;
                }
                self.create(DATABASE_KEY)?
            }
            _ => return Err(ErrorCode::KeyUnavailable),
        };
        reply(&StorageUnlockResponse {
            database_key: hex::encode(database_key.as_slice()).into(),
        })
    }

    fn create_key(&self, request: &CreateKeyRequest) -> Result<Payload, ErrorCode> {
        let user_id = String::from(request.user_id);
        let key = keys::create(
            owner(&user_id, request.key_version),
            request.password.expose().as_bytes(),
            &*self.kek_salt()?,
        )
        .map_err(code)?;
        reply(&UserKey {
            public_key: hex::encode(key.public_key),
            wrapped_private_key: hex::encode(key.wrapped_private_key),
            kdf_params: key.kdf_params,
        })
    }

    fn issue_password(&self, request: &IssuePasswordRequest) -> Result<Payload, ErrorCode> {
        let user_id = String::from(request.user_id);
        let issued = keys::issue_password(&user_id, &*self.kek_salt()?).map_err(code)?;
        reply(&IssuePasswordResponse {
            password: issued.password.as_str().to_owned().into(),
            verifier: issued.verifier,
        })
    }

    fn check_password(&self, request: &CheckPasswordRequest) -> Result<Payload, ErrorCode> {
        keys::check_password(
            &String::from(request.user_id),
            request.password.expose().as_bytes(),
            &*self.kek_salt()?,
            &request.verifier,
        )
        .map_err(code)?;
        Ok(Payload::new())
    }

    /// Só muda o utilizador aberto se tudo correr bem.
    fn unlock(&mut self, request: &VaultUnlockRequest) -> Result<Payload, ErrorCode> {
        let private_key = self.open(request)?;
        self.unlocked = Some(Unlocked {
            user_id: request.user_id,
            key_version: request.key_version,
            private_key,
        });
        Ok(Payload::new())
    }

    fn open(&self, request: &VaultUnlockRequest) -> Result<PrivateKey, ErrorCode> {
        let user_id = String::from(request.user_id);
        let key = keys::UserKey {
            public_key: public_key(&request.key.public_key)?,
            wrapped_private_key: from_hex(&request.key.wrapped_private_key)?,
            kdf_params: request.key.kdf_params.clone(),
        };
        keys::unlock(
            owner(&user_id, request.key_version),
            request.password.expose().as_bytes(),
            &*self.kek_salt()?,
            &key,
        )
        .map_err(code)
    }

    /// Só com a chave privada que a sessão abriu: a aplicação não diz de quem é a cópia.
    fn open_case(&self, request: &OpenCaseRequest) -> Result<Payload, ErrorCode> {
        let case_id = String::from(request.case_id);
        let key = self.case_key(&case_id, request.case_key_version, &request.wrapped_key)?;
        reply(&OpenCaseResponse {
            database_key: database_key(&key, &case_id)?,
        })
    }

    /// Só quem abre o caso o pode partilhar. Se o pode fazer decide-o a aplicação.
    fn grant_case(&self, request: &GrantCaseRequest) -> Result<Payload, ErrorCode> {
        let case_id = String::from(request.case_id);
        let version = request.case_key_version;
        let key = self.case_key(&case_id, version, &request.wrapped_key)?;
        reply(&GrantCaseResponse {
            wrapped_key: wrap_case_key(&key, &case_id, version, &request.recipient)?,
        })
    }

    /// Chave do cofre de um caso que o utilizador da sessão consegue abrir.
    pub(crate) fn vault_key(
        &self,
        case_id: Id,
        version: u32,
        wrapped: &str,
    ) -> Result<Secret, ErrorCode> {
        let case_id = String::from(case_id);
        let key = self.case_key(&case_id, version, wrapped)?;
        key.vault_key(&case_id).map_err(code)
    }

    /// A chave de um caso, a partir da cópia do utilizador da sessão.
    fn case_key(&self, case_id: &str, version: u32, wrapped: &str) -> Result<CaseKey, ErrorCode> {
        let unlocked = self.unlocked.as_ref().ok_or(ErrorCode::NotAuthenticated)?;
        let copy = CaseCopy {
            case_id,
            case_key_version: version,
            recipient_id: &String::from(unlocked.user_id),
            recipient_key_version: unlocked.key_version,
        };
        unwrap(&unlocked.private_key, copy, wrapped)
    }

    /// Criada da primeira vez que faz falta. Se se perder, os checkpoints antigos continuam a
    /// valer: cada um leva a sua chave pública, e o que os prova é a cópia que saiu da máquina.
    pub(crate) fn signing_key(&self) -> Result<Secret, ErrorCode> {
        self.read(SIGNING_KEY)?
            .map_or_else(|| self.create(SIGNING_KEY), Ok)
    }

    /// Criada da primeira vez que se liga um telefone. Se se perder, os telefones voltam a perguntar.
    pub(crate) fn adb_key(&self) -> Result<protocol::Secret, ErrorCode> {
        let secret = self
            .read(ADB_KEY)?
            .map_or_else(|| self.create(ADB_KEY), Ok)?;
        Ok(hex::encode(secret.as_slice()).into())
    }

    fn kek_salt(&self) -> Result<Secret, ErrorCode> {
        self.read(KEK_SALT)?.ok_or(ErrorCode::KeyUnavailable)
    }

    fn read(&self, name: &str) -> Result<Option<Secret>, ErrorCode> {
        self.store.get(name).map_err(|error| report(&error))
    }

    fn create(&self, name: &str) -> Result<Secret, ErrorCode> {
        self.store.create(name).map_err(|error| report(&error))
    }
}

/// Versão da chave de um caso acabado de criar.
const FIRST_CASE_KEY: u32 = 1;

/// A chave do caso é esquecida logo a seguir: quem a quiser tem de abrir a sua cópia.
fn wrap_case_key(
    key: &CaseKey,
    case_id: &str,
    case_key_version: u32,
    recipient: &protocol::CaseKeyRecipient,
) -> Result<String, ErrorCode> {
    let copy = CaseCopy {
        case_id,
        case_key_version,
        recipient_id: &String::from(recipient.id),
        recipient_key_version: recipient.key_version,
    };
    // Aqui, uma chave pública recusada é um pedido inválido, e não uma palavra-passe errada.
    key.wrap(copy, &public_key(&recipient.public_key)?)
        .map(hex::encode)
        .map_err(|_| ErrorCode::ProtocolViolation)
}

fn create_case_key(request: &CreateCaseKeyRequest) -> Result<Payload, ErrorCode> {
    let case_id = String::from(request.case_id);
    let key = CaseKey::generate().map_err(code)?;
    share(&key, &case_id, FIRST_CASE_KEY, &request.recipients)
}

/// Sem sessão nem keystore: numa máquina nova, o código é tudo o que há. Se o pode fazer decide-o
/// a aplicação.
fn recover_case(request: &RecoverCaseRequest) -> Result<Payload, ErrorCode> {
    let case_id = String::from(request.case_id);
    let public_key = public_key(&request.recovery_key.public_key)?;
    let private_key = keys::open_recovery_key(request.code.expose(), &public_key).map_err(code)?;
    let copy = CaseCopy {
        case_id: &case_id,
        case_key_version: request.case_key_version,
        recipient_id: &String::from(request.recovery_key.id),
        recipient_key_version: request.recovery_key.key_version,
    };
    let key = unwrap(&private_key, copy, &request.wrapped_key)?;
    share(
        &key,
        &case_id,
        request.case_key_version,
        &request.recipients,
    )
}

fn unwrap(
    private_key: &PrivateKey,
    copy: CaseCopy<'_>,
    wrapped: &str,
) -> Result<CaseKey, ErrorCode> {
    CaseKey::unwrap(private_key, copy, &from_hex(wrapped)?).map_err(|error| match error {
        KeyError::Rejected => ErrorCode::IntegrityCheckFailed,
        other => code(other),
    })
}

/// A chave da base e uma cópia da do caso por destinatário, pela mesma ordem.
fn share(
    key: &CaseKey,
    case_id: &str,
    version: u32,
    recipients: &[protocol::CaseKeyRecipient],
) -> Result<Payload, ErrorCode> {
    let wrap = |recipient| wrap_case_key(key, case_id, version, recipient);
    reply(&CreateCaseKeyResponse {
        database_key: database_key(key, case_id)?,
        wrapped_keys: recipients.iter().map(wrap).collect::<Result<_, _>>()?,
    })
}

fn database_key(key: &CaseKey, case_id: &str) -> Result<protocol::Secret, ErrorCode> {
    let key = key.database_key(case_id).map_err(code)?;
    Ok(hex::encode(key.as_slice()).into())
}

/// Não fica cá nada: a privada sai na resposta e não se volta a ver.
fn create_recovery_key() -> Result<Payload, ErrorCode> {
    let key = keys::create_recovery_key().map_err(code)?;
    reply(&CreateRecoveryKeyResponse {
        public_key: hex::encode(key.public_key),
        code: key.code.as_str().to_owned().into(),
    })
}

fn check_recovery_key(request: &CheckRecoveryKeyRequest) -> Result<Payload, ErrorCode> {
    let public_key = public_key(&request.public_key)?;
    keys::open_recovery_key(request.code.expose(), &public_key).map_err(code)?;
    Ok(Payload::new())
}

/// A aplicação só recebe o código; a razão do sistema fica no stderr, para o suporte.
fn report(error: &Unavailable) -> ErrorCode {
    // Sem `eprintln!`, que entra em pânico se o stderr estiver fechado.
    let _ = writeln!(io::stderr(), "forensight-runtime: {error}");
    ErrorCode::KeyUnavailable
}

fn owner(user_id: &str, key_version: u32) -> Owner<'_> {
    Owner {
        user_id,
        key_version,
    }
}

fn code(error: KeyError) -> ErrorCode {
    match error {
        KeyError::Unsupported => ErrorCode::ProtocolViolation,
        KeyError::Rejected => ErrorCode::NotAuthenticated,
        KeyError::Internal => ErrorCode::InternalError,
    }
}

pub(crate) fn parse<T: serde::de::DeserializeOwned>(payload: Payload) -> Result<T, ErrorCode> {
    from_payload(payload).map_err(|_: DecodeError| ErrorCode::ProtocolViolation)
}

pub(crate) fn reply(value: &impl serde::Serialize) -> Result<Payload, ErrorCode> {
    to_payload(value).map_err(|_| ErrorCode::InternalError)
}

fn public_key(text: &str) -> Result<[u8; 32], ErrorCode> {
    from_hex(text)?
        .try_into()
        .map_err(|_| ErrorCode::ProtocolViolation)
}

/// Só hexadecimal minúsculo, como o contrato o define.
fn from_hex(text: &str) -> Result<Vec<u8>, ErrorCode> {
    hex::decode(text)
        .ok()
        .filter(|bytes| hex::encode(bytes) == text)
        .ok_or(ErrorCode::ProtocolViolation)
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };

    use serde_json::{Value, json};

    use super::*;

    const ANA: &str = "0194f2c0-7a8a-7b00-a000-000000000001";
    const RUI: &str = "0194f2c0-7a8a-7b00-a000-000000000002";

    #[derive(Default)]
    struct Memory {
        secrets: RefCell<HashMap<String, Secret>>,
        /// Escritas que ainda funcionam; depois disso, o keystore falha.
        writes_left: Cell<Option<usize>>,
        unavailable: Cell<bool>,
    }

    impl Memory {
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = self.secrets.borrow().keys().cloned().collect();
            names.sort();
            names
        }

        fn forget(&self, name: &str) {
            assert!(self.secrets.borrow_mut().remove(name).is_some());
        }
    }

    impl KeyStore for Memory {
        fn get(&self, name: &str) -> Result<Option<Secret>, Unavailable> {
            if self.unavailable.get() {
                return Err(Unavailable::new("simulated"));
            }
            Ok(self.secrets.borrow().get(name).cloned())
        }

        fn put(&self, name: &str, secret: &Secret) -> Result<(), Unavailable> {
            if let Some(left) = self.writes_left.get() {
                self.writes_left.set(Some(
                    left.checked_sub(1)
                        .ok_or_else(|| Unavailable::new("simulated"))?,
                ));
            }
            self.secrets
                .borrow_mut()
                .insert(name.to_owned(), secret.clone());
            Ok(())
        }
    }

    type Broker = Identities<Memory>;

    fn ask(broker: &mut Broker, kind: &str, payload: Value) -> Result<Value, ErrorCode> {
        let Value::Object(payload) = payload else {
            panic!("payload must be an object")
        };
        broker.answer(kind, payload).map(Value::Object)
    }

    fn storage(broker: &mut Broker, create: bool) -> Result<Value, ErrorCode> {
        ask(broker, STORAGE_UNLOCK, json!({"createIfMissing": create}))
    }

    fn installed() -> Broker {
        let mut broker = Identities::new(Memory::default());
        storage(&mut broker, true).unwrap();
        broker
    }

    fn create(broker: &mut Broker, user: &str, password: &str) -> Value {
        let request = json!({"userId": user, "keyVersion": 1, "password": password});
        ask(broker, USER_CREATE_KEY, request).unwrap()
    }

    fn unlock(
        broker: &mut Broker,
        user: &str,
        password: &str,
        key: &Value,
    ) -> Result<Value, ErrorCode> {
        let request = json!({"userId": user, "keyVersion": 1, "password": password, "key": key});
        ask(broker, VAULT_UNLOCK, request)
    }

    /// Utilizador aberto e a chave pública da chave privada em memória.
    fn unlocked(broker: &Broker) -> Option<(String, String)> {
        broker.unlocked.as_ref().map(|unlocked| {
            (
                unlocked.user_id.into(),
                hex::encode(unlocked.private_key.public_key()),
            )
        })
    }

    #[test]
    fn storage_unlock_creates_only_when_told_to() {
        let mut broker = Identities::new(Memory::default());
        assert_eq!(storage(&mut broker, false), Err(ErrorCode::KeyUnavailable));
        assert!(broker.store.names().is_empty());

        let created = storage(&mut broker, true).unwrap();
        assert_eq!(broker.store.names(), [DATABASE_KEY, KEK_SALT]);
        assert_eq!(created["databaseKey"].as_str().unwrap().len(), 64);
        assert_eq!(storage(&mut broker, false), Ok(created.clone()));
        assert_eq!(storage(&mut broker, true), Ok(created));
    }

    /// O sal não é segredo que sirva para abrir a base: são dois valores independentes.
    #[test]
    fn the_two_secrets_are_different() {
        let broker = installed();
        let secrets = broker.store.secrets.borrow();
        assert_ne!(secrets[DATABASE_KEY], secrets[KEK_SALT]);
    }

    #[test]
    fn a_crash_between_the_two_secrets_is_recovered() {
        let mut broker = Identities::new(Memory::default());
        broker.store.writes_left.set(Some(1));
        assert_eq!(storage(&mut broker, true), Err(ErrorCode::KeyUnavailable));
        assert_eq!(broker.store.names(), [KEK_SALT]);
        let salt = broker.store.secrets.borrow()[KEK_SALT].clone();

        broker.store.writes_left.set(None);
        assert_eq!(storage(&mut broker, false), Err(ErrorCode::KeyUnavailable));
        storage(&mut broker, true).unwrap();
        assert_eq!(broker.store.names(), [DATABASE_KEY, KEK_SALT]);
        assert_eq!(broker.store.secrets.borrow()[KEK_SALT], salt);
    }

    #[test]
    fn a_lost_secret_is_never_replaced() {
        for lost in [KEK_SALT, DATABASE_KEY] {
            let mut broker = installed();
            broker.store.forget(lost);
            let left = broker.store.names();
            assert_eq!(
                storage(&mut broker, false),
                Err(ErrorCode::KeyUnavailable),
                "{lost}"
            );
            assert_eq!(broker.store.names(), left);
        }

        // Nem quando a aplicação diz que ainda não há base: a chave prova que o sal existiu.
        let mut broker = installed();
        let key = create(&mut broker, ANA, "one");
        broker.store.forget(KEK_SALT);
        assert_eq!(storage(&mut broker, true), Err(ErrorCode::KeyUnavailable));
        assert_eq!(
            unlock(&mut broker, ANA, "one", &key),
            Err(ErrorCode::KeyUnavailable)
        );
        let request = json!({"userId": ANA, "keyVersion": 2, "password": "one"});
        assert_eq!(
            ask(&mut broker, USER_CREATE_KEY, request),
            Err(ErrorCode::KeyUnavailable)
        );
        assert_eq!(broker.store.names(), [DATABASE_KEY]);
    }

    #[test]
    fn unlock_and_lock() {
        let mut broker = installed();
        let ana = create(&mut broker, ANA, "one");
        let rui = create(&mut broker, RUI, "two");
        assert_eq!(unlocked(&broker), None, "creating a key does not open it");

        assert_eq!(unlock(&mut broker, ANA, "one", &ana), Ok(json!({})));
        let expected = |user: &str, key: &Value| {
            Some((
                user.to_owned(),
                key["publicKey"].as_str().unwrap().to_owned(),
            ))
        };
        assert_eq!(unlocked(&broker), expected(ANA, &ana));

        unlock(&mut broker, RUI, "two", &rui).unwrap();
        assert_eq!(unlocked(&broker), expected(RUI, &rui), "only one at a time");

        assert_eq!(ask(&mut broker, VAULT_LOCK, json!({})), Ok(json!({})));
        assert_eq!(unlocked(&broker), None);
        assert_eq!(ask(&mut broker, VAULT_LOCK, json!({})), Ok(json!({})));
    }

    #[test]
    fn checking_a_password_never_changes_what_is_open() {
        let mut broker = installed();
        let ana = create(&mut broker, ANA, "one");
        let rui = create(&mut broker, RUI, "two");
        let check = |broker: &mut Broker, password: &str| {
            let request = json!({"userId": RUI, "keyVersion": 1, "password": password, "key": rui});
            ask(broker, VAULT_CHECK, request)
        };
        assert_eq!(check(&mut broker, "two"), Ok(json!({})));
        assert_eq!(unlocked(&broker), None);
        unlock(&mut broker, ANA, "one", &ana).unwrap();
        let before = unlocked(&broker);
        assert_eq!(check(&mut broker, "two"), Ok(json!({})));
        assert_eq!(check(&mut broker, "one"), Err(ErrorCode::NotAuthenticated));
        assert_eq!(unlocked(&broker), before);
    }

    #[test]
    fn a_temporary_password_opens_nothing_and_is_for_one_user() {
        let mut broker = installed();
        let issued = ask(&mut broker, USER_ISSUE_PASSWORD, json!({"userId": ANA})).unwrap();
        let mut check = |user: &str, password: &Value| {
            let verifier = &issued["verifier"];
            let request = json!({"userId": user, "password": password, "verifier": verifier});
            ask(&mut broker, USER_CHECK_PASSWORD, request)
        };
        assert_eq!(check(ANA, &issued["password"]), Ok(json!({})));
        let refused = Err(ErrorCode::NotAuthenticated);
        assert_eq!(check(RUI, &issued["password"]), refused);
        assert_eq!(check(ANA, &json!("outra")), refused);
        assert_eq!(unlocked(&broker), None);
    }

    /// O broker não guarda nada: só o código escrito pela pessoa responde ao teste.
    #[test]
    fn the_recovery_key_exists_only_in_the_answer() {
        let mut broker = installed();
        let first = ask(&mut broker, RECOVERY_CREATE_KEY, json!({})).unwrap();
        let second = ask(&mut broker, RECOVERY_CREATE_KEY, json!({})).unwrap();
        assert_eq!(broker.store.names(), [DATABASE_KEY, KEK_SALT]);
        assert_eq!(unlocked(&broker), None);
        // Outro broker, como depois de reiniciar ou noutra máquina.
        let mut broker = Identities::new(Memory::default());
        let mut check = |key: &Value, code: &Value| {
            let request = json!({"publicKey": key["publicKey"], "code": code});
            ask(&mut broker, RECOVERY_CHECK_KEY, request)
        };
        assert_eq!(check(&first, &first["code"]), Ok(json!({})));
        let refused = Err(ErrorCode::NotAuthenticated);
        assert_eq!(check(&first, &second["code"]), refused);
        assert_eq!(check(&first, &json!("")), refused);
    }

    /// KEY-002, no broker: outra máquina, com outro keystore, só com o código e a cópia.
    #[test]
    fn the_recovery_code_opens_a_case_on_another_machine() {
        const CASE: &str = "0194f2c0-7a8a-7b00-a000-0000000000aa";
        const KEY: &str = "0194f2c0-7a8a-7b00-a000-0000000000bb";
        let mut old = installed();
        let recovery = ask(&mut old, RECOVERY_CREATE_KEY, json!({})).unwrap();
        let to = |id: &str, key: &Value| json!({"id": id, "keyVersion": 1, "publicKey": key["publicKey"]});
        let request = json!({"caseId": CASE, "recipients": [to(KEY, &recovery)]});
        let created = ask(&mut old, CASE_CREATE_KEY, request).unwrap();

        let mut new = installed();
        let rui = create(&mut new, RUI, "two");
        let request = json!({"caseId": CASE, "caseKeyVersion": 1, "recoveryKey": to(KEY, &recovery),
            "code": recovery["code"], "wrappedKey": created["wrappedKeys"][0],
            "recipients": [to(RUI, &rui)]});
        let changed = |field: &str, value: Value| {
            let mut request = request.clone();
            request[field] = value;
            request
        };
        let recovered = ask(&mut new, RECOVERY_OPEN_CASE, request.clone()).unwrap();
        assert_eq!(recovered["databaseKey"], created["databaseKey"]);
        assert_eq!(unlocked(&new), None);

        unlock(&mut new, RUI, "two", &rui).unwrap();
        let open = json!({"caseId": CASE, "caseKeyVersion": 1,
            "wrappedKey": recovered["wrappedKeys"][0]});
        let key = json!({"databaseKey": created["databaseKey"]});
        assert_eq!(ask(&mut new, CASE_OPEN, open), Ok(key));

        let other = ask(&mut new, RECOVERY_CREATE_KEY, json!({})).unwrap();
        for (request, code) in [
            (
                changed("code", other["code"].clone()),
                ErrorCode::NotAuthenticated,
            ),
            (
                changed("caseId", json!(ANA)),
                ErrorCode::IntegrityCheckFailed,
            ),
            (
                changed("caseKeyVersion", json!(2)),
                ErrorCode::IntegrityCheckFailed,
            ),
            (
                changed("wrappedKey", json!("00")),
                ErrorCode::IntegrityCheckFailed,
            ),
        ] {
            assert_eq!(ask(&mut new, RECOVERY_OPEN_CASE, request), Err(code));
        }
    }

    /// KEY-001, no broker: só quem recebeu uma cópia, e com a sua sessão aberta, abre o caso.
    #[test]
    fn a_case_opens_only_for_the_owner_of_a_copy() {
        const CASE: &str = "0194f2c0-7a8a-7b00-a000-0000000000aa";
        let mut broker = installed();
        let ana = create(&mut broker, ANA, "one");
        let rui = create(&mut broker, RUI, "two");
        let recipient = json!({"id": ANA, "keyVersion": 1, "publicKey": ana["publicKey"].clone()});
        let request = json!({"caseId": CASE, "recipients": [recipient]});
        let created = ask(&mut broker, CASE_CREATE_KEY, request).unwrap();
        assert_eq!(created["wrappedKeys"].as_array().unwrap().len(), 1);
        assert_eq!(created["databaseKey"].as_str().unwrap().len(), 64);

        let open = |broker: &mut Broker, case: &str, version: u32| {
            let wrapped = &created["wrappedKeys"][0];
            let request = json!({"caseId": case, "caseKeyVersion": version, "wrappedKey": wrapped});
            ask(broker, CASE_OPEN, request)
        };
        let closed = Err(ErrorCode::NotAuthenticated);
        assert_eq!(open(&mut broker, CASE, 1), closed);
        unlock(&mut broker, ANA, "one", &ana).unwrap();
        let key = json!({"databaseKey": created["databaseKey"]});
        assert_eq!(open(&mut broker, CASE, 1), Ok(key));
        let refused = Err(ErrorCode::IntegrityCheckFailed);
        assert_eq!(open(&mut broker, CASE, 2), refused);
        assert_eq!(open(&mut broker, RUI, 1), refused, "another case");
        unlock(&mut broker, RUI, "two", &rui).unwrap();
        assert_eq!(open(&mut broker, CASE, 1), refused);
        ask(&mut broker, VAULT_LOCK, json!({})).unwrap();
        assert_eq!(open(&mut broker, CASE, 1), closed);
    }

    #[test]
    fn only_who_opens_a_case_can_share_it() {
        const CASE: &str = "0194f2c0-7a8a-7b00-a000-0000000000aa";
        let mut broker = installed();
        let ana = create(&mut broker, ANA, "one");
        let rui = create(&mut broker, RUI, "two");
        let to = |id: &str, key: &Value| json!({"id": id, "keyVersion": 1, "publicKey": key["publicKey"]});
        let request = json!({"caseId": CASE, "recipients": [to(ANA, &ana)]});
        let created = ask(&mut broker, CASE_CREATE_KEY, request).unwrap();
        let grant = |broker: &mut Broker, recipient: Value| {
            let own = &created["wrappedKeys"][0];
            let request = json!({"caseId": CASE, "caseKeyVersion": 1, "wrappedKey": own,
                "recipient": recipient});
            ask(broker, CASE_GRANT, request)
        };
        let closed = Err(ErrorCode::NotAuthenticated);
        assert_eq!(grant(&mut broker, to(RUI, &rui)), closed);
        unlock(&mut broker, RUI, "two", &rui).unwrap();
        let refused = Err(ErrorCode::IntegrityCheckFailed);
        assert_eq!(grant(&mut broker, to(RUI, &rui)), refused, "not a member");

        unlock(&mut broker, ANA, "one", &ana).unwrap();
        let unusable = json!({"publicKey": "00".repeat(32)});
        let violation = Err(ErrorCode::ProtocolViolation);
        assert_eq!(grant(&mut broker, to(RUI, &unusable)), violation);
        let granted = grant(&mut broker, to(RUI, &rui)).unwrap();
        assert_eq!(
            granted.as_object().unwrap().len(),
            1,
            "only the copy leaves"
        );
        let open = |broker: &mut Broker| {
            let request = json!({"caseId": CASE, "caseKeyVersion": 1,
                "wrappedKey": granted["wrappedKey"]});
            ask(broker, CASE_OPEN, request)
        };
        assert_eq!(open(&mut broker), refused, "it is not hers");
        unlock(&mut broker, RUI, "two", &rui).unwrap();
        let key = json!({"databaseKey": created["databaseKey"]});
        assert_eq!(open(&mut broker), Ok(key));
    }

    #[test]
    fn a_failed_unlock_keeps_the_previous_state() {
        let mut broker = installed();
        let ana = create(&mut broker, ANA, "one");
        let rui = create(&mut broker, RUI, "two");
        let mut downgraded = rui.clone();
        downgraded["kdfParams"] =
            json!(rui["kdfParams"].as_str().unwrap().replace("m=65536", "m=8"));

        let attempts = [
            (ANA, "wrong", &ana, ErrorCode::NotAuthenticated),
            (RUI, "one", &ana, ErrorCode::NotAuthenticated),
            (RUI, "two", &downgraded, ErrorCode::ProtocolViolation),
        ];
        for (user, password, key, expected) in attempts {
            assert_eq!(unlock(&mut broker, user, password, key), Err(expected));
            assert_eq!(unlocked(&broker), None);
        }

        unlock(&mut broker, ANA, "one", &ana).unwrap();
        let before = unlocked(&broker);
        assert!(before.is_some());
        for (user, password, key, expected) in attempts {
            assert_eq!(unlock(&mut broker, user, password, key), Err(expected));
            assert_eq!(unlocked(&broker), before);
        }
        broker.store.unavailable.set(true);
        assert_eq!(
            unlock(&mut broker, RUI, "two", &rui),
            Err(ErrorCode::KeyUnavailable)
        );
        assert_eq!(unlocked(&broker), before);
    }

    #[test]
    fn an_unavailable_store_is_not_a_missing_secret() {
        let mut broker = Identities::new(Memory::default());
        broker.store.unavailable.set(true);
        for create in [false, true] {
            assert_eq!(storage(&mut broker, create), Err(ErrorCode::KeyUnavailable));
        }
        assert!(broker.store.names().is_empty());
    }

    #[test]
    fn invalid_payloads_violate_the_protocol() {
        let mut broker = installed();
        let key = create(&mut broker, ANA, "one");
        let altered = |field: &str, value: Value| {
            let mut key = key.clone();
            key[field] = value;
            json!({"userId": ANA, "keyVersion": 1, "password": "one", "key": key})
        };
        let public_key = key["publicKey"].as_str().unwrap();
        let cases = [
            (STORAGE_UNLOCK, json!({})),
            (STORAGE_UNLOCK, json!({"createIfMissing": true, "other": 1})),
            (
                USER_CREATE_KEY,
                json!({"userId": "ana", "keyVersion": 1, "password": "one"}),
            ),
            (
                USER_CREATE_KEY,
                json!({"userId": ANA, "keyVersion": -1, "password": "one"}),
            ),
            (VAULT_UNLOCK, json!({"userId": ANA})),
            (VAULT_UNLOCK, altered("publicKey", json!("zz"))),
            (VAULT_UNLOCK, altered("publicKey", json!(public_key[2..]))),
            (
                VAULT_UNLOCK,
                altered("publicKey", json!(format!("{}AB", &public_key[2..]))),
            ),
            (VAULT_UNLOCK, altered("wrappedPrivateKey", json!("00"))),
            (VAULT_UNLOCK, altered("kdfParams", json!(""))),
            (VAULT_LOCK, json!({"userId": ANA})),
            (RECOVERY_CREATE_KEY, json!({"userId": ANA})),
            (RECOVERY_CHECK_KEY, json!({"publicKey": "00", "code": "x"})),
            (
                CASE_CREATE_KEY,
                json!({"caseId": ANA, "recipients": [
                    {"id": ANA, "keyVersion": 1, "publicKey": "00".repeat(32)}]}),
            ),
            (CASE_GRANT, json!({"caseId": ANA})),
            ("case.unknown", json!({})),
        ];
        for (kind, payload) in cases {
            assert_eq!(
                ask(&mut broker, kind, payload.clone()),
                Err(ErrorCode::ProtocolViolation),
                "{kind} {payload}"
            );
        }
    }
}
