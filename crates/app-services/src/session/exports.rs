//! Exportar um relatório: o que se escolheu, o que ficou de fora e a custódia, em JSON canónico.
//!
//! O ficheiro escreve-se primeiro e regista-se a seguir: a custódia nunca diz que saiu o que não
//! saiu. Se não se conseguir registar, o ficheiro é apagado.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::MutexGuard,
};

use domain_acquisition::SessionStatus;
use domain_custody::{BreakKind, Link, withhold};
use package_format::{
    BrokenAt, Counts, ExcludedImport, Exclusion, ImportMethod, Incident, Limitation, Report,
    ReportAnchor, ReportAnchoring, ReportCase, ReportCustody, ReportEvent, ReportImport,
    ReportItem, ReportObject, ReportVerification, ReportVersion, ReportVoid, Software,
};
use serde_json::{Value, json};
use storage_sqlite::{CaseDb, CaseFileChange, FullItemRecord, ImportRecord};

use super::{
    Core, Work, action,
    cases::{OpenCase, change_error, custody_event},
    checkpoints::{holds, save},
    imports::{parse_id, status},
    lock,
    packages::hex,
    report,
};
use crate::command::{
    AnchoringView, CommandError, CommandErrorCode, ExclusionReason, ExportImport,
    ExportPackageInput, ExportPreview, Exported, PreviewExportInput, SignedStanding,
};

/// O que nenhum relatório de uma importação prova. O texto vai no ficheiro, para quem o recebe.
const LIMITATIONS: [(&str, &str); 5] = [
    (
        "IMPORTED_FILES",
        "A evidência são ficheiros que já existiam no computador que os importou. O programa não os obteve do dispositivo de origem.",
    ),
    (
        "HASH_AT_IMPORT",
        "Os hashes foram calculados ao importar. Não provam que os ficheiros não tinham sido alterados antes disso.",
    ),
    (
        "CONTENT_NOT_ANALYSED",
        "O conteúdo dos ficheiros não foi analisado nem interpretado. As subpastas vazias não deixaram registo.",
    ),
    (
        "CUSTODY_UP_TO_LAST_ANCHOR",
        "Uma alteração da custódia só se deteta até ao último ponto de controlo guardado fora do computador.",
    ),
    (
        "ANCHOR_IS_DECLARED",
        "Que um ponto de controlo ficou guardado fora do computador, e onde, foi declarado por uma pessoa. O programa não o consegue confirmar.",
    ),
];
const EXCLUDED: (&str, &str) = (
    "IMPORTS_EXCLUDED",
    "Há importações do caso que ficaram de fora deste relatório. Estão declaradas em \"excluded\", e os eventos de custódia delas aparecem sem o detalhe. As verificações de todo o caso contam também os ficheiros dessas importações; as de um só ficheiro delas não aparecem.",
);
const UNRECORDED: (&str, &str) = (
    "VERIFICATION_NOT_RECORDED",
    "Houve uma verificação da evidência cujo resultado não se conseguiu registar no caso. Este relatório não diz o que ela encontrou: verifique a evidência de novo.",
);
const ALTERED: (&str, &str) = (
    "CUSTODY_ALTERED",
    "A cadeia de custódia foi alterada. Como há importações que ficaram de fora, os eventos a partir do ponto indicado em \"broken\" aparecem sem o detalhe: já não se sabe de que importação são.",
);
const NOT_ACQUIRED: (&str, &str) = (
    "ITEMS_NOT_ACQUIRED",
    "Nem todos os ficheiros foram importados. O resultado de cada um, e o motivo, estão em \"items\".",
);
const INTERRUPTED: (&str, &str) = (
    "IMPORT_INTERRUPTED",
    "Há uma importação interrompida por apurar: pode haver ficheiros guardados que não contam ainda como evidência.",
);

/// O que se leu do caso para exportar.
pub(super) struct Selection {
    case: OpenCase,
    events: Vec<Link>,
    broken: Option<BrokenAt>,
    /// Houve uma verificação que não se conseguiu registar.
    unrecorded: bool,
    /// Da mais antiga para a mais recente, com o estado e o motivo de ficarem de fora.
    imports: Vec<(ImportRecord, SessionStatus, Option<ExclusionReason>)>,
}

impl Selection {
    pub(super) fn seq(&self) -> i64 {
        self.events.last().map_or(0, |event| event.seq)
    }

    pub(super) const fn is_broken(&self) -> bool {
        self.broken.is_some()
    }

    pub(super) fn number(&self) -> &str {
        &self.case.info.number
    }
}

impl Core {
    pub(super) fn preview_export(
        &self,
        work: &mut Work,
        input: &PreviewExportInput,
    ) -> Result<ExportPreview, CommandError> {
        let found = self.select_export(work, &input.case_id, &input.session_ids)?;
        let anchoring = self.anchoring(&input.case_id, &found.case.file, &found.events)?;
        let (included, excluded) = found
            .imports
            .iter()
            .map(|(import, _, exclusion)| ExportImport {
                session_id: import.session_id.clone(),
                source_description: import.source_description.clone(),
                created_at: import.created_at.clone(),
                total: u32::try_from(import.counts.total).unwrap_or(u32::MAX),
                acquired: u32::try_from(import.counts.acquired).unwrap_or(u32::MAX),
                exclusion: *exclusion,
            })
            .partition(|import| import.exclusion.is_none());
        Ok(ExportPreview {
            custody_seq: found.seq(),
            included,
            excluded,
            unanchored: anchoring.unanchored,
        })
    }

    pub(super) fn export_package(
        &self,
        mut work: MutexGuard<'_, Work>,
        input: &ExportPackageInput,
        folder: &Path,
    ) -> Result<Exported, CommandError> {
        let user_id = self.session()?.user_id;
        let found = self.select_export(&mut work, &input.case_id, &input.session_ids)?;
        let seq = found.seq();
        // O que se confirmou foi a pré-visualização: com mais um evento já não é a mesma coisa.
        if seq != input.custody_seq {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let file = format!("relatorio-{}-{seq}.json", found.case.info.number);
        let chosen = |included: bool| {
            let imports = found.imports.iter();
            let ids: Vec<_> = imports
                .filter(|(.., exclusion)| exclusion.is_none() == included)
                .map(|(import, ..)| import.session_id.clone())
                .collect();
            ids
        };
        let mut detail = json!({
            "kind": "REPORT",
            "fileName": file,
            "throughSeq": seq,
            "included": chosen(true),
            "excluded": chosen(false),
        });
        // O relatório não fica em memória enquanto se escreve.
        let content = self.report(&input.case_id, found)?.to_json();
        let content = content.map_err(|_| CommandErrorCode::InternalError)?;
        let sha256 = hex(content.as_bytes());
        detail["sha256"] = json!(sha256);
        detail["sizeBytes"] = json!(content.len());

        // Uma pen lenta não pode parar o resto.
        drop(work);
        let path = folder.join(&file);
        let created = save(&path, &content)?;
        let mut work = lock(&self.work);
        let recorded = self.record_export(&mut work, &user_id, &input.case_id, seq, detail);
        // Nada sai sem ficar registado. O que já lá estava não se apaga.
        if recorded.is_err() && created && std::fs::remove_file(&path).is_err() {
            return Err(CommandErrorCode::ExportLeftBehind.into());
        }
        Ok(Exported {
            file,
            sha256,
            signed: recorded?,
            code: None,
        })
    }

    /// Regista o que saiu e assina um checkpoint que o cobre. Devolve se assinou.
    ///
    /// Se a custódia passou de `seq`, recusa: podia ter sido anulada uma importação que o ficheiro
    /// tem.
    pub(super) fn record_export(
        &self,
        work: &mut Work,
        user_id: &str,
        case_id: &str,
        seq: i64,
        detail: Value,
    ) -> Result<bool, CommandError> {
        // Enquanto se escrevia, podia ter entrado outra pessoa.
        if self.session()?.user_id != user_id {
            return Err(CommandErrorCode::NotAuthenticated.into());
        }
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let event = self.event(None, action::REPORT_EXPORTED, None, Value::Null)?;
        let event = custody_event(user, &event, detail);
        let recorded = case
            .file
            .change(&CaseFileChange::Exported { through: seq }, &event);
        recorded.map_err(change_error)?;
        let signed = self.sign(&mut case.file, case_id);
        if let Err(error) = &signed {
            report("checkpoint not signed", error);
        }
        Ok(signed.is_ok())
    }

    pub(super) fn select_export(
        &self,
        work: &mut Work,
        case_id: &str,
        session_ids: &[String],
    ) -> Result<Selection, CommandError> {
        let unrecorded = work.unrecorded.contains_key(&parse_id(case_id)?);
        let current = work.running.as_ref();
        let current = current.map(|running| String::from(running.session_id));
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        let (events, intact) = case.file.custody().map_err(change_error)?;
        let mut imports = case.file.imports(0).map_err(change_error)?;
        // Por ordem do que aconteceu.
        imports.reverse();
        let known = |id: &String| imports.iter().any(|import| import.session_id == *id);
        if !session_ids.iter().all(known) {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let imports = imports.into_iter().map(|import| {
            let running = current.as_ref() == Some(&import.session_id);
            let status = status(&import.status, running)?;
            let exclusion = if import.voided.is_some() {
                Some(ExclusionReason::Voided)
            } else if running {
                Some(ExclusionReason::Running)
            } else if !session_ids.contains(&import.session_id) {
                Some(ExclusionReason::NotSelected)
            } else {
                None
            };
            Ok((import, status, exclusion))
        });
        Ok(Selection {
            imports: imports.collect::<Result<_, CommandError>>()?,
            case,
            events,
            unrecorded,
            broken: intact.err().map(|found| BrokenAt {
                kind: match found.kind {
                    BreakKind::Missing => "MISSING",
                    BreakKind::Altered => "ALTERED",
                    BreakKind::Inserted => "INSERTED",
                    BreakKind::Unlinked => "UNLINKED",
                }
                .to_owned(),
                seq: found.seq,
            }),
        })
    }

    pub(super) fn report(&self, case_id: &str, found: Selection) -> Result<Report, CommandError> {
        let anchoring = self.anchoring(case_id, &found.case.file, &found.events)?;
        let file = &found.case.file;
        let mut incidents: HashMap<String, Vec<Incident>> = HashMap::new();
        for (object_id, incident) in file.incidents().map_err(change_error)? {
            incidents.entry(object_id).or_default().push(Incident {
                detected_at: incident.detected_at,
                detected_by: incident.detected_by,
                reason_code: incident.reason_code,
            });
        }
        let verifications = file.verifications(u32::MAX).map_err(change_error)?;
        let verifications = verifications.into_iter().rev();
        let anchoring = report_anchoring(anchoring, file, &found.events)?;

        let mut limitations = LIMITATIONS.to_vec();
        let (mut included, mut excluded) = (Vec::new(), Vec::new());
        for (import, status, exclusion) in found.imports {
            if let Some(reason) = exclusion {
                excluded.push(excluded_import(import, reason));
                continue;
            }
            if status == SessionStatus::Interrupted && !limitations.contains(&INTERRUPTED) {
                limitations.push(INTERRUPTED);
            }
            if import.counts.acquired < import.counts.total && !limitations.contains(&NOT_ACQUIRED)
            {
                limitations.push(NOT_ACQUIRED);
            }
            let items = file.full_items(&import.session_id).map_err(change_error)?;
            let items = items
                .into_iter()
                .map(|item| full_item(item, &mut incidents));
            included.push(ReportImport {
                items: items.collect(),
                ..included_import(import, status)
            });
        }
        if !excluded.is_empty() {
            limitations.push(EXCLUDED);
        }
        let shown = Shown {
            all: excluded.is_empty(),
            sessions: included.iter().map(|import| &*import.session_id).collect(),
            objects: included
                .iter()
                .flat_map(|import| &import.items)
                .filter_map(|item| Some(&*item.object.as_ref()?.object_id))
                .collect(),
            before: found.broken.as_ref().map(|broken| broken.seq),
        };
        if found.unrecorded {
            limitations.push(UNRECORDED);
        }
        if !shown.all && found.broken.is_some() {
            limitations.push(ALTERED);
        }
        let events = found.events.into_iter();
        let events = events.map(|event| shown.event(event)).collect();
        let verifications: Vec<_> = verifications
            .filter(|item| item.object_id.as_deref().is_none_or(|id| shown.object(id)))
            .collect();
        let info = found.case.info;
        Ok(Report {
            anchoring,
            case: ReportCase {
                classification: info.details.classification,
                created_at: info.created_at,
                id: case_id.to_owned(),
                number: info.number,
                process_number: info.details.process_number,
                reference: info.details.reference,
                status: info.status,
                title: info.details.title,
            },
            custody: ReportCustody {
                broken: found.broken,
                events,
            },
            excluded,
            imports: included,
            limitations: limitations
                .into_iter()
                .map(|(code, text)| Limitation {
                    code: code.to_owned(),
                    text: text.to_owned(),
                })
                .collect(),
            report_version: ReportVersion::V1,
            software: Software {
                product: "ForenSight".to_owned(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            verifications: verifications
                .into_iter()
                .map(|item| ReportVerification {
                    checked: item.checked,
                    failed: item.failed,
                    finished_at: item.finished_at,
                    object_id: item.object_id,
                    quarantined: item.quarantined,
                    result: item.result,
                    started_at: item.started_at,
                    total: item.total,
                    verified_by: item.verified_by,
                })
                .collect(),
        })
    }
}

fn report_anchoring(
    view: AnchoringView,
    file: &CaseDb,
    events: &[Link],
) -> Result<ReportAnchoring, CommandError> {
    let last = view.checkpoints.iter().find(|item| item.anchor.is_some());
    let last = match last {
        Some(item) => file.checkpoint(&item.id).map_err(change_error)?,
        None => None,
    };
    Ok(ReportAnchoring {
        last_anchor: last.and_then(|item| {
            let anchor = item.anchor?;
            Some(ReportAnchor {
                declared_at: anchor.anchored_at,
                declared_by: anchor.anchored_by,
                matches_custody: holds(events, item.seq, &item.event_hash),
                event_hash: item.event_hash,
                location: anchor.location,
                public_key: item.public_key,
                seq: item.seq,
                signature: item.signature,
            })
        }),
        signed: match view.signed {
            SignedStanding::Consistent => "CONSISTENT",
            SignedStanding::Regressed => "REGRESSED",
            SignedStanding::Damaged => "DAMAGED",
            SignedStanding::Unknown => "UNKNOWN",
        }
        .to_owned(),
        unanchored: view.unanchored,
        unanchored_since: view.since,
    })
}

/// O que se pode ler na custódia de um relatório.
struct Shown<'a> {
    /// Nada ficou de fora.
    all: bool,
    sessions: HashSet<&'a str>,
    objects: HashSet<&'a str>,
    /// Daqui em diante a cadeia foi alterada.
    before: Option<i64>,
}

impl Shown<'_> {
    fn object(&self, object_id: &str) -> bool {
        self.all || self.objects.contains(object_id)
    }

    /// Um evento de uma importação que ficou de fora continua na cadeia, mas não diz o que ela tem.
    /// Um incidente só diz o objeto. Num evento alterado, já não se sabe de que importação é.
    fn event(&self, event: Link) -> ReportEvent {
        let mut payload = event.payload;
        let known = |path: &str, shown: &HashSet<&str>| {
            let id = payload.pointer(path).and_then(Value::as_str);
            id.is_none_or(|id| shown.contains(id))
        };
        let withheld = !self.all
            && (self.before.is_some_and(|broken| event.seq >= broken)
                || !known("/detail/sessionId", &self.sessions)
                || !known("/detail/objectId", &self.objects));
        if withheld {
            // Um evento alterado pode já nem ter a forma de um.
            payload = match withhold(&payload) {
                Ok(shown) if shown.is_object() => shown,
                _ => Value::Null,
            };
        }
        ReportEvent {
            event_hash: event.event_hash,
            payload,
            prev_hash: event.prev_hash,
            seq: event.seq,
            withheld,
        }
    }
}

fn excluded_import(import: ImportRecord, reason: ExclusionReason) -> ExcludedImport {
    ExcludedImport {
        created_at: import.created_at,
        reason: match reason {
            ExclusionReason::NotSelected => Exclusion::NotSelected,
            ExclusionReason::Running => Exclusion::Running,
            ExclusionReason::Voided => Exclusion::Voided,
        },
        session_id: import.session_id,
        source_description: import.source_description,
        total: import.counts.total,
        voided: import.voided.map(|mark| ReportVoid {
            at: mark.voided_at,
            by: mark.voided_by,
            reason: mark.reason,
        }),
    }
}

fn included_import(import: ImportRecord, status: SessionStatus) -> ReportImport {
    ReportImport {
        authorization_reference: import.authorization_reference,
        clearance: import.clearance,
        counts: Counts {
            acquired: import.counts.acquired,
            failed: import.counts.failed,
            total: import.counts.total,
        },
        created_at: import.created_at,
        finished_at: import.finished_at,
        items: Vec::new(),
        method: ImportMethod {
            provider_id: import.provider_id,
            provider_version: import.provider_version,
            source_type: import.source_type,
        },
        operator: import.operator_name,
        plan_hash: import.plan_hash,
        purpose: import.purpose,
        session_id: import.session_id,
        source_description: import.source_description,
        status: status.as_str().to_owned(),
    }
}

fn full_item(item: FullItemRecord, incidents: &mut HashMap<String, Vec<Incident>>) -> ReportItem {
    ReportItem {
        group_id: item.group_id,
        modified_at_ms: item.modified_at_ms,
        object: item.object.map(|object| ReportObject {
            acquired_at: object.acquired_at,
            hash_origin: object.hash_origin,
            incidents: incidents.remove(&object.object_id).unwrap_or_default(),
            object_id: object.object_id,
            sha256: object.sha256,
            size_bytes: object.size_bytes,
            state: object.state,
        }),
        outcome: item.outcome,
        path: item.path,
        plan_item_id: item.plan_item_id,
        reason_code: item.reason_code,
        size_bytes: item.size_bytes,
    }
}
