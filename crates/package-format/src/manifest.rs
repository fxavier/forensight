//! `manifest.json`: tudo o que o pacote tem, além da custódia e da sua assinatura.

use serde::{Deserialize, Serialize};

/// Os campos estão por ordem alfabética, como no relatório: assim a forma escrita é a canónica.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(title = "Package manifest", extend("$id" = "forensight/package-manifest/1.0")))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub case_id: String,
    /// Pela ordem em que estão no pacote: o relatório, as instruções e os objetos.
    pub files: Vec<PackagedFile>,
    pub manifest_version: ManifestVersion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum ManifestVersion {
    #[serde(rename = "1.0")]
    V1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackagedFile {
    pub name: String,
    /// Em hexadecimal minúsculo.
    pub sha256: String,
    pub size_bytes: u64,
}

impl Manifest {
    /// Os bytes de `manifest.json`.
    ///
    /// # Errors
    /// Só se faltar memória: todos os tipos têm forma em JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

/// Nome de um objeto no pacote. O original pode ser hostil e só está no relatório.
///
/// `None` se não for um identificador: é também o que impede um nome de sair da pasta para onde se
/// extrai.
#[must_use]
pub fn object_name(object_id: &str) -> Option<String> {
    let is_id = object_id.len() == 36
        && object_id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b'-'));
    is_id.then(|| format!("objects/{object_id}"))
}
