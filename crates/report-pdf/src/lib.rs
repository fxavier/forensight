//! O PDF de um relatório, feito só do `report.json`.
//!
//! É para ler e imprimir. A referência é o `report.json`, cujo nome e SHA-256 estão em todas as páginas. Não diz
//! quando foi feito: o mesmo relatório dá os mesmos bytes.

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

mod labels;
mod layout;
mod sections;

pub use layout::is_hidden;
use package_format::Report;

/// Porque não se fez o PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRendered;

/// Os bytes do PDF. `file` e `sha256` são os do `report.json` de onde `report` vem.
///
/// # Errors
/// Se não se conseguir escrever o PDF.
pub fn render(report: &Report, file: &str, sha256: &str) -> Result<Vec<u8>, NotRendered> {
    let mut layout = layout::Layout::new()?;
    sections::write(&mut layout, report, file, sha256);
    layout.finish(
        &format!("Relatório do caso {}", report.case.number),
        &format!("Feito de {file}, SHA-256 {sha256}"),
    )
}

#[cfg(test)]
mod tests;
