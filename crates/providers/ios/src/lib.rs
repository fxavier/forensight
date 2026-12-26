//! Aquisição de iPhone: um backup completo, pedido ao telefone por USB (ADR-026).
//!
//! **Não muda nada no telefone** além de ele passar a confiar neste computador. Quem fala com ele pelo cabo é o
//! serviço da Apple desta máquina; aqui só se é seu cliente.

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

mod backup;
mod key;
mod phone;

pub use idevice;
pub use key::PairingKey;
pub use phone::{Found, Iphone, Patience, connected};

/// Quem ouvia já não quer mais.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped;
