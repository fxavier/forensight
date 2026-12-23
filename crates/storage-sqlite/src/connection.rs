//! Abertura de uma base cifrada e migrações, só para a frente.

use std::{fmt, path::Path};

use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};
use zeroize::Zeroizing;

/// Porque uma operação falhou. Nunca inclui SQL, dados nem a chave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    /// A chave não abre este ficheiro, ou o ficheiro está danificado.
    Unreadable,
    /// A base foi escrita por uma versão mais recente do produto.
    NewerSchema,
    /// Já existe uma conta.
    AlreadyInitialised,
    /// Outra conta tem este nome de utilizador.
    UsernameTaken,
    /// A conta já não está no estado que a mudança exige.
    Conflict,
    /// O disco está cheio.
    Full,
    /// Outra falha do SQLite ou do disco, com o código do SQLite se o houver.
    Failed(Option<i32>),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => f.write_str("database is damaged or has another key"),
            Self::NewerSchema => f.write_str("database was written by a newer version"),
            Self::AlreadyInitialised => f.write_str("an account already exists"),
            Self::UsernameTaken => f.write_str("the username is taken"),
            Self::Conflict => f.write_str("the account is not in the expected state"),
            Self::Full => f.write_str("disk is full"),
            Self::Failed(Some(code)) => write!(f, "database failure, SQLite code {code}"),
            Self::Failed(None) => f.write_str("database failure"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        // As mensagens do rusqlite podem trazer o SQL, e o de `PRAGMA key` traz a chave.
        match error.sqlite_error() {
            Some(error) => match error.code {
                ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt => Self::Unreadable,
                ErrorCode::DiskFull => Self::Full,
                _ => Self::Failed(Some(error.extended_code.get())),
            },
            None => Self::Failed(None),
        }
    }
}

/// Abre a base em `path` e aplica as migrações em falta. Só a cria se `create`.
pub(crate) fn open(
    path: &Path,
    key: &str,
    create: bool,
    migrations: &[&str],
) -> Result<Connection, StorageError> {
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(StorageError::Unreadable);
    }
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    flags.set(OpenFlags::SQLITE_OPEN_CREATE, create);
    let mut connection = Connection::open_with_flags(path, flags)?;

    // Chave em bruto: sem derivação, porque já são 32 bytes aleatórios.
    connection.execute_batch(&Zeroizing::new(format!("PRAGMA key = \"x'{key}'\";")))?;
    // Um SQLite sem SQLCipher ignoraria a chave e escreveria tudo em claro.
    connection.query_row("PRAGMA cipher_version", [], |_| Ok(()))?;
    // A primeira leitura confirma a chave, antes de qualquer escrita.
    refuse_newer(&connection, migrations)?;

    connection.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL; PRAGMA temp_store = MEMORY;",
    )?;
    let mode: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return Err(StorageError::Failed(None));
    }
    migrate(&mut connection, migrations)?;
    Ok(connection)
}

fn schema_version(connection: &Connection) -> Result<usize, StorageError> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    // Uma versão negativa não é nossa.
    usize::try_from(version).map_err(|_| StorageError::NewerSchema)
}

fn refuse_newer(connection: &Connection, migrations: &[&str]) -> Result<usize, StorageError> {
    let version = schema_version(connection)?;
    if version > migrations.len() {
        return Err(StorageError::NewerSchema);
    }
    Ok(version)
}

/// Uma transação por migração: uma falha a meio deixa a base na versão anterior.
fn migrate(connection: &mut Connection, migrations: &[&str]) -> Result<(), StorageError> {
    loop {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Lida dentro da transação: outra instância pode ter migrado entretanto.
        let version = refuse_newer(&transaction, migrations)?;
        let Some(migration) = migrations.get(version) else {
            return Ok(());
        };
        transaction.execute_batch(migration)?;
        transaction.execute_batch(&format!("PRAGMA user_version = {}", version + 1))?;
        transaction.commit()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const FIRST: &str = "CREATE TABLE a (x) STRICT;";

    fn tables(connection: &Connection) -> Vec<String> {
        let mut query = connection
            .prepare("SELECT name FROM sqlite_schema ORDER BY name")
            .unwrap();
        let names = query.query_map([], |row| row.get(0)).unwrap();
        names.map(Result::unwrap).collect()
    }

    #[test]
    fn migrations_run_once_and_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        let first = "CREATE TABLE a (x INTEGER) STRICT;";
        let second = "ALTER TABLE a RENAME TO b;";

        let connection = open(&path, KEY, true, &[first]).unwrap();
        assert_eq!(tables(&connection), ["a"]);
        drop(connection);
        for _ in 0..2 {
            let connection = open(&path, KEY, false, &[first, second]).unwrap();
            assert_eq!(tables(&connection), ["b"]);
            assert_eq!(schema_version(&connection), Ok(2));
        }
        assert_eq!(
            open(&path, KEY, false, &[first]).err(),
            Some(StorageError::NewerSchema)
        );
    }

    #[test]
    fn a_failed_migration_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        // `FIRST` não tem tipos, o que STRICT recusa.
        let broken = format!("CREATE TABLE b (x INTEGER) STRICT; {FIRST}");
        assert!(open(&path, KEY, true, &[&broken]).is_err());

        let connection = open(&path, KEY, false, &[]).unwrap();
        assert_eq!(schema_version(&connection), Ok(0));
        assert!(tables(&connection).is_empty());
    }

    #[test]
    fn every_connection_is_durable_and_checks_references() {
        let folder = tempfile::tempdir().unwrap();
        let connection = open(&folder.path().join("test.db"), KEY, true, &[]).unwrap();
        let pragma = |name: &str| -> String {
            let query = format!("SELECT CAST({name} AS TEXT) FROM pragma_{name}");
            connection.query_row(&query, [], |row| row.get(0)).unwrap()
        };
        assert_eq!(pragma("journal_mode"), "wal");
        assert_eq!(pragma("synchronous"), "2");
        assert_eq!(pragma("foreign_keys"), "1");
    }

    #[test]
    fn a_missing_database_is_only_created_on_request() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        assert!(open(&path, KEY, false, &[]).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn errors_never_show_the_key() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        drop(open(&path, KEY, true, &["CREATE TABLE a (x INTEGER) STRICT;"]).unwrap());
        let other = KEY.replace('0', "f");
        // Uma chave com aspas não pode passar para o SQL.
        let injected = format!("{}'\";--", &KEY[..59]);
        for wrong in [other.as_str(), "", "abc", &injected] {
            let error = open(&path, wrong, false, &[]).unwrap_err();
            assert_eq!(error, StorageError::Unreadable);
            assert!(wrong.is_empty() || !format!("{error} {error:?}").contains(wrong));
        }
    }
}
