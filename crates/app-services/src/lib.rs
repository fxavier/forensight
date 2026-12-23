//! Casos de uso, chamados pelo host e pelos testes, sem Tauri.

#![forbid(unsafe_code)]

mod broker;
mod dispatcher;

pub use broker::{Broker, BrokerState, Timeouts};
pub use dispatcher::{AppStatus, Command, Dispatcher, Reply};
