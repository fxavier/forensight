//! Aquisição Android: lê um telefone por USB, com a depuração que o dono ativou (ADR-016).
//!
//! **Só lê.** Do serviço de ficheiros usa listar, ver atributos e receber; do sistema, a lista fechada
//! de perguntas em `phone`. Não há aqui nenhum pedido que escreva, apague ou mova.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod adb;
mod files;
mod key;
mod phone;

pub use adb::{Fault, Patience, Pipe};
pub use key::AdbKey;
pub use phone::{ListStop, Phone, ReadStop};
