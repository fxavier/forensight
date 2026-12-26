//! `app.db`: contas, limite de tentativas e auditoria administrativa.

use std::{fs, io, path::Path};

use domain_custody::{Break, Chain, Link, canonical};
use domain_identity::{DisplayName, Role, Throttle, Username};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde_json::{Value, json};

use crate::{
    connection::{self, StorageError},
    ledger,
};

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/app/001.sql"),
    include_str!("../migrations/app/002.sql"),
    include_str!("../migrations/app/003.sql"),
    include_str!("../migrations/app/004.sql"),
    include_str!("../migrations/app/005.sql"),
    include_str!("../migrations/app/006.sql"),
];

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

/// O que prova quem é o dono de uma conta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// Chave em uso, e se já foi verificada presencialmente.
    Key { key: StoredKey, verified: bool },
    /// Verificador da palavra-passe temporária. Ainda não há chave.
    Temporary(String),
}

/// Conta ativa em que se pode entrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub display_name: String,
    pub role: Role,
    pub credential: Credential,
}

/// Primeira conta.
#[derive(Debug)]
pub struct NewAccount<'a> {
    pub id: &'a str,
    pub username: &'a Username,
    pub display_name: &'a DisplayName,
    pub role: Role,
    pub key: &'a StoredKey,
}

#[derive(Debug)]
pub struct TemporaryPassword<'a> {
    pub verifier: &'a str,
    /// Milissegundos desde 1970.
    pub expires_at: i64,
}

/// Conta criada por outra pessoa, ainda sem chave.
#[derive(Debug)]
pub struct NewUser<'a> {
    pub id: &'a str,
    pub username: &'a Username,
    pub display_name: &'a DisplayName,
    pub role: Role,
    pub password: TemporaryPassword<'a>,
    pub issued_by: &'a str,
}

/// Uma conta, em qualquer estado, como aparece na lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRecord {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: Role,
    pub enabled: bool,
    pub key: Option<StoredPublicKey>,
    /// Milissegundos desde 1970. `None` se não houver palavra-passe temporária por usar.
    pub temporary_password_expires_at: Option<i64>,
}

/// A parte de uma chave em uso que se pode mostrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPublicKey {
    pub version: u32,
    pub public_key: String,
    /// Nome de quem a verificou, com o nome de utilizador, que é único, e quando.
    pub verification: Option<(String, String)>,
}

/// A chave de recuperação, sem a parte privada, que nunca está na máquina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryRecord {
    pub id: String,
    pub public_key: String,
    /// Nome de quem a gerou, com o nome de utilizador.
    pub created_by: String,
    pub created_at: String,
    pub tested_at: Option<String>,
}

/// Quem recebe uma cópia da chave de um caso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient {
    User,
    Recovery,
}

impl Recipient {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => "USER",
            Self::Recovery => "RECOVERY",
        }
    }
}

/// Cópia cifrada da chave de um caso novo, opaca para a aplicação.
#[derive(Debug)]
pub struct NewCaseCopy {
    pub recipient: Recipient,
    pub recipient_id: String,
    pub recipient_key_version: u32,
    pub wrapped_key: String,
}

#[derive(Debug)]
pub struct NewCase<'a> {
    pub id: &'a str,
    pub number: &'a str,
    pub key_version: u32,
    pub copies: &'a [NewCaseCopy],
}

/// O que a `app.db` sabe de um caso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseEntry {
    pub id: String,
    pub number: String,
    pub status: String,
}

/// Um caso e a cópia com que um membro o abre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseCopy {
    pub case: CaseEntry,
    pub key_version: u32,
    pub wrapped_key: String,
}

/// Mudança num caso já registado.
#[derive(Debug)]
pub enum CaseChange<'a> {
    Status(&'a str),
    /// Nova cópia de um membro, com a versão da chave do caso. Substitui uma que já tenha.
    Grant(&'a NewCaseCopy, u32),
    /// Utilizador que deixa de ter acesso.
    Revoke(&'a str),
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

/// O que diz se há licença (ADR-024). Os tempos são milissegundos desde 1970.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub id: String,
    /// Quando se criou a primeira conta, pela auditoria: a data de outra, criada depois com o relógio
    /// atrasado, não conta. `None` se ainda não houver nenhuma.
    pub started_at: Option<i64>,
    pub latest_seen: i64,
    /// O ficheiro da licença, tal como veio.
    pub licence: Option<String>,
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

    /// # Errors
    /// Se a leitura falhar.
    pub fn installation(&self) -> Result<Installation, StorageError> {
        let installation = self.connection.query_row(
            "SELECT id,
                    (SELECT unixepoch(occurred_at) * 1000 FROM audit_event
                     WHERE action = 'BOOTSTRAP' ORDER BY seq LIMIT 1),
                    latest_seen, licence
             FROM installation",
            [],
            |row| {
                Ok(Installation {
                    id: row.get(0)?,
                    started_at: row.get(1)?,
                    latest_seen: row.get(2)?,
                    licence: row.get(3)?,
                })
            },
        )?;
        Ok(installation)
    }

    /// Guarda a hora mais tardia que se viu. Uma anterior à que lá está não muda nada.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn saw(&mut self, now: i64) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                "UPDATE installation SET latest_seen = ?1 WHERE latest_seen < ?1",
                [now],
            )?;
            Ok(())
        })
    }

    /// Guarda uma licença, já confirmada, em vez da anterior.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn set_licence(&mut self, text: &str, event: &AuditEvent) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute("UPDATE installation SET licence = ?1", [text])?)?;
            append(transaction, event)
        })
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
            insert_key(transaction, account.id, account.key, &event.occurred_at)?;
            append(transaction, event)
        })
    }

    /// Cria uma conta com palavra-passe temporária.
    ///
    /// # Errors
    /// [`StorageError::UsernameTaken`] se o nome já existir, mesmo numa conta desativada; ou se a
    /// escrita falhar.
    pub fn create_user(
        &mut self,
        user: &NewUser<'_>,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            let taken = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM user WHERE username = ?1)",
                [user.username.as_str()],
                |row| row.get(0),
            )?;
            if taken {
                return Err(StorageError::UsernameTaken);
            }
            transaction.execute(
                "INSERT INTO user (id, username, display_name, role, created_at,
                   temp_password_verifier, temp_password_expires_at, credentials_issued_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    user.id,
                    user.username.as_str(),
                    user.display_name.as_str(),
                    user.role.as_str(),
                    event.occurred_at,
                    user.password.verifier,
                    user.password.expires_at,
                    user.issued_by,
                ],
            )?;
            append(transaction, event)
        })
    }

    /// Apaga a palavra-passe temporária de uma conta, por ter sido usada, e as suas falhas.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se já não existir; ou se a escrita falhar.
    pub fn use_temporary_password(
        &mut self,
        user_id: &str,
        events: &[AuditEvent],
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute(
                "UPDATE user SET temp_password_verifier = NULL, temp_password_expires_at = NULL
                 WHERE id = ?1 AND enabled = 1 AND temp_password_verifier IS NOT NULL",
                [user_id],
            )?)?;
            clear_throttle(transaction, user_id)?;
            append_all(transaction, events)
        })
    }

    /// Contas com palavra-passe temporária por usar, e o prazo de cada uma.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn temporary_passwords(&self) -> Result<Vec<(String, i64)>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT id, temp_password_expires_at FROM user
             WHERE temp_password_expires_at IS NOT NULL",
        )?;
        let found = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }

    /// Encurta o prazo de uma palavra-passe temporária. Nunca o prolonga.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn shorten_temporary_password(
        &mut self,
        user_id: &str,
        expires_at: i64,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                "UPDATE user SET temp_password_expires_at = ?2
                 WHERE id = ?1 AND temp_password_expires_at > ?2",
                params![user_id, expires_at],
            )?;
            Ok(())
        })
    }

    /// Apaga as palavras-passe temporárias cujo prazo acabou, com um evento por conta.
    ///
    /// # Errors
    /// Se a leitura ou a escrita falhar.
    pub fn expire_temporary_passwords(
        &mut self,
        now_ms: i64,
        event: impl Fn(String) -> AuditEvent,
    ) -> Result<(), StorageError> {
        const EXPIRED: &str = "temp_password_expires_at <= ?1";
        // Quase sempre não há nada, e assim não se escreve no disco.
        let any = format!("SELECT EXISTS (SELECT 1 FROM user WHERE {EXPIRED})");
        if !self
            .connection
            .query_row(&any, [now_ms], |row| row.get(0))?
        {
            return Ok(());
        }
        self.write(|transaction| {
            let expired: Vec<String> = transaction
                .prepare(&format!("SELECT id FROM user WHERE {EXPIRED} ORDER BY id"))?
                .query_map([now_ms], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            transaction.execute(
                &format!(
                    "UPDATE user SET temp_password_verifier = NULL, temp_password_expires_at = NULL
                     WHERE {EXPIRED}"
                ),
                [now_ms],
            )?;
            expired
                .into_iter()
                .try_for_each(|user_id| append(transaction, &event(user_id)))
        })
    }

    /// Versão da próxima chave de uma conta. As revogadas também contam.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn next_key_version(&self, user_id: &str) -> Result<u32, StorageError> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM user_key WHERE user_id = ?1",
            [user_id],
            |row| row.get(0),
        )?)
    }

    /// Guarda a chave nova de uma conta, por verificar.
    ///
    /// # Errors
    /// Se a conta já tiver uma chave em uso ou se a escrita falhar.
    pub fn add_key(
        &mut self,
        user_id: &str,
        key: &StoredKey,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            insert_key(transaction, user_id, key, &event.occurred_at)?;
            append(transaction, event)
        })
    }

    /// Marca a chave em uso de `user_id` como verificada, e limpa as falhas de quem a verificou.
    ///
    /// Quem verifica tem de ter a própria chave verificada, se houver outra pessoa nessas condições
    /// que o possa fazer. Sem isto, bastava a um administrador criar uma segunda conta para si. A
    /// exceção existe porque a primeira verificação não pode vir de ninguém verificado.
    ///
    /// Também não serve quem criou a conta de quem criou esta, e assim por diante: senão, bastava
    /// criar a conta através de outra conta de administrador.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se `verifier` não puder verificar esta chave, por essa razão ou
    /// por ser o dono ou estar na cadeia de quem lhe criou ou repôs a conta, ou se a chave já não estiver em uso ou
    /// por verificar; ou se a escrita falhar.
    pub fn verify_key(
        &mut self,
        user_id: &str,
        version: u32,
        verifier: &str,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute(
                // `UNION` e não `UNION ALL`: repor contas pode fechar a cadeia num ciclo.
                "WITH RECURSIVE issuer (id) AS (
                   SELECT issuer_id FROM account_issuer WHERE user_id = ?1
                   UNION
                   SELECT issuer_id FROM account_issuer JOIN issuer ON user_id = issuer.id)
                 UPDATE user_key SET verified_by = ?3, verified_at = ?4
                 WHERE user_id = ?1 AND version = ?2 AND user_id <> ?3
                   AND revoked_at IS NULL AND verified_by IS NULL
                   AND ?3 NOT IN (SELECT id FROM issuer)
                   AND (
                     EXISTS (SELECT 1 FROM user_key AS own
                       WHERE own.user_id = ?3 AND own.revoked_at IS NULL
                         AND own.verified_by IS NOT NULL)
                     OR NOT EXISTS (SELECT 1 FROM user_key AS other
                       JOIN user ON user.id = other.user_id
                       WHERE user.enabled = 1 AND other.revoked_at IS NULL
                         AND other.verified_by IS NOT NULL AND user.id <> ?1
                         AND user.id NOT IN (SELECT id FROM issuer)))",
                params![user_id, version, verifier, event.occurred_at],
            )?)?;
            clear_throttle(transaction, verifier)?;
            append(transaction, event)
        })
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn recovery_key(&self) -> Result<Option<RecoveryRecord>, StorageError> {
        Ok(self
            .connection
            .query_row(
                "SELECT recovery_recipient.id, public_key,
                        user.display_name || ' (' || user.username || ')',
                        recovery_recipient.created_at, tested_at
                 FROM recovery_recipient JOIN user ON user.id = created_by",
                [],
                |row| {
                    Ok(RecoveryRecord {
                        id: row.get(0)?,
                        public_key: row.get(1)?,
                        created_by: row.get(2)?,
                        created_at: row.get(3)?,
                        tested_at: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Chave para que se cifra a chave de cada caso novo. `None` enquanto não houver uma
    /// chave de recuperação testada, e sem ela não se cria nenhum caso (KEY-004).
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn case_recovery_key(&self) -> Result<Option<RecoveryRecord>, StorageError> {
        Ok(self.recovery_key()?.filter(|key| key.tested_at.is_some()))
    }

    /// Número a seguir ao do último caso cujo número começa por `prefix`.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn next_case(&self, prefix: &str) -> Result<u32, StorageError> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(MAX(CAST(substr(case_number, length(?1) + 1) AS INTEGER)), 0) + 1
             FROM case_directory WHERE substr(case_number, 1, length(?1)) = ?1",
            [prefix],
            |row| row.get(0),
        )?)
    }

    /// Regista um caso novo, já com a sua `case.db`, e as cópias da chave.
    ///
    /// # Errors
    /// Se o número já existir ou se a escrita falhar.
    pub fn create_case(
        &mut self,
        case: &NewCase<'_>,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                "INSERT INTO case_directory (id, case_number, status, created_at)
                 VALUES (?1, ?2, 'OPEN', ?3)",
                [case.id, case.number, &event.occurred_at],
            )?;
            for copy in case.copies {
                insert_copy(
                    transaction,
                    case.id,
                    case.key_version,
                    copy,
                    &event.occurred_at,
                )?;
            }
            append(transaction, event)
        })
    }

    /// O número com que um caso recuperado fica na lista. O que ele traz pode já ser de outro caso
    /// daqui, e não muda, porque está na custódia: só na lista leva `-R2`, `-R3`, e por aí fora.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn listed_number(&self, case_id: &str, number: &str) -> Result<String, StorageError> {
        let listed = |query: &str, value: &str| {
            self.connection
                .query_row(query, [value], |row| row.get::<_, String>(0))
                .optional()
        };
        let by_id = "SELECT case_number FROM case_directory WHERE id = ?1";
        if let Some(known) = listed(by_id, case_id)? {
            return Ok(known);
        }
        let by_number = "SELECT case_number FROM case_directory WHERE case_number = ?1";
        let mut free = number.to_owned();
        let mut copy = 1;
        while listed(by_number, &free)?.is_some() {
            copy += 1;
            free = format!("{number}-R{copy}");
        }
        Ok(free)
    }

    /// A cópia da chave de um caso daqui para esta chave de recuperação.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn recovery_copy(
        &self,
        case_id: &str,
        recovery_id: &str,
    ) -> Result<Option<CaseCopy>, StorageError> {
        Ok(self
            .connection
            .query_row(
                "SELECT id, case_number, status, key_version, wrapped_key
                 FROM case_directory JOIN wrapped_case_key ON case_id = id
                 WHERE id = ?1 AND recipient_id = ?2 AND recipient_kind = 'RECOVERY'
                   AND revoked_at IS NULL",
                [case_id, recovery_id],
                read_copy,
            )
            .optional()?)
    }

    /// Regista um caso recuperado, que pode vir de outra instalação, e as cópias da chave que o
    /// voltam a abrir. O número é o de [`Self::listed_number`].
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn recover_case(
        &mut self,
        case: &NewCase<'_>,
        status: &str,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                "INSERT INTO case_directory (id, case_number, status, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET status = excluded.status",
                [case.id, case.number, status, &event.occurred_at],
            )?;
            for copy in case.copies {
                replace_copy(
                    transaction,
                    case.id,
                    case.key_version,
                    copy,
                    &event.occurred_at,
                )?;
            }
            append(transaction, event)
        })
    }

    /// Muda o que a `app.db` sabe de um caso.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso não existir ou se não houver cópia para revogar; ou se
    /// a escrita falhar.
    pub fn change_case(
        &mut self,
        case_id: &str,
        change: &CaseChange<'_>,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            let at = &event.occurred_at;
            match change {
                CaseChange::Status(status) => one(transaction.execute(
                    "UPDATE case_directory SET status = ?2 WHERE id = ?1",
                    [case_id, status],
                )?)?,
                CaseChange::Grant(copy, key_version) => {
                    replace_copy(transaction, case_id, *key_version, copy, at)?;
                }
                CaseChange::Revoke(user_id) => {
                    let revoked = transaction.execute(
                        "UPDATE wrapped_case_key SET revoked_at = ?3
                         WHERE case_id = ?1 AND recipient_id = ?2 AND recipient_kind = 'USER'
                           AND revoked_at IS NULL",
                        [case_id, user_id, at],
                    )?;
                    if revoked == 0 {
                        return Err(StorageError::Conflict);
                    }
                }
            }
            append(transaction, event)
        })
    }

    /// Utilizadores com uma cópia por revogar da chave de um caso, e a versão da chave de cada um
    /// para que foi cifrada. Só serve a quem ainda usa essa versão.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn case_users(&self, case_id: &str) -> Result<Vec<(String, u32)>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT DISTINCT recipient_id, recipient_key_version FROM wrapped_case_key
             WHERE case_id = ?1 AND recipient_kind = 'USER' AND revoked_at IS NULL
             ORDER BY recipient_id",
        )?;
        let users = query.query_map([case_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(users.collect::<Result<_, _>>()?)
    }

    /// Números dos casos de um utilizador, por ordem.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn cases_of(&self, user_id: &str) -> Result<Vec<String>, StorageError> {
        self.texts(
            "SELECT DISTINCT case_number FROM case_directory JOIN wrapped_case_key ON case_id = id
             WHERE recipient_id = ?1 AND recipient_kind = 'USER' AND revoked_at IS NULL
             ORDER BY case_number",
            user_id,
        )
    }

    /// Números dos casos de um utilizador que não têm outro responsável capaz de os abrir: com a
    /// conta ativa e uma cópia para a chave que usa agora.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn cases_without_other_manager(&self, user_id: &str) -> Result<Vec<String>, StorageError> {
        self.texts(
            "SELECT DISTINCT case_number FROM case_directory JOIN wrapped_case_key AS own
               ON own.case_id = case_directory.id
             WHERE own.recipient_id = ?1 AND own.recipient_kind = 'USER'
               AND own.revoked_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM wrapped_case_key AS other
                 JOIN user ON user.id = other.recipient_id
                 JOIN user_key ON user_key.user_id = user.id AND user_key.revoked_at IS NULL
                   AND user_key.version = other.recipient_key_version
                 WHERE other.case_id = case_directory.id AND other.revoked_at IS NULL
                   AND user.id <> ?1 AND user.enabled = 1 AND user.role = 'LAB_MANAGER')
             ORDER BY case_number",
            user_id,
        )
    }

    fn texts(&self, query: &str, value: &str) -> Result<Vec<String>, StorageError> {
        let mut query = self.connection.prepare(query)?;
        let texts = query.query_map([value], |row| row.get(0))?;
        Ok(texts.collect::<Result<_, _>>()?)
    }

    /// Todos os casos, por número: só o que se pode mostrar a quem não é membro.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn cases(&self) -> Result<Vec<CaseEntry>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT id, case_number, status FROM case_directory ORDER BY created_at DESC, id DESC",
        )?;
        let cases = query.query_map([], read_case)?.collect::<Result<_, _>>()?;
        Ok(cases)
    }

    /// Casos para que esta versão da chave de um utilizador tem uma cópia por revogar.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn case_copies(
        &self,
        user_id: &str,
        key_version: u32,
    ) -> Result<Vec<CaseCopy>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT id, case_number, status, key_version, wrapped_key
             FROM case_directory JOIN wrapped_case_key ON case_id = id
             WHERE recipient_id = ?1 AND recipient_key_version = ?2 AND recipient_kind = 'USER'
               AND revoked_at IS NULL
             ORDER BY created_at DESC, id DESC",
        )?;
        let copies = query
            .query_map(params![user_id, key_version], read_copy)?
            .collect::<Result<_, _>>()?;
        Ok(copies)
    }

    /// Guarda uma chave de recuperação nova, por testar, em vez de outra que nunca foi testada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se já houver uma testada; ou se a escrita falhar.
    pub fn create_recovery_key(
        &mut self,
        id: &str,
        public_key: &str,
        created_by: &str,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute("DELETE FROM recovery_recipient WHERE tested_at IS NULL", [])?;
            one(transaction.execute(
                "INSERT INTO recovery_recipient (id, public_key, created_by, created_at)
                 SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS (SELECT 1 FROM recovery_recipient)",
                params![id, public_key, created_by, event.occurred_at],
            )?)?;
            append(transaction, event)
        })
    }

    /// Marca a chave de recuperação como testada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se já não for esta ou já estiver testada; ou se a escrita falhar.
    pub fn mark_recovery_key_tested(
        &mut self,
        id: &str,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute(
                "UPDATE recovery_recipient SET tested_at = ?2 WHERE id = ?1 AND tested_at IS NULL",
                [id, &event.occurred_at],
            )?)?;
            append(transaction, event)
        })
    }

    /// Muda o perfil de uma conta ativa.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a conta não existir ou estiver desativada; ou se a escrita
    /// falhar.
    pub fn set_role(
        &mut self,
        user_id: &str,
        role: Role,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute(
                "UPDATE user SET role = ?2 WHERE id = ?1 AND enabled = 1",
                [user_id, role.as_str()],
            )?)?;
            append(transaction, event)
        })
    }

    /// Desativa uma conta, com a palavra-passe temporária que tiver. As chaves ficam, para a
    /// auditoria.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a conta não existir ou já estiver desativada; ou se a escrita
    /// falhar.
    pub fn disable_user(&mut self, user_id: &str, event: &AuditEvent) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute(
                "UPDATE user SET enabled = 0, temp_password_verifier = NULL,
                   temp_password_expires_at = NULL
                 WHERE id = ?1 AND enabled = 1",
                [user_id],
            )?)?;
            append(transaction, event)
        })
    }

    /// Repõe uma conta: revoga a chave, se houver, e fica à espera de uma palavra-passe nova.
    /// Também limpa as falhas, para que a temporária sirva já.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a conta não existir ou estiver desativada; ou se a escrita
    /// falhar.
    pub fn reset_user(
        &mut self,
        user_id: &str,
        password: &TemporaryPassword<'_>,
        reset_by: &str,
        event: &AuditEvent,
    ) -> Result<(), StorageError> {
        self.write(|transaction| {
            one(transaction.execute(
                "UPDATE user SET temp_password_verifier = ?2, temp_password_expires_at = ?3
                 WHERE id = ?1 AND enabled = 1",
                params![user_id, password.verifier, password.expires_at],
            )?)?;
            transaction.execute(
                "UPDATE user_key SET revoked_at = ?2 WHERE user_id = ?1 AND revoked_at IS NULL",
                [user_id, &event.occurred_at],
            )?;
            transaction.execute(
                "INSERT INTO account_reset (user_id, reset_by) VALUES (?1, ?2)
                 ON CONFLICT DO NOTHING",
                [user_id, reset_by],
            )?;
            clear_throttle(transaction, user_id)?;
            append(transaction, event)
        })
    }

    /// Todas as contas, por nome da pessoa.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn users(&self) -> Result<Vec<UserRecord>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT user.id, user.username, user.display_name, user.role, user.enabled,
                    user.temp_password_expires_at, version, public_key,
                    verifier.display_name || ' (' || verifier.username || ')', verified_at
             FROM user LEFT JOIN user_key
               ON user_key.user_id = user.id AND user_key.revoked_at IS NULL
             LEFT JOIN user AS verifier ON verifier.id = verified_by
             ORDER BY user.display_name, user.username",
        )?;
        let users = query.query_map([], read_user)?.collect::<Result<_, _>>()?;
        Ok(users)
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

    /// Uma conta qualquer com chave, para gastar o mesmo tempo quando o nome não existe.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn any_account(&self) -> Result<Option<Account>, StorageError> {
        self.account("?1 = '' AND version IS NOT NULL", "")
    }

    fn account(&self, condition: &str, value: &str) -> Result<Option<Account>, StorageError> {
        let query = format!(
            "SELECT id, display_name, role, version, public_key, wrapped_private_key, kdf_params,
                    verified_by IS NOT NULL, temp_password_verifier
             FROM user LEFT JOIN user_key
               ON user_key.user_id = user.id AND user_key.revoked_at IS NULL
             WHERE enabled = 1 AND (version IS NOT NULL OR temp_password_verifier IS NOT NULL)
               AND {condition} LIMIT 1"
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
                clear_throttle(transaction, user_id)?;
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
        ledger::write(&mut self.connection, work)
    }
}

fn has_accounts(connection: &Connection) -> rusqlite::Result<bool> {
    connection.query_row("SELECT EXISTS (SELECT 1 FROM user)", [], |row| row.get(0))
}

/// Uma mudança que tinha de encontrar exatamente uma linha.
fn one(changed: usize) -> Result<(), StorageError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(StorageError::Conflict)
    }
}

fn clear_throttle(transaction: &Transaction<'_>, user_id: &str) -> rusqlite::Result<()> {
    transaction
        .execute("DELETE FROM login_throttle WHERE user_id = ?1", [user_id])
        .map(|_| ())
}

fn insert_key(
    transaction: &Transaction<'_>,
    user_id: &str,
    key: &StoredKey,
    created_at: &str,
) -> rusqlite::Result<()> {
    transaction
        .execute(
            "INSERT INTO user_key
               (user_id, version, public_key, wrapped_private_key, kdf_params, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                user_id,
                key.version,
                key.public_key,
                key.wrapped_private_key,
                key.kdf_params,
                created_at,
            ],
        )
        .map(|_| ())
}

/// Quem foi retirado e volta a entrar já tem uma linha.
fn replace_copy(
    transaction: &Transaction<'_>,
    case_id: &str,
    key_version: u32,
    copy: &NewCaseCopy,
    granted_at: &str,
) -> rusqlite::Result<()> {
    transaction.execute(
        "DELETE FROM wrapped_case_key
         WHERE case_id = ?1 AND recipient_id = ?2 AND key_version = ?3",
        params![case_id, copy.recipient_id, key_version],
    )?;
    insert_copy(transaction, case_id, key_version, copy, granted_at)
}

fn insert_copy(
    transaction: &Transaction<'_>,
    case_id: &str,
    key_version: u32,
    copy: &NewCaseCopy,
    granted_at: &str,
) -> rusqlite::Result<()> {
    transaction
        .execute(
            "INSERT INTO wrapped_case_key (case_id, recipient_id, recipient_kind,
               recipient_key_version, key_version, wrapped_key, granted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                case_id,
                copy.recipient_id,
                copy.recipient.as_str(),
                copy.recipient_key_version,
                key_version,
                copy.wrapped_key,
                granted_at,
            ],
        )
        .map(|_| ())
}

fn read_copy(row: &Row<'_>) -> rusqlite::Result<CaseCopy> {
    Ok(CaseCopy {
        case: read_case(row)?,
        key_version: row.get(3)?,
        wrapped_key: row.get(4)?,
    })
}

fn read_role(row: &Row<'_>, column: usize) -> rusqlite::Result<Role> {
    let text: String = row.get(column)?;
    // O CHECK da tabela só deixa entrar perfis conhecidos.
    Role::parse(&text).ok_or(rusqlite::Error::InvalidQuery)
}

fn read_account(row: &Row<'_>) -> rusqlite::Result<Account> {
    let credential = match row.get(3)? {
        Some(version) => Credential::Key {
            key: StoredKey {
                version,
                public_key: row.get(4)?,
                wrapped_private_key: row.get(5)?,
                kdf_params: row.get(6)?,
            },
            verified: row.get(7)?,
        },
        None => Credential::Temporary(row.get(8)?),
    };
    Ok(Account {
        id: row.get(0)?,
        display_name: row.get(1)?,
        role: read_role(row, 2)?,
        credential,
    })
}

fn read_user(row: &Row<'_>) -> rusqlite::Result<UserRecord> {
    let version: Option<u32> = row.get(6)?;
    let key = version
        .map(|version| -> rusqlite::Result<_> {
            Ok(StoredPublicKey {
                version,
                public_key: row.get(7)?,
                verification: row.get::<_, Option<_>>(8)?.zip(row.get(9)?),
            })
        })
        .transpose()?;
    Ok(UserRecord {
        id: row.get(0)?,
        username: row.get(1)?,
        display_name: row.get(2)?,
        role: read_role(row, 3)?,
        enabled: row.get(4)?,
        temporary_password_expires_at: row.get(5)?,
        key,
    })
}

fn read_case(row: &Row<'_>) -> rusqlite::Result<CaseEntry> {
    Ok(CaseEntry {
        id: row.get(0)?,
        number: row.get(1)?,
        status: row.get(2)?,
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
    let (seq, prev_hash) = ledger::next(transaction, "audit_event")?;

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
    Ok(Link {
        seq: row.get(0)?,
        payload: content(
            actor_id.as_deref(),
            &action,
            (target_type.as_deref(), target_id.as_deref()),
            &ledger::read_payload(payload),
            &occurred_at,
        ),
        prev_hash: row.get(7)?,
        event_hash: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use domain_custody::{BreakKind, GENESIS};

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

    const OTHER: &str = "0194f2c0-7a8a-7b00-a000-000000000002";
    const THIRD: &str = "0194f2c0-7a8a-7b00-a000-000000000003";

    fn create_user(db: &mut AppDb, id: &str, username: &str) -> Result<(), StorageError> {
        create_user_by(db, USER, id, username)
    }

    fn create_user_by(
        db: &mut AppDb,
        issuer: &str,
        id: &str,
        username: &str,
    ) -> Result<(), StorageError> {
        db.create_user(
            &NewUser {
                id,
                username: &Username::parse(username).unwrap(),
                display_name: &DisplayName::parse("Rui").unwrap(),
                role: Role::Operator,
                password: TemporaryPassword {
                    verifier: "v",
                    expires_at: 100,
                },
                issued_by: issuer,
            },
            &event("USER_CREATED"),
        )
    }

    fn key(version: u32) -> StoredKey {
        StoredKey {
            version,
            public_key: "cc".to_owned(),
            wrapped_private_key: "dd".to_owned(),
            kdf_params: "p".to_owned(),
        }
    }

    fn reset(db: &mut AppDb, id: &str, by: &str) -> Result<(), StorageError> {
        let password = TemporaryPassword {
            verifier: "nova",
            expires_at: 200,
        };
        db.reset_user(id, &password, by, &event("USER_RESET"))
    }

    /// KEY-007.
    #[test]
    fn a_reset_revokes_the_key_and_keeps_it() {
        let (_folder, mut db) = database();
        create_user(&mut db, OTHER, "rui").unwrap();
        db.use_temporary_password(OTHER, &[]).unwrap();
        db.add_key(OTHER, &key(1), &event("PASSWORD_SET")).unwrap();
        let throttle = Throttle {
            failures: 9,
            last_failure_at: 1,
        };
        db.set_throttle(OTHER, throttle, &[]).unwrap();
        // Repetir, antes de a pessoa entrar, só troca a palavra-passe.
        for _ in 0..2 {
            reset(&mut db, OTHER, USER).unwrap();
            let account = db.account_by_id(OTHER).unwrap().unwrap();
            assert_eq!(account.credential, Credential::Temporary("nova".to_owned()));
            let pending = vec![(OTHER.to_owned(), 200)];
            assert_eq!(db.temporary_passwords(), Ok(pending));
            assert_eq!(db.throttle(OTHER), Ok(Throttle::default()));
        }
        let kept = format!(
            "user_key WHERE user_id = '{OTHER}' AND version = 1 AND public_key = 'cc'
             AND revoked_at IS NOT NULL"
        );
        assert_eq!(count(&db, &kept), 1);
        assert_eq!(db.next_key_version(OTHER), Ok(2));
        assert!(db.account_by_id(USER).unwrap().is_some());

        db.disable_user(OTHER, &event("USER_DISABLED")).unwrap();
        let refused = Err(StorageError::Conflict);
        assert_eq!(reset(&mut db, OTHER, USER), refused);
        assert_eq!(reset(&mut db, "x", USER), refused);
        assert_eq!(db.temporary_passwords(), Ok(vec![]));
    }

    #[test]
    fn a_temporary_password_is_used_once() {
        let (_folder, mut db) = database();
        create_user(&mut db, OTHER, "rui").unwrap();
        let account = db.account_by_id(OTHER).unwrap().unwrap();
        assert_eq!(account.credential, Credential::Temporary("v".to_owned()));
        assert_eq!(account.role, Role::Operator);

        db.use_temporary_password(OTHER, &[event("LOGIN_SUCCEEDED")])
            .unwrap();
        assert_eq!(db.account_by_id(OTHER), Ok(None));
        let again = db.use_temporary_password(OTHER, &[event("LOGIN_SUCCEEDED")]);
        assert_eq!(again, Err(StorageError::Conflict));
        assert_eq!(count(&db, "audit_event"), 3);

        assert_eq!(db.next_key_version(OTHER), Ok(1));
        db.add_key(OTHER, &key(1), &event("PASSWORD_SET")).unwrap();
        assert_eq!(db.next_key_version(OTHER), Ok(2));
        assert!(db.add_key(OTHER, &key(2), &event("PASSWORD_SET")).is_err());
        let account = db.account_by_id(OTHER).unwrap().unwrap();
        let verified = false;
        assert_eq!(
            account.credential,
            Credential::Key {
                key: key(1),
                verified
            }
        );
    }

    #[test]
    fn expired_temporary_passwords_are_erased_with_an_event_each() {
        let (_folder, mut db) = database();
        create_user(&mut db, OTHER, "rui").unwrap();
        create_user(&mut db, THIRD, "eva").unwrap();
        let expire = |db: &mut AppDb, now| {
            db.expire_temporary_passwords(now, |user_id| AuditEvent {
                target_user: Some(user_id),
                ..event("TEMPORARY_PASSWORD_EXPIRED")
            })
            .unwrap();
        };
        expire(&mut db, 99);
        assert!(db.account_by_id(OTHER).unwrap().is_some());
        for _ in 0..2 {
            expire(&mut db, 100);
            assert_eq!(db.account_by_id(OTHER), Ok(None));
            assert_eq!(count(&db, "audit_event"), 5);
        }
        let left = "user WHERE temp_password_verifier IS NOT NULL";
        assert_eq!(count(&db, left), 0);
    }

    /// KEY-006, no que a base garante.
    #[test]
    fn only_a_third_person_verifies_a_key_and_only_once() {
        let (_folder, mut db) = database();
        for (id, name) in [(OTHER, "rui"), (THIRD, "eva")] {
            create_user(&mut db, id, name).unwrap();
            db.use_temporary_password(id, &[]).unwrap();
            db.add_key(id, &key(1), &event("PASSWORD_SET")).unwrap();
        }
        let done = event("KEY_VERIFIED");
        let refused = Err(StorageError::Conflict);
        assert_eq!(db.verify_key(OTHER, 1, OTHER, &done), refused);
        assert_eq!(db.verify_key(OTHER, 1, USER, &done), refused);
        assert_eq!(db.verify_key(OTHER, 2, THIRD, &done), refused);
        for (by, message) in [(OTHER, "itself"), (USER, "its issuer")] {
            let direct = format!(
                "UPDATE user_key SET verified_by = '{by}', verified_at = 't'
                 WHERE user_id = '{OTHER}'"
            );
            assert!(db.connection.execute_batch(&direct).is_err(), "{message}");
        }
        db.verify_key(OTHER, 1, THIRD, &done).unwrap();
        assert_eq!(db.verify_key(OTHER, 1, THIRD, &done), refused);
        // A primeira conta não foi criada por ninguém: qualquer outra pessoa serve.
        db.verify_key(USER, 1, OTHER, &done).unwrap();
        let users = db.users().unwrap();
        let verified = |id: &str| {
            let user = users.iter().find(|user| user.id == id).unwrap();
            user.key.as_ref().unwrap().verification.is_some()
        };
        assert!(verified(OTHER) && verified(USER) && !verified(THIRD));
    }

    /// Uma segunda conta de quem administra não serve, se houver alguém verificado que o possa fazer.
    #[test]
    fn an_unverified_person_only_verifies_when_nobody_else_can() {
        const SPARE: &str = "0194f2c0-7a8a-7b00-a000-000000000004";
        let (_folder, mut db) = database();
        for (id, name) in [(OTHER, "rui"), (THIRD, "eva"), (SPARE, "sss")] {
            create_user(&mut db, id, name).unwrap();
            db.use_temporary_password(id, &[]).unwrap();
            db.add_key(id, &key(1), &event("PASSWORD_SET")).unwrap();
        }
        let done = event("KEY_VERIFIED");
        let refused = Err(StorageError::Conflict);
        // Só está verificada quem criou as contas, que não as pode verificar: não há mais ninguém.
        db.verify_key(USER, 1, THIRD, &done).unwrap();
        db.verify_key(OTHER, 1, THIRD, &done).unwrap();
        // `rui` já pode verificar `eva`, e por isso `sss` não.
        assert_eq!(db.verify_key(THIRD, 1, SPARE, &done), refused);
        db.verify_key(THIRD, 1, OTHER, &done).unwrap();
        // Uma conta desativada não conta como alguém que o possa fazer.
        for id in [OTHER, THIRD] {
            db.connection
                .execute("UPDATE user SET enabled = 0 WHERE id = ?1", [id])
                .unwrap();
        }
        create_user(&mut db, "x", "ivo").unwrap();
        db.add_key("x", &key(1), &event("PASSWORD_SET")).unwrap();
        db.verify_key("x", 1, SPARE, &done).unwrap();
    }

    /// Uma conta criada através de outra conta própria continua a ser de quem a criou.
    #[test]
    fn nobody_in_the_chain_of_issuers_verifies_a_key() {
        let (_folder, mut db) = database();
        let done = event("KEY_VERIFIED");
        let refused = Err(StorageError::Conflict);
        // marcador (USER) criou ana, eva e rui; ana criou sss, que criou vitima.
        for (issuer, id, name) in [
            (USER, "ana", "ana"),
            (USER, "eva", "eva"),
            (USER, "rui", "rui"),
            ("ana", "sss", "sss"),
            ("sss", "vitima", "vitima"),
        ] {
            create_user_by(&mut db, issuer, id, name).unwrap();
            db.add_key(id, &key(1), &event("PASSWORD_SET")).unwrap();
        }
        db.verify_key("ana", 1, "eva", &done).unwrap();
        // Só `ana` está verificada, mas não o pode fazer: a exceção tem de valer para os outros.
        assert_eq!(db.verify_key("vitima", 1, "ana", &done), refused);
        assert_eq!(db.verify_key("vitima", 1, USER, &done), refused);
        db.verify_key("eva", 1, "ana", &done).unwrap();
        // `eva` já o pode fazer, e por isso `rui`, por verificar, não.
        assert_eq!(db.verify_key("vitima", 1, "rui", &done), refused);
        assert_eq!(db.verify_key("vitima", 1, "ana", &done), refused);

        // Repor contas pode criar um ciclo, que não prende a consulta. E quem repõe junta-se a quem
        // criou: `ana` e a primeira conta continuam sem poder.
        reset(&mut db, "ana", "vitima").unwrap();
        db.add_key("ana", &key(2), &done).unwrap();
        db.verify_key("ana", 2, "eva", &done).unwrap();
        reset(&mut db, "vitima", "rui").unwrap();
        assert_eq!(db.verify_key("vitima", 1, "eva", &done), refused, "revoked");
        db.add_key("vitima", &key(2), &done).unwrap();
        for by in ["ana", USER, "rui", "sss"] {
            assert_eq!(db.verify_key("vitima", 2, by, &done), refused, "{by}");
        }
        for by in ["sss", "rui"] {
            let direct = format!(
                "UPDATE user_key SET verified_by = '{by}', verified_at = 't'
                 WHERE user_id = 'vitima' AND version = 2"
            );
            assert!(db.connection.execute_batch(&direct).is_err(), "{by}");
        }
        for change in [
            "DELETE FROM account_reset",
            "UPDATE account_reset SET reset_by = 'eva' WHERE user_id = 'vitima'",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        db.verify_key("vitima", 2, "eva", &done).unwrap();
    }

    /// Todas as chaves estão verificadas: só a cadeia, através de quem repôs, os pode recusar.
    #[test]
    fn the_issuers_of_whoever_reset_an_account_are_in_its_chain() {
        let (_folder, mut db) = database();
        let done = event("KEY_VERIFIED");
        for (issuer, id) in [
            (USER, "ana"),
            (USER, "eva"),
            (USER, "ivo"),
            ("ana", "rrr"),
            (USER, "sss"),
        ] {
            create_user_by(&mut db, issuer, id, id).unwrap();
            db.add_key(id, &key(1), &event("PASSWORD_SET")).unwrap();
        }
        for (id, by) in [
            ("ana", "eva"),
            ("eva", "ana"),
            ("rrr", "eva"),
            ("sss", "eva"),
        ] {
            db.verify_key(id, 1, by, &done).unwrap();
        }
        // `sss` repôs `rrr`, que repôs `ivo`: três ligações, e só uma é de criação.
        reset(&mut db, "rrr", "sss").unwrap();
        db.add_key("rrr", &key(2), &done).unwrap();
        db.verify_key("rrr", 2, "eva", &done).unwrap();
        reset(&mut db, "ivo", "rrr").unwrap();
        db.add_key("ivo", &key(2), &done).unwrap();
        for by in ["rrr", "ana", "sss"] {
            let refused = db.verify_key("ivo", 2, by, &done);
            assert_eq!(refused, Err(StorageError::Conflict), "{by}");
        }
        db.verify_key("ivo", 2, "eva", &done).unwrap();
    }

    /// Quando só quem está na cadeia tem a chave verificada, outra pessoa serve.
    #[test]
    fn verified_issuers_do_not_block_everybody_else() {
        let (_folder, mut db) = database();
        let done = event("KEY_VERIFIED");
        for (issuer, id) in [(USER, "ana"), (USER, "eva"), ("ana", "sss"), ("sss", "ivo")] {
            create_user_by(&mut db, issuer, id, id).unwrap();
            db.add_key(id, &key(1), &event("PASSWORD_SET")).unwrap();
        }
        db.verify_key("ana", 1, "eva", &done).unwrap();
        db.verify_key("ivo", 1, "eva", &done).unwrap();
    }

    /// Uma chave revogada não conta, nem para verificar nem para impedir outros.
    #[test]
    fn a_revoked_key_gives_no_right_to_verify() {
        let (_folder, mut db) = database();
        let done = event("KEY_VERIFIED");
        for id in ["ana", "eva", "rui", "ivo"] {
            create_user(&mut db, id, id).unwrap();
            db.add_key(id, &key(1), &event("PASSWORD_SET")).unwrap();
        }
        db.verify_key("ana", 1, "eva", &done).unwrap();
        db.verify_key("eva", 1, "ana", &done).unwrap();
        let revoke = |db: &AppDb, id: &str| {
            let query = "UPDATE user_key SET revoked_at = 't' WHERE user_id = ?1";
            db.connection.execute(query, [id]).unwrap();
        };
        revoke(&db, "ana");
        let refused = Err(StorageError::Conflict);
        assert_eq!(db.verify_key("rui", 1, "ana", &done), refused);
        assert_eq!(db.verify_key("rui", 1, "ivo", &done), refused);
        revoke(&db, "eva");
        db.verify_key("rui", 1, "ivo", &done).unwrap();
    }

    #[test]
    fn the_expiry_of_a_temporary_password_only_gets_shorter() {
        let (_folder, mut db) = database();
        create_user(&mut db, OTHER, "rui").unwrap();
        for (expires, kept) in [(101, 100), (99, 99)] {
            db.shorten_temporary_password(OTHER, expires).unwrap();
            let pending = vec![(OTHER.to_owned(), kept)];
            assert_eq!(db.temporary_passwords(), Ok(pending));
        }
        db.use_temporary_password(OTHER, &[]).unwrap();
        assert_eq!(db.temporary_passwords(), Ok(vec![]));
    }

    /// KEY-004: só uma chave testada serve para os casos, e essa já não se troca.
    #[test]
    fn a_recovery_key_is_replaced_only_until_it_is_tested() {
        let (_folder, mut db) = database();
        let done = event("X");
        assert_eq!(db.recovery_key(), Ok(None));
        assert_eq!(db.case_recovery_key(), Ok(None));
        db.create_recovery_key("a", "pa", USER, &done).unwrap();
        db.create_recovery_key("b", "pb", USER, &done).unwrap();
        let key = db.recovery_key().unwrap().unwrap();
        assert_eq!((key.id.as_str(), key.public_key.as_str()), ("b", "pb"));
        assert_eq!(key.created_by, "Marca Visível (marcador)");
        assert_eq!(
            (key.created_at, key.tested_at),
            (done.occurred_at.clone(), None)
        );
        assert_eq!(db.case_recovery_key(), Ok(None), "not tested yet");

        let refused = Err(StorageError::Conflict);
        assert_eq!(db.mark_recovery_key_tested("a", &done), refused);
        db.mark_recovery_key_tested("b", &done).unwrap();
        let tested = db.case_recovery_key().unwrap().unwrap();
        assert_eq!(tested.public_key, "pb");
        assert_eq!(db.mark_recovery_key_tested("b", &done), refused);
        assert_eq!(db.create_recovery_key("c", "pc", USER, &done), refused);
        for change in [
            "DELETE FROM recovery_recipient",
            "UPDATE recovery_recipient SET public_key = 'pc'",
            "UPDATE recovery_recipient SET tested_at = NULL",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        assert_eq!(db.case_recovery_key(), Ok(Some(tested)));
    }

    fn create_case(db: &mut AppDb, id: &str, number: &str) -> Result<(), StorageError> {
        let copy = |recipient, id: &str| NewCaseCopy {
            recipient,
            recipient_id: id.to_owned(),
            recipient_key_version: 1,
            wrapped_key: format!("para {id}"),
        };
        let case = NewCase {
            id,
            number,
            key_version: 1,
            copies: &[
                copy(Recipient::User, USER),
                copy(Recipient::Recovery, "papel"),
            ],
        };
        db.create_case(&case, &event("CASE_CREATED"))
    }

    #[test]
    fn a_case_is_listed_only_to_who_has_a_usable_copy() {
        let (_folder, mut db) = database();
        create_case(&mut db, "c1", "FS-2026-0001").unwrap();
        let listed = CaseEntry {
            id: "c1".to_owned(),
            number: "FS-2026-0001".to_owned(),
            status: "OPEN".to_owned(),
        };
        assert_eq!(db.cases(), Ok(vec![listed.clone()]));
        let copy = CaseCopy {
            case: listed,
            key_version: 1,
            wrapped_key: format!("para {USER}"),
        };
        assert_eq!(db.case_copies(USER, 1), Ok(vec![copy]));
        // Outra pessoa, uma chave nova da mesma pessoa, e a chave de recuperação.
        for (id, version) in [(OTHER, 1), (USER, 2), ("papel", 1)] {
            assert_eq!(db.case_copies(id, version), Ok(vec![]), "{id}");
        }
        db.connection
            .execute_batch("UPDATE wrapped_case_key SET revoked_at = 't'")
            .unwrap();
        assert_eq!(db.case_copies(USER, 1), Ok(vec![]));
    }

    fn copy_for(user_id: &str) -> NewCaseCopy {
        NewCaseCopy {
            recipient: Recipient::User,
            recipient_id: user_id.to_owned(),
            recipient_key_version: 1,
            wrapped_key: format!("nova para {user_id}"),
        }
    }

    #[test]
    fn members_and_state_change_only_where_they_exist() {
        let (_folder, mut db) = database();
        let done = event("X");
        create_case(&mut db, "c1", "FS-2026-0001").unwrap();
        create_case(&mut db, "c2", "FS-2026-0002").unwrap();
        db.change_case("c1", &CaseChange::Status("CLOSED"), &done)
            .unwrap();
        let states: Vec<_> = db
            .cases()
            .unwrap()
            .into_iter()
            .map(|case| case.status)
            .collect();
        assert_eq!(states, ["OPEN", "CLOSED"]);
        let refused = Err(StorageError::Conflict);
        let status = CaseChange::Status("OPEN");
        assert_eq!(db.change_case("x", &status, &done), refused);
        assert!(
            db.change_case("c1", &CaseChange::Status("X"), &done)
                .is_err()
        );

        let copy = copy_for(OTHER);
        let revoke = CaseChange::Revoke(OTHER);
        assert_eq!(db.change_case("c1", &revoke, &done), refused);
        // A cópia da recuperação nunca é revogada por engano.
        assert_eq!(
            db.change_case("c1", &CaseChange::Revoke("papel"), &done),
            refused
        );
        for _ in 0..2 {
            db.change_case("c1", &CaseChange::Grant(&copy, 1), &done)
                .unwrap();
            let copies = db.case_copies(OTHER, 1).unwrap();
            assert_eq!(copies.len(), 1);
            assert_eq!(copies[0].wrapped_key, copy.wrapped_key);
            assert_eq!(db.case_users("c1").unwrap().len(), 2);
            assert_eq!(db.case_users("c2").unwrap(), [(USER.to_owned(), 1)]);
            assert_eq!(db.cases_of(OTHER).unwrap(), ["FS-2026-0001"]);
            db.change_case("c1", &revoke, &done).unwrap();
            assert_eq!(db.case_copies(OTHER, 1), Ok(vec![]));
            assert_eq!(db.case_users("c1").unwrap(), [(USER.to_owned(), 1)]);
            assert!(db.cases_of(OTHER).unwrap().is_empty());
        }
        assert_eq!(db.case_copies(USER, 1).unwrap().len(), 2);
    }

    /// AUTH-003.
    #[test]
    fn only_another_active_manager_of_the_same_case_counts() {
        let (_folder, mut db) = database();
        create_user(&mut db, OTHER, "rui").unwrap();
        create_case(&mut db, "c1", "FS-2026-0001").unwrap();
        create_case(&mut db, "c2", "FS-2026-0002").unwrap();
        let both = ["FS-2026-0001", "FS-2026-0002"];
        db.add_key(OTHER, &key(1), &event("X")).unwrap();
        db.set_role(OTHER, Role::LabManager, &event("X")).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both);
        assert!(db.cases_without_other_manager(OTHER).unwrap().is_empty());

        let copy = copy_for(OTHER);
        let grant = CaseChange::Grant(&copy, 1);
        db.change_case("c1", &grant, &event("X")).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both[1..]);
        db.change_case("c1", &CaseChange::Revoke(OTHER), &event("X"))
            .unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both);
        db.change_case("c1", &grant, &event("X")).unwrap();
        db.set_role(OTHER, Role::Operator, &event("X")).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both);
        db.set_role(OTHER, Role::LabManager, &event("X")).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both[1..]);
        // Depois de reposta, só conta quando tiver uma cópia para a chave nova.
        reset(&mut db, OTHER, USER).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both);
        db.add_key(OTHER, &key(2), &event("X")).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both);
        let restored = NewCaseCopy {
            recipient_key_version: 2,
            ..copy_for(OTHER)
        };
        db.change_case("c1", &CaseChange::Grant(&restored, 1), &event("X"))
            .unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both[1..]);
        db.disable_user(OTHER, &event("X")).unwrap();
        assert_eq!(db.cases_without_other_manager(USER).unwrap(), both);
    }

    #[test]
    fn case_numbers_follow_the_last_one_of_the_year() {
        let (_folder, mut db) = database();
        assert_eq!(db.next_case("FS-2026-"), Ok(1));
        for (id, number) in [
            ("a", "FS-2026-9999"),
            ("b", "FS-2026-10000"),
            ("c", "FS-2027-0003"),
        ] {
            create_case(&mut db, id, number).unwrap();
        }
        assert_eq!(db.next_case("FS-2026-"), Ok(10001));
        assert_eq!(db.next_case("FS-2027-"), Ok(4));
        assert!(create_case(&mut db, "d", "FS-2027-0003").is_err());
        assert_eq!(db.cases().unwrap().len(), 3);
    }

    /// Um estado sem o seu evento, ou o contrário, faria a auditoria mentir.
    #[test]
    fn no_change_is_kept_without_its_event() {
        type Change = fn(&mut AppDb) -> Result<(), StorageError>;
        let prepare = || {
            let (folder, mut db) = database();
            for (id, name) in [(OTHER, "rui"), (THIRD, "eva")] {
                create_user(&mut db, id, name).unwrap();
            }
            db.use_temporary_password(OTHER, &[]).unwrap();
            db.create_recovery_key("a", "pa", USER, &event("X"))
                .unwrap();
            create_case(&mut db, "c0", "FS-2026-0000").unwrap();
            (folder, db)
        };
        let state = |db: &AppDb| {
            let throttle = db.throttle(THIRD).unwrap();
            let recovery = db.recovery_key().unwrap();
            (
                db.users().unwrap(),
                db.account_by_id(THIRD),
                throttle,
                recovery,
                (db.cases().unwrap(), db.case_users("c0").unwrap()),
            )
        };
        let changes: [(&str, Change); 14] = [
            ("change_case status", |db| {
                db.change_case("c0", &CaseChange::Status("CLOSED"), &event("X"))
            }),
            ("change_case grant", |db| {
                let copy = copy_for(OTHER);
                db.change_case("c0", &CaseChange::Grant(&copy, 1), &event("X"))
            }),
            ("change_case revoke", |db| {
                db.change_case("c0", &CaseChange::Revoke(USER), &event("X"))
            }),
            ("create_case", |db| create_case(db, "c", "FS-2026-0001")),
            ("create_recovery_key", |db| {
                db.create_recovery_key("b", "pb", USER, &event("X"))
            }),
            ("mark_recovery_key_tested", |db| {
                db.mark_recovery_key_tested("a", &event("X"))
            }),
            ("create_user", |db| create_user(db, "x", "ivo")),
            ("use_temporary_password", |db| {
                db.use_temporary_password(THIRD, &[event("X")])
            }),
            ("expire_temporary_passwords", |db| {
                db.expire_temporary_passwords(100, |_| event("X"))
            }),
            ("add_key", |db| db.add_key(OTHER, &key(1), &event("X"))),
            ("verify_key", |db| {
                db.verify_key(USER, 1, OTHER, &event("X"))
            }),
            ("set_role", |db| {
                db.set_role(THIRD, Role::Admin, &event("X"))
            }),
            ("disable_user", |db| db.disable_user(THIRD, &event("X"))),
            ("set_throttle", |db| {
                let failed = Throttle::default().after_failure(1);
                db.set_throttle(THIRD, failed, &[event("X")])
            }),
        ];
        for (name, change) in changes {
            let (_folder, mut db) = prepare();
            db.connection
                .execute_batch(
                    "CREATE TRIGGER fail BEFORE INSERT ON audit_event
                     BEGIN SELECT RAISE(ABORT, 'x'); END;",
                )
                .unwrap();
            let before = state(&db);
            assert!(change(&mut db).is_err(), "{name}");
            assert_eq!(state(&db), before, "{name}");
            // Com a auditoria a funcionar, a mesma mudança tem efeito.
            db.connection.execute_batch("DROP TRIGGER fail").unwrap();
            change(&mut db).unwrap();
            assert_ne!(state(&db), before, "{name}");
        }
    }

    #[test]
    fn a_disabled_account_cannot_be_used_or_replaced() {
        let (_folder, mut db) = database();
        create_user(&mut db, OTHER, "rui").unwrap();
        assert_eq!(
            create_user(&mut db, THIRD, "rui"),
            Err(StorageError::UsernameTaken)
        );
        let change = event("USER_ROLE_CHANGED");
        db.set_role(OTHER, Role::Examiner, &change).unwrap();
        db.disable_user(OTHER, &event("USER_DISABLED")).unwrap();
        assert_eq!(db.account_by_id(OTHER), Ok(None));
        let conflict = Err(StorageError::Conflict);
        assert_eq!(db.disable_user(OTHER, &event("USER_DISABLED")), conflict);
        assert_eq!(db.set_role(OTHER, Role::Admin, &change), conflict);
        assert_eq!(db.set_role(THIRD, Role::Admin, &change), conflict);
        assert_eq!(
            create_user(&mut db, THIRD, "rui"),
            Err(StorageError::UsernameTaken)
        );
        let users = db.users().unwrap();
        let user = users.iter().find(|user| user.id == OTHER).unwrap();
        assert_eq!((user.role, user.enabled), (Role::Examiner, false));
        assert_eq!(user.temporary_password_expires_at, None);
        assert_eq!(count(&db, "audit_event"), 4);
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
