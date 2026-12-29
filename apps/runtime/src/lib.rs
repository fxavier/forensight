//! Broker e workers. O executável está em `main.rs`; aqui fica o que os testes também usam.

#![forbid(unsafe_code)]

mod acquire;
mod backup;
mod broker;
mod checkpoint;
mod copy;
mod device;
mod identity;
mod ingest;
mod iphone;
mod likeness;
mod package;
mod parse;
mod preview;

pub use acquire::acquire;
pub use broker::run;
pub use device::{device, usb_phone};
pub use parse::parse;
pub use provider_ios::connected as iphones;
pub use vault::Vault;
