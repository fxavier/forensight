//! Broker e workers. O executável está em `main.rs`; aqui fica o que os testes também usam.

#![forbid(unsafe_code)]

mod broker;
mod identity;

pub use broker::run;
