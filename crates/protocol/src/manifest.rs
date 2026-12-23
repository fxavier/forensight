//! Manifesto de um objeto selado. Ver `docs/06-INTEGRATION-CONTRACTS.md`, secção 10.

use serde::{Deserialize, Serialize};

use crate::values::{Id, Sha256, Sha256Hex, Timestamp};

/// Descreve um objeto selado, a sua origem e o software que o tratou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(title = "Evidence manifest", extend("$id" = "forensight/evidence-manifest/2.0")))]
pub struct EvidenceManifest {
    pub manifest_version: ManifestVersion,
    pub evidence_object_id: Id,
    pub case_id: Id,
    pub session_id: Id,
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "Id"))]
    pub object_group_id: Option<Id>,
    pub source: Source,
    pub object: SealedObject,
    pub acquisition: Acquisition,
    pub software: Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum ManifestVersion {
    #[serde(rename = "2.0")]
    V2,
}

/// Origem do objeto. Uma aquisição identifica sempre o provider, o dispositivo e o item do plano.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "UPPERCASE",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Source {
    Import {
        path: String,
        #[serde(
            default,
            deserialize_with = "crate::values::not_null",
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(test, schemars(with = "String"))]
        provider_id: Option<String>,
        #[serde(
            default,
            deserialize_with = "crate::values::not_null",
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(test, schemars(with = "String"))]
        provider_version: Option<String>,
        #[serde(
            default,
            deserialize_with = "crate::values::not_null",
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(test, schemars(with = "String"))]
        device_ref: Option<String>,
        #[serde(
            default,
            deserialize_with = "crate::values::not_null",
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(test, schemars(with = "Id"))]
        plan_item_id: Option<Id>,
    },
    Acquisition {
        path: String,
        provider_id: String,
        provider_version: String,
        device_ref: String,
        plan_item_id: Id,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SealedObject {
    pub size_bytes: u64,
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "String"))]
    pub media_type: Option<String>,
    pub hash: ObjectHash,
    pub hash_origin: HashOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ObjectHash {
    pub algorithm: HashAlgorithm,
    pub value: Sha256Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum HashAlgorithm {
    #[serde(rename = "SHA-256")]
    Sha256,
}

/// Onde o hash foi calculado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum HashOrigin {
    DeviceAndHost,
    HostOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Acquisition {
    pub started_at: Timestamp,
    pub finished_at: Timestamp,
    pub outcome: AcquisitionOutcome,
    pub limitations: Vec<String>,
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "String"))]
    pub authorization_reference: Option<String>,
    pub plan_hash: Sha256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum AcquisitionOutcome {
    Acquired,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Software {
    pub product_version: String,
    pub runtime_version: String,
}
