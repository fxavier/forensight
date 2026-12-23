//! Repositórios cifrados e migrações em SQLite.

#![forbid(unsafe_code)]

mod app_db;
mod connection;

pub use app_db::{
    Account, AppDb, AuditEvent, Credential, NewAccount, NewUser, RecoveryRecord, StoredKey,
    StoredPublicKey, TemporaryPassword, UserRecord,
};
pub use connection::StorageError;
