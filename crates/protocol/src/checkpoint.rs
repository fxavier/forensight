//! Assinar checkpoints da custódia (`docs/06-INTEGRATION-CONTRACTS.md`, secção 3).

use serde::{Deserialize, Serialize};

use crate::values::{Id, Sha256};

/// Pedido: assinar até onde vai a cadeia de um caso. Repetir a última posição devolve a mesma
/// assinatura; uma anterior, ou a mesma com outro hash, é `CHECKPOINT_REGRESSION`.
pub const CHECKPOINT_SIGN: &str = "checkpoint.sign";
/// Pedido: a última posição que o broker assinou de um caso.
pub const CHECKPOINT_LAST: &str = "checkpoint.last";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignCheckpointRequest {
    pub case_id: Id,
    pub seq: i64,
    pub event_hash: Sha256,
}

/// Em hexadecimal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignCheckpointResponse {
    pub public_key: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LastCheckpointRequest {
    pub case_id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastCheckpointResponse {
    /// `None` se ainda não assinou nenhum.
    pub last: Option<SignedPosition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedPosition {
    pub seq: i64,
    pub event_hash: Sha256,
}
