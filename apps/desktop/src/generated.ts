// Gerado a partir de crates/app-services. Não editar.

export type Role = "ADMIN" | "LAB_MANAGER" | "OPERATOR" | "EXAMINER" | "REVIEWER";

export type BrokerState = "starting" | "active" | "unavailable";

export type StorageState = "starting" | "inUse" | "setupRequired" | "ready" | "keyUnavailable" | "unreadable" | "newer" | "unavailable";

export type KeyStatus = { 
/**
 * Para duas pessoas compararem.
 */
code: string, verified: boolean, };

export type KeyVerification = { 
/**
 * Nome da pessoa e, entre parênteses, o nome de utilizador, que é único.
 */
by: string, 
/**
 * RFC 3339, em UTC.
 */
at: string, };

export type SessionStatus = { displayName: string, role: Role, locked: boolean, 
/**
 * Entrou com uma palavra-passe temporária: só pode definir a sua ou sair.
 */
passwordRequired: boolean, 
/**
 * Chave do dono da sessão. `None` até definir a palavra-passe.
 */
key: KeyStatus | null, };

export type AppStatus = { version: string, broker: BrokerState, storage: StorageState, session: SessionStatus | null, };

export type CommandErrorCode = "NOT_AUTHENTICATED" | "SESSION_LOCKED" | "SESSION_ACTIVE" | "REAUTHENTICATION_REQUIRED" | "PASSWORD_REQUIRED" | "FORBIDDEN" | "INVALID_CREDENTIALS" | "THROTTLED" | "ALREADY_INITIALISED" | "INVALID_USERNAME" | "INVALID_DISPLAY_NAME" | "INVALID_PASSWORD" | "PASSWORD_REUSED" | "USERNAME_TAKEN" | "OWN_ACCOUNT" | "VERIFIED_ADMINISTRATOR" | "ACCOUNT_CHANGED" | "VERIFIER_NOT_ALLOWED" | "KEY_ALREADY_VERIFIED" | "KEY_NOT_VERIFIED" | "RECOVERY_KEY_CHANGED" | "RECOVERY_CODE_WRONG" | "BROKER_UNAVAILABLE" | "KEY_UNAVAILABLE" | "APP_IN_USE" | "STORAGE_UNAVAILABLE" | "STORAGE_FULL" | "DATABASE_UNREADABLE" | "DATABASE_NEWER" | "INTERNAL_ERROR";

export type CommandError = { code: CommandErrorCode, 
/**
 * Só com `THROTTLED`.
 */
retryAfterSeconds: number | null, };

export type BootstrapInput = { username: string, displayName: string, password: string, };

export type LoginInput = { username: string, password: string, };

export type ReauthenticateInput = { password: string, };

export type SetPasswordInput = { password: string, };

export type UserSummary = { id: string, username: string, displayName: string, role: Role, enabled: boolean, key: KeyStatus | null, 
/**
 * Quem verificou a chave em uso, para que uma verificação estranha dê nas vistas.
 */
verification: KeyVerification | null, 
/**
 * Milissegundos desde 1970. `None` se não houver palavra-passe temporária por usar.
 */
temporaryPasswordExpiresAt: number | null, };

export type CreateUserInput = { username: string, displayName: string, role: Role, };

export type UserCreated = { temporaryPassword: string, };

export type SetUserRoleInput = { userId: string, role: Role, };

export type DisableUserInput = { userId: string, };

export type VerifyUserKeyInput = { username: string, password: string, };

export type RecoveryKeyStatus = { 
/**
 * Nome da pessoa e, entre parênteses, o nome de utilizador.
 */
createdBy: string, 
/**
 * RFC 3339, em UTC.
 */
createdAt: string, testedAt: string | null, };

export type RecoveryKeyCreated = { code: string, };

export type TestRecoveryKeyInput = { code: string, };
