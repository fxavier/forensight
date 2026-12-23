import { invoke } from "@tauri-apps/api/core";

import type {
  BootstrapInput,
  CaseCreated,
  CaseInput,
  CaseSummary,
  CaseView,
  CommandError,
  CreateCaseInput,
  CreateUserInput,
  CustodyView,
  DisableUserInput,
  LoginInput,
  ReauthenticateInput,
  RecoveryKeyCreated,
  RecoveryKeyStatus,
  ReopenCaseInput,
  SetCaseMemberInput,
  SetPasswordInput,
  SetUserRoleInput,
  TestRecoveryKeyInput,
  UserCreated,
  UserDisabled,
  UserSummary,
  VerifyUserKeyInput,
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
  create_user: [CreateUserInput, UserCreated];
  set_user_role: [SetUserRoleInput, null];
  disable_user: [DisableUserInput, UserDisabled];
  verify_user_key: [VerifyUserKeyInput, null];
  get_recovery_key: [undefined, RecoveryKeyStatus | null];
  create_recovery_key: [undefined, RecoveryKeyCreated];
  test_recovery_key: [TestRecoveryKeyInput, null];
  list_cases: [undefined, CaseSummary[]];
  create_case: [CreateCaseInput, CaseCreated];
  get_case: [CaseInput, CaseView];
  list_custody: [CaseInput, CustodyView];
  set_case_member: [SetCaseMemberInput, null];
  close_case: [CaseInput, null];
  reopen_case: [ReopenCaseInput, null];
  archive_case: [CaseInput, null];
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
