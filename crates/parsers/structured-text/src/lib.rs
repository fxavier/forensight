//! Leitor de property lists da Apple, binárias e em XML. JSON e XML virão com a DF-011.7.
//!
//! Lê bytes hostis: nada aqui confia num tamanho, numa referência ou numa profundidade.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod analyze;
pub mod binary;
mod xml;

pub use analyze::{BOOLEAN, COLUMNS, TABLE, analyze};
