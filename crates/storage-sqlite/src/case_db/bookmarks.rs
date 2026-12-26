//! O que quem examina marca e escreve, à parte da evidência.

use std::collections::HashMap;

use rusqlite::params;

use super::{CaseDb, analyses::VISIBLE, imports::one};
use crate::connection::StorageError;

/// Uma marca num registo, e quem a pôs.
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

    /// Os registos marcados que se podem ver: primeiro os que estão nas bases, e por data. Devolve também a última
    /// mudança de qualquer marca.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn marked(&self) -> Result<(Vec<MarkedArtifact>, i64), StorageError> {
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
        let found = found.collect::<Result<_, _>>()?;
        let last = "SELECT COALESCE(MAX(id), 0) FROM bookmark";
        let last = self.connection.query_row(last, [], |row| row.get(0))?;
        Ok((found, last))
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
