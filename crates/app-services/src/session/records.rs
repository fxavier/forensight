//! O que se marcou, como vai no relatório: inteiro, com a nota e com o sítio de onde veio.

use std::collections::HashMap;

use package_format::{
    ReportAnalysis, ReportFile, ReportMark, ReportName, ReportPlace, ReportRecord,
};
use storage_sqlite::{AnalysisRecord, CaseDb, MarkedArtifact};

use super::{analyses, artifacts, cases::change_error, search};
use crate::command::{
    ArtifactView, CommandError, CommandErrorCode, MediaState, MediaView, TimePrecision,
};

/// Os registos pela ordem de `marked`, e as análises de onde vêm.
///
/// `is_shown` diz se um objeto é de uma importação que está no relatório: das outras não se diz o que têm.
pub(super) fn records(
    file: &CaseDb,
    marked: &[MarkedArtifact],
    is_shown: impl Fn(&str) -> bool,
) -> Result<(Vec<ReportAnalysis>, Vec<ReportRecord>), CommandError> {
    let mut by_analysis: HashMap<&str, Vec<i64>> = HashMap::new();
    for one in marked {
        by_analysis
            .entry(&one.analysis_id)
            .or_default()
            .push(one.id);
    }
    let mut used = Vec::new();
    let mut found = HashMap::new();
    // Da mais antiga para a mais recente.
    for analysis in file.analyses(None).map_err(change_error)?.into_iter().rev() {
        let id = &analysis.id;
        let Some(ids) = by_analysis.get(&**id) else {
            continue;
        };
        let (application, _) = search::application(file, id)?;
        let records = file.artifacts_by_id(ids).map_err(change_error)?;
        for view in artifacts::whole_views(file, id, records)? {
            found.insert(view.id, record(view, id, application, &is_shown));
        }
        used.push(report_analysis(file, analysis)?);
    }
    let records = marked.iter().map(|one| {
        let record = found.remove(&one.id).flatten();
        record.map(|record| ReportRecord {
            live: !one.lost,
            ..record
        })
    });
    let records: Option<_> = records.collect();
    // Nenhum pode faltar sem se dizer.
    Ok((used, records.ok_or(CommandErrorCode::CaseUnreadable)?))
}

fn report_analysis(file: &CaseDb, record: AnalysisRecord) -> Result<ReportAnalysis, CommandError> {
    let complete = record.status == "COMPLETED"
        && record.wal != "UNAVAILABLE"
        && record.journal != "UNAVAILABLE"
        && artifacts::whole(file, &record.id, None)?
        && !analyses::has_gaps(file, &record.id)?;
    Ok(ReportAnalysis {
        complete,
        source_path: search::shown_path(&record),
        finished_at: record.finished_at,
        id: record.id,
        journal: record.journal,
        module_hash: record.module_hash,
        object_id: record.object_id,
        parser_name: record.parser_name,
        parser_version: record.parser_version,
        session_id: record.session_id,
        started_at: record.started_at,
        started_by: record.started_by,
        status: record.status,
        stop_reason: record.stop_reason,
        wal: record.wal,
    })
}

/// `None` se já não tem uma marca.
fn record(
    view: ArtifactView,
    analysis_id: &str,
    application: Option<&str>,
    is_shown: &impl Fn(&str) -> bool,
) -> Option<ReportRecord> {
    let precision = search::precision(&view);
    let mark = view.bookmark?;
    let (version, version_offset) = view
        .version
        .map(|version| (version.place, version.offset))
        .unzip();
    let files = view.media.into_iter().chain(view.more);
    Some(ReportRecord {
        analysis_id: analysis_id.to_owned(),
        application: application.map(str::to_owned),
        chat: view.chat,
        chat_name: view.chat_name,
        direction: view.direction,
        duration_seconds: view.duration.filter(|value| is_exact(*value)),
        files: files.map(|media| report_file(media, is_shown)).collect(),
        id: view.id,
        kind: artifacts::kind(view.kind).to_owned(),
        live: false,
        mark: ReportMark {
            at: mark.at,
            by: mark.by,
            note: mark.note,
        },
        name: view.name,
        names: view
            .names
            .into_iter()
            .map(|name| ReportName {
                more: name.more,
                name: name.name,
                number: name.number,
                own: name.own,
                uncertain: name.uncertain,
            })
            .collect(),
        number: view.number,
        number_recovered: view.number_recovered,
        origin: view.origin,
        place: ReportPlace {
            offset: view.offset,
            page: view.page,
            row_number: view.row_number,
            version,
            version_offset: version_offset
                .filter(|value| i64::try_from(*value).is_ok_and(is_exact)),
        },
        recently_deleted: view.recently_deleted,
        recipients: view.recipients,
        service: view.service,
        state: view.state,
        still_live: view.still_live,
        subject: view.subject,
        table: view.table,
        text: view.text,
        text_note: view.text_note,
        text_unreadable: view.text_unreadable,
        time_ms: view.time_ms.filter(|value| is_exact(*value)),
        time_precision: precision.map(|precision| {
            match precision {
                TimePrecision::Second => "SECOND",
                TimePrecision::Millisecond => "MILLISECOND",
            }
            .to_owned()
        }),
        time_raw: view.time_raw,
        truncated: view.truncated,
        video: view.video,
    })
}

/// O que o JSON canónico escreve sem perder nada. Só uma base estragada tem mais.
fn is_exact(value: i64) -> bool {
    value.unsigned_abs() < 1 << 53
}

fn report_file(media: MediaView, is_shown: &impl Fn(&str) -> bool) -> ReportFile {
    let hidden = media.object_id.as_deref().is_some_and(|id| !is_shown(id));
    let state = match media.state {
        MediaState::Present if hidden => "EXCLUDED",
        MediaState::Present => "PRESENT",
        MediaState::Missing => "MISSING",
        MediaState::Ambiguous => "AMBIGUOUS",
    };
    ReportFile {
        caption: media.caption,
        confirmed: media.confirmed.filter(|_| !hidden),
        kind: media.kind,
        mime: media.mime,
        name: media.name,
        object_id: media.object_id.filter(|_| !hidden),
        path: media.path,
        recovered: media.recovered,
        size_bytes: media
            .size
            .filter(|value| i64::try_from(*value).is_ok_and(is_exact)),
        state: state.to_owned(),
    }
}
