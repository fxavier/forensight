//! Listas de hashes conhecidos: o que se trouxe para o caso, e que ficheiros estão nelas.
//!
//! Uma coincidência é sempre com uma lista concreta. Não diz o que o ficheiro é, e não estar em nenhuma não diz nada.

use rusqlite::{Statement, params};

use super::{CaseDb, CustodyEvent, catalog::SESSIONS, imports::one};
use crate::connection::StorageError;

/// Uma lista já lida, por guardar.
#[derive(Debug, Clone, Copy)]
pub struct NewHashList<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub version: Option<&'a str>,
    pub origin: &'a str,
    /// O do ficheiro da lista.
    pub sha256: &'a str,
    pub size_bytes: u64,
    /// Por ordem e sem repetidos: assim cada um escreve-se a seguir ao anterior.
    pub hashes: &'a [[u8; 32]],
    pub repeated: u64,
    pub invalid: u64,
}

/// Uma lista de um caso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashListRecord {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub origin: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub hashes: u64,
    /// Linhas com um hash que já lá estava.
    pub repeated: u64,
    /// Linhas que não são um SHA-256.
    pub invalid: u64,
    pub added_by: String,
    pub added_at: String,
    pub used: bool,
}

/// Uma lista em uso onde um ficheiro está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedIn {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
}

/// Os ficheiros de `?1` que estão numa destas listas: `?2`, em JSON. Só contam as que estão em uso. Pela ordem dos
/// hashes, para se percorrer cada lista uma vez e sempre para a frente.
pub(super) fn listed_query() -> String {
    format!(
        "SELECT e.rowid FROM evidence_object AS e INDEXED BY evidence_object_hash
         WHERE e.state = 'SEALED' AND +e.session_id IN {SESSIONS}
           AND EXISTS (SELECT 1 FROM hash_list AS l CROSS JOIN hash_list_entry AS h
                       ON h.list_number = l.number AND h.hash = unhex(e.hash_value)
                       WHERE l.used = 1 AND l.id IN (SELECT value FROM json_each(?2)))
         ORDER BY e.hash_value, e.size_bytes"
    )
}

/// Para [`listed_in`].
pub(super) const LISTED_IN: &str = "SELECT l.id, l.name, l.version FROM hash_list AS l
     WHERE l.used = 1
       AND EXISTS (SELECT 1 FROM hash_list_entry WHERE list_number = l.number AND hash = unhex(?1))
     ORDER BY l.number";

impl CaseDb {
    /// Guarda uma lista inteira, com o seu evento de custódia, ou nada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso não estiver aberto; ou se a escrita falhar, também por já haver uma com o
    /// mesmo nome e versão.
    pub fn add_hash_list(
        &mut self,
        list: &NewHashList<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| {
            let number: i64 = transaction.query_row(
                "SELECT COALESCE(MAX(number), 0) + 1 FROM hash_list",
                [],
                |row| row.get(0),
            )?;
            let mut insert = transaction
                .prepare("INSERT INTO hash_list_entry (list_number, hash) VALUES (?1, ?2)")?;
            for hash in list.hashes {
                insert.execute(params![number, hash])?;
            }
            one(transaction.execute(
                "INSERT INTO hash_list (number, id, name, version, origin, sha256, size_bytes, hash_count,
                   repeated_count, invalid_count, added_by, added_by_name, added_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13
                 FROM case_info WHERE status = 'OPEN'",
                params![
                    number,
                    list.id,
                    list.name,
                    list.version,
                    list.origin,
                    list.sha256,
                    list.size_bytes,
                    list.hashes.len() as u64,
                    list.repeated,
                    list.invalid,
                    event.actor_id,
                    event.actor_name,
                    event.occurred_at,
                ],
            )?)
        })
    }

    /// Deixa de usar uma lista, ou volta a usá-la. Nada se apaga.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso não estiver aberto, ou se a lista não existir ou já estiver assim; ou se a
    /// escrita falhar.
    pub fn use_hash_list(
        &mut self,
        id: &str,
        used: bool,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| {
            one(transaction.execute(
                "UPDATE hash_list SET used = ?2 WHERE id = ?1 AND used <> ?2
                   AND EXISTS (SELECT 1 FROM case_info WHERE status = 'OPEN')",
                params![id, used],
            )?)
        })
    }

    /// Todas as listas do caso, também as que já não se usam, pela ordem em que entraram.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn hash_lists(&self) -> Result<Vec<HashListRecord>, StorageError> {
        let mut rows = self.connection.prepare(
            "SELECT id, name, version, origin, sha256, size_bytes, hash_count, repeated_count, invalid_count,
                    added_by_name, added_at, used
             FROM hash_list ORDER BY number",
        )?;
        let rows = rows.query_map([], |row| {
            Ok(HashListRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                version: row.get(2)?,
                origin: row.get(3)?,
                sha256: row.get(4)?,
                size_bytes: row.get(5)?,
                hashes: row.get(6)?,
                repeated: row.get(7)?,
                invalid: row.get(8)?,
                added_by: row.get(9)?,
                added_at: row.get(10)?,
                used: row.get(11)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// As listas em uso onde está este SHA-256, pela ordem em que entraram. `query` é [`LISTED_IN`].
pub(super) fn listed_in(
    query: &mut Statement<'_>,
    sha256: &str,
) -> Result<Vec<ListedIn>, StorageError> {
    let rows = query.query_map([sha256], |row| {
        Ok(ListedIn {
            id: row.get(0)?,
            name: row.get(1)?,
            version: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, time::Instant};

    use super::{
        super::{
            CaseFileChange, FileFilter, ImportChange,
            files::tests::sealed,
            tests::{CASE, KEY, database, event},
        },
        *,
    };

    const HEX: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn list<'a>(id: &'a str, hashes: &'a [[u8; 32]]) -> NewHashList<'a> {
        NewHashList {
            id,
            name: id,
            version: None,
            origin: "Laboratório",
            sha256: HEX,
            size_bytes: 65,
            hashes,
            repeated: 1,
            invalid: 2,
        }
    }

    /// Dá a cada objeto um hash feito só deste byte.
    fn contents(db: &CaseDb, of: &[(&str, u8)]) {
        db.connection
            .execute_batch("DROP TRIGGER evidence_object_no_update")
            .unwrap();
        for (object, byte) in of {
            let hash = format!("{byte:02x}").repeat(32);
            let query = "UPDATE evidence_object SET hash_value = ?2 WHERE id = ?1";
            assert_eq!(db.connection.execute(query, [*object, &hash]), Ok(1));
        }
    }

    fn found(db: &CaseDb, session_id: Option<&str>, lists: &[&str]) -> Vec<String> {
        let lists: Vec<_> = lists.iter().map(|id| (*id).to_owned()).collect();
        let filter = FileFilter {
            session_id,
            listed: Some(&lists),
            ..FileFilter::default()
        };
        let page = db.files(&filter, 0, 50).unwrap();
        assert_eq!(page.total, page.files.len() as u64);
        assert_eq!(page.incomparable, Some(0));
        page.files.into_iter().map(|file| file.path).collect()
    }

    /// HASH-001: só está numa lista o que lá está, e só enquanto ela se usa.
    #[test]
    fn a_file_is_in_the_lists_that_have_its_hash() {
        let (_folder, mut db) = database();
        sealed(
            &db,
            &[&[("/a", 5), ("/b", 5), ("/c", 5)], &[("/d", 5), ("/e", 5)]],
        );
        contents(
            &db,
            &[("/a", 1), ("/b", 2), ("/c", 3), ("/d", 1), ("/e", 4)],
        );
        db.add_hash_list(&list("x", &[[1; 32], [2; 32], [9; 32]]), &event("2"))
            .unwrap();
        db.add_hash_list(&list("y", &[[2; 32], [4; 32]]), &event("3"))
            .unwrap();
        assert_eq!(found(&db, None, &["x"]), ["/a", "/b", "/d"]);
        assert_eq!(found(&db, None, &["x", "y"]), ["/a", "/b", "/d", "/e"]);
        assert_eq!(found(&db, Some("s1"), &["x"]), ["/d"]);
        assert!(found(&db, None, &[]).is_empty() && found(&db, None, &["z"]).is_empty());
        // Cada ficheiro diz em quais está, também sem filtro.
        let names = |db: &CaseDb| -> Vec<String> {
            let page = db.files(&FileFilter::default(), 0, 50).unwrap();
            let files = page.files.iter();
            files
                .map(|file| file.listed.iter().map(|list| &*list.name).collect())
                .collect()
        };
        assert_eq!(names(&db), ["x", "xy", "", "x", "y"]);

        db.use_hash_list("x", false, &event("4")).unwrap();
        assert!(found(&db, None, &["x"]).is_empty());
        assert_eq!(names(&db), ["", "y", "", "", "y"]);
        let conflict = Err(StorageError::Conflict);
        assert_eq!(db.use_hash_list("x", false, &event("5")), conflict);
        assert_eq!(db.use_hash_list("z", false, &event("5")), conflict);
        db.use_hash_list("x", true, &event("5")).unwrap();
        assert_eq!(names(&db), ["x", "xy", "", "x", "y"]);
        assert_eq!(db.hash_lists().unwrap().len(), 2);

        let voided = ImportChange::Voided {
            session_id: "s1",
            reason: "engano",
        };
        db.change_import(&voided, &event("6")).unwrap();
        assert_eq!(found(&db, None, &["x", "y"]), ["/a", "/b"]);
    }

    /// Uma lista entra inteira e com o seu evento, ou não entra; e depois não muda.
    #[test]
    fn a_list_is_kept_whole_with_its_event_and_does_not_change() {
        let (_folder, mut db) = database();
        let hashes = [[1; 32], [2; 32]];
        db.add_hash_list(&list("x", &hashes), &event("2")).unwrap();
        let known = db.hash_lists().unwrap();
        assert_eq!(
            (known[0].hashes, known[0].repeated, known[0].invalid),
            (2, 1, 2)
        );
        assert_eq!(known[0].added_by, "Ana Sitoe");
        let count = |db: &CaseDb| -> (i64, usize) {
            let query = "SELECT COUNT(*) FROM hash_list_entry";
            let entries = db.connection.query_row(query, [], |row| row.get(0));
            (entries.unwrap(), db.custody().unwrap().0.len())
        };
        assert_eq!(count(&db), (2, 2));
        // O mesmo nome, um hash repetido, e um evento que não entra: não fica nada.
        assert!(db.add_hash_list(&list("x", &hashes), &event("3")).is_err());
        let twice = [[1; 32], [1; 32]];
        assert!(db.add_hash_list(&list("y", &twice), &event("3")).is_err());
        assert!(db.add_hash_list(&list("y", &hashes), &event("2")).is_err());
        assert!(db.use_hash_list("x", false, &event("2")).is_err());
        assert_eq!(
            (count(&db), db.hash_lists().unwrap()),
            ((2, 2), known.clone())
        );

        for change in [
            "UPDATE hash_list SET name = 'z'",
            "UPDATE hash_list SET hash_count = 3",
            "DELETE FROM hash_list",
            "INSERT OR REPLACE INTO hash_list SELECT * FROM hash_list",
            "UPDATE hash_list_entry SET hash = zeroblob(32)",
            "DELETE FROM hash_list_entry",
            "INSERT INTO hash_list_entry VALUES (1, zeroblob(32))",
        ] {
            let refused = db.connection.execute_batch(change).unwrap_err();
            assert!(refused.to_string().contains("does not change"), "{change}");
        }
        // Hashes sem a lista deles.
        let alone = "INSERT INTO hash_list_entry VALUES (7, zeroblob(32))";
        assert!(db.connection.execute_batch(alone).is_err());

        let close = CaseFileChange::Status {
            from: "OPEN",
            to: "CLOSED",
        };
        db.change(&close, &event("4")).unwrap();
        let conflict = Err(StorageError::Conflict);
        assert_eq!(db.add_hash_list(&list("y", &hashes), &event("5")), conflict);
        assert_eq!(db.use_hash_list("x", false, &event("5")), conflict);
        assert_eq!((count(&db), db.hash_lists().unwrap()), ((2, 3), known));
    }

    /// Não se percorre uma lista de milhões, nem a tabela dos ficheiros.
    #[test]
    fn a_list_is_searched_by_its_key() {
        let (_folder, db) = database();
        for (query, sealed) in [(listed_query(), true), (LISTED_IN.to_owned(), false)] {
            let mut plan = db
                .connection
                .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
                .unwrap();
            let values = &["x", "[]"][..plan.parameter_count()];
            let steps = plan.query_map(rusqlite::params_from_iter(values), |row| {
                row.get::<_, String>(3)
            });
            let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
            let plan = steps.join("\n");
            assert!(
                plan.contains("PRIMARY KEY (list_number=? AND hash=?)"),
                "{plan}"
            );
            assert!(
                !sealed || plan.contains("USING COVERING INDEX evidence_object_hash"),
                "{plan}"
            );
            assert!(!plan.contains("TEMP B-TREE FOR ORDER"), "{plan}");
        }
    }

    /// `cargo test --release -p storage-sqlite -- --ignored --nocapture measure_hash_lists`. `FORENSIGHT_HASHES` e
    /// `FORENSIGHT_FILES` dizem quantos.
    #[test]
    #[ignore = "mede"]
    fn measure_hash_lists() {
        let many = |name: &str, usual: usize| {
            std::env::var(name).map_or(usual, |many| many.parse().unwrap())
        };
        let (hashes, files) = (
            many("FORENSIGHT_HASHES", 1_000_000),
            many("FORENSIGHT_FILES", 100_000),
        );
        let (folder, mut db) = database();
        let path = folder.path().join("cases").join(CASE).join("case.db");
        sealed(&db, &[&[]]);
        // Um em cada dez ficheiros está na lista.
        db.connection
            .execute_batch(&format!(
                "BEGIN;
                 CREATE TEMP TABLE made AS
                   WITH RECURSIVE up (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM up WHERE n < {files})
                   SELECT n, lower(hex(randomblob(18))) AS id, lower(hex(randomblob(32))) AS hash FROM up;
                 INSERT INTO plan_item SELECT 'i' || id, (SELECT id FROM plan LIMIT 1), n + 10,
                   json_object('path', '/' || n, 'sizeBytes', 9), 'ACQUIRED', NULL FROM made;
                 INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm, hash_value,
                   hash_origin, size_bytes, key_version, state, acquired_at)
                   SELECT id, 's0', 'i' || id, '/' || n, 'SHA-256', hash, 'HOST_ONLY', 9, 1, 'SEALED', 't' FROM made;
                 COMMIT;"
            ))
            .unwrap();
        let mut query = db
            .connection
            .prepare("SELECT unhex(hash) FROM made WHERE n % 10 = 0")
            .unwrap();
        let mut all: BTreeSet<[u8; 32]> = query
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        drop(query);
        let known = all.len() as u64;
        let mut more = db.connection.prepare("SELECT randomblob(32)").unwrap();
        while all.len() < hashes {
            all.insert(more.query_row([], |row| row.get(0)).unwrap());
        }
        drop(more);
        let all: Vec<_> = all.into_iter().collect();
        db.connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        let before = std::fs::metadata(&path).unwrap().len();
        let timed = Instant::now();
        db.add_hash_list(&list("x", &all), &event("2")).unwrap();
        println!("guardar {hashes} hashes: {:?}", timed.elapsed());
        let wal = std::fs::metadata(path.with_extension("db-wal")).unwrap();
        db.connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        let after = std::fs::metadata(&path).unwrap().len();
        println!(
            "disco: {} MiB, com um WAL de {} MiB",
            (after - before) >> 20,
            wal.len() >> 20
        );
        // Volta a abrir, para não medir a memória do SQLite.
        drop(db);
        let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
        let lists = ["x".to_owned()];
        for (name, listed) in [("sem filtro", None), ("numa lista", Some(&lists[..]))] {
            let filter = FileFilter {
                listed,
                ..FileFilter::default()
            };
            for (which, limit) in [("primeira", 50), ("outra vez", 50), ("mil", 1_000)] {
                let timed = Instant::now();
                let page = db.files(&filter, 0, limit).unwrap();
                println!(
                    "{name}, {which}: {:?}, {} ao todo",
                    timed.elapsed(),
                    page.total
                );
                assert_eq!(
                    page.total,
                    if listed.is_some() {
                        known
                    } else {
                        files as u64
                    }
                );
            }
        }
    }
}
