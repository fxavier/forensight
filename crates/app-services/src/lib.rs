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
    AppStatus, BootstrapInput, Command, CommandError, CommandErrorCode, LoginInput,
    ReauthenticateInput, Reply, SessionStatus, StorageState,
};
pub use dispatcher::Dispatcher;
