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
    BrokenAt, Counts, ExcludedImport, Exclusion, HashComparison, HashObstacle, Identification,
    ImportMethod, Incident, Limitation, Report, ReportAnalysis, ReportAnchor, ReportAnchoring,
    ReportCase, ReportCustody, ReportEvent, ReportFile, ReportHashList, ReportImport, ReportItem,
    ReportMark, ReportMarkedFile, ReportName, ReportNote, ReportObject, ReportPlace, ReportRecord,
    ReportVerification, ReportVersion, ReportVoid, Software,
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

/// O maior ficheiro de texto de um pacote. O verificador lê-os para a memória, e o produto não faz
/// um que ele não aceite.
// ponytail: um pacote hostil deste tamanho ainda pode gastar vários GB ao ser lido. Ler por partes se
// isso contar.
pub const MAX_TEXT: usize = 256 * 1024 * 1024;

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
  Que nada mudou desde que o pacote foi assinado. Não prova quem o assinou: peça
  a quem o exportou, por outra via, o SHA-256 do manifesto, e confirme que é igual
  ao que o programa mostra. Se já tinha um ponto de controlo do caso, de antes da
  exportação, pode também compará-lo:

    forensight-verify pacote.zip --checkpoint checkpoint.json

  Não prova que os ficheiros não tinham sido alterados antes de serem importados.
";

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use schemars::{JsonSchema, schema_for};

    use super::{Manifest, Report};

    fn check<T: JsonSchema>(name: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts")
            .join(format!("{name}.schema.json"));
        let generated = serde_json::to_string_pretty(&schema_for!(T)).unwrap() + "\n";
        if std::env::var_os("UPDATE_CONTRACTS").is_some() {
            fs::write(&path, &generated).unwrap();
        }
        assert!(
            fs::read_to_string(&path).unwrap() == generated,
            "{name}.schema.json is out of date; run UPDATE_CONTRACTS=1 cargo test -p package-format"
        );
    }

    /// Para quem quiser ler um pacote sem o `forensight-verify`.
    #[test]
    fn schemas_match_the_rust_types() {
        check::<Manifest>("package-manifest");
        check::<Report>("report");
    }
}
