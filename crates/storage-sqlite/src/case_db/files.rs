//! O que cada ficheiro é, pelos bytes, e os que falta identificar.

use std::collections::HashMap;

use rusqlite::{OptionalExtension as _, params};

use super::{
    CaseDb,
    analyses::{AnalysisSource, BesideRecord, SourceObject, VISIBLE},
    artifacts::last_part,
    backups::{ORIGINAL, ObjectCipher, backup_folder, best_entry},
};
use crate::connection::StorageError;

/// O que um objeto ocupa no pedido ao broker, sem contar com as chaves.
const ENTRY: usize = 160;
const LIST: &str = "Manifest.db";

/// O que se percebeu de um ficheiro. Só textos do programa: nada que o parser escreva chega aqui.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileData {
    /// `READ`, `PARTIAL` ou `UNREADABLE`.
    pub state: &'static str,
    /// `None` se não se leu.
    pub format: Option<&'static str>,
    /// `ENCRYPTED`, `POSSIBLE` ou `NOT_SEEN`.
    pub encryption: &'static str,
    pub proof: Option<&'static str>,
    /// Milésimos de bit por byte.
    pub entropy: Option<u16>,
    pub name_match: &'static str,
}

/// Quantos ficheiros são iguais nisto tudo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileGroup {
    pub format: String,
    pub name_match: String,
    pub encryption: String,
    pub partial: bool,
    pub count: u64,
}

/// O que se sabe dos ficheiros selados de uma importação.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileTotals {
    /// Os que se leram.
    pub groups: Vec<FileGroup>,
    /// Os que se podem identificar agora, com os `unreadable`.
    pub pending: u64,
    /// Já se tentaram, e não se conseguiram ler.
    pub unreadable: u64,
    pub not_opened: u64,
    pub no_key: u64,
}

/// Porque não se envia um ficheiro ao parser: o que lá está podem ser bytes cifrados.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// O backup de iPhone a que pertence ainda não se abriu, ou não se pode abrir por lhe faltar uma parte.
    NotOpened,
    /// Já se abriu, está cifrado, e não há chave para este ficheiro.
    NoKey,
}

/// Uma pasta com um `Manifest.db` ou um `Manifest.plist`, que é a de um backup de iPhone.
#[derive(Default)]
pub(super) struct Folder {
    /// Tem o `Manifest.plist`, ou ficheiros com nome de hash. Um `Manifest.db` sem nada disto é um ficheiro como os
    /// outros.
    backup: bool,
    /// `None` se ainda não se abriu.
    encrypted: Option<bool>,
}

pub(super) type Folders = HashMap<String, Folder>;

/// A ordem por que se procuram os ficheiros por identificar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    /// Pelo identificador, como estão os identificados: salta estes sem os ler.
    ById,
    /// Pela importação, como estão no disco. Melhor, se quase nenhum está identificado.
    BySession,
}

/// Os objetos `e` pela ordem em que entraram, que é a do disco. Pelo índice dos selados iam pela ordem do caminho: num
/// backup, em que é um hash, cada linha ficava noutro sítio.
pub(super) const IN_ORDER: &str = "evidence_object AS e INDEXED BY evidence_object_session";

/// Os ficheiros selados de uma importação que ainda não se identificaram.
fn unidentified(select: &str, scan: Scan, join: &str, rest: &str) -> String {
    // O `CROSS JOIN` fixa a ordem, e o `+` não deixa partir da importação.
    let (from, id, session) = match scan {
        Scan::ById => (
            "evidence_object AS own CROSS JOIN evidence_object AS e ON e.id = own.id",
            "own.id",
            "+e.session_id",
        ),
        Scan::BySession => (IN_ORDER, "e.id", "e.session_id"),
    };
    format!(
        "SELECT {select}
         FROM {from} {join}
         WHERE {session} = ?1 AND e.state = 'SEALED'
           AND EXISTS (SELECT 1 FROM ingest_session AS s WHERE s.id = ?1 AND s.voided_at IS NULL)
           AND NOT EXISTS (SELECT 1 FROM file_identity AS i
                           WHERE i.object_id = {id} AND i.state <> 'UNREADABLE')
           {rest}"
    )
}

fn source_query() -> String {
    unidentified(
        "e.id, e.source_path, e.size_bytes, e.hash_value, f.domain || '/' || f.path, f.lost, b.keys,
         hex(f.file_key)",
        Scan::ById,
        &format!(
            "LEFT JOIN backup_file AS f ON f.id = ({})
             LEFT JOIN backup AS b ON b.job_number = f.job_number",
            best_entry("f.id", "own.id")
        ),
        "AND own.id > ?2 ORDER BY own.id",
    )
}

/// Os que não estão na lista de nenhum backup aberto.
fn unlisted_query(scan: Scan) -> String {
    let id = if scan == Scan::ById { "own.id" } else { "e.id" };
    unidentified(
        "e.source_path, e.size_bytes",
        scan,
        "",
        &format!("AND NOT EXISTS (SELECT 1 FROM backup_file AS f WHERE f.object_id = {id})"),
    )
}

/// Se o ficheiro `id` está na lista de um backup cifrado e não tem chave. São poucos: procuram-se numa só passagem pela
/// lista, pela ordem do disco (o `+`), porque ir buscar a linha de cada ficheiro demora dez vezes mais. Um ficheiro
/// vazio também não tem chave, e não precisa dela.
pub(super) fn keyless(id: &str, size: &str) -> String {
    format!(
        "{size} > 0
         AND {id} IN (SELECT f.object_id FROM backup_file AS f
                      WHERE f.file_key IS NULL AND +f.object_id IS NOT NULL
                        AND +f.job_number IN (SELECT job_number FROM backup WHERE keys IS NOT NULL))
         AND ({})",
        best_entry("b.keys IS NOT NULL AND f.file_key IS NULL", id)
    )
}

fn keyless_query() -> String {
    unidentified(
        "COUNT(*)",
        Scan::ById,
        "",
        &format!("AND {}", keyless("own.id", "e.size_bytes")),
    )
}

/// O `+` faz com que se parta das análises, que são poucas, e não dos ficheiros.
pub(super) fn jobs() -> String {
    format!("SELECT j.number {VISIBLE} WHERE i.role = 'FILE' AND +e.session_id = ?1")
}

fn groups_query() -> String {
    // Também por trabalho: é a ordem do índice, e não se junta nada numa tabela à parte.
    format!(
        "SELECT format, name_match, encryption, state = 'PARTIAL', COUNT(*) FROM file_identity
         WHERE job_number IN ({}) AND format IS NOT NULL
         GROUP BY job_number, format, name_match, encryption, state",
        jobs()
    )
}

fn unreadable_query() -> String {
    format!(
        "SELECT COUNT(DISTINCT object_id) FROM file_identity AS bad
         WHERE job_number IN ({}) AND format IS NULL
           AND NOT EXISTS (SELECT 1 FROM file_identity AS i
                           WHERE i.object_id = bad.object_id AND i.state <> 'UNREADABLE')",
        jobs()
    )
}

/// Os ficheiros com nome de hash, e mais alguns. O intervalo faz com que se veja o tamanho do nome só no índice.
fn hashed_query() -> String {
    let name = last_part("source_path");
    format!(
        "SELECT source_path FROM evidence_object
         WHERE {name} >= '0' AND {name} < 'g' AND length({name}) = 40 AND +session_id = ?1 AND state = 'SEALED'"
    )
}

/// `entry` diz se o ficheiro está na lista de um backup aberto, e se lhe falta a chave.
pub(super) fn held(folders: &Folders, path: &str, size: u64, entry: Option<bool>) -> Option<Held> {
    let folder = match entry {
        // Um ficheiro vazio não tem chave, nem precisa dela.
        Some(keyless) => return (keyless && size > 0).then_some(Held::NoKey),
        None => match path.strip_suffix(LIST) {
            Some(folder) => folders.get(folder.trim_end_matches(['/', '\\'])),
            None => folders.get(backup_folder(path)?),
        },
    };
    match folder?.encrypted {
        None => Some(Held::NotOpened),
        Some(encrypted) => (encrypted && size > 0).then_some(Held::NoKey),
    }
}

impl CaseDb {
    /// As pastas de backups de iPhone de uma importação. Quase todas as importações não têm nenhuma.
    pub(super) fn backup_folders(&self, session_id: &str) -> Result<Folders, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT e.source_path,
                    (SELECT MAX(b.keys IS NOT NULL) FROM job_input AS i JOIN backup AS b ON b.job_number = i.job_number
                     WHERE i.object_id = e.id AND i.role = 'DATABASE')
             FROM evidence_object AS e
             WHERE {} IN ('{LIST}', 'Manifest.plist') AND +e.session_id = ?1 AND e.state = 'SEALED'",
            last_part("e.source_path")
        ))?;
        let mut found = found.query([session_id])?;
        let mut folders = Folders::new();
        while let Some(row) = found.next()? {
            let path: String = row.get(0)?;
            let Some((folder, name)) = path.rsplit_once(['/', '\\']) else {
                continue;
            };
            let folder = folders.entry(folder.to_owned()).or_default();
            if name == LIST {
                folder.encrypted = folder.encrypted.max(row.get(1)?);
            } else {
                folder.backup = true;
            }
        }
        let mut lone = folders.values().filter(|folder| !folder.backup).count();
        if lone > 0 {
            // Uma só passagem por todas as pastas, até não faltar nenhuma.
            let mut hashed = self.connection.prepare(&hashed_query())?;
            let mut hashed = hashed.query([session_id])?;
            while lone > 0
                && let Some(row) = hashed.next()?
            {
                let path = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                let folder = backup_folder(path).and_then(|folder| folders.get_mut(folder));
                if let Some(folder) = folder.filter(|folder| !folder.backup) {
                    folder.backup = true;
                    lone -= 1;
                }
            }
            folders.retain(|_, folder| folder.backup);
        }
        Ok(folders)
    }

    /// Os próximos ficheiros por identificar de uma importação, pelo identificador: os que vêm depois de
    /// `after`, até `most` ficheiros e até `bytes` de um pedido ao broker. `None` se não há mais nenhum.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn file_source(
        &self,
        session_id: &str,
        after: Option<&str>,
        most: usize,
        bytes: usize,
    ) -> Result<Option<AnalysisSource>, StorageError> {
        self.many_files(&source_query(), session_id, after, most, bytes)
    }

    /// O que [`Self::file_source`] faz, com os ficheiros que `query` escolher: com as colunas de
    /// [`source_query`], e pelo identificador.
    pub(super) fn many_files(
        &self,
        query: &str,
        session_id: &str,
        after: Option<&str>,
        most: usize,
        bytes: usize,
    ) -> Result<Option<AnalysisSource>, StorageError> {
        let folders = self.backup_folders(session_id)?;
        let mut found = self.connection.prepare(query)?;
        let mut found = found.query(params![session_id, after.unwrap_or_default()])?;
        let mut first: Option<AnalysisSource> = None;
        let mut size = 0_usize;
        let mut last_keys = None;
        while let Some(row) = found.next()? {
            let (path, size_bytes): (String, u64) = (row.get(1)?, row.get(2)?);
            let original: Option<String> = row.get(4)?;
            let cipher = match row.get(6)? {
                Some(keys) => Some(ObjectCipher {
                    keys,
                    file_key: row.get(7)?,
                }),
                None => None,
            };
            let keyless = cipher.as_ref().is_some_and(|own| own.file_key.is_empty());
            let entry = original.is_some().then_some(keyless);
            if held(&folders, &path, size_bytes, entry).is_some() {
                continue;
            }
            // De um ficheiro vazio não há nada para decifrar.
            let cipher = cipher.filter(|_| size_bytes > 0);
            size += ENTRY;
            if let Some(cipher) = &cipher {
                size += cipher.file_key.len();
                // Só se enviam quando mudam.
                if last_keys.as_ref() != Some(&cipher.keys) {
                    size += cipher.keys.len();
                    last_keys = Some(cipher.keys.clone());
                }
            }
            let object = SourceObject {
                object_id: row.get(0)?,
                sha256: row.get(3)?,
                size_bytes,
                cipher,
            };
            match &mut first {
                None => {
                    first = Some(AnalysisSource {
                        path,
                        object,
                        more: Vec::new(),
                        wal: BesideRecord::None,
                        journal: BesideRecord::None,
                        original,
                        original_recovered: row.get::<_, Option<bool>>(5)? == Some(true),
                        manifest: None,
                        format: None,
                    });
                }
                Some(_) if size > bytes => break,
                Some(first) => first.more.push(object),
            }
            // Antes de procurar o seguinte: pode já não haver mais nenhum, e só no fim se saberia.
            if first
                .as_ref()
                .is_some_and(|first| first.more.len() + 1 >= most)
            {
                break;
            }
        }
        Ok(first)
    }

    /// O nome de cada ficheiro que uma análise recebeu, pela ordem em que os recebeu.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn file_names(&self, id: &str) -> Result<Vec<String>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT COALESCE({ORIGINAL}, e.source_path)
             FROM processing_job AS j JOIN job_input AS i ON i.job_number = j.number AND i.role = 'FILE'
             JOIN evidence_object AS e ON e.id = i.object_id
             WHERE j.id = ?1 ORDER BY i.position"
        ))?;
        let found = found.query_map([id], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Escreve o que se percebeu de cada ficheiro, com o lugar dele na análise.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr, ou se não recebeu esse ficheiro; ou
    /// se a escrita falhar.
    pub fn add_files(&mut self, id: &str, files: &[(u32, FileData)]) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, proof,
                   entropy, name_match, again)
                 SELECT i.job_number, i.object_id, i.position, ?3, ?4, ?5, ?6, ?7, ?8,
                   ?4 IS NOT NULL AND EXISTS (SELECT 1 FROM file_identity AS old
                     WHERE old.object_id = i.object_id AND old.state <> 'UNREADABLE')
                 FROM processing_job AS j JOIN job_input AS i ON i.job_number = j.number
                 WHERE j.id = ?1 AND j.status = 'RUNNING' AND i.role = 'FILE' AND i.position = ?2",
            )?;
            for (position, file) in files {
                super::imports::one(insert.execute(params![
                    id,
                    position,
                    file.state,
                    file.format,
                    file.encryption,
                    file.proof,
                    file.entropy,
                    file.name_match,
                ])?)?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// Até onde uma análise identificou sem falhar nenhum: quantos, e o último. `None` se nem o primeiro.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn files_done(&self, id: &str) -> Result<Option<(usize, String)>, StorageError> {
        self.done(id, "file_identity")
    }

    /// O mesmo para a tabela em que uma análise de muitos ficheiros pôs uma linha por cada um.
    pub(super) fn done(
        &self,
        id: &str,
        table: &'static str,
    ) -> Result<Option<(usize, String)>, StorageError> {
        let query = format!(
            "WITH job AS (SELECT number FROM processing_job WHERE id = ?1),
             input AS (SELECT position, object_id FROM job_input
                       WHERE job_number = (SELECT number FROM job) AND role = 'FILE'),
             missing AS (SELECT MIN(position) AS position FROM input
                         WHERE position NOT IN (SELECT position FROM {table}
                                                WHERE job_number = (SELECT number FROM job)))
             SELECT position + 1, object_id FROM input
             WHERE position < COALESCE((SELECT position FROM missing), position + 1)
             ORDER BY position DESC LIMIT 1"
        );
        let found = self
            .connection
            .query_row(&query, [id], |row| Ok((row.get(0)?, row.get(1)?)));
        Ok(found.optional()?)
    }

    /// O que se sabe dos ficheiros de uma importação, e quantos falta identificar.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn file_totals(&self, session_id: &str) -> Result<FileTotals, StorageError> {
        let sealed = self.connection.query_row(
            "SELECT COUNT(*) FROM evidence_object AS e JOIN ingest_session AS s ON s.id = e.session_id
             WHERE e.session_id = ?1 AND e.state = 'SEALED' AND s.voided_at IS NULL",
            [session_id],
            |row| row.get(0),
        )?;
        self.totals(session_id, sealed)
    }

    /// Como [`Self::file_totals`], quando já se sabe quantos ficheiros estão selados. Não serve para uma
    /// importação anulada.
    pub(super) fn totals(&self, session_id: &str, sealed: u64) -> Result<FileTotals, StorageError> {
        let mut found = self.connection.prepare(&groups_query())?;
        let found = found.query_map([session_id], |row| {
            Ok(FileGroup {
                format: row.get(0)?,
                name_match: row.get(1)?,
                encryption: row.get(2)?,
                partial: row.get(3)?,
                count: row.get(4)?,
            })
        })?;
        let mut totals = FileTotals {
            groups: found.collect::<Result<_, _>>()?,
            ..FileTotals::default()
        };
        // Um ficheiro identificado não volta a enviar-se: cada um conta uma vez.
        let identified = totals.groups.iter().map(|group| group.count).sum();
        totals.pending = sealed.saturating_sub(identified);
        if totals.pending == 0 {
            return Ok(totals);
        }
        let folders = self.backup_folders(session_id)?;
        if !folders.is_empty() {
            let opened = folders.values().any(|folder| folder.encrypted.is_some());
            // Só se lê a linha dos que faltam na lista, ou por identificar: num backup aberto, ou quase todo
            // identificado, são poucos.
            let scan = if opened || totals.pending < sealed / 4 {
                Scan::ById
            } else {
                Scan::BySession
            };
            let mut found = self.connection.prepare(&unlisted_query(scan))?;
            let mut found = found.query([session_id])?;
            while let Some(row) = found.next()? {
                let path = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                match held(&folders, path, row.get(1)?, None) {
                    None => {}
                    Some(Held::NotOpened) => totals.not_opened += 1,
                    Some(Held::NoKey) => totals.no_key += 1,
                }
            }
            if folders
                .values()
                .any(|folder| folder.encrypted == Some(true))
            {
                let keyless: u64 =
                    self.connection
                        .query_row(&keyless_query(), [session_id], |row| row.get(0))?;
                totals.no_key += keyless;
            }
        }
        totals.pending = totals
            .pending
            .saturating_sub(totals.not_opened + totals.no_key);
        totals.unreadable =
            self.connection
                .query_row(&unreadable_query(), [session_id], |row| row.get(0))?;
        Ok(totals)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::time::Instant;

    use rusqlite::Connection;

    use super::{
        super::{
            AnalysisChange, AnalysisEnd, ArtifactNote, Batch, ImportChange, InputRole, MIGRATIONS,
            NewAnalysis, NewBackupFile, Untried,
            analyses::tests::{batch, end},
            tests::{database, event},
        },
        *,
    };

    pub(in super::super) const KNOWN: FileData = FileData {
        state: "READ",
        format: Some("JPEG"),
        encryption: "NOT_SEEN",
        proof: None,
        entropy: None,
        name_match: "MATCH",
    };
    pub(in super::super) const UNREADABLE: FileData = FileData {
        state: "UNREADABLE",
        format: None,
        name_match: "UNKNOWN",
        ..KNOWN
    };
    pub(in super::super) const STOPPED: AnalysisEnd<'_> =
        AnalysisEnd::Incomplete { reason: "TIME" };

    /// Uma importação de cada lista, `s0`, `s1`…, com um objeto selado, chamado como o caminho, por cada um.
    pub(in super::super) fn sealed(db: &CaseDb, imports: &[&[(&str, u64)]]) {
        for (number, files) in imports.iter().enumerate() {
            db.connection
                .execute_batch(&format!(
                    "INSERT INTO ingest_session (id, source_type, source_description, operator_id, operator_name,
                       status, created_at) VALUES ('s{number}', 'IMPORT', 'x', 'ana', 'Ana', 'COMPLETED', 't{number}');
                     INSERT INTO plan VALUES ('p{number}', 's{number}', '{{}}', 'h{number}', 'x', '1');
                     INSERT INTO plan_clearance VALUES ('c{number}', 'h{number}', 'CONFIRMED', 'ana', 't', 't', 'g{number}', NULL);"
                ))
                .unwrap();
            for (position, (path, size)) in files.iter().enumerate() {
                let item = format!("{number}-{position}");
                let descriptor = serde_json::json!({ "path": path }).to_string();
                db.connection
                    .execute(
                        "INSERT INTO plan_item VALUES (?1, ?2, ?3, ?4, 'ACQUIRED', NULL)",
                        params![item, format!("p{number}"), position, descriptor],
                    )
                    .unwrap();
                db.connection
                    .execute(
                        "INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm,
                           hash_value, hash_origin, size_bytes, key_version, state, acquired_at)
                         VALUES (?2, ?3, ?1, ?2, 'SHA-256', 'x', 'HOST_ONLY', ?4, 1, 'SEALED', 't')",
                        params![item, path, format!("s{number}"), size],
                    )
                    .unwrap();
            }
        }
    }

    pub(in super::super) fn start(
        db: &mut CaseDb,
        id: &str,
        source: &AnalysisSource,
        role: InputRole,
    ) {
        let analysis = NewAnalysis {
            id,
            parser_name: "x",
            parser_version: "1",
            module_hash: "x",
            role,
            source,
        };
        db.change_analysis(&AnalysisChange::Started(analysis), &event(id))
            .unwrap();
    }

    pub(in super::super) fn stop(db: &mut CaseDb, id: &str, stop: AnalysisEnd<'_>) {
        let rest = Batch::default();
        db.change_analysis(&end(id, &rest, stop), &event(&format!("{id} fim")))
            .unwrap();
    }

    fn next(db: &CaseDb, after: Option<&str>, most: usize) -> Vec<String> {
        let found = db.file_source("s0", after, most, 100_000).unwrap();
        found.map_or(Vec::new(), |source| {
            let all = std::iter::once(source.object).chain(source.more);
            all.map(|object| object.object_id).collect()
        })
    }

    /// Identifica o que há, com estes resultados pela ordem.
    pub(in super::super) fn identify(db: &mut CaseDb, id: &str, found: &[FileData]) {
        let source = db.file_source("s0", None, 100, 100_000).unwrap().unwrap();
        start(db, id, &source, InputRole::File);
        let found: Vec<_> = (0..).zip(found.iter().copied()).collect();
        db.add_files(id, &found).unwrap();
    }

    #[test]
    fn files_come_in_order_and_only_until_they_are_identified() {
        let (_folder, mut db) = database();
        sealed(
            &db,
            &[&[("c", 5), ("a", 5), ("d", 0), ("b", 5)], &[("aa", 5)]],
        );
        let pending = |db: &CaseDb| db.file_totals("s0").unwrap().pending;
        assert_eq!(
            (next(&db, None, 9), pending(&db)),
            (
                vec!["a", "b", "c", "d"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                4
            )
        );
        assert_eq!(next(&db, None, 2), ["a", "b"]);
        assert_eq!(next(&db, Some("b"), 1), ["c"]);
        assert!(next(&db, Some("d"), 9).is_empty());
        // Também pelo que cabe no pedido.
        let small = db.file_source("s0", None, 9, 2 * ENTRY).unwrap().unwrap();
        assert_eq!(small.more.len(), 1);

        identify(&mut db, "j1", &[KNOWN, UNREADABLE]);
        assert_eq!(db.files_done("j1"), Ok(Some((2, "b".to_owned()))));
        stop(&mut db, "j1", STOPPED);
        // O que não se leu volta a pedir-se.
        assert_eq!(next(&db, None, 9), ["b", "c", "d"]);
        let totals = db.file_totals("s0").unwrap();
        assert_eq!((totals.pending, totals.unreadable), (3, 1));
        assert_eq!(totals.groups.len(), 1);
        assert_eq!(
            (&*totals.groups[0].format, totals.groups[0].count),
            ("JPEG", 1)
        );
        let job = db.analyses(None).unwrap().remove(0);
        assert_eq!((job.files, job.images, &*job.object_id), (4, 0, "a"));

        // Falhou outra vez, e conta uma vez só. Depois leu-se.
        identify(&mut db, "j2", &[UNREADABLE]);
        stop(&mut db, "j2", STOPPED);
        assert_eq!(db.file_totals("s0").unwrap().unreadable, 1);
        identify(&mut db, "j3", &[KNOWN, KNOWN, KNOWN]);
        stop(&mut db, "j3", STOPPED);
        let totals = db.file_totals("s0").unwrap();
        assert_eq!((totals.pending, totals.unreadable), (0, 0));
        assert_eq!(db.file_totals("s1").unwrap().pending, 1);

        let voided = ImportChange::Voided {
            session_id: "s0",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert_eq!(db.file_totals("s0"), Ok(FileTotals::default()));
        assert!(next(&db, None, 9).is_empty());
        let imports = db.imports(9).unwrap();
        let of = |id: &str| imports.iter().find(|one| one.session_id == id).unwrap();
        assert_eq!(
            (of("s0").files.is_none(), of("s1").files.is_none()),
            (true, false)
        );
    }

    #[test]
    fn a_batch_says_how_far_it_went_without_a_gap() {
        for (positions, done) in [
            (&[][..], None),
            (&[0], Some((1, "a"))),
            (&[0, 1, 2], Some((3, "c"))),
            (&[1, 2], None),
            (&[0, 2], Some((1, "a"))),
        ] {
            let (_folder, mut db) = database();
            sealed(&db, &[&[("a", 5), ("b", 5), ("c", 5)]]);
            identify(&mut db, "j", &[]);
            let found: Vec<_> = positions.iter().map(|&at| (at, KNOWN)).collect();
            db.add_files("j", &found).unwrap();
            let done = done.map(|(count, last)| (count, last.to_owned()));
            assert_eq!(db.files_done("j"), Ok(done), "{positions:?}");
            // Nem o que não se enviou, nem depois de acabar.
            assert_eq!(
                db.add_files("j", &[(3, KNOWN)]),
                Err(StorageError::Conflict)
            );
            stop(&mut db, "j", STOPPED);
            assert_eq!(
                db.add_files("j", &[(0, KNOWN)]),
                Err(StorageError::Conflict)
            );
        }
    }

    /// Identificar as respostas de um telefone não é ler as mensagens que elas têm.
    #[test]
    fn an_identified_answer_still_waits_to_be_read() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("content://sms", 5)]]);
        identify(&mut db, "j1", &[KNOWN]);
        let completed = AnalysisEnd::Completed {
            rows: 1,
            warnings: 0,
            output_hash: "x",
        };
        stop(&mut db, "j1", completed);
        assert_eq!(db.unread_answers(Some("s0")).unwrap(), ["content://sms"]);
        let source = db.analysis_source("content://sms").unwrap().unwrap();
        start(&mut db, "j2", &source, InputRole::Database);
        stop(&mut db, "j2", completed);
        assert!(db.unread_answers(None).unwrap().is_empty());
    }

    /// Bytes cifrados nunca chegam ao parser como se fossem o ficheiro.
    #[test]
    fn the_files_of_a_backup_wait_for_it_to_be_opened() {
        let hashed = |start: &str| format!("/b/{start}/{}", start.repeat(20));
        let [good, keyless, unlisted, empty] = ["aa", "bb", "cc", "dd"].map(hashed);
        let files: &[(&str, u64)] = &[
            (&good, 5),
            (&keyless, 5),
            (&unlisted, 5),
            (&empty, 0),
            ("/b/Manifest.db", 5),
            ("/b/Manifest.plist", 5),
            ("/b/Info.plist", 5),
            // Fora da pasta do backup, ou sem o outro ao lado.
            ("/c/Manifest.db", 5),
            ("/x.jpg", 5),
        ];
        let others = ["/b/Info.plist", "/b/Manifest.plist"];
        let plain = ["/c/Manifest.db", "/x.jpg"];
        let entry = |object: &str, file_key: Option<Vec<u8>>| NewBackupFile {
            row_id: 1,
            lost: false,
            domain: "HomeDomain".to_owned(),
            path: format!("Media/{}.JPG", &object[3..5]),
            folded: String::new(),
            object_id: Some(object.to_owned()),
            size_bytes: None,
            modified_ms: None,
            file_key,
        };
        for (keys, sent, counts) in [
            (
                None,
                vec![&*good, &keyless, &unlisted, &empty, "/b/Manifest.db"],
                (9, 0, 0),
            ),
            (Some("chaves"), vec![&*good, &empty], (6, 0, 3)),
        ] {
            let (_folder, mut db) = database();
            sealed(&db, &[files]);
            let ordered = |some: &[&str]| {
                let mut all = [some, &others, &plain].concat();
                all.sort_unstable();
                all.into_iter().map(str::to_owned).collect::<Vec<_>>()
            };
            let counted = |db: &CaseDb| {
                let totals = db.file_totals("s0").unwrap();
                (totals.pending, totals.not_opened, totals.no_key)
            };
            assert_eq!(next(&db, None, 99), ordered(&[]));
            assert_eq!(counted(&db), (4, 5, 0));

            let source = db.analysis_source("/b/Manifest.db").unwrap().unwrap();
            start(&mut db, "j1", &source, InputRole::Database);
            db.add_parsed("j1", &batch()).unwrap();
            db.add_backup("j1", "/b/Manifest.plist", keys).unwrap();
            let listed = [
                entry(&good, Some(vec![0xab])),
                entry(&keyless, None),
                entry(&empty, None),
            ];
            db.add_backup_files("j1", &listed).unwrap();
            let read = ArtifactNote {
                code: "READ".to_owned(),
                subject: String::new(),
                count: 1,
            };
            db.add_artifacts("j1", &[], &[read]).unwrap();
            stop(&mut db, "j1", STOPPED);
            assert_eq!(next(&db, None, 99), ordered(&sent), "{keys:?}");
            assert_eq!(counted(&db), counts, "{keys:?}");
            // Também não se pede uma imagem de que se sabe que falta a chave: parecia que o cofre se tinha estragado.
            let images = |source: Option<AnalysisSource>| {
                let source = source.unwrap();
                let all = std::iter::once(source.object).chain(source.more);
                let mut ids: Vec<_> = all
                    .map(|one| (one.object_id, one.cipher.is_some()))
                    .collect();
                ids.sort_unstable();
                ids
            };
            let cipher = keys.is_some();
            let mut expected = vec![(good.clone(), cipher), (empty.clone(), false)];
            if keys.is_none() {
                expected.push((keyless.clone(), false));
            }
            expected.push(("/x.jpg".to_owned(), false));
            expected.sort_unstable();
            assert_eq!(images(db.image_source("s0", 100_000).unwrap()), expected);
            let source = db.likeness_source("x", None, 99, 100_000);
            assert_eq!(images(source.unwrap()), expected);
            let many = expected.len() as u64;
            assert_eq!(db.import_images("s0"), Ok((many, many)));
            let totals = db.likeness_totals("x", &keyless).unwrap();
            let (left, chosen) = match keys {
                Some(_) => (1, Untried::NoKey),
                None => (0, Untried::Pending),
            };
            assert_eq!((totals.pending, totals.keyless), (many, left));
            assert_eq!(totals.chosen, chosen);

            let source = db.file_source("s0", None, 99, 100_000).unwrap().unwrap();
            let objects: Vec<_> = std::iter::once(&source.object)
                .chain(&source.more)
                .collect();
            let of = |id: &str| objects.iter().find(|one| one.object_id == id).unwrap();
            let cipher = keys.map(|keys| ObjectCipher {
                keys: keys.to_owned(),
                file_key: "AB".to_owned(),
            });
            assert_eq!(of(&good).cipher, cipher);
            assert_eq!(of(&empty).cipher, None);
            // O nome que se compara é o do telefone.
            start(&mut db, "j2", &source, InputRole::File);
            let names = db.file_names("j2").unwrap();
            assert_eq!(names.len(), objects.len());
            let at = objects
                .iter()
                .position(|one| one.object_id == good)
                .unwrap();
            assert_eq!(names[at], "HomeDomain/Media/aa.JPG");
        }
    }

    /// Sem uma das duas listas não se pode abrir, e não se sabe se os ficheiros estão cifrados.
    #[test]
    fn the_files_of_an_incomplete_backup_are_never_sent() {
        let hashed = |start: &str| format!("/b/{start}/{}", start.repeat(20));
        let [one, two] = ["aa", "bb"].map(hashed);
        for (list, sent) in [
            // A própria lista do outro lado lê-se: nunca está cifrada.
            ("/b/Manifest.plist", vec!["/b/Manifest.plist", "/x.jpg"]),
            ("/b/Manifest.db", vec!["/x.jpg"]),
        ] {
            // O da raiz e o de uma pasta sem nenhum ficheiro de backup são ficheiros como os outros.
            for lone in ["/Manifest.db", "/c/Manifest.db"] {
                let (_folder, mut db) = database();
                let files = [(list, 5), (&*one, 5), (&*two, 0), ("/x.jpg", 5), (lone, 5)];
                sealed(&db, &[&files]);
                let mut sent = [&sent[..], &[lone]].concat();
                sent.sort_unstable();
                let held = (sent.len() as u64, 5 - sent.len() as u64);
                let check = |db: &CaseDb| {
                    assert_eq!(next(db, None, 99), sent, "{list} {lone}");
                    let totals = db.file_totals("s0").unwrap();
                    assert_eq!((totals.pending, totals.not_opened), held, "{list}");
                    assert_eq!(totals.no_key, 0, "{list}");
                };
                check(&db);
                // Ler o `Manifest.db` como uma base qualquer não o abre.
                let source = db.analysis_source(lone).unwrap().unwrap();
                start(&mut db, "j1", &source, InputRole::Database);
                stop(&mut db, "j1", STOPPED);
                check(&db);
            }
        }
    }

    #[test]
    fn what_was_identified_does_not_change() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("a", 5)]]);
        identify(&mut db, "j", &[KNOWN]);
        for (change, reason) in [
            ("UPDATE file_identity SET format = 'PNG'", "does not change"),
            ("DELETE FROM file_identity", "does not change"),
            ("INSERT OR REPLACE INTO file_identity SELECT * FROM file_identity", "does not change"),
            // Cifrado só com prova, e possível só no que não se conhece.
            ("INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, name_match)
                SELECT job_number, object_id, 0, 'READ', 'ZIP', 'ENCRYPTED', 'MATCH' FROM file_identity", "CHECK"),
            ("INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, name_match)
                SELECT job_number, object_id, 0, 'READ', 'ZIP', 'POSSIBLE', 'MATCH' FROM file_identity", "CHECK"),
            ("INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, name_match)
                SELECT job_number, object_id, 0, 'UNREADABLE', 'ZIP', 'NOT_SEEN', 'MATCH' FROM file_identity", "CHECK"),
        ] {
            let refused = db.connection.execute_batch(change).unwrap_err();
            assert!(refused.to_string().contains(reason), "{change}: {refused}");
        }
        stop(&mut db, "j", STOPPED);
        let more = "INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, name_match)
                    SELECT job_number, object_id, 0, 'READ', 'ZIP', 'NOT_SEEN', 'MATCH' FROM file_identity";
        assert!(db.connection.execute_batch(more).is_err());
    }

    /// As análises de antes guardam as suas fontes, também as de muitas imagens, e as regras voltam.
    #[test]
    fn earlier_analyses_keep_their_sources() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        let (before, after) = MIGRATIONS.split_at(17);
        for migration in before {
            db.execute_batch(migration).unwrap();
        }
        db.execute_batch(
            "DROP TRIGGER job_input_once;
             INSERT INTO job_input (job_number, role, position, object_id)
               VALUES (1, 'DATABASE', 0, 'a'), (1, 'WAL', 0, 'b'), (2, 'IMAGE', 0, 'c'), (2, 'IMAGE', 1, 'd');",
        )
        .unwrap();
        for migration in after {
            db.execute_batch(migration).unwrap();
        }
        let mut found = db
            .prepare("SELECT job_number || role || position || object_id FROM job_input ORDER BY 1")
            .unwrap();
        let found = found.query_map([], |row| row.get(0)).unwrap();
        let found: Vec<String> = found.map(Result::unwrap).collect();
        assert_eq!(found, ["1DATABASE0a", "1WAL0b", "2IMAGE0c", "2IMAGE1d"]);
        for change in [
            "UPDATE job_input SET object_id = 'c'",
            "DELETE FROM job_input",
            "INSERT INTO job_input VALUES (3, 'FILE', 0, 'a')",
        ] {
            let refused = db.execute_batch(change).unwrap_err();
            assert!(refused.to_string().contains("does not change"), "{change}");
        }
    }

    pub(in super::super) fn plan(db: &CaseDb, query: &str, values: &[&str]) -> String {
        let mut plan = db
            .connection
            .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
            .unwrap();
        let steps = plan.query_map(rusqlite::params_from_iter(values), |row| {
            row.get::<_, String>(3)
        });
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        steps.join("\n")
    }

    /// Com centenas de milhares de ficheiros, cada lote lê só a sua parte, e os totais só o índice.
    #[test]
    fn files_go_through_the_indexes() {
        let (_folder, db) = database();
        let source = plan(&db, &source_query(), &["s0", ""]);
        assert!(
            source.contains(
                "SEARCH own USING COVERING INDEX sqlite_autoindex_evidence_object_1 (id>?)"
            ),
            "{source}"
        );
        assert!(
            source.contains("i USING COVERING INDEX file_identity_object (object_id=?)"),
            "{source}"
        );
        let held = plan(&db, &unlisted_query(Scan::ById), &["s0"]);
        assert!(held.starts_with("SCAN own USING COVERING INDEX"), "{held}");
        for query in [&source, &held] {
            // O identificado salta-se antes de o ler.
            let place = |step: &str| query.find(step).unwrap();
            assert!(place("SEARCH i ") < place("SEARCH e "), "{query}");
        }
        // A lista de um backup lê-se de seguida, e não ficheiro a ficheiro.
        let keyless = plan(&db, &keyless_query(), &["s0"]);
        assert!(
            keyless.starts_with("SEARCH own ") && keyless.contains("SCAN f\n"),
            "{keyless}"
        );
        let hashed = plan(&db, &hashed_query(), &["s0"]);
        assert!(
            hashed.contains("evidence_object_name (<expr>>? AND <expr><?)"),
            "{hashed}"
        );
        let groups = plan(&db, &groups_query(), &["s0"]);
        assert!(
            groups.contains(
                "file_identity USING COVERING INDEX file_identity_job (job_number=? AND format>?)"
            ),
            "{groups}"
        );
        let unreadable = plan(&db, &unreadable_query(), &["s0"]);
        // Nunca pelos ficheiros todos da importação.
        for query in [&groups, &unreadable] {
            assert!(!query.contains("evidence_object_session"), "{query}");
        }
        assert!(
            unreadable.contains("bad USING INDEX file_identity_job (job_number=? AND format=?)"),
            "{unreadable}"
        );
    }

    /// `cargo test --release -p storage-sqlite -- --ignored --nocapture measure_files`. `FORENSIGHT_FILES` diz quantos.
    #[test]
    #[ignore = "mede"]
    fn measure_files() {
        let many: u64 =
            std::env::var("FORENSIGHT_FILES").map_or(500_000, |many| many.parse().unwrap());
        for backup in [false, true] {
            let (folder, mut db) = database();
            sealed(&db, &[&[]]);
            // Identificadores ao acaso, como os do broker.
            let path = if backup {
                "'/b/' || substr(hash, 1, 2) || '/' || hash"
            } else {
                "'/storage/emulated/0/DCIM/Camera/IMG_' || n || '.jpg'"
            };
            db.connection
                .execute_batch(&format!(
                    "BEGIN;
                     CREATE TEMP TABLE made AS
                       WITH RECURSIVE up (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM up WHERE n < {many})
                       SELECT n, lower(hex(randomblob(18))) AS id, lower(hex(randomblob(20))) AS hash FROM up;
                     INSERT INTO plan_item SELECT 'i' || id, 'p0', n, json_object('path', {path}, 'sizeBytes', 9),
                       'ACQUIRED', NULL FROM made ORDER BY n;
                     INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm,
                       hash_value, hash_origin, size_bytes, key_version, state, acquired_at)
                       SELECT id, 's0', 'i' || id, {path}, 'SHA-256', 'sha256:' || hex(randomblob(32)), 'HOST_ONLY',
                         9, 1, 'SEALED', '2026-12-28T10:00:00Z' FROM made ORDER BY n;
                     COMMIT;"
                ))
                .unwrap();
            if backup {
                let lists = [("/b/Manifest.db", "l1"), ("/b/Manifest.plist", "l2")];
                for (path, id) in lists {
                    db.connection
                        .execute_batch(&format!(
                            "INSERT INTO plan_item VALUES ('{id}', 'p0', -{}, json_object('path', '{path}'), 'ACQUIRED', NULL);
                             INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm,
                               hash_value, hash_origin, size_bytes, key_version, state, acquired_at)
                             VALUES ('{id}', 's0', '{id}', '{path}', 'SHA-256', 'x', 'HOST_ONLY', 9, 1, 'SEALED', 't')",
                            &id[1..]
                        ))
                        .unwrap();
                }
                let timed = Instant::now();
                let totals = db.file_totals("s0").unwrap();
                println!(
                    "backup por abrir: file_totals {:?}, {} por abrir",
                    timed.elapsed(),
                    totals.not_opened
                );
                let timed = Instant::now();
                assert_eq!(
                    db.file_source("s0", None, 9999, 800_000)
                        .unwrap()
                        .unwrap()
                        .more
                        .len(),
                    0
                );
                println!("backup por abrir: file_source {:?}", timed.elapsed());
                let source = db.analysis_source("l1").unwrap().unwrap();
                start(&mut db, "b", &source, InputRole::Database);
                db.add_parsed("b", &batch()).unwrap();
                db.add_backup("b", "l2", Some(&"k".repeat(2000))).unwrap();
                db.connection
                    .execute_batch(
                        "INSERT INTO backup_file (job_number, row_id, lost, domain, path, folded, object_id, file_key)
                         SELECT 1, 1, 0, 'CameraRollDomain', 'Media/DCIM/100APPLE/IMG_' || n || '.HEIC', '', id,
                           CASE WHEN n % 100 THEN randomblob(40) END FROM made ORDER BY hash",
                    )
                    .unwrap();
                stop(&mut db, "b", STOPPED);
            }
            // Volta a abrir, para não medir a memória do SQLite.
            let reopen = || {
                CaseDb::open(
                    folder.path(),
                    super::super::tests::CASE,
                    super::super::tests::KEY,
                )
                .unwrap()
            };
            db = reopen();
            let kind = if backup { "backup cifrado" } else { "pasta" };
            for query in [
                source_query(),
                groups_query(),
                unreadable_query(),
                unlisted_query(Scan::ById),
                unlisted_query(Scan::BySession),
                keyless_query(),
            ] {
                let values = ["s0", ""];
                let own = if query.contains("?2") {
                    &values[..]
                } else {
                    &values[..1]
                };
                println!("{}\n", plan(&db, &query, own));
            }
            let timed = Instant::now();
            let totals = db.file_totals("s0").unwrap();
            println!(
                "{kind}, por identificar: file_totals {:?}, {} por ler",
                timed.elapsed(),
                totals.pending
            );
            let (mut jobs, mut after, mut slowest) = (0, None, std::time::Duration::ZERO);
            let (mut finding, mut writing) = (slowest, slowest);
            loop {
                let timed = Instant::now();
                let source = db
                    .file_source("s0", after.as_deref(), usize::MAX, 800_000)
                    .unwrap();
                let took = timed.elapsed();
                (finding, slowest) = (finding + took, slowest.max(took));
                let Some(source) = source else { break };
                jobs += 1;
                let id = format!("j{jobs}");
                start(&mut db, &id, &source, InputRole::File);
                let timed = Instant::now();
                let names = db.file_names(&id).unwrap();
                let found: Vec<_> = (0..).zip(&names).map(|(at, _)| (at, KNOWN)).collect();
                db.add_files(&id, &found).unwrap();
                after = db.files_done(&id).unwrap().map(|(_, last)| last);
                writing += timed.elapsed();
                stop(&mut db, &id, STOPPED);
            }
            println!(
                "{kind}: {jobs} lotes; file_source {finding:?} ao todo, {slowest:?} o pior; escrever {writing:?}"
            );
            db = reopen();
            for time in ["primeira", "segunda"] {
                let timed = Instant::now();
                let totals = db.file_totals("s0").unwrap();
                println!(
                    "{kind}, identificada, {time} vez: file_totals {:?}, {} lotes, {} sem chave",
                    timed.elapsed(),
                    totals.groups.len(),
                    totals.no_key
                );
                let timed = Instant::now();
                db.import_images("s0").unwrap();
                println!("  para comparar, import_images: {:?}", timed.elapsed());
                let timed = Instant::now();
                let mut dated = 0;
                db.dated_files(None, &|_| true, &mut |_| dated += 1)
                    .unwrap();
                println!("  na pesquisa, dated_files: {:?}, {dated}", timed.elapsed());
                let timed = Instant::now();
                db.unrecognised_images(None).unwrap();
                println!("  na pesquisa, unrecognised_images: {:?}", timed.elapsed());
            }
        }
    }
}
