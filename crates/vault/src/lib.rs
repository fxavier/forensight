//! Objetos cifrados e journal de selagem (`docs/06-INTEGRATION-CONTRACTS.md`, secção 7).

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

mod checkpoints;
mod journal;
mod object;

use std::{fmt, io};

pub use journal::{Batch, Entry, Pending, Sealed, Staged, State, Vault};
pub use object::{Digest, ObjectReader, ObjectWriter, read_object};

/// Porque uma operação do cofre falhou. Nunca inclui conteúdo nem chaves.
#[derive(Debug)]
pub enum VaultError {
    Io(io::Error),
    /// O objeto foi alterado, truncado ou trocado, ou não é deste caso.
    Integrity,
    /// O objeto excede o que o formato suporta.
    TooLarge,
    /// Quem lia pediu para parar.
    Stopped,
    Internal,
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "vault storage error: {error}"),
            Self::Integrity => f.write_str("vault object failed verification"),
            Self::TooLarge => f.write_str("object too large for the vault"),
            Self::Stopped => f.write_str("vault operation stopped"),
            Self::Internal => f.write_str("vault internal error"),
        }
    }
}

impl std::error::Error for VaultError {}

impl From<io::Error> for VaultError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
