//! Casos de uso, chamados pelo host e pelos testes, sem Tauri.

#![forbid(unsafe_code)]

mod broker;
mod clock;
mod command;
mod dispatcher;
mod keys;
mod session;

pub use broker::{Broker, BrokerState, Timeouts};
pub use command::{
    Activity, ActivityKind, AnchorCheckpointInput, AnchorView, AnchoringView, AppStatus,
    BootstrapInput, BreakKind, CaseCreated, CaseHeader, CaseInput, CaseMember, CaseSummary,
    CaseView, CheckpointInput, CheckpointView, Command, CommandError, CommandErrorCode,
    ComparisonResult, Coverage, CreateCaseInput, CreateUserInput, CustodyBreak, CustodyComparison,
    CustodyEntry, CustodyInput, CustodyView, EvidenceView, ExclusionReason, ExportImport,
    ExportKind, ExportPackageInput, ExportPreview, Exported, ImportInput, ImportItemView,
    ImportItemsInput, ImportPlanView, ImportSource, ImportStatus, ImportView, IncidentView,
    KeyStatus, KeyVerification, LoginInput, MemberAccess, PasswordIssued, PrepareImportInput,
    PreviewExportInput, ReauthenticateInput, RecoverCaseInput, RecoverableCase, RecoverableCases,
    RecoveryKeyCreated, RecoveryKeyStatus, RejectedItem, ReopenCaseInput, Reply,
    RestoreCaseMemberInput, SavedCheckpoint, SelectSourceInput, SessionStatus, SetCaseMemberInput,
    SetPasswordInput, SetUserRoleInput, SignedStanding, StartImportInput, StorageState,
    TestRecoveryKeyInput, UserDisabled, UserInput, UserSummary, VerificationResult,
    VerificationView, VerifyEvidenceInput, VerifyUserKeyInput, VoidImportInput, VoidView,
};
pub use dispatcher::Dispatcher;
pub use domain_identity::Role;
