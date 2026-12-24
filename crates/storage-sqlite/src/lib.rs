//! Repositórios cifrados e migrações em SQLite.

#![forbid(unsafe_code)]

mod app_db;
mod case_db;
mod connection;
mod ledger;

pub use app_db::{
    Account, AppDb, AuditEvent, CaseChange, CaseCopy, CaseEntry, Credential, NewAccount, NewCase,
    NewCaseCopy, NewUser, Recipient, RecoveryRecord, StoredKey, StoredPublicKey, TemporaryPassword,
    UserRecord,
};
pub use case_db::{
    AnchorRecord, CaseDb, CaseFileChange, CaseInfo, CheckpointRecord, CustodyEvent, EvidenceRecord,
    FullItemRecord, ImportChange, ImportCounts, ImportItemRecord, ImportRecord, IncidentRecord,
    NewCaseFile, NewCheckpoint, NewEvidence, NewImport, NewVerification, ObjectDetails,
    ObjectRecord, SealedRecord, UnsettledImport, VerificationChange, VerificationRecord,
    recovery_files,
};
pub use connection::StorageError;
