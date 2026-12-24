//! Formato do pacote exportado, partilhado com o verificador (`docs/06-INTEGRATION-CONTRACTS.md`,
//! secção 11).
//!
//! Um pacote é um ZIP sem compressão, com os ficheiros por esta ordem: [`MANIFEST`],
//! [`CHECKPOINT`], [`CUSTODY`], [`REPORT`], [`README`] e os objetos. Se não for em claro, o ZIP
//! inteiro vai cifrado com um código ([`sealed`]).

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

mod manifest;
mod report;
mod sealed;
mod writer;
mod zip;

pub use manifest::{Manifest, ManifestVersion, PackagedFile, object_name};
pub use report::{
    BrokenAt, Counts, ExcludedImport, Exclusion, ImportMethod, Incident, Limitation, Report,
    ReportAnchor, ReportAnchoring, ReportCase, ReportCustody, ReportEvent, ReportImport,
    ReportItem, ReportObject, ReportVerification, ReportVersion, ReportVoid, Software,
};
pub use sealed::{Opener, is_sealed};
pub use writer::PackageWriter;
pub use zip::{ReadError, ZipReader};

/// Todos os outros ficheiros, com o tamanho e o hash. O hash dele está na custódia.
pub const MANIFEST: &str = "manifest.json";
/// Assina a custódia até ao evento que tem o hash do manifesto.
pub const CHECKPOINT: &str = "checkpoint.json";
/// Um evento por linha, como em `custody.events` do relatório, mais o desta exportação.
pub const CUSTODY: &str = "custody.jsonl";
pub const REPORT: &str = "report.json";
pub const README: &str = "VERIFY.txt";

/// O conteúdo de [`README`].
pub const README_TEXT: &str = "\
ForenSight: pacote de evidência
===============================

Conteúdo
  manifest.json     os ficheiros deste pacote, com o tamanho e o hash SHA-256
  checkpoint.json   assinatura da cadeia de custódia
  custody.jsonl     cadeia de custódia, um evento por linha
  report.json       relatório: importações, resultados, hashes, limitações
  objects/          ficheiros importados, com o identificador que têm no relatório

O nome e o caminho originais de cada ficheiro estão em report.json: procure o
identificador em \"objectId\".

Como verificar
  Peça o programa forensight-verify a quem lhe entregou o pacote, de preferência
  por outra via, e corra-o sobre o ficheiro do pacote, sem o descomprimir:

    forensight-verify pacote.zip

  Não precisa de rede, nem de instalar nada, nem de ser administrador.

O que a verificação prova
  Que nada mudou desde que o pacote foi assinado. Não prova quem o assinou:
  confirme por outra via, com quem o exportou, a chave que o programa mostra, ou
  compare com um ponto de controlo guardado antes:

    forensight-verify pacote.zip --checkpoint checkpoint.json

  Não prova que os ficheiros não tinham sido alterados antes de serem importados.
";
