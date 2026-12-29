//! O texto dos documentos, e a lista do que há nos ZIP: guardar o que o parser disse, e mostrá-lo.

use parser_sqlite::wire::{Layout, Owned};
use storage_sqlite::{CaseDb, DocumentData, DocumentRecord, DocumentTotals, READABLE, RawRow};

use super::{
    Core, Work,
    artifacts::{content, each_batch},
    cases::change_error,
};
use crate::command::{
    ArchiveEntryView, CommandError, CommandErrorCode, DocumentInput, DocumentMetadataView,
    DocumentState, DocumentTotalsView, DocumentView, TextPieceView,
};

/// As tabelas do parser, pelas posições em que ele as declara.
pub(super) const TEXT: usize = 1;
const METADATA: usize = 2;
pub(super) const ENTRIES: usize = 3;

/// O que se mostra de cada vez. Um pedaço tem uns 16 KiB, e nunca mais de quatro vezes isso.
const PIECES: u32 = 10;
const LISTED: u32 = 200;
/// Um documento tem menos de vinte: mais do que isto só se foi feito para encher o ecrã.
const DETAILS: u32 = 50;

/// Os textos do contrato do parser que se deixam passar.
const KINDS: [&str; 10] = [
    "PAGE",
    "SHEET",
    "SLIDE",
    "SLIDE_NOTES",
    "HEADER",
    "FOOTER",
    "NOTE",
    "COMMENT",
    "DELETED",
    "LINE",
];

/// Guarda como ficou cada documento, e em que linhas está o que saiu dele. O texto não se copia. O que o parser não
/// chegou a acabar fica por ler.
pub(super) fn derive(file: &mut CaseDb, id: &str, layouts: &[Layout]) -> Result<(), CommandError> {
    let names = layouts.iter().map(|layout| &*layout.name);
    if !names.eq(["documents", "text", "metadata", "entries"]) {
        return Ok(());
    }
    let (mut next, mut before) = (0, 0);
    each_batch(file, id, 0, false, |file, rows| {
        let mut found = Vec::with_capacity(rows.len());
        for row in rows {
            let data = data(&content(&row)?, (before, row.id));
            before = row.id;
            // Pela ordem dos ficheiros: um que viesse duas vezes contava duas vezes.
            if let Some((position, data)) = data.filter(|(position, _)| *position >= next) {
                next = position.saturating_add(1);
                found.push((position, data));
            }
        }
        file.add_documents(id, &found).map_err(change_error)
    })
}

/// O lugar do ficheiro e como ficou. `None` se não for o que o parser pode dizer: não se guarda.
fn data(values: &[Owned], rows: (i64, i64)) -> Option<(u32, DocumentData)> {
    let [
        Owned::Int(number),
        format,
        Owned::Text(state),
        cut,
        damaged,
        overlaps,
        Owned::Int(letters),
        parts,
        Owned::Int(entries),
    ] = values
    else {
        return None;
    };
    let yes = |value: &Owned| match value {
        Owned::Int(0) => Some(false),
        Owned::Int(1) => Some(true),
        _ => None,
    };
    let state = std::str::from_utf8(state).ok()?;
    let state = ["READ", "ENCRYPTED", "UNREADABLE"]
        .contains(&state)
        .then_some(state)?;
    let format = match format {
        Owned::Null => None,
        Owned::Text(text) => {
            let format = std::str::from_utf8(text).ok()?;
            Some(READABLE.contains(&format).then_some(format)?.to_owned())
        }
        _ => return None,
    };
    let parts = match parts {
        Owned::Null => None,
        Owned::Int(parts) => Some(u32::try_from(*parts).ok()?),
        _ => return None,
    };
    if format.is_none() != (state == "UNREADABLE") {
        return None;
    }
    Some((
        // Contam-se a partir de 1.
        u32::try_from(number.checked_sub(1)?).ok()?,
        DocumentData {
            state: state.to_owned(),
            format,
            cut: yes(cut)?,
            damaged: yes(damaged)?,
            overlaps: yes(overlaps)?,
            letters: u64::try_from(*letters).ok()?,
            parts,
            entries: u32::try_from(*entries).ok()?,
            rows,
        },
    ))
}

pub(super) const fn totals(totals: DocumentTotals) -> DocumentTotalsView {
    DocumentTotalsView {
        read: totals.read,
        listed: totals.listed,
        empty: totals.empty,
        encrypted: totals.encrypted,
        cut: totals.cut,
        damaged: totals.damaged,
        pending: totals.pending,
        unreadable: totals.unreadable,
        pdf: totals.pdf,
        unsupported: totals.unsupported,
        archives: totals.archives,
        unrecognised: totals.unrecognised,
        structured: totals.structured,
    }
}

impl Core {
    /// O que se sabe de um ficheiro como documento, e uma página do texto dele, ou da lista se é um ZIP.
    pub(super) fn document(
        &self,
        work: &mut Work,
        input: &DocumentInput,
    ) -> Result<DocumentView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let found = case.file.document(&input.object_id).map_err(change_error)?;
        let record = found.ok_or(CommandErrorCode::NothingToAnalyse)?;
        let state = state(&record);
        let mut view = DocumentView {
            state,
            format: record.identity,
            ..DocumentView::default()
        };
        let Some((job_id, data)) = record.read.filter(|(_, data)| data.format.is_some()) else {
            return Ok(view);
        };
        let page = |table, after, limit| -> Result<Vec<(i64, Vec<Owned>)>, CommandError> {
            let rows = case
                .file
                .document_rows(&job_id, data.rows, table, after, limit);
            let rows = rows.map_err(change_error)?.into_iter();
            rows.map(|row: RawRow| Ok((row.id, content(&row)?)))
                .collect()
        };
        let zip = data.format.as_deref() == Some("ZIP");
        let table = if zip { ENTRIES } else { TEXT };
        let rows = page(table, input.after, if zip { LISTED } else { PIECES })?;
        // Se há mais, pergunta-se: uma página pode vir curta por ter muitos bytes.
        view.more = match rows.last() {
            Some((last, _)) if !page(table, *last, 1)?.is_empty() => Some(*last),
            _ => None,
        };
        if zip {
            view.listed = rows.iter().filter_map(entry).collect();
        } else {
            view.text = rows.iter().filter_map(piece).collect();
        }
        if input.after == 0 {
            let details = page(METADATA, 0, DETAILS)?;
            view.metadata = details.iter().filter_map(detail).collect();
        }
        view.format = data.format;
        view.cut = data.cut;
        view.damaged = data.damaged;
        view.overlaps = data.overlaps;
        // Se ficou alguma coisa por ler, não se sabe se tinha texto.
        view.empty =
            !zip && data.state == "READ" && data.letters == 0 && !data.cut && !data.damaged;
        view.parts = data.parts;
        view.entries = data.entries;
        view.job_id = Some(job_id);
        Ok(view)
    }
}

fn state(record: &DocumentRecord) -> DocumentState {
    if let Some((_, data)) = &record.read {
        return match &*data.state {
            "READ" => DocumentState::Read,
            "ENCRYPTED" => DocumentState::Encrypted,
            _ => DocumentState::Unreadable,
        };
    }
    match record.identity.as_deref() {
        None => DocumentState::NotIdentified,
        Some(format) if READABLE.contains(&format) => DocumentState::Pending,
        Some("PDF") => DocumentState::PdfNotRead,
        // Um DOCX com palavra-passe vai dentro de um contentor antigo.
        Some("OLE") if record.encrypted => DocumentState::Encrypted,
        Some("OLE" | "RTF" | "ODF") => DocumentState::Unsupported,
        Some("7Z" | "RAR" | "GZIP" | "TAR" | "APK") => DocumentState::ArchiveNotListed,
        Some("UNKNOWN") => DocumentState::Unrecognised,
        Some(_) => DocumentState::NotADocument,
    }
}

fn text(value: &Owned) -> Option<String> {
    match value {
        Owned::Text(text) => Some(String::from_utf8_lossy(text).into_owned()),
        _ => None,
    }
}

/// Um nome, com o que não se vê ou troca a ordem das letras à vista: `foto[U+202E]gpj.exe`.
fn shown(value: &Owned) -> Option<String> {
    Some(visible(&text(value)?))
}

pub(super) fn visible(text: &str) -> String {
    let mut shown = String::new();
    for char in text.chars() {
        if report_pdf::is_hidden(char) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(char)));
        } else {
            shown.push(char);
        }
    }
    shown
}

fn number(value: &Owned) -> Option<u64> {
    match value {
        Owned::Int(value) => u64::try_from(*value).ok(),
        _ => None,
    }
}

pub(super) fn piece(row: &(i64, Vec<Owned>)) -> Option<TextPieceView> {
    any_piece(row).filter(|piece| KINDS.contains(&&*piece.kind))
}

/// O mesmo, também dos tipos que ainda não se mostram: o índice da pesquisa não depende de quais são.
pub(super) fn any_piece((id, values): &(i64, Vec<Owned>)) -> Option<TextPieceView> {
    let [_, kind, part, name, body] = &**values else {
        return None;
    };
    Some(TextPieceView {
        id: *id,
        kind: text(kind)?,
        part: number(part),
        name: shown(name),
        text: text(body)?,
    })
}

fn detail((_, values): &(i64, Vec<Owned>)) -> Option<DocumentMetadataView> {
    let [_, name, value] = &**values else {
        return None;
    };
    Some(DocumentMetadataView {
        name: shown(name)?,
        value: shown(value)?,
    })
}

pub(super) fn entry((id, values): &(i64, Vec<Owned>)) -> Option<ArchiveEntryView> {
    let [_, name, guessed, size, packed, modified, encrypted] = &**values else {
        return None;
    };
    Some(ArchiveEntryView {
        id: *id,
        name: shown(name)?,
        guessed: *guessed == Owned::Int(1),
        size: number(size)?,
        packed: number(packed)?,
        modified: shown(modified)?,
        encrypted: *encrypted == Owned::Int(1),
    })
}
