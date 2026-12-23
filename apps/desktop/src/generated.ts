// Gerado a partir de crates/app-services. Não editar.

export type BrokerState = "starting" | "active" | "unavailable";

export type StorageState = "starting" | "inUse" | "setupRequired" | "ready" | "keyUnavailable" | "unreadable" | "newer" | "unavailable";

export type SessionStatus = { displayName: string, locked: boolean, };

export type AppStatus = { version: string, broker: BrokerState, storage: StorageState, session: SessionStatus | null, };

export type CommandErrorCode = "NOT_AUTHENTICATED" | "SESSION_LOCKED" | "SESSION_ACTIVE" | "REAUTHENTICATION_REQUIRED" | "INVALID_CREDENTIALS" | "THROTTLED" | "ALREADY_INITIALISED" | "INVALID_USERNAME" | "INVALID_DISPLAY_NAME" | "INVALID_PASSWORD" | "BROKER_UNAVAILABLE" | "KEY_UNAVAILABLE" | "APP_IN_USE" | "STORAGE_UNAVAILABLE" | "STORAGE_FULL" | "DATABASE_UNREADABLE" | "DATABASE_NEWER" | "INTERNAL_ERROR";

export type CommandError = { code: CommandErrorCode, 
/**
 * Só com `THROTTLED`.
 */
retryAfterSeconds: number | null, };

export type BootstrapInput = { username: string, displayName: string, password: string, };

export type LoginInput = { username: string, password: string, };

export type ReauthenticateInput = { password: string, };
