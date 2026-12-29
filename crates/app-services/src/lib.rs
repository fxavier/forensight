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
    Activity, ActivityKind, AddHashListInput, AnchorCheckpointInput, AnchorView, AnchoringView,
    AppStatus, ArchiveEntryView, ArtifactCounts, ArtifactKind, ArtifactNoteView, ArtifactView,
    ArtifactsInput, BackupFileView, BackupFilesInput, BackupFilesView, BackupPasswordState,
    BackupPasswordView, BackupSource, BackupView, BesideState, BookmarkFileInput, BookmarkInput,
    BookmarkView, BootstrapInput, BreakKind, CaseCreated, CaseHeader, CaseInput, CaseMember,
    CaseSummary, CaseView, CellKind, CellView, CheckpointInput, CheckpointView, Command,
    CommandError, CommandErrorCode, CompareInput, ComparisonResult, ComparisonView,
    ConversationInput, ConversationView, ConversationsInput, ConversationsView, CountsView,
    Coverage, CreateCaseInput, CreateUserInput, CustodyBreak, CustodyComparison, CustodyEntry,
    CustodyInput, CustodyView, DayView, DeviceAreaView, DeviceView, DocumentInput,
    DocumentMetadataView, DocumentState, DocumentTotalsView, DocumentView, EvidenceView,
    ExclusionReason, ExportImport, ExportKind, ExportPackageInput, ExportPreview, Exported,
    ExportedPdf, FileCategoryView, FileIdentityView, FileTotalsView, FileView, FilesInput,
    FilesView, FoundRecordView, FoundView, HashListView, ImageCountsView, ImageView, ImagesInput,
    ImportInput, ImportItemView, ImportItemsInput, ImportPlanView, ImportSource, ImportStatus,
    ImportView, IncidentView, Included, Incomparable, IphoneView, JobInput, JobStatus, JobView,
    KeyStatus, KeyVerification, KnownName, LicenceStatus, LinkRef, LinkView, LinksInput, LinksView,
    ListedInView, LoginInput, MediaInput, MediaPart, MediaState, MediaView, MemberAccess,
    NotComparedView, OpenedMedia, ParsedView, PasswordIssued, PlaceView, PrepareImportInput,
    PreviewExportInput, PreviewPicture, PreviewView, ProblemView, ReadImagesInput,
    ReauthenticateInput, RecoverCaseInput, RecoverableCase, RecoverableCases, RecoveryKeyCreated,
    RecoveryKeyStatus, RejectedItem, ReopenCaseInput, Reply, RestoreCaseMemberInput, RowView,
    RowsInput, SavedCheckpoint, SearchInput, SearchView, SearchedFilesView, SelectSourceInput,
    SessionStatus, SetCaseMemberInput, SetPasswordInput, SetUserRoleInput, SignedStanding,
    SimilarImageView, SimilarInput, SimilarView, StartImportInput, StartProcessingInput,
    StorageState, TableView, TestRecoveryKeyInput, TextPieceView, TextPlaceView, TimePrecision,
    UseHashListInput, UserDisabled, UserInput, UserSummary, VerificationResult, VerificationView,
    VerifyEvidenceInput, VerifyUserKeyInput, VersionView, VoidImportInput, VoidView, WarningView,
};
pub use dispatcher::Dispatcher;
pub use domain_identity::Role;
pub use session::media_type;
