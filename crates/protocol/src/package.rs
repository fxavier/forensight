//! Exportação de um pacote de evidência (`docs/06-INTEGRATION-CONTRACTS.md`, secção 11).
//!
//! A aplicação faz os ficheiros pequenos e o broker acrescenta os objetos, porque só ele os decifra.
//! Pela ordem: [`PACKAGE_BEGIN`], [`PACKAGE_PART`] as vezes que forem precisas, a lista dos objetos
//! com [`crate::INGEST_PLAN_PART`] e `packageId` no lugar da sessão, e [`PACKAGE_WRITE`].

use serde::{Deserialize, Serialize};

use crate::{Id, Secret};

/// Cria o ficheiro. Nunca escreve por cima de outro.
pub const PACKAGE_BEGIN: &str = "package.begin";
/// Conteúdo dos ficheiros pequenos, seguido, pela ordem em que foram declarados.
pub const PACKAGE_PART: &str = "package.part";
/// Acrescenta os objetos e acaba o pacote. Responde logo. Pára-se, a qualquer altura, com
/// [`crate::INGEST_CANCEL`]; acaba com [`PACKAGE_FINISHED`] e `ingest.finished`.
pub const PACKAGE_WRITE: &str = "package.write";
/// Evento: o pacote está completo no disco, ou não ficou nada, a menos que `fileLeft` o diga.
pub const PACKAGE_FINISHED: &str = "package.finished";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BeginPackageRequest {
    pub package_id: Id,
    pub case_id: Id,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
    /// Na pasta que a pessoa escolheu no diálogo nativo.
    pub path: String,
    /// Cifrado com um código, que vem na resposta.
    pub sealed: bool,
    /// Os ficheiros que vêm antes dos objetos.
    pub files: Vec<PackageFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageFile {
    pub name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeginPackageResponse {
    /// O que abre um pacote cifrado. Não fica guardado em lado nenhum.
    pub code: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackagePartRequest {
    pub package_id: Id,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WritePackageRequest {
    pub package_id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageFinished {
    pub package_id: Id,
    /// `null` se o pacote está completo.
    pub failure: Option<PackageFailure>,
    /// O objeto que o impediu, se foi um.
    pub object_id: Option<Id>,
    /// Do ficheiro. Zero se falhou.
    pub size_bytes: u64,
    /// Falhou, e não se conseguiu apagar o que já estava escrito.
    pub file_left: bool,
}

/// Porque um pacote não saiu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PackageFailure {
    /// Um objeto não é o que o caso registou.
    Altered,
    /// Um objeto não está no cofre.
    Missing,
    /// O disco não deixou ler um objeto até ao fim.
    Unreadable,
    Cancelled,
    /// O destino ficou cheio, foi retirado ou não aceita um ficheiro deste tamanho.
    NotWritten,
}

impl PackageFailure {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Altered => "ALTERED",
            Self::Missing => "MISSING",
            Self::Unreadable => "UNREADABLE",
            Self::Cancelled => "CANCELLED",
            Self::NotWritten => "NOT_WRITTEN",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PackageFailure as F;

    #[test]
    fn failures_are_written_as_the_contract_names_them() {
        for failure in [
            F::Altered,
            F::Missing,
            F::Unreadable,
            F::Cancelled,
            F::NotWritten,
        ] {
            assert_eq!(serde_json::to_value(failure).unwrap(), failure.as_str());
        }
    }
}
