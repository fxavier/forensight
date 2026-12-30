//! Repositórios cifrados e migrações em SQLite.

#![forbid(unsafe_code)]

mod app_db;
mod case_db;
mod connection;
mod ledger;

pub use app_db::{
    Account, AppDb, AuditEvent, CaseChange, CaseCopy, CaseEntry, Credential, Installation,
    NewAccount, NewCase, NewCaseCopy, NewUser, Recipient, RecoveryRecord, StoredKey,
    StoredPublicKey, TemporaryPassword, UserRecord,
};
pub use case_db::{
    AnalysisChange, AnalysisEnd, AnalysisRecord, AnalysisSource, AnchorRecord, ArtifactCount,
    ArtifactMedia, ArtifactNote, ArtifactRecord, BackupFileRecord, BackupRecord, Batch,
    BesideRecord, Bookmark, CaseDb, CaseFileChange, CaseInfo, CheckpointRecord, ContactName,
    ConversationRecord, CustodyEvent, DatedArtifacts, DatedFile, DatedImage, DocumentData,
    DocumentRecord, DocumentTotals, EvidenceRecord, FileData, FileFilter, FileGroup, FileIdentity,
    FilePage, FileRecord, FileTotals, FullItemRecord, HashListRecord, ImageCounts, ImageData,
    ImageRecord, ImportChange, ImportCounts, ImportItemRecord, ImportRecord, IncidentRecord,
    Incomparable, IndexPart, IndexState, InputRole, Likeness, LikenessTotals, ListedIn,
    MarkedArtifact, MarkedFile, MediaFile, MissingArtifacts, NAMES, NewAnalysis, NewArtifact,
    NewBackupFile, NewCaseFile, NewCheckpoint, NewEvidence, NewHashList, NewImport, NewRow,
    NewTable, NewVerification, NewWarning, ObjectCipher, ObjectDetails, ObjectRecord, READABLE,
    RawRow, ReadDocument, RowRecord, ScannedArtifact, SealedRecord, SearchParty, Searched,
    SimilarImage, SimilarPage, SourceObject, TableRecord, UnsettledImport, Untried,
    VerificationChange, VerificationRecord, WarningRecord, is_image, is_image_format,
    recovery_files,
};
pub use connection::StorageError;
