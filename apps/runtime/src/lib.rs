//! Broker e workers. O executável está em `main.rs`; aqui fica o que os testes também usam.

#![forbid(unsafe_code)]

mod acquire;
mod broker;
mod checkpoint;
mod identity;
mod ingest;
mod package;

pub use acquire::acquire;
pub use broker::run;
pub use vault::Vault;
