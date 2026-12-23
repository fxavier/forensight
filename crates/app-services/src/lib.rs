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
    AppStatus, BootstrapInput, BreakKind, CaseCreated, CaseHeader, CaseInput, CaseMember,
    CaseSummary, CaseView, Command, CommandError, CommandErrorCode, CreateCaseInput,
    CreateUserInput, CustodyBreak, CustodyEntry, CustodyView, DisableUserInput, KeyStatus,
    KeyVerification, LoginInput, ReauthenticateInput, RecoveryKeyCreated, RecoveryKeyStatus, Reply,
    SessionStatus, SetPasswordInput, SetUserRoleInput, StorageState, TestRecoveryKeyInput,
    UserCreated, UserSummary, VerifyUserKeyInput,
};
pub use dispatcher::Dispatcher;
pub use domain_identity::Role;
