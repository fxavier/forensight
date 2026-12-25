//! Mensagens e chamadas tiradas das linhas de uma análise.

use rusqlite::{OptionalExtension as _, params};

use super::{
    CaseDb,
    analyses::{STILL_LIVE, VISIBLE},
};
use crate::connection::StorageError;

/// Bytes de linhas de cada vez na memória.
const MAX_BYTES: usize = 16 << 20;

/// Uma linha lida, para tirar dela uma mensagem ou uma chamada.
#[derive(Debug)]
pub struct RawRow {
    pub id: i64,
    pub row_number: Option<i64>,
    pub truncated: bool,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewArtifact {
    pub row_id: i64,
    /// `MESSAGE` ou `CALL`.
    pub kind: &'static str,
    pub lost: bool,
    pub direction: Option<&'static str>,
    pub state: Option<&'static str>,
    pub recently_deleted: bool,
    pub number: Option<String>,
    pub number_recovered: bool,
    pub service: Option<String>,
    pub time_raw: Option<String>,
    pub time_ms: Option<i64>,
    pub duration: Option<i64>,
    pub text: Option<String>,
    pub text_unreadable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactNote {
    pub code: String,
    /// O nome da tabela, ou vazio.
    pub subject: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactCount {
    pub kind: String,
    pub lost: bool,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactRecord {
    pub id: i64,
    pub direction: Option<String>,
    pub state: Option<String>,
    pub recently_deleted: bool,
    pub number: Option<String>,
    pub number_recovered: bool,
    pub service: Option<String>,
    pub time_raw: Option<String>,
    pub time_ms: Option<i64>,
    pub duration: Option<i64>,
    pub text: Option<String>,
    pub text_unreadable: bool,
    pub table: String,
    pub origin: String,
    pub row_number: Option<i64>,
    pub page: u32,
    pub offset: u32,
    pub truncated: bool,
    /// Como em [`super::RowRecord`].
    pub still_live: Option<bool>,
}

impl CaseDb {
    /// As linhas de uma tabela de uma análise que ainda corre, por ordem, a partir de `after`. Para antes
    /// de `limit` se já tiver muitos bytes, mas só vem vazio no fim.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn raw_rows(
        &self,
        id: &str,
        table: usize,
        lost: bool,
        after: i64,
        limit: u32,
    ) -> Result<Vec<RawRow>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT id, row_number, truncated, content FROM parsed_row
             WHERE job_number = (SELECT number FROM processing_job WHERE id = ?1)
               AND table_position = ?2 AND lost = ?3 AND id > ?4 ORDER BY id LIMIT ?5",
        )?;
        let mut found = found.query(params![id, table, lost, after, limit])?;
        let (mut rows, mut bytes) = (Vec::new(), 0);
        while bytes < MAX_BYTES
            && let Some(row) = found.next()?
        {
            let content: Vec<u8> = row.get(3)?;
            bytes += content.len();
            rows.push(RawRow {
                id: row.get(0)?,
                row_number: row.get(1)?,
                truncated: row.get(2)?,
                content,
            });
        }
        Ok(rows)
    }

    /// Quantas linhas tem uma tabela, ou quantas não se sabe de que tabela são, numa análise que ainda
    /// corre.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn count_rows(&self, id: &str, table: Option<usize>) -> Result<u64, StorageError> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM parsed_row
             WHERE job_number = (SELECT number FROM processing_job WHERE id = ?1)
               AND table_position IS ?2",
            params![id, table],
            |row| row.get(0),
        )?)
    }

    /// Escreve o que se tirou das linhas. Tudo ou nada em cada chamada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr; ou se a escrita falhar.
    pub fn add_artifacts(
        &mut self,
        id: &str,
        artifacts: &[NewArtifact],
        notes: &[ArtifactNote],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        let number: Option<i64> = transaction
            .query_row(
                "SELECT number FROM processing_job WHERE id = ?1 AND status = 'RUNNING'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let number = number.ok_or(StorageError::Conflict)?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO artifact (job_number, row_id, kind, lost, direction, state, number,
                   number_recovered, service, time_raw, time_ms, duration, text, text_unreadable,
                   recently_deleted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            )?;
            for new in artifacts {
                insert.execute(params![
                    number,
                    new.row_id,
                    new.kind,
                    new.lost,
                    new.direction,
                    new.state,
                    new.number,
                    new.number_recovered,
                    new.service,
                    new.time_raw,
                    new.time_ms,
                    new.duration,
                    new.text,
                    new.text_unreadable,
                    new.recently_deleted,
                ])?;
            }
            let mut insert = transaction.prepare(
                "INSERT INTO artifact_note (job_number, code, subject, count)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for note in notes {
                insert.execute(params![number, note.code, note.subject, note.count])?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// Quantas mensagens e chamadas tem uma análise.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifact_counts(&self, id: &str) -> Result<Vec<ArtifactCount>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT kind, lost, COUNT(*) FROM artifact
             WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             GROUP BY kind, lost"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(ArtifactCount {
                kind: row.get(0)?,
                lost: row.get(1)?,
                count: row.get(2)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O que ficou por dizer, ou de fora.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifact_notes(&self, id: &str) -> Result<Vec<ArtifactNote>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT code, subject, count FROM artifact_note
             WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             ORDER BY code, subject"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(ArtifactNote {
                code: row.get(0)?,
                subject: row.get(1)?,
                count: row.get(2)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// As mensagens ou as chamadas, da mais recente para a mais antiga; as sem data no fim. As que
    /// não estão vivas vêm só se `lost`, e nunca com as outras.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifacts(
        &self,
        id: &str,
        kind: &str,
        lost: bool,
        skip: u32,
        limit: u32,
    ) -> Result<Vec<ArtifactRecord>, StorageError> {
        let mut found = self.connection.prepare(&artifacts_query())?;
        let found = found.query_map(params![id, kind, lost, skip, limit], |row| {
            Ok(ArtifactRecord {
                id: row.get(0)?,
                direction: row.get(1)?,
                state: row.get(2)?,
                number: row.get(3)?,
                number_recovered: row.get(4)?,
                service: row.get(5)?,
                time_raw: row.get(6)?,
                time_ms: row.get(7)?,
                duration: row.get(8)?,
                text: row.get(9)?,
                text_unreadable: row.get(10)?,
                table: row.get(11)?,
                origin: row.get(12)?,
                row_number: row.get(13)?,
                page: row.get(14)?,
                offset: row.get(15)?,
                truncated: row.get(16)?,
                still_live: row.get(17)?,
                recently_deleted: row.get(18)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }
}

/// Os resultados de uma análise acabada não mudam: saltar um número deles dá sempre a mesma página.
fn artifacts_query() -> String {
    format!(
        "WITH shown AS MATERIALIZED (
           SELECT id AS artifact_id FROM artifact
           WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             AND kind = ?2 AND lost = ?3
           ORDER BY time_ms DESC, id LIMIT ?5 OFFSET ?4)
         SELECT a.id, direction, state, number, number_recovered, service, time_raw, time_ms,
                duration, text, text_unreadable,
                (SELECT name FROM parsed_table AS t
                 WHERE t.job_number = r.job_number AND t.position = r.table_position),
                origin, row_number, page, page_offset, truncated,
                CASE WHEN ?3 AND row_number IS NOT NULL THEN {STILL_LIVE} END,
                recently_deleted
         FROM shown CROSS JOIN artifact AS a ON a.id = artifact_id
         CROSS JOIN parsed_row AS r ON r.id = a.row_id
         ORDER BY time_ms DESC, a.id"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        super::analyses::tests::{COMPLETED, batch, end, started},
        super::{Batch, imports::tests::with_evidence, tests::event},
        *,
    };

    fn message(row_id: i64, lost: bool, time_ms: Option<i64>) -> NewArtifact {
        NewArtifact {
            row_id,
            kind: "MESSAGE",
            lost,
            direction: Some("INCOMING"),
            state: None,
            recently_deleted: false,
            number: Some("84".to_owned()),
            number_recovered: false,
            service: None,
            time_raw: Some("7".to_owned()),
            time_ms,
            duration: None,
            text: Some("Olá".to_owned()),
            text_unreadable: false,
        }
    }

    #[test]
    fn messages_come_by_date_with_the_place_they_came_from() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        let rows = |lost| -> Vec<_> {
            let rows = db.raw_rows("j1", 0, lost, 0, 9).unwrap();
            rows.iter().map(|row| row.id).collect()
        };
        let (live, lost) = (rows(false), rows(true));
        assert_eq!((live.len(), lost.len()), (2, 3));
        assert_eq!(db.count_rows("j1", Some(0)), Ok(5));
        assert_eq!(db.count_rows("j1", None), Ok(1));
        let call = NewArtifact {
            kind: "CALL",
            ..message(live[0], false, None)
        };
        let new = [
            message(live[0], false, None),
            message(live[1], false, Some(5)),
            message(live[0], false, Some(9)),
            call,
            message(lost[0], true, Some(7)),
            message(lost[1], true, Some(6)),
        ];
        let note = ArtifactNote {
            code: "UNKNOWN_LAYOUT".to_owned(),
            subject: "calls".to_owned(),
            count: 1,
        };
        db.add_artifacts("j1", &new, std::slice::from_ref(&note))
            .unwrap();
        let rest = Batch::default();
        db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
            .unwrap();

        let read = |lost, skip, limit| db.artifacts("j1", "MESSAGE", lost, skip, limit).unwrap();
        let times: Vec<_> = read(false, 0, 9)
            .iter()
            .map(|found| found.time_ms)
            .collect();
        assert_eq!(times, [Some(9), Some(5), None]);
        assert_eq!(read(false, 1, 1)[0].time_ms, Some(5));
        let found = read(true, 0, 9);
        let states: Vec<_> = found
            .iter()
            .map(|found| (&*found.origin, found.still_live, &*found.table))
            .collect();
        assert_eq!(
            states,
            [
                ("RECOVERED", Some(true), "sms"),
                ("RECOVERED", Some(false), "sms")
            ]
        );
        assert_eq!((found[0].page, found[0].offset), (2, 100));
        let counts: Vec<_> = db
            .artifact_counts("j1")
            .unwrap()
            .into_iter()
            .map(|found| (found.kind, found.lost, found.count))
            .collect();
        assert_eq!(
            counts,
            [
                ("CALL".to_owned(), false, 1),
                ("MESSAGE".to_owned(), false, 3),
                ("MESSAGE".to_owned(), true, 2)
            ]
        );
        assert_eq!(db.artifact_notes("j1").unwrap(), [note]);

        // Acabada, não muda.
        let late = db.add_artifacts("j1", &new, &[]);
        assert_eq!(late, Err(StorageError::Conflict));
        for change in [
            "UPDATE artifact SET text = 'x'",
            "DELETE FROM artifact",
            "INSERT OR REPLACE INTO artifact SELECT * FROM artifact",
            "UPDATE artifact_note SET count = 0",
            "DELETE FROM artifact_note",
            "INSERT OR REPLACE INTO artifact_note SELECT * FROM artifact_note",
            "INSERT INTO artifact_note VALUES (1, 'x', '', 1)",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
    }

    #[test]
    fn a_page_of_messages_goes_through_the_index() {
        let (_folder, db) = with_evidence();
        let plan = format!("EXPLAIN QUERY PLAN {}", artifacts_query());
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map(params!["j1", "CALL", true, 0, 9], |row| {
            row.get::<_, String>(3)
        });
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        let step =
            "artifact USING COVERING INDEX artifact_time (job_number=? AND kind=? AND lost=?)";
        assert!(steps.iter().any(|found| found.contains(step)), "{steps:#?}");
        assert!(!steps.iter().any(|found| found.starts_with("SCAN a ")));
    }
}
