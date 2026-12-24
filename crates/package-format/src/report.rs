//! `report.json`: o que se importou para um caso, com que método e resultado, e a sua custódia.
//!
//! É JSON canónico (RFC 8785) e não diz quando foi feito: a mesma entrada dá os mesmos bytes. Para o
//! escrever de uma vez, sem uma segunda cópia em memória, **os campos de cada tipo estão por ordem
//! alfabética do seu nome em JSON**; um teste compara o resultado com a forma canónica.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Um relatório inteiro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(title = "Report", extend("$id" = "forensight/report/1.0")))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub anchoring: ReportAnchoring,
    pub case: ReportCase,
    pub custody: ReportCustody,
    /// Importações do caso que não estão em `imports`, e porquê.
    pub excluded: Vec<ExcludedImport>,
    pub imports: Vec<ReportImport>,
    pub limitations: Vec<Limitation>,
    pub report_version: ReportVersion,
    pub software: Software,
    /// Verificações da evidência já seladas, de todo o caso.
    pub verifications: Vec<ReportVerification>,
}

impl Report {
    /// Os bytes de `report.json`.
    ///
    /// # Errors
    /// Só se faltar memória: todos os tipos têm forma em JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum ReportVersion {
    #[serde(rename = "1.0")]
    V1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Software {
    pub product: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportCase {
    pub classification: String,
    pub created_at: String,
    pub id: String,
    pub number: String,
    pub process_number: Option<String>,
    pub reference: String,
    pub status: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportImport {
    /// Texto livre, nunca validado.
    pub authorization_reference: Option<String>,
    /// `CONFIRMED`: por quem importou, e não por outra pessoa.
    pub clearance: String,
    pub counts: Counts,
    pub created_at: String,
    pub finished_at: Option<String>,
    /// Pela ordem do plano. Nenhum é omitido.
    pub items: Vec<ReportItem>,
    pub method: ImportMethod,
    pub operator: String,
    pub plan_hash: String,
    /// Texto livre, nunca validado.
    pub purpose: Option<String>,
    pub session_id: String,
    pub source_description: String,
    pub status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Counts {
    pub acquired: u64,
    /// Tentados, ou recusados, sem serem adquiridos.
    pub failed: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportMethod {
    pub provider_id: String,
    pub provider_version: String,
    /// `IMPORT` ou `ACQUISITION`.
    pub source_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportItem {
    /// O mesmo nos ficheiros que só fazem sentido juntos, como uma base SQLite e o seu `-wal`.
    pub group_id: Option<String>,
    /// Milissegundos desde 1970, como o sistema de ficheiros o dizia ao planear.
    pub modified_at_ms: Option<i64>,
    pub object: Option<ReportObject>,
    pub outcome: String,
    /// Onde estava no computador que importou.
    pub path: String,
    pub plan_item_id: String,
    pub reason_code: Option<String>,
    /// Ao planear.
    pub size_bytes: u64,
}

/// O que ficou no cofre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportObject {
    pub acquired_at: String,
    /// `HOST_ONLY`: calculado só por quem importou.
    pub hash_origin: String,
    /// Todas as vezes em que não passou numa verificação.
    pub incidents: Vec<Incident>,
    pub object_id: String,
    /// `null` só em quarentena: o que se leu não é de confiança.
    pub sha256: Option<String>,
    pub size_bytes: Option<u64>,
    /// `SEALED` ou `QUARANTINED`.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Incident {
    pub detected_at: String,
    pub detected_by: String,
    pub reason_code: String,
}

/// Uma importação que ficou de fora. Só se diz qual é, e não o que tem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExcludedImport {
    pub created_at: String,
    pub reason: Exclusion,
    pub session_id: String,
    pub source_description: String,
    pub total: u64,
    pub voided: Option<ReportVoid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Exclusion {
    /// Quem exportou não a escolheu.
    NotSelected,
    /// Ainda estava a decorrer.
    Running,
    /// Foi anulada por um responsável: nunca entra.
    Voided,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportVoid {
    pub at: String,
    pub by: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportVerification {
    pub checked: u32,
    pub failed: u32,
    pub finished_at: String,
    /// `null` se foi todo o caso.
    pub object_id: Option<String>,
    pub quarantined: u32,
    pub result: String,
    pub started_at: String,
    pub total: u32,
    pub verified_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportCustody {
    /// Onde a cadeia se parte. `null` se confere.
    pub broken: Option<BrokenAt>,
    /// Todos, por ordem.
    pub events: Vec<ReportEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrokenAt {
    pub kind: String,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportEvent {
    pub event_hash: String,
    /// O conteúdo que o hash cobre. Se `withheld`, `detail` é só o seu hash: a cadeia confirma-se na mesma.
    pub payload: Value,
    pub prev_hash: String,
    pub seq: i64,
    /// O evento é de uma importação que ficou de fora.
    pub withheld: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportAnchoring {
    /// O último ponto de controlo que alguém declarou ter guardado fora do computador.
    pub last_anchor: Option<ReportAnchor>,
    /// Se a custódia ainda tem o que este computador assinou: `CONSISTENT`, `REGRESSED`,
    /// `DAMAGED` ou `UNKNOWN`.
    pub signed: String,
    /// Eventos depois dele.
    pub unanchored: u32,
    pub unanchored_since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportAnchor {
    pub declared_at: String,
    pub declared_by: String,
    pub event_hash: String,
    /// Onde essa pessoa disse que ficou.
    pub location: String,
    /// Se a custódia ainda tem esse evento. Se não, não cobre nada.
    pub matches_custody: bool,
    pub public_key: String,
    pub seq: i64,
    pub signature: String,
}

/// O que o relatório não prova.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limitation {
    pub code: String,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use domain_custody::canonical;
    use serde_json::json;

    use super::*;

    fn text(value: &str) -> String {
        value.to_owned()
    }

    /// Com um de cada, para que todos os campos sejam comparados.
    fn report() -> Report {
        let void = ReportVoid {
            at: text("a"),
            by: text("b"),
            reason: text("Engano\n\"x\" \u{1f}\u{20ac}"),
        };
        Report {
            anchoring: ReportAnchoring {
                last_anchor: Some(ReportAnchor {
                    declared_at: text("a"),
                    declared_by: text("b"),
                    event_hash: text("c"),
                    location: text("d"),
                    matches_custody: true,
                    public_key: text("e"),
                    seq: 1,
                    signature: text("f"),
                }),
                signed: text("CONSISTENT"),
                unanchored: 1,
                unanchored_since: None,
            },
            case: ReportCase {
                classification: text("a"),
                created_at: text("b"),
                id: text("c"),
                number: text("d"),
                process_number: None,
                reference: text("e"),
                status: text("f"),
                title: text("g"),
            },
            custody: ReportCustody {
                broken: Some(BrokenAt {
                    kind: text("ALTERED"),
                    seq: 1,
                }),
                events: vec![ReportEvent {
                    event_hash: text("a"),
                    payload: json!({"id": "1", "detail": {"b": 1, "a": null}}),
                    prev_hash: text("b"),
                    seq: 1,
                    withheld: false,
                }],
            },
            excluded: vec![ExcludedImport {
                created_at: text("a"),
                reason: Exclusion::Voided,
                session_id: text("b"),
                source_description: text("c"),
                total: 2,
                voided: Some(void),
            }],
            imports: vec![ReportImport {
                authorization_reference: None,
                clearance: text("a"),
                counts: Counts {
                    acquired: 1,
                    failed: 0,
                    total: 1,
                },
                created_at: text("b"),
                finished_at: None,
                items: vec![ReportItem {
                    group_id: None,
                    modified_at_ms: Some(-1),
                    object: Some(ReportObject {
                        acquired_at: text("a"),
                        hash_origin: text("HOST_ONLY"),
                        incidents: vec![Incident {
                            detected_at: text("a"),
                            detected_by: text("b"),
                            reason_code: text("c"),
                        }],
                        object_id: text("b"),
                        sha256: None,
                        size_bytes: Some(3),
                        state: text("c"),
                    }),
                    outcome: text("a"),
                    path: text("/ação"),
                    plan_item_id: text("b"),
                    reason_code: None,
                    size_bytes: 3,
                }],
                method: ImportMethod {
                    provider_id: text("a"),
                    provider_version: text("b"),
                    source_type: text("IMPORT"),
                },
                operator: text("c"),
                plan_hash: text("d"),
                purpose: None,
                session_id: text("e"),
                source_description: text("f"),
                status: text("g"),
            }],
            limitations: vec![Limitation {
                code: text("a"),
                text: text("b"),
            }],
            report_version: ReportVersion::V1,
            software: Software {
                product: text("a"),
                version: text("b"),
            },
            verifications: vec![ReportVerification {
                checked: 1,
                failed: 0,
                finished_at: text("a"),
                object_id: None,
                quarantined: 0,
                result: text("b"),
                started_at: text("c"),
                total: 1,
                verified_by: text("d"),
            }],
        }
    }

    #[test]
    fn a_report_is_written_in_its_canonical_form() {
        let report = report();
        let json = report.to_json().unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(canonical(&value).unwrap(), json);
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    }
}
