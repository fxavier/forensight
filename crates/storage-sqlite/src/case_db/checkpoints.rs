//! Checkpoints da custódia, e onde se declarou que ficaram guardados.

use rusqlite::{OptionalExtension, Row, params};

use super::{CaseDb, CustodyEvent, imports::one};
use crate::{connection::StorageError, ledger};

/// Um checkpoint que o broker acabou de assinar.
#[derive(Debug, Clone, Copy)]
pub struct NewCheckpoint<'a> {
    pub id: &'a str,
    pub seq: i64,
    pub event_hash: &'a str,
    pub public_key: &'a str,
    pub signature: &'a str,
    pub created_at: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRecord {
    pub id: String,
    pub seq: i64,
    pub event_hash: String,
    pub public_key: String,
    pub signature: String,
    pub created_at: String,
    /// `None` enquanto ninguém declarar que o guardou fora da máquina.
    pub anchor: Option<AnchorRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorRecord {
    pub location: String,
    pub anchored_by: String,
    pub anchored_at: String,
}

const SELECT: &str = "SELECT c.id, custody_seq, event_hash, public_key, signature, created_at,
    location, anchored_by_name, anchored_at
  FROM checkpoint AS c LEFT JOIN checkpoint_anchor ON checkpoint_id = c.id";

impl CaseDb {
    /// Número e hash do último evento da custódia.
    ///
    /// # Errors
    /// Se a leitura falhar, ou se não houver nenhum.
    pub fn custody_head(&self) -> Result<(i64, String), StorageError> {
        Ok(self.connection.query_row(
            "SELECT seq, event_hash FROM custody_event ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    /// Hash do evento `seq`. `None` se a custódia não chega lá.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn event_hash(&self, seq: i64) -> Result<Option<String>, StorageError> {
        let hash = self.connection.query_row(
            "SELECT event_hash FROM custody_event WHERE seq = ?1",
            [seq],
            |row| row.get(0),
        );
        Ok(hash.optional()?)
    }

    /// Guarda um checkpoint. Não altera o caso nem a custódia.
    ///
    /// # Errors
    /// Se a custódia não tiver esse evento, se já houver um checkpoint dele ou se a escrita falhar.
    pub fn record_checkpoint(&mut self, new: &NewCheckpoint<'_>) -> Result<(), StorageError> {
        ledger::write(&mut self.connection, |transaction| {
            one(transaction.execute(
                "INSERT INTO checkpoint (id, custody_seq, event_hash, public_key, signature,
                   created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    new.id,
                    new.seq,
                    new.event_hash,
                    new.public_key,
                    new.signature,
                    new.created_at,
                ],
            )?)
        })
    }

    /// Regista a declaração de que um checkpoint ficou guardado fora da máquina.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso não tiver esse checkpoint ou se ele já estiver ancorado;
    /// ou se a escrita falhar.
    pub fn anchor_checkpoint(
        &mut self,
        checkpoint_id: &str,
        location: &str,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| {
            one(transaction.execute(
                "INSERT INTO checkpoint_anchor (checkpoint_id, location, anchored_by,
                   anchored_by_name, anchored_at)
                 SELECT id, ?2, ?3, ?4, ?5 FROM checkpoint WHERE id = ?1
                   AND NOT EXISTS (SELECT 1 FROM checkpoint_anchor WHERE checkpoint_id = ?1)",
                params![
                    checkpoint_id,
                    location,
                    event.actor_id,
                    event.actor_name,
                    event.occurred_at,
                ],
            )?)
        })
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn checkpoint(&self, id: &str) -> Result<Option<CheckpointRecord>, StorageError> {
        let sql = format!("{SELECT} WHERE c.id = ?1");
        Ok(self
            .connection
            .query_row(&sql, [id], read_checkpoint)
            .optional()?)
    }

    /// Os últimos checkpoints, do mais avançado para o mais antigo. O último ancorado vem sempre.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn checkpoints(&self, limit: u32) -> Result<Vec<CheckpointRecord>, StorageError> {
        let mut checkpoints = self.connection.prepare(&format!(
            "{SELECT}
             WHERE custody_seq IN (SELECT custody_seq FROM checkpoint
                                   ORDER BY custody_seq DESC LIMIT ?1)
                OR custody_seq = (SELECT MAX(custody_seq) FROM checkpoint
                                  WHERE id IN (SELECT checkpoint_id FROM checkpoint_anchor))
             ORDER BY custody_seq DESC"
        ))?;
        let checkpoints = checkpoints.query_map([limit], read_checkpoint)?;
        Ok(checkpoints.collect::<Result<_, _>>()?)
    }
}

fn read_checkpoint(row: &Row<'_>) -> rusqlite::Result<CheckpointRecord> {
    let location: Option<String> = row.get(6)?;
    Ok(CheckpointRecord {
        id: row.get(0)?,
        seq: row.get(1)?,
        event_hash: row.get(2)?,
        public_key: row.get(3)?,
        signature: row.get(4)?,
        created_at: row.get(5)?,
        anchor: match location {
            Some(location) => Some(AnchorRecord {
                location,
                anchored_by: row.get(7)?,
                anchored_at: row.get(8)?,
            }),
            None => None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{database, event},
        *,
    };
    use crate::case_db::CaseFileChange;

    fn sign(db: &mut CaseDb, id: &str) -> Result<i64, StorageError> {
        let (seq, event_hash) = db.custody_head()?;
        db.record_checkpoint(&NewCheckpoint {
            id,
            seq,
            event_hash: &event_hash,
            public_key: "pk",
            signature: "sig",
            created_at: "2026-12-24T09:30:00Z",
        })?;
        Ok(seq)
    }

    fn grow(db: &mut CaseDb, id: &str) {
        let change = CaseFileChange::RestoreMember("ana");
        db.change(&change, &event(id)).unwrap();
    }

    #[test]
    fn a_checkpoint_is_anchored_once_and_only_by_declaration() {
        let (_folder, mut db) = database();
        assert_eq!(sign(&mut db, "c1"), Ok(1));
        assert_eq!(db.custody().unwrap().0.len(), 1, "signing adds no event");
        assert_eq!(db.checkpoint("c1").unwrap().unwrap().anchor, None);
        assert_eq!(db.checkpoint("c9"), Ok(None));

        db.anchor_checkpoint("c1", "Cofre 2", &event("2")).unwrap();
        let anchor = db.checkpoint("c1").unwrap().unwrap().anchor.unwrap();
        assert_eq!(anchor.location, "Cofre 2");
        assert_eq!(anchor.anchored_by, "Ana Sitoe");
        for id in ["c1", "c9"] {
            let refused = db.anchor_checkpoint(id, "Outro", &event("3"));
            assert_eq!(refused, Err(StorageError::Conflict), "{id}");
        }
        assert_eq!(db.custody().unwrap().0.len(), 2);

        // Só o que a custódia tem mesmo.
        let hash = db.event_hash(1).unwrap().unwrap();
        assert_eq!(db.event_hash(3), Ok(None));
        for (id, seq) in [("c2", 1), ("c2", 2), ("c2", 3)] {
            let wrong = NewCheckpoint {
                id,
                seq,
                event_hash: &hash,
                public_key: "pk",
                signature: "sig",
                created_at: "x",
            };
            assert!(db.record_checkpoint(&wrong).is_err(), "{seq}");
        }
    }

    #[test]
    fn the_last_anchored_checkpoint_is_always_listed() {
        let (_folder, mut db) = database();
        sign(&mut db, "c1").unwrap();
        db.anchor_checkpoint("c1", "Cofre", &event("2")).unwrap();
        for id in ["c2", "c3", "c4"] {
            sign(&mut db, id).unwrap();
            grow(&mut db, id);
        }
        let ids = |limit| {
            let checkpoints = db.checkpoints(limit).unwrap().into_iter();
            checkpoints.map(|item| item.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(2), ["c4", "c3", "c1"]);
        assert_eq!(ids(9), ["c4", "c3", "c2", "c1"]);
    }

    #[test]
    fn checkpoints_and_anchors_cannot_be_changed() {
        let (_folder, mut db) = database();
        sign(&mut db, "c1").unwrap();
        db.anchor_checkpoint("c1", "Cofre", &event("2")).unwrap();
        for change in [
            "UPDATE checkpoint SET signature = 'x'",
            "DELETE FROM checkpoint",
            "INSERT OR REPLACE INTO checkpoint SELECT id, custody_seq, event_hash, 'x', signature,
               created_at FROM checkpoint",
            "UPDATE checkpoint_anchor SET location = 'x'",
            "DELETE FROM checkpoint_anchor",
            "INSERT OR REPLACE INTO checkpoint_anchor SELECT checkpoint_id, 'x', anchored_by,
               anchored_by_name, anchored_at FROM checkpoint_anchor",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        let anchor = db.checkpoint("c1").unwrap().unwrap().anchor.unwrap();
        assert_eq!(anchor.location, "Cofre");
    }
}
