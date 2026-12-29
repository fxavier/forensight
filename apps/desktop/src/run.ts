import { invoke } from "@tauri-apps/api/core";

import type {
  ArtifactsInput,
  CompareInput,
  ComparisonView,
  ConversationInput,
  ConversationsInput,
  ConversationsView,
  BackupFilesInput,
  BackupFilesView,
  ArtifactView,
  AddHashListInput,
  AnchorCheckpointInput,
  BookmarkFileInput,
  BookmarkInput,
  BookmarkView,
  BootstrapInput,
  CaseCreated,
  CaseInput,
  CaseSummary,
  CaseView,
  CheckpointInput,
  CommandError,
  CreateCaseInput,
  CreateUserInput,
  CustodyComparison,
  CustodyInput,
  CustodyView,
  ExportPackageInput,
  ExportPreview,
  Exported,
  HashListView,
  ImagesInput,
  ImageView,
  ImportItemView,
  FilesInput,
  FilesView,
  ImportInput,
  ImportItemsInput,
  ImportPlanView,
  ImportSource,
  ImportView,
  JobInput,
  JobView,
  ParsedView,
  RowView,
  RowsInput,
  LinksInput,
  LinksView,
  SearchInput,
  SearchView,
  PrepareImportInput,
  PreviewExportInput,
  StartImportInput,
  StartProcessingInput,
  UseHashListInput,
  UserInput,
  LoginInput,
  MediaInput,
  OpenedMedia,
  PreviewView,
  ReadImagesInput,
  ReauthenticateInput,
  RecoveryKeyCreated,
  DocumentInput,
  DocumentView,
  RecoveryKeyStatus,
  RecoverCaseInput,
  RecoverableCases,
  ReopenCaseInput,
  RestoreCaseMemberInput,
  SavedCheckpoint,
  SelectSourceInput,
  SetCaseMemberInput,
  SetPasswordInput,
  SetUserRoleInput,
  SimilarInput,
  SimilarView,
  TestRecoveryKeyInput,
  PasswordIssued,
  UserDisabled,
  UserSummary,
  VerifyEvidenceInput,
  VerifyUserKeyInput,
  VoidImportInput,
} from "./generated";
import { messages } from "./messages";

/** O que cada comando recebe e devolve. */
export interface Commands {
  bootstrap: [BootstrapInput, null];
  login: [LoginInput, null];
  logout: [undefined, null];
  lock: [undefined, null];
  reauthenticate: [ReauthenticateInput, null];
  set_password: [SetPasswordInput, null];
  list_users: [undefined, UserSummary[]];
  create_user: [CreateUserInput, PasswordIssued];
  set_user_role: [SetUserRoleInput, null];
  reset_user: [UserInput, PasswordIssued];
  disable_user: [UserInput, UserDisabled];
  verify_user_key: [VerifyUserKeyInput, null];
  get_recovery_key: [undefined, RecoveryKeyStatus | null];
  create_recovery_key: [undefined, RecoveryKeyCreated];
  test_recovery_key: [TestRecoveryKeyInput, null];
  list_cases: [undefined, CaseSummary[]];
  create_case: [CreateCaseInput, CaseCreated];
  get_case: [CaseInput, CaseView];
  list_custody: [CustodyInput, CustodyView];
  set_case_member: [SetCaseMemberInput, null];
  close_case: [CaseInput, null];
  reopen_case: [ReopenCaseInput, null];
  archive_case: [CaseInput, null];
  restore_case_member: [RestoreCaseMemberInput, null];
  /** `null` se a pessoa fechar o diálogo sem escolher. */
  select_import_source: [SelectSourceInput, ImportSource | null];
  /** O telefone ligado por USB. */
  select_device: [undefined, ImportSource];
  prepare_import: [PrepareImportInput, ImportPlanView];
  start_import: [StartImportInput, null];
  cancel_import: [CaseInput, null];
  list_evidence: [CaseInput, ImportView[]];
  list_import_items: [ImportItemsInput, ImportItemView[]];
  list_files: [FilesInput, FilesView];
  /** `null` se a pessoa fechar o diálogo sem escolher. */
  add_hash_list: [AddHashListInput, HashListView | null];
  use_hash_list: [UseHashListInput, null];
  list_hash_lists: [CaseInput, HashListView[]];
  verify_evidence: [VerifyEvidenceInput, null];
  cancel_verification: [CaseInput, null];
  start_processing: [StartProcessingInput, null];
  analyse_answers: [CaseInput, null];
  read_images: [ReadImagesInput, null];
  identify_files: [ImportInput, null];
  read_documents: [ImportInput, null];
  compare_images: [CaseInput, null];
  cancel_job: [CaseInput, null];
  list_jobs: [CaseInput, JobView[]];
  get_job: [JobInput, ParsedView];
  list_job_rows: [RowsInput, RowView[]];
  list_artifacts: [ArtifactsInput, ArtifactView[]];
  list_conversations: [ConversationsInput, ConversationsView];
  search_artifacts: [SearchInput, SearchView];
  list_links: [LinksInput, LinksView];
  bookmark: [BookmarkInput, BookmarkView | null];
  bookmark_file: [BookmarkFileInput, BookmarkView | null];
  get_conversation: [ConversationInput, ArtifactView[]];
  compare_artifacts: [CompareInput, ComparisonView];
  list_images: [ImagesInput, ImageView[]];
  get_document: [DocumentInput, DocumentView];
  list_similar_images: [SimilarInput, SimilarView];
  preview_media: [MediaInput, PreviewView];
  open_media: [MediaInput, OpenedMedia];
  list_backup_files: [BackupFilesInput, BackupFilesView];
  create_checkpoint: [CaseInput, null];
  anchor_checkpoint: [AnchorCheckpointInput, null];
  /** `null` se a pessoa fechar o diálogo sem escolher. */
  save_checkpoint: [CheckpointInput, SavedCheckpoint | null];
  /** `null` se a pessoa fechar o diálogo sem escolher. */
  verify_custody: [CaseInput, CustodyComparison | null];
  void_import: [VoidImportInput, null];
  restore_voided_import: [ImportInput, null];
  remove_backup_password: [ImportInput, null];
  list_recoverable_cases: [undefined, RecoverableCases];
  recover_case_access: [RecoverCaseInput, null];
  preview_export: [PreviewExportInput, ExportPreview];
  /** `null` se a pessoa fechar o diálogo sem escolher. */
  export_package: [ExportPackageInput, Exported | null];
  cancel_export: [CaseInput, null];
  /** `null` também se a pessoa fechar o diálogo sem escolher. */
  install_licence: [undefined, null];
}

/**
 * Executa um comando. Devolve o texto do erro, ou `null` se correu bem; a resposta vai para
 * `onReply`.
 */
export type Run = <C extends keyof Commands>(
  command: C,
  input: Commands[C][0],
  onReply?: (reply: Commands[C][1]) => void,
) => Promise<string | null>;

function isCommandError(error: unknown): error is CommandError {
  return typeof error === "object" && error !== null && "code" in error;
}

export function errorText(error: unknown): string {
  return isCommandError(error)
    ? messages.error(error.code, error.retryAfterSeconds)
    : messages.error("INTERNAL_ERROR", null);
}

export const run: Run = async (command, input, onReply) => {
  try {
    const reply = await invoke<Commands[typeof command][1]>(
      command,
      input && { input },
    );
    onReply?.(reply);
    return null;
  } catch (error) {
    return errorText(error);
  }
};
