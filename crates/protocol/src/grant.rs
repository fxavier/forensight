//! Autorização de execução, criada pela aplicação e consumida uma só vez pelo broker.

use serde::{Deserialize, Serialize};

use crate::values::{DeviceRef, Id, ProviderId, Sha256, Timestamp};

/// Autoriza uma sessão com um plano exato. Ver `docs/06-INTEGRATION-CONTRACTS.md`, secção 4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(title = "Execution grant", extend("$id" = "forensight/execution-grant/1.0")))]
pub struct ExecutionGrant {
    pub grant_id: Id,
    pub session_id: Id,
    pub case_id: Id,
    pub plan_hash: Sha256,
    pub provider_id: ProviderId,
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "DeviceRef"))]
    pub device_ref: Option<DeviceRef>,
    pub expires_at: Timestamp,
}
