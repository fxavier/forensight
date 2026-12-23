//! Repositórios cifrados e migrações em SQLite.

#![forbid(unsafe_code)]

mod app_db;
mod case_db;
mod connection;
mod ledger;

pub use app_db::{
    Account, AppDb, AuditEvent, CaseCopy, CaseEntry, Credential, NewAccount, NewCase, NewCaseCopy,
    NewUser, Recipient, RecoveryRecord, StoredKey, StoredPublicKey, TemporaryPassword, UserRecord,
};
pub use case_db::{CaseDb, CaseInfo, CustodyEvent, NewCaseFile};
pub use connection::StorageError;
