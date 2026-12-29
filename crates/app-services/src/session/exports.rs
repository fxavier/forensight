//! Exportar um relatório: o que se escolheu, o que ficou de fora e a custódia, em JSON canónico, e o PDF feito dele.
//!
//! Os ficheiros escrevem-se primeiro e registam-se a seguir: a custódia nunca diz que saiu o que não
//! saiu. Se não se conseguir registar, são apagados.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::MutexGuard,
};

use domain_acquisition::SessionStatus;
use domain_custody::{BreakKind, Link, withhold};
use package_format::{
    BrokenAt, Counts, ExcludedImport, Exclusion, HashComparison, HashObstacle, Identification,
    ImportMethod, Incident, Limitation, Report, ReportAnchor, ReportAnchoring, ReportCase,
    ReportCustody, ReportEvent, ReportHashList, ReportImport, ReportItem, ReportMark,
    ReportMarkedFile, ReportObject, ReportVerification, ReportVersion, ReportVoid, Software,
};
use serde_json::{Value, json};
use storage_sqlite::{
    CaseDb, CaseFileChange, FullItemRecord, HashListRecord, ImportRecord, Incomparable,
    MarkedArtifact, MarkedFile,
};

use super::{
    Core, Work, action,
    cases::{OpenCase, change_error, custody_event},
    checkpoints::{holds, save},
    imports::{count, parse_id, status},
    lock,
    packages::hex,
    records, report,
};
use crate::command::{
    AnchoringView, CommandError, CommandErrorCode, ExclusionReason, ExportImport,
    ExportPackageInput, ExportPreview, Exported, ExportedPdf, PreviewExportInput, SignedStanding,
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
        "CONTENT_NOT_DESCRIBED",
        "Do conteúdo dos ficheiros só se diz o que alguém marcou, em \"records\" e em \"markedFiles\". O relatório não diz o que mais há neles, nem o que ficou por analisar. As subpastas vazias não deixaram registo.",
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
const AS_STORED: (&str, &str) = (
    "RECORDS_AS_STORED",
    "Os registos são o que as bases de dados do telefone dizem. As datas, os números e os nomes podem estar errados, ou ter sido alterados no telefone antes de ele ser examinado. As notas são de quem examinou, e não fazem parte da evidência.",
);
const FILES_BY_CONTENT: (&str, &str) = (
    "FILES_BY_CONTENT",
    "O que se diz dos ficheiros marcados vem de uma parte dos seus bytes, no princípio e no fim. O formato é o que se reconheceu neles: não prova que o ficheiro está inteiro, nem o que ele mostra. Uma extensão que não condiz não prova que alguém o escondeu. \"NOT_SEEN\" em \"encryption\" quer dizer que não se viram sinais de cifra, e não que não está cifrado. Com \"identification\" a \"UNREADABLE\" tentou-se ler o ficheiro para saber o que é, e não se conseguiu; a \"PENDING\" não há registo de se ter tentado. Num backup cifrado de iPhone, o hash e o tamanho são os do ficheiro cifrado, tal como foi selado. As notas são de quem examinou, e não fazem parte da evidência.",
);
const HASH_LISTS: (&str, &str) = (
    "HASH_LISTS",
    "Um ficheiro está numa lista de hashes quando o SHA-256 dele é um dos que ela tem. Isso não diz o que o ficheiro é, nem quem o tinha ou porquê. Não estar em nenhuma lista não diz nada sobre o ficheiro. As listas foram trazidas para o caso por uma pessoa: o nome e a origem de cada uma são os que ela escreveu, e o programa não os confirma. Só se diz isto dos ficheiros marcados. O hash de um ficheiro de um backup cifrado de iPhone é o do ficheiro cifrado, e não se pode comparar; num backup por abrir, não se sabe se está cifrado.",
);
const RECOVERED: (&str, &str) = (
    "RECORDS_RECOVERED",
    "Os registos com \"live\" a \"false\" já não estavam na base: foram encontrados em espaço que ela já não usa, ou em versões antigas dela. Podem ter erros ou partes trocadas, e podem ser cópias antigas de um registo que ainda existe. O que não se encontrou também pode ter existido.",
);
const NOT_COMPLETE: (&str, &str) = (
    "ANALYSIS_NOT_COMPLETE",
    "Pelo menos uma das bases de onde vieram os registos não se leu toda, ou tem partes que o programa não conhece. São as que têm \"complete\" a \"false\" em \"analyses\".",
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

/// Os ficheiros que esta exportação criou. O que já lá estava não se apaga.
struct Created(Vec<PathBuf>);

impl Created {
    fn save(&mut self, path: PathBuf, content: &[u8]) -> Result<(), CommandError> {
        if save(&path, content)? {
            self.0.push(path);
        }
        Ok(())
    }

    /// Apaga-os todos, ou diz que pode ter ficado algum.
    fn discard(self) -> Result<(), CommandError> {
        let left = self
            .0
            .iter()
            .filter(|path| std::fs::remove_file(path).is_err());
        if left.count() > 0 {
            return Err(CommandErrorCode::ExportLeftBehind.into());
        }
        Ok(())
    }
}

/// O que se leu do caso para exportar.
pub(super) struct Selection {
    case: OpenCase,
    events: Vec<Link>,
    broken: Option<BrokenAt>,
    /// Houve uma verificação que não se conseguiu registar.
    unrecorded: bool,
    /// Da mais antiga para a mais recente, com o estado e o motivo de ficarem de fora.
    imports: Vec<(ImportRecord, SessionStatus, Option<ExclusionReason>)>,
    /// Também os das importações que ficam de fora.
    marked: Vec<MarkedArtifact>,
    marked_files: Vec<MarkedFile>,
    /// Só as que estão em uso.
    hash_lists: Vec<HashListRecord>,
    marks: i64,
}

impl Selection {
    pub(super) fn seq(&self) -> i64 {
        self.events.last().map_or(0, |event| event.seq)
    }

    /// Quantas vezes se mudou uma marca.
    pub(super) const fn marks(&self) -> i64 {
        self.marks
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
            .map(|(import, _, exclusion)| {
                let own = found.marked.iter();
                let own = own.filter(|one| one.session_id == import.session_id);
                let (lost, live): (Vec<_>, Vec<_>) = own.partition(|one| one.lost);
                let files = found.marked_files.iter();
                let files = files.filter(|one| one.session_id == import.session_id);
                ExportImport {
                    marked_files: count(files.count()),
                    marked: count(live.len() + lost.len()),
                    marked_lost: count(lost.len()),
                    session_id: import.session_id.clone(),
                    source_description: import.source_description.clone(),
                    created_at: import.created_at.clone(),
                    total: u32::try_from(import.counts.total).unwrap_or(u32::MAX),
                    acquired: u32::try_from(import.counts.acquired).unwrap_or(u32::MAX),
                    exclusion: *exclusion,
                }
            })
            .partition(|import| import.exclusion.is_none());
        Ok(ExportPreview {
            custody_seq: found.seq(),
            marks: found.marks,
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
        let (seq, marks) = (found.seq(), found.marks);
        // O que se confirmou foi a pré-visualização: com mais um evento já não é a mesma coisa.
        if seq != input.custody_seq || marks != input.marks {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let name = format!("relatorio-{}-{seq}", found.case.info.number);
        let (file, pdf_file) = (format!("{name}.json"), format!("{name}.pdf"));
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
        let report = self.report(&input.case_id, found)?;
        // O PDF e uma pen lenta não podem parar o resto.
        drop(work);
        let internal = |_| CommandErrorCode::InternalError;
        let content = report.to_json().map_err(internal)?;
        let sha256 = hex(content.as_bytes());
        detail["sha256"] = json!(sha256);
        detail["sizeBytes"] = json!(content.len());
        let pdf = report_pdf::render(&report, &file, &sha256);
        let pdf = pdf.map_err(|_| CommandErrorCode::InternalError)?;
        drop(report);
        let pdf_sha256 = hex(&pdf);
        detail["pdf"] = json!({
            "fileName": pdf_file,
            "sha256": pdf_sha256,
            "sizeBytes": pdf.len(),
        });

        let path = folder.join(&file);
        let pdf_path = folder.join(&pdf_file);
        let mut created = Created(Vec::new());
        created.save(path, content.as_bytes())?;
        if let Err(error) = created.save(pdf_path, &pdf) {
            created.discard()?;
            return Err(error);
        }
        let mut work = lock(&self.work);
        let recorded =
            self.record_export(&mut work, &user_id, &input.case_id, (seq, marks), detail);
        // Nada sai sem ficar registado. O que já lá estava não se apaga.
        if recorded.is_err() {
            created.discard()?;
        }
        Ok(Exported {
            file,
            sha256,
            pdf: Some(ExportedPdf {
                file: pdf_file,
                sha256: pdf_sha256,
            }),
            signed: recorded?,
            code: None,
        })
    }

    /// Regista o que saiu e assina um checkpoint que o cobre. Devolve se assinou.
    ///
    /// Se a custódia passou de `seq`, recusa: podia ter sido anulada uma importação que o ficheiro
    /// tem. Se uma marca mudou depois de `marks`, também.
    pub(super) fn record_export(
        &self,
        work: &mut Work,
        user_id: &str,
        case_id: &str,
        (seq, marks): (i64, i64),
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
        if case.file.marks().map_err(change_error)? != marks {
            return Err(CommandErrorCode::CaseChanged.into());
        }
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
        let marked = case.file.marked().map_err(change_error)?;
        let marked_files = case.file.marked_files().map_err(change_error)?;
        let marks = case.file.marks().map_err(change_error)?;
        let mut hash_lists = case.file.hash_lists().map_err(change_error)?;
        hash_lists.retain(|list| list.used);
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
            marked,
            marked_files,
            hash_lists,
            marks,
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
            let bare = file
                .bare_folders(&import.session_id)
                .map_err(change_error)?;
            included.push(ReportImport {
                items: items.collect(),
                bare_folders: bare,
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
        let mut marked = found.marked;
        marked.retain(|one| shown.sessions.contains(&*one.session_id));
        // De uma importação que ficou de fora, nem quantos são.
        let marked_files = found.marked_files.into_iter();
        let marked_files: Vec<_> = marked_files
            .filter(|one| shown.sessions.contains(&*one.session_id))
            .map(marked_file)
            .collect();
        let sessions = included.iter().map(|import| import.session_id.clone());
        let sessions: Vec<_> = sessions.collect();
        let (analyses, records) = records::records(file, &marked, &sessions)?;
        for (applies, limitation) in [
            (!records.is_empty(), AS_STORED),
            (!marked_files.is_empty(), FILES_BY_CONTENT),
            (!found.hash_lists.is_empty(), HASH_LISTS),
            (records.iter().any(|record| !record.live), RECOVERED),
            (analyses.iter().any(|one| !one.complete), NOT_COMPLETE),
            (found.unrecorded, UNRECORDED),
        ] {
            if applies {
                limitations.push(limitation);
            }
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
            analyses,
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
            hash_lists: Some(found.hash_lists.into_iter().map(hash_list).collect()),
            imports: included,
            limitations: limitations
                .into_iter()
                .map(|(code, text)| Limitation {
                    code: code.to_owned(),
                    text: text.to_owned(),
                })
                .collect(),
            marked_files: Some(marked_files),
            records,
            report_version: ReportVersion::V1_3,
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
        bare_folders: Vec::new(),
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

fn hash_list(list: HashListRecord) -> ReportHashList {
    ReportHashList {
        added_at: list.added_at,
        added_by: list.added_by,
        hashes: list.hashes,
        id: list.id,
        invalid_lines: list.invalid,
        name: list.name,
        origin: list.origin,
        repeated: list.repeated,
        sha256: list.sha256,
        size_bytes: list.size_bytes,
        version: list.version,
    }
}

fn marked_file(file: MarkedFile) -> ReportMarkedFile {
    let mut marked = ReportMarkedFile {
        encryption: None,
        format: None,
        hash_comparison: Some(HashComparison {
            incomparable: file.incomparable.map(|why| match why {
                Incomparable::EncryptedBackup => HashObstacle::EncryptedBackup,
                Incomparable::UnopenedBackup => HashObstacle::UnopenedBackup,
            }),
            lists: file.listed,
        }),
        identification: if file.unreadable {
            Identification::Unreadable
        } else {
            Identification::Pending
        },
        mark: ReportMark {
            at: file.bookmark.at,
            by: file.bookmark.by_name,
            note: file.bookmark.note,
        },
        name_match: None,
        object_id: file.object_id,
        original_path: file.original,
        partial: None,
        path: file.path,
        proof: None,
        session_id: file.session_id,
        sha256: file.sha256,
        size_bytes: file.size_bytes,
    };
    if let Some(identity) = file.identity {
        marked.identification = Identification::Read;
        marked.encryption = Some(identity.encryption);
        marked.format = Some(identity.format);
        marked.name_match = Some(identity.name_match);
        marked.partial = Some(identity.partial);
        marked.proof = identity.proof;
    }
    marked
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
