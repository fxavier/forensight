//! O que se marcou, como vai no relatório: inteiro, com a nota e com o sítio de onde veio.

use std::collections::HashMap;

use package_format::{
    ReportAnalysis, ReportFile, ReportMark, ReportName, ReportNote, ReportPlace, ReportRecord,
};
use storage_sqlite::{AnalysisRecord, CaseDb, MarkedArtifact};

use super::{analyses, artifacts, cases::change_error, search};
use crate::command::{
    ArtifactView, CommandError, CommandErrorCode, MediaState, MediaView, TimePrecision,
};

/// Os registos pela ordem de `marked`, e as análises de onde vêm.
///
/// `included` são as importações que estão no relatório: das outras não se diz o que têm.
pub(super) fn records(
    file: &CaseDb,
    marked: &[MarkedArtifact],
    included: &[String],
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
        let views = artifacts::whole_views(file, id, records.clone(), Some(included))?;
        // Só se diz que um ficheiro não está no caso depois de o procurar em todo ele.
        let all = artifacts::whole_views(file, id, records, None)?;
        for (view, all) in views.into_iter().zip(all) {
            found.insert(view.id, record(view, all, id, application));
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
    let (_, notes) = artifacts::summary(file, &record.id)?;
    let notes = notes.into_iter().map(|note| ReportNote {
        code: note.code,
        count: note.count,
        subject: note.subject,
    });
    Ok(ReportAnalysis {
        complete,
        notes: notes.collect(),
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

/// `all` é o mesmo registo, com os ficheiros procurados em todo o caso. `None` se já não tem uma marca.
fn record(
    view: ArtifactView,
    all: ArtifactView,
    analysis_id: &str,
    application: Option<&str>,
) -> Option<ReportRecord> {
    let precision = search::precision(&view);
    let mark = view.bookmark?;
    let (version, version_offset) = view
        .version
        .map(|version| (version.place, version.offset))
        .unzip();
    let files = view.media.into_iter().chain(view.more);
    let files = files.zip(all.media.into_iter().chain(all.more));
    Some(ReportRecord {
        analysis_id: analysis_id.to_owned(),
        application: application.map(str::to_owned),
        chat: view.chat,
        chat_name: view.chat_name,
        direction: view.direction,
        duration_seconds: view.duration.filter(|value| is_exact(*value)),
        files: files.map(|(media, all)| report_file(media, &all)).collect(),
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
                elsewhere: name.elsewhere,
                more: name.more,
                name: name.name,
                number: name.number,
                own: name.own,
                path: name.path,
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

/// `all` é o que se encontra em todo o caso. O que só está fora do relatório não se descreve, mas diz-se que há.
fn report_file(media: MediaView, all: &MediaView) -> ReportFile {
    let only_outside = media.state == MediaState::Missing;
    let better = all.confirmed == Some(true) && media.confirmed != Some(true);
    let unsure = media.state == MediaState::Ambiguous;
    let more = all.state == MediaState::Ambiguous;
    let state = match media.state {
        MediaState::Present => "PRESENT",
        MediaState::Missing if all.state == MediaState::Missing => "MISSING",
        MediaState::Missing => "EXCLUDED",
        MediaState::Ambiguous => "AMBIGUOUS",
    };
    ReportFile {
        caption: media.caption,
        confirmed: media.confirmed,
        kind: media.kind,
        mime: media.mime,
        name: media.name,
        object_id: media.object_id,
        other_excluded: !only_outside && !unsure && (better || more),
        path: media.path,
        recovered: media.recovered,
        size_bytes: media
            .size
            .filter(|value| i64::try_from(*value).is_ok_and(is_exact)),
        state: state.to_owned(),
    }
}
