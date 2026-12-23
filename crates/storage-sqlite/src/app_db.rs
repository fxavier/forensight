//! `app.db`: contas, limite de tentativas e auditoria administrativa.

use std::{fs, io, path::Path};

use domain_custody::{Break, Chain, GENESIS, Link, canonical};
use domain_identity::{DisplayName, Role, Throttle, Username};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::connection::{self, StorageError};

const MIGRATIONS: &[&str] = &[include_str!("../migrations/app/001.sql")];

const FILE: &str = "app.db";
/// Ficheiros do SQLite: se algum existir, a base já existiu.
const FILES: [&str; 3] = [FILE, "app.db-wal", "app.db-shm"];

/// Chave de um utilizador, opaca para a aplicação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredKey {
    pub version: u32,
    pub public_key: String,
    pub wrapped_private_key: String,
    pub kdf_params: String,
}

/// Conta ativa, com a chave em uso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub display_name: String,
    pub key: StoredKey,
}

#[derive(Debug)]
pub struct NewAccount<'a> {
    pub id: &'a str,
    pub username: &'a Username,
    pub display_name: &'a DisplayName,
    pub role: Role,
    pub key: &'a StoredKey,
}

/// Evento de auditoria, ainda sem lugar na cadeia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub actor_id: Option<String>,
    pub action: &'static str,
    /// Conta a que o evento diz respeito.
    pub target_user: Option<String>,
    pub payload: Value,
    /// RFC 3339, em UTC.
    pub occurred_at: String,
}

pub struct AppDb {
    connection: Connection,
}

impl AppDb {
    /// Se já houve uma `app.db` em `folder`, mesmo que incompleta.
    ///
    /// # Errors
    /// Se não for possível consultar a pasta: na dúvida, ninguém pode criar outra base.
    pub fn exists(folder: &Path) -> io::Result<bool> {
        for file in FILES {
            if folder.join(file).try_exists()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Abre a base de `folder` com uma chave de 32 bytes em hexadecimal. Só a cria se `create`.
    ///
    /// # Errors
    /// Se a chave não servir, se a base for mais recente do que o produto ou se o disco falhar.
    pub fn open(folder: &Path, key: &str, create: bool) -> Result<Self, StorageError> {
        if create {
            fs::create_dir_all(folder).map_err(|_| StorageError::Failed(None))?;
        }
        let connection = connection::open(&folder.join(FILE), key, create, MIGRATIONS)?;
        Ok(Self { connection })
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn has_accounts(&self) -> Result<bool, StorageError> {
        Ok(has_accounts(&self.connection)?)
    }

    /// Cria a primeira conta e o evento, numa só transação.
    ///
    /// # Errors
    /// [`StorageError::AlreadyInitialised`] se já houver uma conta, mesmo criada por outra
    /// instância; ou se a escrita falhar.
    pub fn create_first_account(
        &mut self,
        account: &NewAccount<'_>,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            if has_accounts(transaction)? {
                return Err(StorageError::AlreadyInitialised);
            }
            transaction.execute(
                "INSERT INTO user (id, username, display_name, role, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    account.id,
                    account.username.as_str(),
                    account.display_name.as_str(),
                    account.role.as_str(),
                    event.occurred_at,
                ],
            )?;
            transaction.execute(
                "INSERT INTO user_key
                   (user_id, version, public_key, wrapped_private_key, kdf_params, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    account.id,
                    account.key.version,
                    account.key.public_key,
                    account.key.wrapped_private_key,
                    account.key.kdf_params,
                    event.occurred_at,
                ],
            )?;
            append(transaction, event)
        })
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn account_by_username(&self, name: &Username) -> Result<Option<Account>, StorageError> {
        self.account("user.username = ?1", name.as_str())
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn account_by_id(&self, id: &str) -> Result<Option<Account>, StorageError> {
        self.account("user.id = ?1", id)
    }

    /// Uma conta qualquer, para gastar o mesmo tempo quando o nome não existe.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn any_account(&self) -> Result<Option<Account>, StorageError> {
        self.account("?1 = ''", "")
    }

    fn account(&self, condition: &str, value: &str) -> Result<Option<Account>, StorageError> {
        let query = format!(
            "SELECT user.id, display_name, version, public_key, wrapped_private_key, kdf_params
             FROM user JOIN user_key ON user_key.user_id = user.id
             WHERE user.enabled = 1 AND user_key.revoked_at IS NULL AND {condition} LIMIT 1"
        );
        Ok(self
            .connection
            .query_row(&query, [value], read_account)
            .optional()?)
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn throttle(&self, user_id: &str) -> Result<Throttle, StorageError> {
        let found = self
            .connection
            .query_row(
                "SELECT failures, last_failure_at FROM login_throttle WHERE user_id = ?1",
                [user_id],
                |row| {
                    Ok(Throttle {
                        failures: row.get(0)?,
                        last_failure_at: row.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(found.unwrap_or_default())
    }

    /// Guarda as falhas de uma conta com os eventos, numa só transação. Sem falhas, limpa-as.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn set_throttle(
        &mut self,
        user_id: &str,
        throttle: Throttle,
        events: &[AuditEvent],
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            if throttle.failures == 0 {
                transaction.execute("DELETE FROM login_throttle WHERE user_id = ?1", [user_id])?;
            } else {
                transaction.execute(
                    "INSERT INTO login_throttle (user_id, failures, last_failure_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT (user_id) DO UPDATE
                     SET failures = excluded.failures, last_failure_at = excluded.last_failure_at",
                    params![user_id, throttle.failures, throttle.last_failure_at],
                )?;
            }
            append_all(transaction, events)
        })
    }

    /// Acrescenta eventos, sem outra mudança de estado: ou todos ou nenhum.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn append(&mut self, events: &[AuditEvent]) -> Result<(), StorageError> {
        self.write(|transaction| append_all(transaction, events))
    }

    /// Confirma a cadeia de auditoria. O segundo resultado diz onde ela se parte.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn verify_audit(&self) -> Result<Result<(), Break>, StorageError> {
        Ok(Chain::audit().verify(self.audit_events()?))
    }

    /// Eventos de auditoria, por ordem.
    ///
    /// # Errors
    /// Se a leitura falhar.
    // ponytail: lê tudo para a memória; passar a ler por partes se a auditoria crescer muito.
    pub fn audit_events(&self) -> Result<Vec<Link>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT seq, actor_id, action, target_type, target_id, payload_jcs, occurred_at,
                    prev_hash, event_hash
             FROM audit_event ORDER BY seq",
        )?;
        let events = query.query_map([], read_link)?.collect::<Result<_, _>>()?;
        Ok(events)
    }

    fn write<T>(
        &mut self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        // `Immediate`: o que se lê para decidir não muda até ao commit.
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = work(&transaction)?;
        transaction.commit()?;
        Ok(result)
    }
}

fn has_accounts(connection: &Connection) -> rusqlite::Result<bool> {
    connection.query_row("SELECT EXISTS (SELECT 1 FROM user)", [], |row| row.get(0))
}

fn read_account(row: &Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: row.get(0)?,
        display_name: row.get(1)?,
        key: StoredKey {
            version: row.get(2)?,
            public_key: row.get(3)?,
            wrapped_private_key: row.get(4)?,
            kdf_params: row.get(5)?,
        },
    })
}

const TARGET_USER: &str = "USER";

/// Tudo o que o hash de um evento cobre, além do número e do evento anterior.
fn content(
    actor_id: Option<&str>,
    action: &str,
    target: (Option<&str>, Option<&str>),
    payload: &Value,
    occurred_at: &str,
) -> Value {
    json!({
        "actorId": actor_id,
        "action": action,
        "targetType": target.0,
        "targetId": target.1,
        "payload": payload,
        "occurredAt": occurred_at,
    })
}

fn append_all(transaction: &Transaction<'_>, events: &[AuditEvent]) -> Result<(), StorageError> {
    events
        .iter()
        .try_for_each(|event| append(transaction, event))
}

fn append(transaction: &Transaction<'_>, event: &AuditEvent) -> Result<(), StorageError> {
    let last = transaction
        .query_row(
            "SELECT seq, event_hash FROM audit_event ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (last_seq, prev_hash): (i64, String) = last.unwrap_or((0, GENESIS.to_owned()));
    let seq = last_seq + 1;

    let target_id = event.target_user.as_deref();
    let target_type = target_id.map(|_| TARGET_USER);
    let content = content(
        event.actor_id.as_deref(),
        event.action,
        (target_type, target_id),
        &event.payload,
        &event.occurred_at,
    );
    let not_canonical = |_| StorageError::Failed(None);
    let event_hash = Chain::audit()
        .hash(seq, &content, &prev_hash)
        .map_err(not_canonical)?;
    transaction.execute(
        "INSERT INTO audit_event
           (seq, actor_id, action, target_type, target_id, payload_jcs, prev_hash, event_hash, occurred_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            seq,
            event.actor_id,
            event.action,
            target_type,
            target_id,
            canonical(&event.payload).map_err(not_canonical)?,
            prev_hash,
            event_hash,
            event.occurred_at,
        ],
    )?;
    Ok(())
}

fn read_link(row: &Row<'_>) -> rusqlite::Result<Link> {
    let actor_id: Option<String> = row.get(1)?;
    let action: String = row.get(2)?;
    let target_type: Option<String> = row.get(3)?;
    let target_id: Option<String> = row.get(4)?;
    let payload: String = row.get(5)?;
    let occurred_at: String = row.get(6)?;
    // Um texto que já não seja a forma canónica foi alterado: fica como texto, e o hash falha.
    let payload = serde_json::from_str(&payload)
        .ok()
        .filter(|value| canonical(value).as_ref() == Ok(&payload))
        .unwrap_or(Value::String(payload));
    Ok(Link {
        seq: row.get(0)?,
        payload: content(
            actor_id.as_deref(),
            &action,
            (target_type.as_deref(), target_id.as_deref()),
            &payload,
            &occurred_at,
        ),
        prev_hash: row.get(7)?,
        event_hash: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use domain_custody::BreakKind;

    use super::*;

    const KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const USER: &str = "0194f2c0-7a8a-7b00-a000-000000000001";

    fn event(action: &'static str) -> AuditEvent {
        AuditEvent {
            actor_id: Some(USER.to_owned()),
            action,
            target_user: Some(USER.to_owned()),
            payload: json!({"b": 1, "a": "x"}),
            occurred_at: "2026-12-23T09:30:00Z".to_owned(),
        }
    }

    fn create(db: &mut AppDb, username: &str) -> Result<(), StorageError> {
        db.create_first_account(
            &NewAccount {
                id: USER,
                username: &Username::parse(username).unwrap(),
                display_name: &DisplayName::parse("Marca Visível").unwrap(),
                role: Role::Admin,
                key: &StoredKey {
                    version: 1,
                    public_key: "aa".to_owned(),
                    wrapped_private_key: "bb".to_owned(),
                    kdf_params: "p".to_owned(),
                },
            },
            &event("BOOTSTRAP"),
        )
    }

    fn database() -> (tempfile::TempDir, AppDb) {
        let folder = tempfile::tempdir().unwrap();
        let mut db = AppDb::open(folder.path(), KEY, true).unwrap();
        create(&mut db, "marcador").unwrap();
        (folder, db)
    }

    fn count(db: &AppDb, table: &str) -> i64 {
        let query = format!("SELECT COUNT(*) FROM {table}");
        db.connection
            .query_row(&query, [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn the_first_account_can_be_read_back() {
        let (_folder, db) = database();
        let name = Username::parse("MARCADOR").unwrap();
        let account = db.account_by_username(&name).unwrap().unwrap();
        assert_eq!(account.display_name, "Marca Visível");
        assert_eq!(db.account_by_id(USER), Ok(Some(account.clone())));
        assert_eq!(db.any_account(), Ok(Some(account)));
    }

    #[test]
    fn disabled_accounts_and_revoked_keys_cannot_be_used() {
        for change in [
            "UPDATE user SET enabled = 0",
            "UPDATE user_key SET revoked_at = '2026-12-23T09:30:00Z'",
        ] {
            let (_folder, db) = database();
            db.connection.execute_batch(change).unwrap();
            assert_eq!(db.account_by_id(USER), Ok(None), "{change}");
            assert_eq!(db.has_accounts(), Ok(true));
        }
    }

    #[test]
    fn only_one_first_account_even_from_two_instances() {
        let folder = tempfile::tempdir().unwrap();
        let mut one = AppDb::open(folder.path(), KEY, true).unwrap();
        let mut other = AppDb::open(folder.path(), KEY, false).unwrap();
        create(&mut one, "primeira").unwrap();
        assert_eq!(
            create(&mut other, "segunda"),
            Err(StorageError::AlreadyInitialised)
        );
        assert_eq!((count(&one, "user"), count(&one, "audit_event")), (1, 1));
    }

    #[test]
    fn an_account_without_its_event_is_never_kept() {
        let (_folder, mut db) = database();
        db.connection
            .execute_batch(
                "CREATE TRIGGER fail BEFORE INSERT ON audit_event WHEN NEW.action = 'LOGIN_FAILED'
                 BEGIN SELECT RAISE(ABORT, 'x'); END;",
            )
            .unwrap();
        let failed = Throttle::default().after_failure(1);
        assert!(
            db.set_throttle(USER, failed, &[event("LOGIN_FAILED")])
                .is_err()
        );
        assert_eq!(db.throttle(USER), Ok(Throttle::default()));
    }

    #[test]
    fn the_throttle_survives_reopening() {
        let (folder, mut db) = database();
        let failed = Throttle::default().after_failure(5).after_failure(7);
        db.set_throttle(USER, failed, &[]).unwrap();
        drop(db);
        let mut db = AppDb::open(folder.path(), KEY, false).unwrap();
        assert_eq!(db.throttle(USER), Ok(failed));
        db.set_throttle(USER, Throttle::default(), &[]).unwrap();
        assert_eq!(count(&db, "login_throttle"), 0);
    }

    #[test]
    fn any_sqlite_file_counts_as_an_existing_database() {
        for file in FILES {
            let folder = tempfile::tempdir().unwrap();
            assert!(!AppDb::exists(folder.path()).unwrap());
            fs::write(folder.path().join(file), "").unwrap();
            assert!(AppDb::exists(folder.path()).unwrap(), "{file}");
        }
    }

    /// A criação foi interrompida antes da primeira migração.
    #[test]
    fn an_empty_file_is_completed_on_the_next_start() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(FILE), "").unwrap();
        let mut db = AppDb::open(folder.path(), KEY, false).unwrap();
        assert_eq!(db.has_accounts(), Ok(false));
        create(&mut db, "marcador").unwrap();
    }

    /// DB-001, para o que esta base guarda.
    #[test]
    fn nothing_is_written_in_clear() {
        let (folder, _db) = database();
        let mut files = 0;
        for entry in fs::read_dir(folder.path()).unwrap() {
            let path = entry.unwrap().path();
            let bytes = fs::read(&path).unwrap();
            for marker in ["marcador", "Marca Vis", "BOOTSTRAP", "SQLite format", USER] {
                let found = bytes
                    .windows(marker.len())
                    .any(|part| part == marker.as_bytes());
                assert!(!found, "{marker} in {path:?}");
            }
            files += 1;
        }
        // Com a base aberta, para incluir o -wal e o -shm.
        assert_eq!(files, 3);
    }

    #[test]
    fn audit_events_can_only_be_appended() {
        let (_folder, mut db) = database();
        db.append(&[event("LOGOUT")]).unwrap();
        let hash: String = db
            .connection
            .query_row(
                "SELECT event_hash FROM audit_event WHERE seq = 2",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let insert = |verb: &str, seq: &str, prev: &str| {
            format!(
                "{verb} INTO audit_event (seq, action, payload_jcs, prev_hash, event_hash, occurred_at)
                 VALUES ({seq}, 'X', '{{}}', '{prev}', 'h', 't')"
            )
        };
        for refused in [
            "UPDATE audit_event SET action = 'X' WHERE seq = 1".to_owned(),
            "DELETE FROM audit_event WHERE seq = 2".to_owned(),
            insert("INSERT", "4", &hash),
            insert("INSERT", "2", &hash),
            insert("INSERT OR REPLACE", "2", GENESIS),
            insert("INSERT", "NULL", &hash),
            insert("INSERT", "3", GENESIS),
        ] {
            assert!(db.connection.execute_batch(&refused).is_err(), "{refused}");
        }
        db.connection
            .execute_batch(&insert("INSERT", "3", &hash))
            .unwrap();
        assert_eq!(count(&db, "audit_event"), 3);
    }

    #[test]
    fn tampering_with_any_column_is_located() {
        for change in [
            "UPDATE audit_event SET actor_id = NULL WHERE seq = 2",
            "UPDATE audit_event SET action = 'X' WHERE seq = 2",
            "UPDATE audit_event SET target_type = 'X' WHERE seq = 2",
            "UPDATE audit_event SET target_id = 'X' WHERE seq = 2",
            "UPDATE audit_event SET payload_jcs = '{}' WHERE seq = 2",
            "UPDATE audit_event SET payload_jcs = '{\"b\":1,\"a\":\"x\"}' WHERE seq = 2",
            "UPDATE audit_event SET payload_jcs = 'x' WHERE seq = 2",
            "UPDATE audit_event SET occurred_at = 'X' WHERE seq = 2",
            "UPDATE audit_event SET prev_hash = 'X' WHERE seq = 2",
            "UPDATE audit_event SET event_hash = 'X' WHERE seq = 2",
        ] {
            assert_eq!(tamper(change), Err((2, BreakKind::Altered)), "{change}");
        }
        let removed = tamper("DELETE FROM audit_event WHERE seq = 2");
        assert_eq!(removed, Err((2, BreakKind::Missing)));
        assert_eq!(tamper(""), Ok(()));
    }

    /// Altera uma cadeia de três eventos como faria quem removesse os triggers.
    fn tamper(change: &str) -> Result<(), (i64, BreakKind)> {
        let (_folder, mut db) = database();
        db.append(&[event("LOGOUT")]).unwrap();
        db.append(&[event("LOGOUT")]).unwrap();
        db.connection
            .execute_batch(
                "DROP TRIGGER audit_event_no_update; DROP TRIGGER audit_event_no_delete;",
            )
            .unwrap();
        db.connection.execute_batch(change).unwrap();
        db.verify_audit()
            .unwrap()
            .map_err(|found| (found.seq, found.kind))
    }
}
