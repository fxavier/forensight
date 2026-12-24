//! Verificações da evidência selada, e os incidentes que elas encontraram.

use rusqlite::{Transaction, params};

use super::{CaseDb, CustodyEvent, imports::one};
use crate::connection::StorageError;

/// Um objeto selado, como o caso o registou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedRecord {
    pub object_id: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// O que uma verificação deixa no caso. Fica na custódia, na mesma transação.
#[derive(Debug)]
pub enum VerificationChange<'a> {
    /// Um objeto selado não estava como devia.
    Incident {
        id: &'a str,
        verification_id: &'a str,
        object_id: &'a str,
        reason_code: &'a str,
    },
    Ended(NewVerification<'a>),
}

/// Uma verificação que acabou, seja como for.
#[derive(Debug, Clone, Copy)]
pub struct NewVerification<'a> {
    pub id: &'a str,
    /// `None` se foi todo o caso.
    pub object_id: Option<&'a str>,
    /// `COMPLETED`, `CANCELLED` ou `INTERRUPTED`.
    pub result: &'a str,
    pub total: u32,
    pub checked: u32,
    pub failed: u32,
    pub quarantined: u32,
    pub started_at: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationRecord {
    /// `None` se foi todo o caso.
    pub object_id: Option<String>,
    /// De onde veio o único objeto verificado. `None` se foi todo o caso.
    pub path: Option<String>,
    pub result: String,
    pub total: u32,
    pub checked: u32,
    pub failed: u32,
    pub quarantined: u32,
    pub verified_by: String,
    pub started_at: String,
    pub finished_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentRecord {
    pub reason_code: String,
    pub detected_by: String,
    pub detected_at: String,
}

impl CaseDb {
    /// Os objetos selados do caso, ou só um. Os que estão em quarentena nunca aparecem.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn sealed_objects(&self, only: Option<&str>) -> Result<Vec<SealedRecord>, StorageError> {
        let mut objects = self.connection.prepare(
            "SELECT id, hash_value, size_bytes FROM evidence_object
             WHERE state = 'SEALED' AND (?1 IS NULL OR id = ?1) ORDER BY acquired_at, id",
        )?;
        let objects = objects.query_map([only], |row| {
            Ok(SealedRecord {
                object_id: row.get(0)?,
                sha256: row.get(1)?,
                size_bytes: row.get(2)?,
            })
        })?;
        Ok(objects.collect::<Result<_, _>>()?)
    }

    /// Quantos objetos estão em quarentena.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn quarantined(&self) -> Result<u32, StorageError> {
        self.count("SELECT COUNT(*) FROM evidence_object WHERE state = 'QUARANTINED'")
    }

    /// Todos os incidentes, cada um com o seu objeto, por ordem.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn incidents(&self) -> Result<Vec<(String, IncidentRecord)>, StorageError> {
        let mut incidents = self.connection.prepare(
            "SELECT object_id, reason_code, detected_by_name, detected_at
             FROM integrity_incident ORDER BY detected_at, id",
        )?;
        let incidents = incidents.query_map([], |row| {
            let incident = IncidentRecord {
                reason_code: row.get(1)?,
                detected_by: row.get(2)?,
                detected_at: row.get(3)?,
            };
            Ok((row.get(0)?, incident))
        })?;
        Ok(incidents.collect::<Result<_, _>>()?)
    }

    /// Quantos objetos têm algum incidente.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn objects_with_incidents(&self) -> Result<u32, StorageError> {
        self.count("SELECT COUNT(DISTINCT object_id) FROM integrity_incident")
    }

    fn count(&self, sql: &str) -> Result<u32, StorageError> {
        Ok(self.connection.query_row(sql, [], |row| row.get(0))?)
    }

    /// Regista o que uma verificação encontrou, ou como acabou.
    ///
    /// # Errors
    /// Se o objeto não for deste caso, se os números não baterem certo ou se a escrita falhar.
    pub fn record_verification(
        &mut self,
        change: &VerificationChange<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| match change {
            VerificationChange::Incident {
                id,
                verification_id,
                object_id,
                reason_code,
            } => one(transaction.execute(
                "INSERT INTO integrity_incident (id, verification_id, object_id, reason_code,
                   detected_by_name, detected_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id,
                    verification_id,
                    object_id,
                    reason_code,
                    event.actor_name,
                    event.occurred_at,
                ],
            )?),
            VerificationChange::Ended(verification) => end(transaction, verification, event),
        })
    }

    /// As últimas verificações, da mais recente para a mais antiga. A última que chegou ao fim de
    /// todo o caso vem sempre, mesmo que já haja muitas depois dela.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn verifications(&self, limit: u32) -> Result<Vec<VerificationRecord>, StorageError> {
        let mut verifications = self.connection.prepare(
            "SELECT source_path, result, total, checked, failed, quarantined, verified_by_name,
                    started_at, finished_at, object_id
             FROM verification AS v LEFT JOIN evidence_object AS e ON e.id = object_id
             WHERE v.id IN (SELECT id FROM verification ORDER BY finished_at DESC, id DESC LIMIT ?1)
                OR v.id = (SELECT id FROM verification
                           WHERE object_id IS NULL AND result = 'COMPLETED'
                           ORDER BY finished_at DESC, id DESC LIMIT 1)
             ORDER BY finished_at DESC, v.id DESC",
        )?;
        let verifications = verifications.query_map([limit], |row| {
            Ok(VerificationRecord {
                object_id: row.get(9)?,
                path: row.get(0)?,
                result: row.get(1)?,
                total: row.get(2)?,
                checked: row.get(3)?,
                failed: row.get(4)?,
                quarantined: row.get(5)?,
                verified_by: row.get(6)?,
                started_at: row.get(7)?,
                finished_at: row.get(8)?,
            })
        })?;
        Ok(verifications.collect::<Result<_, _>>()?)
    }
}

fn end(
    transaction: &Transaction<'_>,
    verification: &NewVerification<'_>,
    event: &CustodyEvent,
) -> Result<(), StorageError> {
    one(transaction.execute(
        "INSERT INTO verification (id, object_id, result, total, checked, failed, quarantined,
           verified_by, verified_by_name, started_at, finished_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            verification.id,
            verification.object_id,
            verification.result,
            verification.total,
            verification.checked,
            verification.failed,
            verification.quarantined,
            event.actor_id,
            event.actor_name,
            verification.started_at,
            event.occurred_at,
        ],
    )?)
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            imports::tests::with_evidence,
            tests::{database, event},
        },
        *,
    };

    fn at(id: &str, time: &str) -> CustodyEvent {
        CustodyEvent {
            occurred_at: time.to_owned(),
            ..event(id)
        }
    }

    const fn incident<'a>(id: &'a str, object_id: &'a str) -> VerificationChange<'a> {
        VerificationChange::Incident {
            id,
            verification_id: "v1",
            object_id,
            reason_code: "ALTERED",
        }
    }

    const WHOLE: NewVerification<'_> = NewVerification {
        id: "v1",
        object_id: None,
        result: "COMPLETED",
        total: 1,
        checked: 1,
        failed: 1,
        quarantined: 1,
        started_at: "t0",
    };

    #[test]
    fn only_sealed_objects_are_verified() {
        let (_folder, db) = with_evidence();
        let sealed = db.sealed_objects(None).unwrap();
        assert_eq!(sealed.len(), 1);
        assert_eq!((&*sealed[0].object_id, sealed[0].size_bytes), ("o1", 5));
        assert_eq!(db.sealed_objects(Some("o1")).unwrap(), sealed);
        // Em quarentena, ou de outro caso.
        assert_eq!(db.sealed_objects(Some("o2")), Ok(vec![]));
        assert_eq!(db.sealed_objects(Some("o9")), Ok(vec![]));
        assert_eq!(db.quarantined(), Ok(1));
        let (_folder, empty) = database();
        assert_eq!(empty.sealed_objects(None), Ok(vec![]));
    }

    #[test]
    fn an_incident_stays_visible_and_comes_first() {
        let (_folder, mut db) = with_evidence();
        let last = |db: &CaseDb| db.import_items("s", 0, 9).unwrap().pop().unwrap();
        assert_eq!(last(&db).path, "/origem/i1");
        assert_eq!(db.objects_with_incidents(), Ok(0));

        db.record_verification(&incident("n1", "o1"), &at("6", "t1"))
            .unwrap();
        db.record_verification(&VerificationChange::Ended(WHOLE), &at("7", "t2"))
            .unwrap();
        assert_eq!(db.objects_with_incidents(), Ok(1));
        let found = db.import_items("s", 0, 1).unwrap().remove(0);
        assert_eq!(found.path, "/origem/i1");
        let expected = IncidentRecord {
            reason_code: "ALTERED".to_owned(),
            detected_by: "Ana Sitoe".to_owned(),
            detected_at: "t1".to_owned(),
        };
        assert_eq!(found.evidence.unwrap().incident, Some(expected));

        // O mais recente de cada objeto, e uma verificação que depois passa não o apaga.
        let again = VerificationChange::Incident {
            id: "n2",
            verification_id: "v2",
            object_id: "o1",
            reason_code: "MISSING",
        };
        db.record_verification(&again, &at("8", "t3")).unwrap();
        let passed = NewVerification {
            id: "v3",
            object_id: Some("o1"),
            failed: 0,
            quarantined: 0,
            ..WHOLE
        };
        db.record_verification(&VerificationChange::Ended(passed), &at("9", "t4"))
            .unwrap();
        assert_eq!(db.objects_with_incidents(), Ok(1));
        let items = db.import_items("s", 0, 9).unwrap();
        assert_eq!(items.len(), 2, "one row per item");
        let incident = items[0].evidence.as_ref().unwrap().incident.as_ref();
        assert_eq!(incident.unwrap().reason_code, "MISSING");

        let paths = |limit| -> Vec<_> {
            let found = db.verifications(limit).unwrap().into_iter();
            found.map(|found| (found.path, found.failed)).collect()
        };
        let (object, whole) = ((Some("/origem/i1".to_owned()), 0), (None, 1));
        assert_eq!(paths(9), [object.clone(), whole.clone()]);
        // A última de todo o caso não se perde atrás das outras.
        assert_eq!(paths(1), [object, whole]);
        let (events, intact) = db.custody().unwrap();
        assert_eq!((events.last().unwrap().seq, intact), (9, Ok(())));
    }

    #[test]
    fn a_verification_never_says_more_than_it_did() {
        let (_folder, mut db) = with_evidence();
        for wrong in [
            // Completa sem ter chegado a todos, ou o contrário.
            NewVerification { total: 2, ..WHOLE },
            NewVerification {
                result: "CANCELLED",
                ..WHOLE
            },
            NewVerification { failed: 2, ..WHOLE },
            NewVerification {
                object_id: Some("o9"),
                ..WHOLE
            },
        ] {
            let refused = db.record_verification(&VerificationChange::Ended(wrong), &event("6"));
            assert!(refused.is_err(), "{wrong:?}");
        }
        let stranger = db.record_verification(&incident("n1", "o9"), &event("6"));
        assert!(stranger.is_err());
        assert_eq!(db.verifications(9), Ok(vec![]));
        assert_eq!(
            db.custody().unwrap().0.len(),
            5,
            "no event without a change"
        );
    }

    #[test]
    fn what_was_found_cannot_be_changed() {
        let (_folder, mut db) = with_evidence();
        db.record_verification(&incident("n1", "o1"), &event("6"))
            .unwrap();
        db.record_verification(&VerificationChange::Ended(WHOLE), &event("7"))
            .unwrap();
        for change in [
            "UPDATE verification SET failed = 0",
            "DELETE FROM verification",
            "INSERT OR REPLACE INTO verification SELECT id, NULL, result, total, checked, 0,
               quarantined, verified_by, verified_by_name, started_at, finished_at
               FROM verification",
            "UPDATE integrity_incident SET reason_code = 'MISSING'",
            "DELETE FROM integrity_incident",
            "INSERT OR REPLACE INTO integrity_incident SELECT 'n9', verification_id, object_id,
               'MISSING', detected_by_name, detected_at FROM integrity_incident",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        assert_eq!(db.objects_with_incidents(), Ok(1));
        assert_eq!(db.verifications(9).unwrap()[0].failed, 1);
    }
}
