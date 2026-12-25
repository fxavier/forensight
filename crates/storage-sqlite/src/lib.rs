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
    AnalysisChange, AnalysisEnd, AnalysisRecord, AnalysisSource, AnchorRecord, ArtifactCount,
    ArtifactMedia, ArtifactNote, ArtifactRecord, BackupFileRecord, BackupRecord, Batch, CaseDb,
    CaseFileChange, CaseInfo, CheckpointRecord, CustodyEvent, EvidenceRecord, FullItemRecord,
    ImportChange, ImportCounts, ImportItemRecord, ImportRecord, IncidentRecord, MediaFile,
    NewAnalysis, NewArtifact, NewBackupFile, NewCaseFile, NewCheckpoint, NewEvidence, NewImport,
    NewRow, NewTable, NewVerification, NewWarning, ObjectCipher, ObjectDetails, ObjectRecord,
    RawRow, RowRecord, SealedRecord, SourceObject, TableRecord, UnsettledImport,
    VerificationChange, VerificationRecord, WalRecord, WarningRecord, recovery_files,
};
pub use connection::StorageError;
