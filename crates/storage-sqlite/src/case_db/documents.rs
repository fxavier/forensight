//! O que se leu de cada documento e de cada ZIP, e os que falta ler.

use rusqlite::{OptionalExtension as _, Row, params};

use super::{
    CaseDb, FileTotals, RawRow, analyses::AnalysisSource, backups::best_entry, files::jobs,
};
use crate::connection::StorageError;

/// Os formatos que se leem, já identificados pelos bytes.
pub const READABLE: [&str; 5] = ["DOCX", "XLSX", "PPTX", "ZIP", "TEXT"];

/// Como ficou um documento, e onde está o que saiu dele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentData {
    /// `READ`, `ENCRYPTED` ou `UNREADABLE`.
    pub state: String,
    /// `None` se não se conseguiu ler.
    pub format: Option<String>,
    pub cut: bool,
    pub damaged: bool,
    /// Há entradas do ZIP a ocupar os mesmos bytes.
    pub overlaps: bool,
    pub letters: u64,
    pub parts: Option<u32>,
    pub entries: u32,
    /// As linhas dele estão entre estas duas, sem as contar.
    pub rows: (i64, i64),
}

/// Um documento já lido, ou só identificado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentRecord {
    /// O que os bytes dizem que é. `None` se ainda não se identificou.
    pub identity: Option<String>,
    /// A estrutura do ficheiro prova que está cifrado.
    pub encrypted: bool,
    /// O trabalho que o leu, e o que ele disse. `None` se ainda não se leu.
    pub read: Option<(String, DocumentData)>,
}

/// O que se sabe dos documentos de uma importação. Só conta os ficheiros já identificados.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DocumentTotals {
    /// Os documentos lidos, com os `empty`, e os ZIP de que se fez a lista.
    pub read: u64,
    pub listed: u64,
    /// Não têm texto nenhum.
    pub empty: u64,
    /// Precisam de uma palavra-passe.
    pub encrypted: u64,
    /// Entre os lidos e os listados: chegou-se a um limite, ou uma parte não se percebeu.
    pub cut: u64,
    pub damaged: u64,
    /// Os que se podem ler agora, com os `unreadable`.
    pub pending: u64,
    /// Já se tentaram, e não se conseguiram ler do cofre.
    pub unreadable: u64,
    /// Os que este programa não lê: PDF, por agora; documentos de outros formatos; e outros arquivos.
    pub pdf: u64,
    pub unsupported: u64,
    pub archives: u64,
    /// Os que não se reconheceram: podem ser texto numa codificação que não se lê.
    pub unrecognised: u64,
    /// JSON, XML, listas de propriedades e bases `SQLite`: têm texto, e não se leem como documentos.
    pub structured: u64,
}

/// As colunas de [`reading`], com `d` como o documento e `j` como a análise que o leu.
pub(super) const READING: &str =
    "j.id, d.state, d.format, d.cut, d.damaged, d.overlaps, d.letters, d.parts, d.entries,
     d.rows_after, d.rows_until";

/// O trabalho que leu um documento, e o que ele disse.
pub(super) fn reading(row: &Row<'_>) -> Result<(String, DocumentData), rusqlite::Error> {
    let read = DocumentData {
        state: row.get(1)?,
        format: row.get(2)?,
        cut: row.get(3)?,
        damaged: row.get(4)?,
        overlaps: row.get(5)?,
        letters: row.get(6)?,
        parts: row.get(7)?,
        entries: row.get(8)?,
        rows: (row.get(9)?, row.get(10)?),
    };
    Ok((row.get(0)?, read))
}

/// Os documentos identificados que ainda não se leram: primeiro só os identificadores, até `most`, para não juntar
/// nada aos outros milhares.
fn source_query(most: usize) -> String {
    format!(
        "SELECT e.id, e.source_path, e.size_bytes, e.hash_value, f.domain || '/' || f.path, f.lost, b.keys,
                hex(f.file_key)
         FROM evidence_object AS e
         LEFT JOIN backup_file AS f ON f.id = ({})
         LEFT JOIN backup AS b ON b.job_number = f.job_number
         WHERE e.id IN (
           SELECT own.object_id FROM file_identity AS own
           WHERE own.job_number IN ({}) AND own.format IN ('{}') AND own.object_id > ?2
             AND NOT EXISTS (SELECT 1 FROM document AS d
                             WHERE d.object_id = own.object_id AND d.state <> 'UNREADABLE')
           ORDER BY own.object_id LIMIT {most})
         ORDER BY e.id",
        best_entry("f.id", "e.id"),
        jobs(),
        READABLE.join("', '"),
    )
}

fn groups_query() -> String {
    format!(
        "SELECT state = 'ENCRYPTED', format = 'ZIP', COUNT(*), SUM(cut), SUM(damaged OR overlaps), 
                SUM(letters = 0 AND NOT cut AND NOT damaged)
         FROM document WHERE job_number IN ({}) AND state <> 'UNREADABLE' GROUP BY 1, 2",
        jobs()
    )
}

fn unreadable_query() -> String {
    format!(
        "SELECT COUNT(DISTINCT object_id) FROM document AS bad
         WHERE job_number IN ({}) AND state = 'UNREADABLE'
           AND NOT EXISTS (SELECT 1 FROM document AS d
                           WHERE d.object_id = bad.object_id AND d.state <> 'UNREADABLE')",
        jobs()
    )
}

impl CaseDb {
    /// Os próximos documentos por ler de uma importação, como em [`CaseDb::file_source`]. Só os que já se
    /// identificaram, e pelos bytes: um nome não chega.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn document_source(
        &self,
        session_id: &str,
        after: Option<&str>,
        most: usize,
        bytes: usize,
    ) -> Result<Option<AnalysisSource>, StorageError> {
        self.many_files(&source_query(most), session_id, after, most, bytes)
    }

    /// Escreve como ficou cada documento, com o lugar dele na análise.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr, ou se não recebeu esse ficheiro; ou se a
    /// escrita falhar.
    pub fn add_documents(
        &mut self,
        id: &str,
        documents: &[(u32, DocumentData)],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO document (job_number, object_id, position, state, format, cut, damaged, overlaps,
                   letters, parts, entries, rows_after, rows_until)
                 SELECT i.job_number, i.object_id, i.position, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12
                 FROM processing_job AS j JOIN job_input AS i ON i.job_number = j.number
                 WHERE j.id = ?1 AND j.status = 'RUNNING' AND i.role = 'FILE' AND i.position = ?2",
            )?;
            for (position, document) in documents {
                super::imports::one(insert.execute(params![
                    id,
                    position,
                    document.state,
                    document.format,
                    document.cut,
                    document.damaged,
                    document.overlaps,
                    document.letters,
                    document.parts,
                    document.entries,
                    document.rows.0,
                    document.rows.1,
                ])?)?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// Como [`CaseDb::files_done`].
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn documents_done(&self, id: &str) -> Result<Option<(usize, String)>, StorageError> {
        self.done(id, "document")
    }

    /// O que se sabe dos documentos de uma importação. `files` é o que se sabe dos ficheiros dela.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn document_totals(
        &self,
        session_id: &str,
        files: &FileTotals,
    ) -> Result<DocumentTotals, StorageError> {
        let mut totals = DocumentTotals::default();
        for group in &files.groups {
            let to = match &*group.format {
                format if READABLE.contains(&format) => &mut totals.pending,
                "PDF" => &mut totals.pdf,
                // Um DOCX com palavra-passe vai dentro de um contentor antigo.
                "OLE" if group.encryption == "ENCRYPTED" => &mut totals.encrypted,
                "OLE" | "RTF" | "ODF" => &mut totals.unsupported,
                "7Z" | "RAR" | "GZIP" | "TAR" | "APK" => &mut totals.archives,
                "UNKNOWN" => &mut totals.unrecognised,
                "JSON" | "XML" | "PLIST" | "SQLITE" => &mut totals.structured,
                _ => continue,
            };
            *to += group.count;
        }
        if totals.pending == 0 {
            return Ok(totals);
        }
        let mut found = self.connection.prepare(&groups_query())?;
        let mut found = found.query([session_id])?;
        while let Some(row) = found.next()? {
            let (encrypted, zip, count): (bool, bool, u64) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            // Um documento lido não volta a enviar-se: cada um conta uma vez.
            totals.pending = totals.pending.saturating_sub(count);
            totals.cut += row.get::<_, u64>(3)?;
            totals.damaged += row.get::<_, u64>(4)?;
            if encrypted {
                totals.encrypted += count;
            } else if zip {
                totals.listed += count;
            } else {
                totals.read += count;
                totals.empty += row.get::<_, u64>(5)?;
            }
        }
        totals.unreadable =
            self.connection
                .query_row(&unreadable_query(), [session_id], |row| row.get(0))?;
        Ok(totals)
    }

    /// O que se sabe de um ficheiro como documento. `None` se não está selado, ou se a importação foi anulada.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn document(&self, object_id: &str) -> Result<Option<DocumentRecord>, StorageError> {
        let found = self.connection.query_row(
            "SELECT i.format, i.encryption IS 'ENCRYPTED'
             FROM evidence_object AS e JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
             LEFT JOIN file_identity AS i ON i.object_id = e.id AND i.state <> 'UNREADABLE'
             WHERE e.id = ?1 AND e.state = 'SEALED' LIMIT 1",
            [object_id],
            |row| {
                Ok(DocumentRecord {
                    identity: row.get(0)?,
                    encrypted: row.get(1)?,
                    read: None,
                })
            },
        );
        let Some(mut record) = found.optional()? else {
            return Ok(None);
        };
        // O que se leu conta antes do que falhou.
        let read = self.connection.query_row(
            &format!(
                "SELECT {READING} FROM document AS d JOIN processing_job AS j ON j.number = d.job_number
                 WHERE d.object_id = ?1 ORDER BY d.state = 'UNREADABLE', d.id DESC LIMIT 1"
            ),
            [object_id],
            reading,
        );
        record.read = read.optional()?;
        Ok(Some(record))
    }

    /// As linhas de um documento numa das tabelas do parser, pela ordem dele, a seguir a `after`. Podem ser menos do
    /// que `limit` se já tiverem muitos bytes, mas só vêm vazias no fim: serve para ler o texto todo aos pedaços.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn document_rows(
        &self,
        job_id: &str,
        rows: (i64, i64),
        table: usize,
        after: i64,
        limit: u32,
    ) -> Result<Vec<RawRow>, StorageError> {
        self.rows_between(job_id, table, false, (after.max(rows.0), rows.1), limit)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            AnalysisEnd, FileData, ImportChange, InputRole,
            analyses::tests::{batch, end},
            files::tests::{KNOWN, identify, plan, sealed, start},
            tests::{database, event},
        },
        *,
    };

    const fn of(format: &'static str) -> FileData {
        FileData {
            format: Some(format),
            ..KNOWN
        }
    }

    fn document(state: &str, format: Option<&str>, rows: (i64, i64)) -> DocumentData {
        DocumentData {
            state: state.to_owned(),
            format: format.map(str::to_owned),
            cut: false,
            damaged: false,
            overlaps: false,
            letters: 0,
            parts: None,
            entries: 0,
            rows,
        }
    }

    fn stop(db: &mut CaseDb, id: &str) {
        let rest = super::super::Batch::default();
        let stopped = AnalysisEnd::Incomplete { reason: "TIME" };
        db.change_analysis(&end(id, &rest, stopped), &event(&format!("{id} fim")))
            .unwrap();
    }

    fn next(db: &CaseDb, after: Option<&str>, most: usize) -> Vec<String> {
        let found = db.document_source("s0", after, most, 100_000).unwrap();
        found.map_or(Vec::new(), |source| {
            let all = std::iter::once(source.object).chain(source.more);
            all.map(|object| object.object_id).collect()
        })
    }

    /// Um caso com um ficheiro de cada formato, já identificados e com a primeira leitura a correr.
    fn reading(formats: &[&'static str]) -> (tempfile::TempDir, CaseDb) {
        let (folder, mut db) = database();
        let names: Vec<_> = (b'a'..)
            .map(|name| char::from(name).to_string())
            .take(formats.len())
            .collect();
        let files: Vec<_> = names.iter().map(|name| (&**name, 5)).collect();
        sealed(&db, &[&files[..], &[("zz", 5)]]);
        let found: Vec<_> = formats.iter().map(|format| of(format)).collect();
        identify(&mut db, "j1", &found);
        stop(&mut db, "j1");
        let source = db
            .document_source("s0", None, 99, 100_000)
            .unwrap()
            .unwrap();
        start(&mut db, "j2", &source, InputRole::File);
        (folder, db)
    }

    #[test]
    fn documents_come_in_order_and_only_until_they_are_read() {
        let (_folder, mut db) = reading(&["TEXT", "JPEG", "ZIP", "PDF", "DOCX", "UNKNOWN"]);
        assert_eq!(next(&db, None, 99), ["a", "c", "e"]);
        assert_eq!(next(&db, None, 2), ["a", "c"]);
        assert_eq!(next(&db, Some("a"), 1), ["c"]);
        assert!(next(&db, Some("e"), 1).is_empty());
        let read = [
            (0, document("READ", Some("TEXT"), (0, 1))),
            (1, document("UNREADABLE", None, (1, 2))),
        ];
        db.add_documents("j2", &read).unwrap();
        assert_eq!(db.documents_done("j2"), Ok(Some((2, "c".to_owned()))));
        // Nem o que não se enviou, nem depois de acabar.
        let other = [(3, document("READ", Some("ZIP"), (2, 3)))];
        assert_eq!(db.add_documents("j2", &other), Err(StorageError::Conflict));
        stop(&mut db, "j2");
        let late = [(2, document("READ", Some("DOCX"), (2, 3)))];
        assert_eq!(db.add_documents("j2", &late), Err(StorageError::Conflict));

        assert_eq!(next(&db, None, 99), ["c", "e"]);
        let totals = |db: &CaseDb| {
            let files = db.file_totals("s0").unwrap();
            db.document_totals("s0", &files).unwrap()
        };
        let mut expected = DocumentTotals {
            read: 1,
            empty: 1,
            pending: 2,
            unreadable: 1,
            pdf: 1,
            unrecognised: 1,
            ..DocumentTotals::default()
        };
        assert_eq!(totals(&db), expected);
        // O que se leu depois conta em vez do que falhou.
        let source = db.document_source("s0", None, 1, 100_000).unwrap().unwrap();
        start(&mut db, "j3", &source, InputRole::File);
        db.add_documents("j3", &[(0, document("READ", Some("ZIP"), (0, 1)))])
            .unwrap();
        stop(&mut db, "j3");
        expected = DocumentTotals {
            listed: 1,
            pending: 1,
            unreadable: 0,
            ..expected
        };
        assert_eq!(totals(&db), expected);
        assert_eq!(db.document("c").unwrap().unwrap().read.unwrap().0, "j3");
        let photo = db.document("b").unwrap().unwrap();
        assert_eq!(
            (photo.identity.as_deref(), photo.read),
            (Some("JPEG"), None)
        );
        assert_eq!(db.document("zz").unwrap().unwrap().identity, None);

        let voided = ImportChange::Voided {
            session_id: "s0",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert!(next(&db, None, 9).is_empty());
        assert_eq!(db.document("a"), Ok(None));
        assert_eq!(totals(&db), DocumentTotals::default());
    }

    /// Os que têm texto e não se leem como documentos contam-se, mesmo sem haver nenhum para ler.
    #[test]
    fn files_with_text_that_is_not_read_are_counted() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("a", 5), ("b", 5), ("c", 5), ("d", 5), ("e", 5)]]);
        identify(
            &mut db,
            "j1",
            &["JSON", "XML", "PLIST", "SQLITE", "JPEG"].map(of),
        );
        stop(&mut db, "j1");
        let files = db.file_totals("s0").unwrap();
        let expected = DocumentTotals {
            structured: 4,
            ..DocumentTotals::default()
        };
        assert_eq!(db.document_totals("s0", &files), Ok(expected));
    }

    /// Para a pesquisa, só os que se leram, na última vez, e que ainda contam.
    #[test]
    fn documents_to_search_are_read_sealed_and_not_voided() {
        let (_folder, mut db) = reading(&["TEXT", "ZIP", "DOCX"]);
        let whole = |rows| document("READ", Some("TEXT"), rows);
        let failed = document("UNREADABLE", None, (0, 1));
        let read = [(0, whole((0, 1))), (1, whole((1, 2))), (2, failed)];
        db.add_documents("j2", &read).unwrap();
        stop(&mut db, "j2");
        let found = |db: &CaseDb, session: Option<&str>| -> Vec<_> {
            let found = db.read_documents(session, None).unwrap();
            let found = found.into_iter().map(|one| (one.name, one.job_id));
            let mut found: Vec<_> = found.collect();
            found.sort();
            found
        };
        let one = |name: &str| (name.to_owned(), "j2".to_owned());
        assert_eq!(found(&db, None), [one("a"), one("b")]);
        assert!(found(&db, Some("s1")).is_empty());
        db.connection
            .execute_batch(
                "DROP TRIGGER evidence_object_no_update;
                 UPDATE evidence_object SET state = 'QUARANTINED', hash_value = NULL, size_bytes = NULL
                 WHERE id = 'b'",
            )
            .unwrap();
        assert_eq!(found(&db, Some("s0")), [one("a")]);
        let voided = ImportChange::Voided {
            session_id: "s0",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert!(found(&db, None).is_empty());
    }

    /// Cada documento só dá as suas linhas.
    #[test]
    fn the_rows_of_a_document_are_only_its_own() {
        let (_folder, mut db) = reading(&["TEXT"]);
        for _ in 0..3 {
            let mut rows = batch();
            rows.tables
                .retain(|_| db.table_layouts("j2").unwrap().is_empty());
            db.add_parsed("j2", &rows).unwrap();
        }
        let all: Vec<_> = db
            .raw_rows("j2", 0, false, 0, 99)
            .unwrap()
            .iter()
            .map(|row| row.id)
            .collect();
        assert!(all.len() >= 3, "{all:?}");
        let ids = |rows, after, limit| -> Vec<i64> {
            let found = db.document_rows("j2", rows, 0, after, limit).unwrap();
            found.iter().map(|row| row.id).collect()
        };
        let last = all.len() - 1;
        assert_eq!(ids((all[0], all[last]), 0, 99), all[1..last]);
        assert_eq!(ids((all[0], all[last]), all[1], 99), all[2..last]);
        assert_eq!(ids((0, all[last]), 0, 1), all[..1]);
    }

    #[test]
    fn what_was_read_does_not_change() {
        let (_folder, mut db) = reading(&["TEXT"]);
        db.add_documents("j2", &[(0, document("READ", Some("TEXT"), (0, 1)))])
            .unwrap();
        for change in [
            "UPDATE document SET letters = 1",
            "DELETE FROM document",
            "INSERT OR REPLACE INTO document SELECT * FROM document",
        ] {
            let refused = db.connection.execute_batch(change).unwrap_err();
            assert!(
                refused.to_string().contains("does not change"),
                "{change}: {refused}"
            );
        }
    }

    /// Cada lote lê só os documentos que ainda faltam, e não todos os ficheiros.
    #[test]
    fn documents_go_through_the_indexes() {
        let (_folder, db) = reading(&["TEXT"]);
        // As linhas dos outros documentos nem se leem.
        let rows = ["j2", "0", "0", "1", "9", "16"];
        let rows = plan(&db, super::super::artifacts::ROWS_BETWEEN, &rows);
        assert!(
            rows.contains("(job_number=? AND table_position=? AND lost=? AND rowid>? AND rowid<?)"),
            "{rows}"
        );
        let source = plan(&db, &source_query(9), &["s0", ""]);
        for step in [
            "own USING INDEX file_identity_job (job_number=? AND format=?)",
            "d USING COVERING INDEX document_object (object_id=?)",
            "SEARCH e USING INDEX sqlite_autoindex_evidence_object_1 (id=?)",
        ] {
            assert!(source.contains(step), "{step}: {source}");
        }
        let groups = plan(&db, &groups_query(), &["s0"]);
        assert!(
            groups.contains("document USING COVERING INDEX document_job (job_number=?"),
            "{groups}"
        );
        let unreadable = plan(&db, &unreadable_query(), &["s0"]);
        assert!(
            unreadable.contains("bad USING INDEX document_job (job_number=? AND state=?)"),
            "{unreadable}"
        );
    }
}
