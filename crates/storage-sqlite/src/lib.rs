//! Repositórios cifrados e migrações em SQLite.

#![forbid(unsafe_code)]

mod app_db;
mod connection;

pub use app_db::{Account, AppDb, AuditEvent, NewAccount, StoredKey};
pub use connection::StorageError;
