//! O que quem examina marca e escreve, à parte da evidência.

use std::collections::HashMap;

use rusqlite::{Row, params};

use super::{
    CaseDb,
    analyses::VISIBLE,
    backups::{ORIGINAL, best_entry},
    catalog::{FileIdentity, IDENTITY, Incomparable, file_identity, latest_identity},
    hash_lists::{LISTED_IN, listed_in},
    imports::one,
};
use crate::connection::StorageError;

/// Uma marca num registo ou num ficheiro, e quem a pôs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub note: Option<String>,
    pub by_id: String,
    pub by_name: String,
    /// RFC 3339, em UTC.
    pub at: String,
}

/// Um registo marcado, e de onde vem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedArtifact {
    pub id: i64,
    pub analysis_id: String,
    pub session_id: String,
    /// Não está na base: foi recuperado.
    pub lost: bool,
}

/// Um ficheiro marcado, com o que se sabe dele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedFile {
    pub object_id: String,
    pub session_id: String,
    pub path: String,
    /// O domínio e o caminho que tinha no telefone, se é de um backup já aberto.
    pub original: Option<String>,
    pub sha256: String,
    pub size_bytes: u64,
    /// `None` se ainda não se identificou, ou se não se conseguiu ler.
    pub identity: Option<FileIdentity>,
    /// Tentou-se identificar, e nunca se conseguiu ler.
    pub unreadable: bool,
    pub bookmark: Bookmark,
    /// Os identificadores das listas de hashes em uso onde está.
    pub listed: Vec<String>,
    pub incomparable: Option<Incomparable>,
}

/// As colunas de [`file_mark`], com `m` como a marca que vale.
pub(super) const MARK: &str = "m.by_id, m.note, m.by_name, m.at";

/// Junta a marca do ficheiro `e`, se está marcado e se a importação não foi anulada. Vale a última mudança.
pub(super) const MARKS: &str = "LEFT JOIN file_bookmark AS m ON m.marked = 1
     AND m.id = (SELECT MAX(id) FROM file_bookmark WHERE object_id = e.id)
     AND EXISTS (SELECT 1 FROM ingest_session WHERE id = e.session_id AND voided_at IS NULL)";

/// A marca de um ficheiro, a partir da coluna `at`.
pub(super) fn file_mark(row: &Row<'_>, at: usize) -> Result<Option<Bookmark>, rusqlite::Error> {
    let Some(by_id) = row.get(at)? else {
        return Ok(None);
    };
    Ok(Some(Bookmark {
        by_id,
        note: row.get(at + 1)?,
        by_name: row.get(at + 2)?,
        at: row.get(at + 3)?,
    }))
}

impl CaseDb {
    /// Marca um registo, ou tira-lhe a marca se `marked` for falso. O que lá estava fica no histórico.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso não estiver aberto, ou se o registo não existir ou for de uma importação
    /// anulada; ou se a escrita falhar.
    pub fn bookmark(
        &mut self,
        artifact_id: i64,
        marked: bool,
        new: &Bookmark,
    ) -> Result<(), StorageError> {
        one(self.connection.execute(
            &format!(
                "INSERT INTO bookmark (artifact_id, marked, note, by_id, by_name, at)
                 SELECT a.id, ?2, ?3, ?4, ?5, ?6 FROM artifact AS a, case_info
                 WHERE a.id = ?1 AND case_info.status = 'OPEN'
                   AND EXISTS (SELECT 1 {VISIBLE} WHERE j.number = a.job_number)"
            ),
            params![
                artifact_id,
                marked,
                new.note.as_ref().filter(|_| marked),
                new.by_id,
                new.by_name,
                new.at
            ],
        )?)
    }

    /// O mesmo que [`Self::bookmark`], num ficheiro selado.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso não estiver aberto, ou se o ficheiro não existir, não estiver selado ou for
    /// de uma importação anulada; ou se a escrita falhar.
    pub fn bookmark_file(
        &mut self,
        object_id: &str,
        marked: bool,
        new: &Bookmark,
    ) -> Result<(), StorageError> {
        one(self.connection.execute(
            "INSERT INTO file_bookmark (object_id, marked, note, by_id, by_name, at)
             SELECT e.id, ?2, ?3, ?4, ?5, ?6 FROM evidence_object AS e
             JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL, case_info
             WHERE e.id = ?1 AND e.state = 'SEALED' AND case_info.status = 'OPEN'",
            params![
                object_id,
                marked,
                new.note.as_ref().filter(|_| marked),
                new.by_id,
                new.by_name,
                new.at
            ],
        )?)
    }

    /// Quantas vezes se mudou uma marca, de um registo ou de um ficheiro. Cresce com cada mudança, porque o histórico
    /// das duas tabelas nunca perde linhas.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn marks(&self) -> Result<i64, StorageError> {
        let changes = "SELECT (SELECT COALESCE(MAX(id), 0) FROM bookmark)
                            + (SELECT COALESCE(MAX(id), 0) FROM file_bookmark)";
        Ok(self.connection.query_row(changes, [], |row| row.get(0))?)
    }

    /// Os ficheiros marcados que se podem ver, pela ordem em que entraram no caso.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn marked_files(&self) -> Result<Vec<MarkedFile>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT e.id, e.session_id, e.source_path, {ORIGINAL}, e.hash_value, e.size_bytes, {MARK}, {IDENTITY},
                    f.id IS NULL AND EXISTS (SELECT 1 FROM file_identity WHERE object_id = e.id), ({})
             FROM file_bookmark AS m
             JOIN evidence_object AS e ON e.id = m.object_id AND e.state = 'SEALED'
             JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
             LEFT JOIN file_identity AS f ON f.id = ({})
             WHERE m.marked = 1
               AND m.id = (SELECT MAX(id) FROM file_bookmark WHERE object_id = m.object_id)
             ORDER BY e.rowid",
            best_entry("b.keys IS NOT NULL", "e.id"),
            latest_identity("e.id")
        ))?;
        let mut rows = found.query([])?;
        let mut found = Vec::new();
        let mut folders = HashMap::new();
        let mut lists = self.connection.prepare(LISTED_IN)?;
        while let Some(row) = rows.next()? {
            let Some(bookmark) = file_mark(row, 6)? else {
                continue;
            };
            let mut file = MarkedFile {
                object_id: row.get(0)?,
                session_id: row.get(1)?,
                path: row.get(2)?,
                original: row.get(3)?,
                sha256: row.get(4)?,
                size_bytes: row.get(5)?,
                identity: file_identity(row, 10)?,
                unreadable: row.get(15)?,
                bookmark,
                listed: Vec::new(),
                incomparable: None,
            };
            let listed = listed_in(&mut lists, &file.sha256)?.into_iter();
            file.listed = listed.map(|list| list.id).collect();
            file.incomparable = self.obstacle(
                &mut folders,
                &file.session_id,
                &file.path,
                file.size_bytes,
                row.get(16)?,
            )?;
            found.push(file);
        }
        Ok(found)
    }

    /// Os registos marcados que se podem ver: primeiro os que estão nas bases, e por data.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn marked(&self) -> Result<Vec<MarkedArtifact>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT a.id, j.id, e.session_id, a.lost {VISIBLE}
             JOIN artifact AS a ON a.job_number = j.number
             JOIN bookmark AS b ON b.artifact_id = a.id
             WHERE b.marked = 1
               AND b.id = (SELECT MAX(id) FROM bookmark WHERE artifact_id = a.id)
             ORDER BY a.lost, a.time_ms IS NULL, a.time_ms, a.id"
        ))?;
        let found = found.query_map([], |row| {
            Ok(MarkedArtifact {
                id: row.get(0)?,
                analysis_id: row.get(1)?,
                session_id: row.get(2)?,
                lost: row.get(3)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O que está marcado agora, por registo. Só se pede com os que se podem ver.
    ///
    /// ponytail: lê-os todos. São os que as pessoas marcaram à mão: poucos milhares, se tanto.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn bookmarks(&self) -> Result<HashMap<i64, Bookmark>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT artifact_id, note, by_id, by_name, at FROM bookmark AS b
             WHERE marked = 1
               AND id = (SELECT MAX(id) FROM bookmark WHERE artifact_id = b.artifact_id)",
        )?;
        let found = found.query_map([], |row| {
            Ok((
                row.get(0)?,
                Bookmark {
                    note: row.get(1)?,
                    by_id: row.get(2)?,
                    by_name: row.get(3)?,
                    at: row.get(4)?,
                },
            ))
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            CaseFileChange, FileFilter, ImportChange, InputRole,
            files::tests::{KNOWN, STOPPED, UNREADABLE, sealed, start, stop},
            tests::{database, event},
        },
        *,
    };

    fn new(note: &str) -> Bookmark {
        Bookmark {
            note: Some(note.to_owned()),
            by_id: "ana".to_owned(),
            by_name: "Ana (ana)".to_owned(),
            at: "2026-12-29T10:00:00Z".to_owned(),
        }
    }

    fn notes(db: &CaseDb) -> Vec<(String, Option<String>)> {
        let found = db.marked_files().unwrap().into_iter();
        found
            .map(|file| (file.object_id, file.bookmark.note))
            .collect()
    }

    /// BOOK-003: as regras de uma marca num ficheiro são as de uma marca num registo.
    #[test]
    fn a_marked_file_keeps_its_history_and_needs_an_open_case() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("/a", 5), ("/b", 6)], &[("/c", 7)]]);
        let before = db.custody().unwrap().0.len();
        let said = |object: &str, note: &str| (object.to_owned(), Some(note.to_owned()));
        for (object, note) in [("/c", "x"), ("/a", "antiga"), ("/a", "nova")] {
            db.bookmark_file(object, true, &new(note)).unwrap();
        }
        // Pela ordem em que entraram no caso, e não por aquela em que se marcaram.
        assert_eq!(notes(&db), [said("/a", "nova"), said("/c", "x")]);
        assert_eq!(db.marks(), Ok(3));
        assert_eq!(db.custody().unwrap().0.len(), before);

        // As listas dizem o mesmo.
        let page = db.files(&FileFilter::default(), 0, 9).unwrap();
        let marks: Vec<_> = page.files.into_iter().map(|file| file.mark).collect();
        assert_eq!(marks, [Some(new("nova")), None, Some(new("x"))]);
        let items = db.import_items("s0", 0, 9).unwrap().into_iter();
        let marks: Vec<_> = items.map(|item| item.evidence.unwrap().mark).collect();
        assert_eq!(marks, [Some(new("nova")), None]);

        // Tirar a marca também é uma mudança, e não guarda nota.
        db.bookmark_file("/a", false, &new("fica no histórico?"))
            .unwrap();
        assert_eq!((notes(&db), db.marks()), (vec![said("/c", "x")], Ok(4)));
        for change in [
            "UPDATE file_bookmark SET note = 'x'",
            "DELETE FROM file_bookmark",
            "INSERT OR REPLACE INTO file_bookmark SELECT * FROM file_bookmark",
        ] {
            let refused = db.connection.execute_batch(change).unwrap_err();
            assert!(refused.to_string().contains("does not change"), "{change}");
        }

        let conflict = Err(StorageError::Conflict);
        assert_eq!(db.bookmark_file("não há", true, &new("x")), conflict);
        let voided = ImportChange::Voided {
            session_id: "s1",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert!(notes(&db).is_empty());
        let item = db.import_items("s1", 0, 9).unwrap().remove(0);
        assert_eq!(item.evidence.unwrap().mark, None);
        assert_eq!(db.bookmark_file("/c", true, &new("x")), conflict);
        assert_eq!(db.bookmark_file("/c", false, &new("x")), conflict);
        db.change_import(&ImportChange::Restored { session_id: "s1" }, &event("r"))
            .unwrap();
        assert_eq!(notes(&db), [said("/c", "x")]);

        let close = CaseFileChange::Status {
            from: "OPEN",
            to: "CLOSED",
        };
        db.change(&close, &event("f")).unwrap();
        assert_eq!(db.bookmark_file("/a", true, &new("x")), conflict);
        assert_eq!(db.marks(), Ok(4));
    }

    /// O que não está selado não é evidência.
    #[test]
    fn a_file_in_quarantine_is_not_marked() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("/a", 5)]]);
        db.connection
            .execute_batch(
                "DROP TRIGGER evidence_object_no_update; UPDATE evidence_object SET state = 'QUARANTINED'",
            )
            .unwrap();
        let refused = db.bookmark_file("/a", true, &new("x"));
        assert_eq!(refused, Err(StorageError::Conflict));
    }

    /// Só se diz o que é um ficheiro depois de se identificar.
    #[test]
    fn a_marked_file_says_what_is_known_of_it() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("/a", 5), ("/b", 6), ("/c", 7)]]);
        for object in ["/a", "/b", "/c"] {
            db.bookmark_file(object, true, &new("")).unwrap();
        }
        let source = db.file_source("s0", None, 2, 100_000).unwrap().unwrap();
        // Uma identificação que falha depois de outra que se leu não a apaga, e uma que se lê vale sobre a que falhou.
        let good = Some("JPEG");
        for (job, read, expected) in [
            ("j1", [KNOWN, UNREADABLE], [(good, false), (None, true)]),
            ("j2", [UNREADABLE, KNOWN], [(good, false), (good, false)]),
        ] {
            start(&mut db, job, &source, InputRole::File);
            db.add_files(job, &[(0, read[0]), (1, read[1])]).unwrap();
            stop(&mut db, job, STOPPED);
            let files = db.marked_files().unwrap();
            let said = files.iter().map(|file| {
                let identity = file.identity.as_ref();
                (identity.map(|one| &*one.format), file.unreadable)
            });
            let said: Vec<_> = said.collect();
            assert_eq!(said[..2], expected, "{job}");
            // Neste ninguém tocou.
            assert_eq!(said[2], (None, false));
        }
    }
}
