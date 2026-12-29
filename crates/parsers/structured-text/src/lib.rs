//! Leitor de property lists da Apple, binárias e em XML, de JSON e de XML, e das respostas de
//! um Android a `content query`.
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
mod content;
mod json;
mod markup;
mod xml;

pub use analyze::{BOOLEAN, COLUMNS, Format, analyze};
/// Para o leitor de documentos, que tem outro XML.
pub use {markup::attributes, xml::unescape};
