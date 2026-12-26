//! Tipos e enquadramento do IPC entre processos (`docs/06-INTEGRATION-CONTRACTS.md`).
//!
//! Os schemas em `contracts/` são gerados a partir destes tipos; ver `contracts` nos testes.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod checkpoint;
mod device;
mod envelope;
mod exchange;
mod framing;
mod grant;
mod ingest;
mod manifest;
mod media;
mod package;
mod parse;
mod session;
mod values;

#[cfg(test)]
mod contracts;

pub use checkpoint::{
    CHECKPOINT_LAST, CHECKPOINT_SIGN, LastCheckpointRequest, LastCheckpointResponse,
    SignCheckpointRequest, SignCheckpointResponse, SignedPosition,
};
pub use device::{
    ANDROID_PROVIDER, BACKUP_INFO, BackupPiece, BackupRequest, ChangePasswordRequest,
    DEVICE_BACKUP, DEVICE_LIST, DEVICE_OPEN, DEVICE_PART, DEVICE_PASSWORD, DEVICE_SCAN, DeviceArea,
    DeviceBackedUp, DeviceFailure, DeviceInfo, DeviceListed, DeviceOpened, DevicePlan, FILE_COST,
    FoundItem, IOS_PROVIDER, IphoneInfo, MAX_ANSWER, MAX_SCAN, OmittedArea, OpenDeviceRequest,
    PasswordChange, PasswordChanged, RemovePassword, SCAN_PART, ScanPart, ScanPartRequest,
    ScanRequest, is_query,
};
pub use envelope::{
    Ack, AckKind, DecodeError, ErrorCode, ErrorDetail, Event, EventKind, Failure, HEARTBEAT, HELLO,
    HelloRequest, HelloResponse, Message, Outcome, Payload, Request, RequestKind, Response,
    ResponseKind, from_payload, to_payload,
};
pub use exchange::{EventWindow, InboundSequences, Lookup, ResponseCache, SequenceError, WINDOW};
pub use framing::{
    Frame, FrameKind, FramingError, MAX_MESSAGE, read_frame, read_line, write_frame, write_message,
};
pub use grant::ExecutionGrant;
pub use ingest::{
    BackupPassword, BackupPasswordChanged, CancelIngestRequest, CommitObjectRequest,
    ExpectedObject, FoundFile, IMPORT_PROVIDER, INGEST_CANCEL, INGEST_FINISHED,
    INGEST_ITEM_FINISHED, INGEST_ITEMS_FOUND, INGEST_OBJECTS_READY, INGEST_PASSWORD,
    INGEST_PLAN_PART, INGEST_PROGRESS, INGEST_REFUSE, INGEST_START, ITEM_READ, ImportPlan,
    IngestFinished, IngestProgress, ItemFinished, ItemRead, ItemsFound, JOURNAL_PENDING,
    JOURNAL_RESUME, MAX_PLAN, OBJECT_COMMIT, OBJECT_VERIFIED, OBJECT_VERIFY, ObjectReady,
    ObjectVerified, ObjectsReady, PendingObject, PendingObjects, PendingRequest, PlanItem,
    PlanPartRequest, PlanVersion, ReasonCode, ResumeRequest, StartIngestRequest, VerifyFailure,
    VerifyRequest, unix_ms,
};
pub use manifest::{
    Acquisition, AcquisitionOutcome, EvidenceManifest, HashAlgorithm, HashOrigin, ManifestVersion,
    ObjectHash, SealedObject, Software, Source,
};
pub use media::{
    MEDIA_PREVIEW, MEDIA_READ, MediaPart, MediaReadRequest, MediaReadResponse, PreviewFailure,
    PreviewImage, PreviewRequest, PreviewResponse,
};
pub use package::{
    BeginPackageRequest, BeginPackageResponse, PACKAGE_BEGIN, PACKAGE_FINISHED, PACKAGE_PART,
    PACKAGE_WRITE, PackageFailure, PackageFile, PackageFinished, PackagePartRequest,
    WritePackageRequest,
};
pub use parse::{
    BackupCipher, OUTPUT_PART, OpenBackupRequest, OpenCopyRequest, OpenedBackup, OpenedCopy,
    PARSE_FINISHED, PARSE_OUTPUT, PARSE_RUN, PARSE_START, ParseFinished, ParseOutput, ParseRan,
    ParseSource, ParseStop, Parser, ReadSegmentRequest, RunParseRequest, SEGMENT, SEGMENT_READ,
    StartParseRequest, StartParseResponse,
};
pub use session::{
    CASE_CREATE_KEY, CASE_GRANT, CASE_OPEN, CaseKeyRecipient, CheckPasswordRequest,
    CheckRecoveryKeyRequest, CreateCaseKeyRequest, CreateCaseKeyResponse, CreateKeyRequest,
    CreateRecoveryKeyResponse, GrantCaseRequest, GrantCaseResponse, IssuePasswordRequest,
    IssuePasswordResponse, OpenCaseRequest, OpenCaseResponse, RECOVERY_CHECK_KEY,
    RECOVERY_CREATE_KEY, RECOVERY_OPEN_CASE, RecoverCaseRequest, STORAGE_UNLOCK, Secret,
    StorageUnlockRequest, StorageUnlockResponse, USER_CHECK_PASSWORD, USER_CREATE_KEY,
    USER_ISSUE_PASSWORD, UserKey, VAULT_CHECK, VAULT_LOCK, VAULT_UNLOCK, VaultUnlockRequest,
    carries_secrets,
};
pub use values::{
    DeviceRef, Id, InvalidValue, MessageType, ProtocolVersion, ProviderId, Sha256, Sha256Hex,
    Timestamp,
};
