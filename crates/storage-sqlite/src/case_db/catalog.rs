//! O catálogo: os ficheiros selados de todo o caso, com o que se sabe de cada um e as suas cópias idênticas.
//!
//! Podem ser centenas de milhares. Cada filtro dá os lugares dos ficheiros que servem, tirados só de índices, e as
//! linhas leem-se só para a página que se mostra.

use std::collections::HashMap;

use rusqlite::{OptionalExtension as _, Params, Row, params};
use serde_json::json;

use super::{
    CaseDb, IncidentRecord,
    backups::{ORIGINAL, best_entry},
    bookmarks::{Bookmark, MARK, MARKS, file_mark},
    files::{Folders, Held, held},
    hash_lists::{LISTED_IN, ListedIn, listed_in, listed_query},
};
use crate::connection::StorageError;

/// O que se procura entre os ficheiros selados. O que fica por dizer não filtra, e o resto tem de servir tudo.
#[derive(Clone, Copy, Default)]
pub struct FileFilter<'a> {
    pub session_id: Option<&'a str>,
    /// O conteúdo é de um destes formatos.
    pub formats: Option<&'a [&'static str]>,
    /// A extensão não condiz com o conteúdo.
    pub mismatched: bool,
    /// `ENCRYPTED` ou `POSSIBLE`.
    pub encryption: Option<&'a str>,
    /// Há outro igual no caso.
    pub copied: bool,
    /// Iguais a este objeto, com ele.
    pub same_as: Option<&'a str>,
    /// Está numa destas listas de hashes, pelo identificador delas, e ela está em uso.
    pub listed: Option<&'a [String]>,
    /// Se um nome serve. É o do telefone, se se conhece.
    pub name: Option<&'a dyn Fn(&str) -> bool>,
}

/// O que se sabe de um ficheiro pelo conteúdo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    pub format: String,
    /// Reconheceu-se, mas falta uma parte.
    pub partial: bool,
    pub encryption: String,
    pub proof: Option<String>,
    pub name_match: String,
}

/// Porque a comparação com outros ficheiros não diz se há cópias deste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Incomparable {
    /// É de um backup cifrado de iPhone, em que cada ficheiro tem a sua chave: o que se selou é o ficheiro cifrado.
    EncryptedBackup,
    /// É de um backup de iPhone por abrir: não se sabe se está cifrado.
    UnopenedBackup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    /// Para pedir os seguintes: a ordem por que entraram no caso.
    pub entry: i64,
    pub session_id: String,
    pub object_id: String,
    pub path: String,
    /// O domínio e o caminho que tinha no telefone, se é de um backup já aberto.
    pub original: Option<String>,
    pub size_bytes: u64,
    pub sha256: String,
    pub acquired_at: String,
    /// O último.
    pub incident: Option<IncidentRecord>,
    /// `None` se ainda não se identificou, ou se não se conseguiu ler.
    pub identity: Option<FileIdentity>,
    /// Tentou-se identificar, e nunca se conseguiu ler.
    pub unreadable: bool,
    pub mark: Option<Bookmark>,
    /// Quantos outros são iguais, no caso todo.
    pub copies: u64,
    pub incomparable: Option<Incomparable>,
    /// As listas de hashes em uso onde está.
    pub listed: Vec<ListedIn>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilePage {
    /// Quantos servem ao todo.
    pub total: u64,
    /// Quantos ficheiros da importação, ou do caso, ainda não se identificaram: um filtro pelo conteúdo não os vê.
    pub unidentified: u64,
    /// Quantos deles não se podem comparar com os outros, nem com uma lista. Só se contam quando se procura isso.
    pub incomparable: Option<u64>,
    pub files: Vec<FileRecord>,
}

/// As importações que contam: a de `?1`, ou todas. O que vem de uma anulada não se vê.
pub(super) const SESSIONS: &str =
    "(SELECT id FROM ingest_session WHERE voided_at IS NULL AND (?1 IS NULL OR id = ?1))";

/// O que vale de um ficheiro: a última vez que se conseguiu ler. Pode identificar-se mais do que uma vez.
pub(super) fn latest_identity(object_id: &str) -> String {
    format!(
        "SELECT id FROM file_identity
         WHERE object_id = {object_id} AND state <> 'UNREADABLE' ORDER BY id DESC LIMIT 1"
    )
}

/// As colunas de [`file_identity`], com `f` como a linha que vale.
pub(super) const IDENTITY: &str =
    "f.format, f.state = 'PARTIAL', f.encryption, f.proof, f.name_match";

/// Tentou-se identificar o ficheiro `e`, e nunca se conseguiu ler. Com `f` como em [`IDENTITY`].
pub(super) const UNREADABLE: &str =
    "f.id IS NULL AND EXISTS (SELECT 1 FROM file_identity WHERE object_id = e.id)";

/// O que se sabe de um ficheiro, a partir da coluna `at`.
pub(super) fn file_identity(
    row: &Row<'_>,
    at: usize,
) -> Result<Option<FileIdentity>, rusqlite::Error> {
    let Some(format) = row.get(at)? else {
        return Ok(None);
    };
    Ok(Some(FileIdentity {
        format,
        partial: row.get(at + 1)?,
        encryption: row.get(at + 2)?,
        proof: row.get(at + 3)?,
        name_match: row.get(at + 4)?,
    }))
}

/// `i` é o que vale do seu ficheiro. Só o que se identificou outra vez se procura, e o índice desses está quase
/// sempre vazio.
pub(super) const LATEST: &str = "i.format IS NOT NULL
     AND NOT EXISTS (SELECT 1 FROM file_identity AS n
                     WHERE n.again = 1 AND n.object_id = i.object_id AND n.id > i.id)";

/// As análises que identificaram ficheiros destas importações: os de cada uma são todos da mesma. Parte-se das
/// análises (`CROSS JOIN`), que são poucas, e não dos ficheiros que elas leram.
pub(super) fn jobs() -> String {
    format!(
        "SELECT j.number FROM processing_job AS j
         CROSS JOIN job_input AS f ON f.job_number = j.number AND f.role = 'FILE' AND f.position = 0
         CROSS JOIN evidence_object AS o ON o.id = f.object_id
         WHERE o.session_id IN {SESSIONS}"
    )
}

fn all_query() -> String {
    format!(
        "SELECT rowid, source_path FROM evidence_object
         WHERE state = 'SEALED' AND session_id IN {SESSIONS}"
    )
}

pub(super) fn count_query() -> String {
    format!(
        "SELECT COUNT(*) FROM evidence_object WHERE state = 'SEALED' AND session_id IN {SESSIONS}"
    )
}

/// Os caminhos e os tamanhos dos ficheiros selados de uma importação.
const PATHS: &str = "SELECT source_path, size_bytes FROM evidence_object WHERE state = 'SEALED' AND session_id = ?1";

/// Cada um que se identificou outra vez conta uma vez só.
pub(super) fn identified_query() -> String {
    let jobs = jobs();
    format!(
        "SELECT (SELECT COUNT(*) FROM file_identity WHERE job_number IN ({jobs}) AND format IS NOT NULL)
              - (SELECT COUNT(*) FROM file_identity WHERE again = 1 AND +job_number IN ({jobs}))"
    )
}

/// `?2` são os formatos, numa lista em JSON.
fn content_query(filter: &FileFilter<'_>) -> String {
    let mut chosen = String::new();
    if filter.formats.is_some() {
        chosen += " AND i.format IN (SELECT value FROM json_each(?2))";
    }
    if filter.mismatched {
        chosen += " AND i.name_match = 'MISMATCH'";
    }
    if filter.encryption.is_some() {
        chosen += " AND i.encryption = ?3";
    }
    format!(
        "SELECT e.rowid FROM file_identity AS i CROSS JOIN evidence_object AS e ON e.id = i.object_id
         WHERE i.job_number IN ({}){chosen} AND {LATEST}",
        jobs()
    )
}

/// Os iguais ficam seguidos, com os das importações que não contam já de fora. O `+` faz com que se siga a ordem do
/// índice dos hashes, em vez de se ordenar tudo.
fn hashes_query() -> &'static str {
    "SELECT hash_value, size_bytes, rowid, session_id IS ?1 OR ?1 IS NULL FROM evidence_object
     WHERE state = 'SEALED' AND +session_id IN (SELECT id FROM ingest_session WHERE voided_at IS NULL)
     ORDER BY hash_value, size_bytes"
}

fn same_query() -> String {
    format!(
        "SELECT rowid FROM evidence_object
         WHERE state = 'SEALED' AND session_id IN {SESSIONS}
           AND (hash_value, size_bytes) = (SELECT hash_value, size_bytes FROM evidence_object WHERE id = ?2 AND state = 'SEALED')"
    )
}

/// O nome no telefone dos ficheiros dos backups abertos, do mais antigo para o mais recente, que é o que conta.
const ORIGINALS: &str = "SELECT object_id, domain || '/' || path FROM backup_file
     WHERE lost = 0 AND +object_id IS NOT NULL ORDER BY id";
/// Pela ordem do índice, que é o que custa menos.
const OBJECTS: &str = "SELECT id, rowid FROM evidence_object ORDER BY id";

const COPIES: &str = "SELECT COUNT(*) FROM evidence_object
     WHERE hash_value = ?1 AND size_bytes = ?2 AND state = 'SEALED'
       AND session_id IN (SELECT id FROM ingest_session WHERE voided_at IS NULL)";

/// `?1` são os lugares, numa lista em JSON.
fn page_query() -> String {
    format!(
        "SELECT e.rowid, e.session_id, e.id, e.source_path, {ORIGINAL}, e.size_bytes, e.hash_value, e.acquired_at,
                x.reason_code, x.detected_by_name, x.detected_at,
                {IDENTITY},
                ({}), {MARK}, {UNREADABLE}
         FROM json_each(?1) AS p CROSS JOIN evidence_object AS e ON e.rowid = p.value
         LEFT JOIN integrity_incident AS x ON x.id =
           (SELECT id FROM integrity_incident WHERE object_id = e.id ORDER BY detected_at DESC, id DESC LIMIT 1)
         LEFT JOIN file_identity AS f ON f.id = ({})
         {MARKS}
         ORDER BY e.rowid",
        best_entry("b.keys IS NOT NULL", "e.id"),
        latest_identity("e.id"),
    )
}

/// Os que estão nas duas listas, ambas por ordem.
fn both(found: Option<Vec<i64>>, mut other: Vec<i64>) -> Vec<i64> {
    other.sort_unstable();
    if let Some(found) = found {
        other.retain(|entry| found.binary_search(entry).is_ok());
    }
    other
}

impl CaseDb {
    /// Os ficheiros selados que servem, pela ordem em que entraram, a seguir a `after`; quantos são ao todo; e quantos
    /// falta identificar.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn files(
        &self,
        filter: &FileFilter<'_>,
        after: i64,
        limit: usize,
    ) -> Result<FilePage, StorageError> {
        let session = filter.session_id;
        let count = |query: &str| {
            let count = self
                .connection
                .query_row(query, [session], |row| row.get(0));
            count.map_err(StorageError::from)
        };
        let (found, sealed) = match self.matching(filter)? {
            Some(found) => (found, count(&count_query())?),
            // Sem filtros são todos: não se contam outra vez.
            None => {
                let all = both(None, self.entries(&all_query(), [session])?);
                let sealed = all.len() as u64;
                (all, sealed)
            }
        };
        let identified = count(&identified_query())?;
        let start = found.partition_point(|entry| *entry <= after);
        let page = found.iter().skip(start).take(limit).copied().collect();
        Ok(FilePage {
            total: found.len() as u64,
            unidentified: sealed.saturating_sub(identified),
            incomparable: (filter.copied || filter.listed.is_some())
                .then(|| self.incomparable(session))
                .transpose()?,
            files: self.file_page(page)?,
        })
    }

    /// Quantos ficheiros são de um backup cifrado, ou por abrir. Pelo caminho: a pasta diz de que backup são. Só se
    /// percorrem as importações com backups, que são poucas.
    fn incomparable(&self, session: Option<&str>) -> Result<u64, StorageError> {
        let mut paths = self.connection.prepare(PATHS)?;
        let mut count = 0;
        for session in self.sessions(session)? {
            let folders = self.backup_folders(&session)?;
            if folders.is_empty() {
                continue;
            }
            let mut rows = paths.query([session])?;
            while let Some(row) = rows.next()? {
                let path = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                count += u64::from(held(&folders, path, row.get(1)?, None).is_some());
            }
        }
        Ok(count)
    }

    /// Os lugares dos ficheiros que servem, por ordem. `None` se nada filtra.
    fn matching(&self, filter: &FileFilter<'_>) -> Result<Option<Vec<i64>>, StorageError> {
        let session = filter.session_id;
        let mut found = None;
        if let Some(object_id) = filter.same_as {
            found = Some(both(
                found,
                self.entries(&same_query(), params![session, object_id])?,
            ));
        }
        if filter.formats.is_some() || filter.mismatched || filter.encryption.is_some() {
            let formats = filter.formats.map(|formats| json!(formats).to_string());
            let query = content_query(filter);
            let mut statement = self.connection.prepare(&query)?;
            statement.raw_bind_parameter(1, session)?;
            for (at, value) in [(2, formats.as_deref()), (3, filter.encryption)] {
                if let Some(value) = value {
                    statement.raw_bind_parameter(at, value)?;
                }
            }
            let mut rows = statement.raw_query();
            let mut own = Vec::new();
            while let Some(row) = rows.next()? {
                own.push(row.get(0)?);
            }
            found = Some(both(found, own));
        }
        if filter.copied {
            found = Some(both(found, self.copied(session)?));
        }
        if let Some(lists) = filter.listed {
            let lists = json!(lists).to_string();
            let own = self.entries(&listed_query(), params![session, lists])?;
            found = Some(both(found, own));
        }
        if let Some(serves) = filter.name {
            found = Some(self.named(session, found, serves)?);
        }
        Ok(found)
    }

    fn entries(&self, query: &str, values: impl Params) -> Result<Vec<i64>, StorageError> {
        let mut rows = self.connection.prepare(query)?;
        let rows = rows.query_map(values, |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Os que têm outro igual, numa só passagem. O outro pode ser de outra importação.
    fn copied(&self, session: Option<&str>) -> Result<Vec<i64>, StorageError> {
        let mut rows = self.connection.prepare(hashes_query())?;
        let mut rows = rows.query([session])?;
        let mut found = Vec::new();
        let (mut last, mut size, mut many) = (String::new(), None, 0_u64);
        let mut own: Vec<i64> = Vec::new();
        while let Some(row) = rows.next()? {
            let hash = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            let bytes: Option<i64> = row.get(1)?;
            if hash != last || bytes != size {
                if many > 1 {
                    found.append(&mut own);
                }
                own.clear();
                last.clear();
                last.push_str(hash);
                (size, many) = (bytes, 0);
            }
            many += 1;
            if row.get(3)? {
                own.push(row.get(2)?);
            }
        }
        if many > 1 {
            found.append(&mut own);
        }
        Ok(found)
    }

    /// Os que têm um nome que serve, entre `among` se se disser quais.
    fn named(
        &self,
        session: Option<&str>,
        among: Option<Vec<i64>>,
        serves: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<i64>, StorageError> {
        // Junta-se aqui: procurar cada ficheiro pelo identificador, que é ao acaso, demora o triplo.
        let mut by_object: HashMap<String, bool> = HashMap::new();
        let mut rows = self.connection.prepare(ORIGINALS)?;
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            by_object.insert(row.get(0)?, serves(name));
        }
        let mut original: HashMap<i64, bool> = HashMap::new();
        if !by_object.is_empty() {
            let mut rows = self.connection.prepare(OBJECTS)?;
            let mut rows = rows.query([])?;
            while let Some(row) = rows.next()? {
                let id = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                if let Some(good) = by_object.get(id) {
                    original.insert(row.get(1)?, *good);
                }
            }
        }
        let mut rows = self.connection.prepare(&all_query())?;
        let mut rows = rows.query([session])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let entry = row.get(0)?;
            if among
                .as_ref()
                .is_some_and(|among| among.binary_search(&entry).is_err())
            {
                continue;
            }
            let good = match original.get(&entry) {
                Some(good) => *good,
                None => serves(row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?),
            };
            if good {
                found.push(entry);
            }
        }
        found.sort_unstable();
        Ok(found)
    }

    /// O que se sabe dos ficheiros destes lugares.
    pub(super) fn file_page(&self, entries: Vec<i64>) -> Result<Vec<FileRecord>, StorageError> {
        let mut rows = self.connection.prepare(&page_query())?;
        let rows = rows.query_map([json!(entries).to_string()], |row| {
            let incident = match row.get(8)? {
                Some(reason_code) => Some(IncidentRecord {
                    reason_code,
                    detected_by: row.get(9)?,
                    detected_at: row.get(10)?,
                }),
                None => None,
            };
            let file = FileRecord {
                entry: row.get(0)?,
                session_id: row.get(1)?,
                object_id: row.get(2)?,
                path: row.get(3)?,
                original: row.get(4)?,
                size_bytes: row.get(5)?,
                sha256: row.get(6)?,
                acquired_at: row.get(7)?,
                incident,
                identity: file_identity(row, 11)?,
                unreadable: row.get(21)?,
                mark: file_mark(row, 17)?,
                copies: 0,
                incomparable: None,
                listed: Vec::new(),
            };
            Ok((file, row.get::<_, Option<bool>>(16)?))
        })?;
        let mut files = Vec::new();
        let mut folders = HashMap::new();
        // Podem ser todos iguais, e muitos: cada conteúdo conta-se uma vez.
        let mut same: HashMap<(String, u64), (u64, Vec<ListedIn>)> = HashMap::new();
        let mut copies = self.connection.prepare(COPIES)?;
        let mut lists = self.connection.prepare(LISTED_IN)?;
        for row in rows {
            let (mut file, encrypted) = row?;
            let content = (file.sha256.clone(), file.size_bytes);
            let (many, listed) = match same.get(&content) {
                Some(known) => known.clone(),
                None => {
                    let many = copies.query_row(params![content.0, content.1], |row| row.get(0))?;
                    let known = (many, listed_in(&mut lists, &content.0)?);
                    same.insert(content, known.clone());
                    known
                }
            };
            file.copies = many.saturating_sub(1);
            file.listed = listed;
            file.incomparable = self.obstacle(
                &mut folders,
                &file.session_id,
                &file.path,
                file.size_bytes,
                encrypted,
            )?;
            files.push(file);
        }
        Ok(files)
    }

    /// Porque o hash de um ficheiro não serve para o comparar, se não serve. `encrypted` diz se está cifrado, se é de
    /// um backup já aberto. `folders` guarda as pastas dos backups de cada importação, para as ler uma vez.
    pub(super) fn obstacle(
        &self,
        folders: &mut HashMap<String, Folders>,
        session_id: &str,
        path: &str,
        size_bytes: u64,
        encrypted: Option<bool>,
    ) -> Result<Option<Incomparable>, StorageError> {
        if let Some(encrypted) = encrypted {
            // Um vazio não tem nada para cifrar.
            return Ok((encrypted && size_bytes > 0).then_some(Incomparable::EncryptedBackup));
        }
        if !folders.contains_key(session_id) {
            let own = self.backup_folders(session_id)?;
            folders.insert(session_id.to_owned(), own);
        }
        let own = folders.get(session_id);
        let held = own.and_then(|own| held(own, path, size_bytes, None));
        Ok(held.map(|held| match held {
            Held::NotOpened => Incomparable::UnopenedBackup,
            Held::NoKey => Incomparable::EncryptedBackup,
        }))
    }

    /// O formato de um ficheiro, se já se identificou.
    pub(super) fn known_format(&self, object_id: &str) -> Result<Option<String>, StorageError> {
        let query = format!(
            "SELECT format FROM file_identity WHERE id = ({})",
            latest_identity("?1")
        );
        let found = self
            .connection
            .query_row(&query, [object_id], |row| row.get(0));
        Ok(found.optional()?)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use rusqlite::Connection;

    use super::{
        super::{
            AnalysisSource, ArtifactNote, FileData, ImportChange, InputRole, MIGRATIONS,
            NewBackupFile,
            analyses::tests::batch,
            files::tests::{KNOWN, STOPPED, UNREADABLE, sealed, start, stop},
            tests::{CASE, KEY, database, event},
        },
        *,
    };

    fn plan(db: &CaseDb, query: &str, values: &[Option<&str>]) -> String {
        let mut plan = db
            .connection
            .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
            .unwrap();
        let values = &values[..plan.parameter_count()];
        let steps = plan.query_map(rusqlite::params_from_iter(values), |row| {
            row.get::<_, String>(3)
        });
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        steps.join("\n")
    }

    /// `cargo test --release -p storage-sqlite -- --ignored --nocapture measure_catalogue`. `FORENSIGHT_FILES` diz
    /// quantos.
    #[test]
    #[ignore = "mede"]
    fn measure_catalogue() {
        let many: u64 =
            std::env::var("FORENSIGHT_FILES").map_or(500_000, |many| many.parse().unwrap());
        for backup in [false, true] {
            let (folder, db) = database();
            db.connection
                .execute_batch("PRAGMA cache_size = -1000000")
                .unwrap();
            // Três importações, com 70%, 20% e 10% dos ficheiros. Num backup, tudo está na primeira.
            let session = if backup {
                "'s0'"
            } else {
                "CASE WHEN n % 10 < 7 THEN 's0' WHEN n % 10 < 9 THEN 's1' ELSE 's2' END"
            };
            let path = if backup {
                "'/b/' || substr(hash, 1, 2) || '/' || hash"
            } else {
                "'/storage/emulated/0/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/IMG-20250307-WA' || n || '.jpg'"
            };
            for number in 0..3 {
                db.connection
                    .execute_batch(&format!(
                        "INSERT INTO ingest_session (id, source_type, source_description, operator_id, operator_name,
                           status, created_at) VALUES ('s{number}', 'IMPORT', 'x', 'ana', 'Ana', 'COMPLETED', 't{number}');
                         INSERT INTO plan VALUES ('p{number}', 's{number}', '{{}}', 'h{number}', 'x', '1');"
                    ))
                    .unwrap();
            }
            // Identificadores ao acaso, como os do broker; um em cada dez igual a outro; e 5% por identificar.
            db.connection
                .execute_batch(&format!(
                    "BEGIN;
                     CREATE TEMP TABLE made AS
                       WITH RECURSIVE up (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM up WHERE n < {many})
                       SELECT n, lower(hex(randomblob(18))) AS id, lower(hex(randomblob(20))) AS hash FROM up;
                     CREATE TEMP TABLE placed AS SELECT n, id, hash, {session} AS session FROM made ORDER BY session, n;
                     INSERT INTO plan_item SELECT 'i' || id, 'p' || substr(session, 2), n,
                       json_object('path', {path}, 'sizeBytes', 9), 'ACQUIRED', NULL FROM placed ORDER BY rowid;
                     INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm,
                       hash_value, hash_origin, size_bytes, key_version, state, acquired_at)
                       SELECT id, session, 'i' || id, {path}, 'SHA-256',
                         CASE WHEN n % 10 = 0 THEN printf('%064x', n / 20) ELSE lower(hex(randomblob(32))) END,
                         'HOST_ONLY', 9, 1, 'SEALED', '2026-12-28T10:00:00Z' FROM placed ORDER BY rowid;
                     DROP TRIGGER job_input_once; DROP TRIGGER file_identity_once;
                     INSERT INTO processing_job (number, id, status, parser_name, parser_version, parser_module_hash, wal,
                       journal, started_by, started_by_name, started_at, row_count, warning_count, output_hash, finished_at)
                       SELECT number, 'j' || number, 'COMPLETED', 'signature', '1', 'x', 'NONE', 0, 'a', 'A', 't', 1, 0, 'x', 't'
                       FROM (WITH RECURSIVE up (number) AS (SELECT 1 UNION ALL SELECT number + 1 FROM up WHERE number < {many} / 5000 + 3)
                             SELECT number FROM up);
                     CREATE TEMP TABLE sent AS
                       SELECT id, n, session, row_number() OVER (ORDER BY session, id) - 1 AS at,
                         row_number() OVER (PARTITION BY session ORDER BY id) - 1 AS own FROM placed WHERE n % 20 > 0;
                     CREATE TEMP TABLE job AS
                       SELECT *, dense_rank() OVER (ORDER BY session, own / 5000) AS number, own % 5000 AS position FROM sent;
                     INSERT INTO job_input SELECT number, 'FILE', position, id FROM job ORDER BY at;
                     INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, proof, name_match)
                       SELECT number, id, position, 'READ',
                         CASE WHEN n % 100 < 60 THEN 'JPEG' WHEN n % 100 < 75 THEN 'MP4' WHEN n % 100 < 80 THEN 'PDF'
                           WHEN n % 100 < 85 THEN 'SQLITE' WHEN n % 100 < 90 THEN 'ZIP' ELSE 'UNKNOWN' END,
                         CASE WHEN n % 100 = 87 THEN 'ENCRYPTED' WHEN n % 100 = 95 THEN 'POSSIBLE' ELSE 'NOT_SEEN' END,
                         CASE WHEN n % 100 = 87 THEN 'ZIP_ENTRY' END,
                         CASE WHEN n % 50 = 1 THEN 'MISMATCH' ELSE 'MATCH' END FROM job ORDER BY at;
                     COMMIT;"
                ))
                .unwrap();
            if backup {
                db.connection
                    .execute_batch(
                        "PRAGMA foreign_keys = OFF;
                         INSERT INTO processing_job (number, id, status, parser_name, parser_version, parser_module_hash,
                           wal, journal, started_by, started_by_name, started_at)
                           VALUES (900, 'b', 'RUNNING', 'sqlite', '1', 'x', 'NONE', 0, 'a', 'A', 't');
                         INSERT INTO backup VALUES (900, 'm', 'chaves');
                         INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm, hash_value,
                           hash_origin, size_bytes, key_version, state, acquired_at)
                           SELECT column1, 's0', column1, '/b/Manifest.' || column1, 'SHA-256', column1, 'HOST_ONLY', 9, 1, 'SEALED', 't'
                           FROM (VALUES ('db'), ('plist'));
                         INSERT INTO job_input VALUES (900, 'DATABASE', 0, 'db');
                         INSERT INTO backup_file (job_number, row_id, lost, domain, path, folded, object_id, file_key)
                           SELECT 900, 1, 0, 'CameraRollDomain', 'Media/DCIM/100APPLE/IMG_' || n || '.HEIC', '', id,
                             randomblob(40) FROM made ORDER BY hash;",
                    )
                    .unwrap();
            }
            for (name, bytes) in db
                .connection
                .prepare(
                    "SELECT name, SUM(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC LIMIT 14",
                )
                .and_then(|mut found| {
                    found
                        .query_map([], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
                        })?
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap_or_default()
            {
                println!("{:>6} MiB {name}", bytes >> 20);
            }
            drop(db);
            let rare = |name: &str| name.to_ascii_lowercase().contains("1234");
            let common = |name: &str| name.to_ascii_lowercase().contains("img");
            let pictures: &[&'static str] = &["JPEG", "PNG", "GIF", "HEIF"];
            let none = FileFilter::default();
            let one = Some("s0");
            for (name, filter) in [
                ("nenhum", none),
                (
                    "importação",
                    FileFilter {
                        session_id: one,
                        ..none
                    },
                ),
                (
                    "categoria",
                    FileFilter {
                        formats: Some(pictures),
                        ..none
                    },
                ),
                (
                    "categoria e importação",
                    FileFilter {
                        formats: Some(pictures),
                        session_id: one,
                        ..none
                    },
                ),
                (
                    "extensão",
                    FileFilter {
                        mismatched: true,
                        ..none
                    },
                ),
                (
                    "cifra",
                    FileFilter {
                        encryption: Some("ENCRYPTED"),
                        ..none
                    },
                ),
                (
                    "com cópias",
                    FileFilter {
                        copied: true,
                        ..none
                    },
                ),
                (
                    "nome raro",
                    FileFilter {
                        name: Some(&rare),
                        ..none
                    },
                ),
                (
                    "nome comum",
                    FileFilter {
                        name: Some(&common),
                        ..none
                    },
                ),
                (
                    "categoria, cópias e nome",
                    FileFilter {
                        formats: Some(pictures),
                        copied: true,
                        name: Some(&common),
                        ..none
                    },
                ),
            ] {
                // Volta a abrir, para não medir a memória do SQLite.
                let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
                let timed = Instant::now();
                let page = db.files(&filter, 0, 50).unwrap();
                let first = timed.elapsed();
                let last = page.files.last().map_or(0, |file| file.entry);
                let timed = Instant::now();
                db.files(&filter, last, 50).unwrap();
                println!(
                    "{}, {name}: {first:?}, a seguinte {:?}; {} de {}, {} por identificar, {:?} por comparar",
                    if backup { "backup" } else { "pastas" },
                    timed.elapsed(),
                    page.files.len(),
                    page.total,
                    page.unidentified,
                    page.incomparable
                );
            }
            // O que a pesquisa e a timeline leem de todos.
            let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
            db.connection
                .execute_batch(
                    "PRAGMA foreign_keys = OFF; DROP TRIGGER image_once;
                     INSERT INTO image (job_number, object_id, position, state, tags, taken_raw, taken_kind, taken_offset, taken_ms)
                       SELECT 1, object_id, id, 'READ', 1, 'x', 'ORIGINAL', '+02:00', id FROM file_identity WHERE format = 'JPEG'",
                )
                .unwrap();
            drop(db);
            let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
            let (timed, mut images) = (Instant::now(), 0);
            db.dated_images(None, &mut |_| images += 1).unwrap();
            println!("datas das imagens: {:?}, {images}", timed.elapsed());
            for (name, serves) in [("sem nome", None), ("nome raro", Some(&rare))] {
                let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
                let (timed, mut dated) = (Instant::now(), 0);
                let serves = |name: &str| serves.is_none_or(|serves| serves(name));
                let visit = &mut |file: super::super::DatedFile| dated += u64::from(file.named);
                db.dated_files(None, &serves, visit).unwrap();
                println!("datas, {name}: {:?}, {dated}", timed.elapsed());
            }
        }
    }

    /// Nenhum filtro lê a tabela inteira, nem a do JSON do plano: só índices que têm tudo o que ele pede.
    #[test]
    fn every_filter_reads_only_indexes() {
        let (_folder, db) = database();
        let content = FileFilter {
            formats: Some(&["JPEG"]),
            mismatched: true,
            encryption: Some("ENCRYPTED"),
            ..FileFilter::default()
        };
        let sealed = "USING COVERING INDEX evidence_object_sealed (session_id=?)";
        let hashes = "USING COVERING INDEX evidence_object_hash";
        for (query, wanted) in [
            (count_query(), &[sealed][..]),
            (all_query(), &[sealed]),
            (PATHS.to_owned(), &[sealed]),
            (
                identified_query(),
                &[
                    "USING COVERING INDEX file_identity_job (job_number=? AND format>?)",
                    "USING INDEX file_identity_again",
                ],
            ),
            (
                content_query(&content),
                &[
                    "SEARCH i USING INDEX file_identity_job (job_number=? AND format=? AND name_match=? AND encryption=?)",
                    "file_identity_again (object_id=?",
                ],
            ),
            (hashes_query().to_owned(), &[hashes]),
            (same_query(), &[hashes]),
            (COPIES.to_owned(), &[hashes]),
            (OBJECTS.to_owned(), &["USING COVERING INDEX"]),
        ] {
            let plan = plan(&db, &query, &[None, Some("[]"), Some("x")]);
            for step in wanted {
                assert!(plan.contains(step), "falta {step} em:\n{plan}");
            }
            for table in [
                "SCAN evidence_object",
                "SCAN file_identity",
                "SCAN i",
                "SCAN o",
                "SCAN e",
                "SCAN f",
            ] {
                let whole = plan.lines().any(|line| line == table);
                assert!(!whole, "{table} em:\n{plan}");
            }
            assert!(!plan.contains("TEMP B-TREE FOR ORDER"), "{plan}");
        }
    }

    /// Dá a cada objeto o conteúdo que se lhe diz.
    fn contents(db: &CaseDb, of: &[(&str, &str)]) {
        db.connection
            .execute_batch("DROP TRIGGER evidence_object_no_update")
            .unwrap();
        for (object, hash) in of {
            let query = "UPDATE evidence_object SET hash_value = ?2 WHERE id = ?1";
            assert_eq!(db.connection.execute(query, [object, hash]), Ok(1));
        }
    }

    /// Identifica o que falta a uma importação, pela ordem do identificador.
    fn identify(db: &mut CaseDb, session: &str, id: &str, found: &[FileData]) {
        let source = db
            .file_source(session, None, 100, 100_000)
            .unwrap()
            .unwrap();
        identify_these(db, id, &source, found);
    }

    fn identify_these(db: &mut CaseDb, id: &str, source: &AnalysisSource, found: &[FileData]) {
        start(db, id, source, InputRole::File);
        let found: Vec<_> = (0..).zip(found.iter().copied()).collect();
        db.add_files(id, &found).unwrap();
        stop(db, id, STOPPED);
    }

    fn paths(page: &FilePage) -> Vec<&str> {
        page.files.iter().map(|file| &*file.path).collect()
    }

    const PDF: FileData = FileData {
        format: Some("PDF"),
        name_match: "MISMATCH",
        encryption: "ENCRYPTED",
        proof: Some("PDF_TRAILER"),
        ..KNOWN
    };

    #[test]
    fn filters_find_what_they_say_and_all_must_agree() {
        let (_folder, mut db) = database();
        sealed(
            &db,
            &[
                &[("/a.jpg", 5), ("/b.jpg", 5), ("/c.jpg", 5)],
                &[("/d.jpg", 5), ("/e.pdf", 5)],
            ],
        );
        contents(
            &db,
            &[
                ("/a.jpg", "1"),
                ("/b.jpg", "2"),
                ("/c.jpg", "3"),
                ("/d.jpg", "1"),
                ("/e.pdf", "4"),
            ],
        );
        identify(&mut db, "s0", "j1", &[KNOWN, PDF, UNREADABLE]);
        identify(&mut db, "s1", "j2", &[KNOWN]);
        let none = FileFilter::default();
        let ends = |name: &str| name.ends_with(".jpg");
        for (name, filter, found, unidentified) in [
            (
                "nada",
                none,
                vec!["/a.jpg", "/b.jpg", "/c.jpg", "/d.jpg", "/e.pdf"],
                2,
            ),
            (
                "importação",
                FileFilter {
                    session_id: Some("s1"),
                    ..none
                },
                vec!["/d.jpg", "/e.pdf"],
                1,
            ),
            (
                "formato",
                FileFilter {
                    formats: Some(&["PNG", "JPEG"]),
                    ..none
                },
                vec!["/a.jpg", "/d.jpg"],
                2,
            ),
            (
                "nenhum formato",
                FileFilter {
                    formats: Some(&[]),
                    ..none
                },
                vec![],
                2,
            ),
            (
                "extensão",
                FileFilter {
                    mismatched: true,
                    ..none
                },
                vec!["/b.jpg"],
                2,
            ),
            (
                "cifra",
                FileFilter {
                    encryption: Some("ENCRYPTED"),
                    ..none
                },
                vec!["/b.jpg"],
                2,
            ),
            (
                "possível",
                FileFilter {
                    encryption: Some("POSSIBLE"),
                    ..none
                },
                vec![],
                2,
            ),
            (
                "cópias",
                FileFilter {
                    copied: true,
                    ..none
                },
                vec!["/a.jpg", "/d.jpg"],
                2,
            ),
            // O outro é de outra importação, e conta.
            (
                "cópias de uma",
                FileFilter {
                    copied: true,
                    session_id: Some("s1"),
                    ..none
                },
                vec!["/d.jpg"],
                1,
            ),
            (
                "iguais",
                FileFilter {
                    same_as: Some("/d.jpg"),
                    ..none
                },
                vec!["/a.jpg", "/d.jpg"],
                2,
            ),
            (
                "nome",
                FileFilter {
                    name: Some(&ends),
                    ..none
                },
                vec!["/a.jpg", "/b.jpg", "/c.jpg", "/d.jpg"],
                2,
            ),
            (
                "tudo",
                FileFilter {
                    formats: Some(&["JPEG"]),
                    copied: true,
                    name: Some(&ends),
                    session_id: Some("s0"),
                    ..none
                },
                vec!["/a.jpg"],
                1,
            ),
        ] {
            let page = db.files(&filter, 0, 50).unwrap();
            assert_eq!(paths(&page), found, "{name}");
            assert_eq!(
                (page.total, page.unidentified),
                (found.len() as u64, unidentified),
                "{name}"
            );
        }

        // Página a página dão todos, uma vez cada um.
        let (mut after, mut seen) = (0, Vec::new());
        loop {
            let page = db.files(&none, after, 2).unwrap();
            assert_eq!(page.total, 5);
            let Some(last) = page.files.last() else { break };
            after = last.entry;
            seen.extend(paths(&page).into_iter().map(str::to_owned));
        }
        assert_eq!(seen, ["/a.jpg", "/b.jpg", "/c.jpg", "/d.jpg", "/e.pdf"]);
        let page = db.files(&none, 0, 9).unwrap();
        assert_eq!(page.files[0].identity.as_ref().unwrap().format, "JPEG");
        assert_eq!(
            page.files[1].identity.as_ref().unwrap().proof.as_deref(),
            Some("PDF_TRAILER")
        );
        // O que não se conseguiu ler está por identificar.
        assert_eq!(page.files[2].identity, None);
    }

    #[test]
    fn copies_keep_their_origin_and_leave_with_their_import() {
        let (_folder, mut db) = database();
        // O mesmo SHA-256 com outro tamanho não é o mesmo ficheiro.
        sealed(
            &db,
            &[
                &[("/a", 5), ("/b", 6)],
                &[("/c", 5)],
                &[("/d", 5), ("/e", 0)],
            ],
        );
        let of = |db: &CaseDb, object: &str| {
            let same = FileFilter {
                same_as: Some(object),
                ..FileFilter::default()
            };
            let page = db.files(&same, 0, 50).unwrap();
            let found = page.files.iter();
            found
                .map(|file| (file.session_id.clone(), file.path.clone(), file.copies))
                .collect::<Vec<_>>()
        };
        let one = |session: &str, path: &str, copies| (session.to_owned(), path.to_owned(), copies);
        assert_eq!(
            of(&db, "/a"),
            [one("s0", "/a", 2), one("s1", "/c", 2), one("s2", "/d", 2)]
        );
        assert_eq!(of(&db, "/b"), [one("s0", "/b", 0)]);
        assert!(of(&db, "não há").is_empty());

        let voided = ImportChange::Voided {
            session_id: "s1",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert_eq!(of(&db, "/a"), [one("s0", "/a", 1), one("s2", "/d", 1)]);
        let page = db.files(&FileFilter::default(), 0, 50).unwrap();
        assert_eq!(paths(&page), ["/a", "/b", "/d", "/e"]);
        let voided = ImportChange::Voided {
            session_id: "s2",
            reason: "engano",
        };
        db.change_import(&voided, &event("w")).unwrap();
        let copied = FileFilter {
            copied: true,
            ..FileFilter::default()
        };
        assert_eq!(db.files(&copied, 0, 50).unwrap().total, 0);
    }

    /// Identificar outra vez dá outra linha, e vale a última que se conseguiu ler.
    #[test]
    fn the_last_reading_of_a_file_is_the_one_that_counts() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("/a", 5), ("/b", 5)]]);
        let source = db.file_source("s0", None, 100, 100_000).unwrap().unwrap();
        for (id, found, format) in [
            ("j1", [UNREADABLE, KNOWN], None),
            ("j2", [KNOWN, KNOWN], Some("JPEG")),
            ("j3", [PDF, KNOWN], Some("PDF")),
            // Falhar depois não apaga o que se sabia.
            ("j4", [UNREADABLE, KNOWN], Some("PDF")),
        ] {
            identify_these(&mut db, id, &source, &found);
            let page = db.files(&FileFilter::default(), 0, 9).unwrap();
            let first = page.files[0].identity.as_ref();
            assert_eq!(first.map(|found| &*found.format), format, "{id}");
            assert_eq!(page.unidentified, u64::from(format.is_none()), "{id}");
            assert_eq!(db.known_format("/a").unwrap().as_deref(), format, "{id}");
            for wanted in ["JPEG", "PDF"] {
                let formats: &[&'static str] = &[wanted];
                let filter = FileFilter {
                    formats: Some(formats),
                    ..FileFilter::default()
                };
                let found = db.files(&filter, 0, 9).unwrap();
                assert_eq!(
                    paths(&found).contains(&"/a"),
                    format == Some(wanted),
                    "{id} {wanted}"
                );
                // Uma vez cada um, por muitas linhas que tenha.
                assert_eq!(
                    found.total,
                    1 + u64::from(format == Some(wanted)) - u64::from(wanted == "PDF"),
                    "{id}"
                );
            }
        }
    }

    #[test]
    fn a_backup_gives_its_names_and_says_what_cannot_be_compared() {
        let hashed = |start: &str| format!("/b/{start}/{}", start.repeat(20));
        let [listed, unlisted, empty] = ["aa", "bb", "cc"].map(hashed);
        let files: &[(&str, u64)] = &[
            (&listed, 5),
            (&unlisted, 5),
            (&empty, 0),
            ("/b/Manifest.db", 5),
            ("/b/Manifest.plist", 5),
            ("/x.jpg", 5),
        ];
        for (keys, wanted) in [
            (None, None),
            (Some("chaves"), Some(Incomparable::EncryptedBackup)),
        ] {
            let (_folder, mut db) = database();
            sealed(&db, &[files, &[("/y.jpg", 5)]]);
            let of = |db: &CaseDb, path: &str| {
                let page = db.files(&FileFilter::default(), 0, 50).unwrap();
                page.files
                    .into_iter()
                    .find(|file| file.path == path)
                    .unwrap()
            };
            assert_eq!(
                of(&db, &listed).incomparable,
                Some(Incomparable::UnopenedBackup)
            );
            assert_eq!(of(&db, "/x.jpg").incomparable, None);
            // Só com o filtro das cópias se conta: os do backup, com a lista dele, e sem o vazio.
            let uncompared = |db: &CaseDb, session_id, copied| {
                let filter = FileFilter {
                    session_id,
                    copied,
                    ..FileFilter::default()
                };
                db.files(&filter, 0, 9).unwrap().incomparable
            };
            assert_eq!(uncompared(&db, None, false), None);
            // Por abrir, não se sabe se até o vazio está cifrado.
            assert_eq!(uncompared(&db, None, true), Some(4));
            assert_eq!(uncompared(&db, Some("s1"), true), Some(0));
            // Aberto duas vezes, vale o nome da última.
            for (id, name) in [("j1", "velho"), ("j2", "Foto Férias.JPG")] {
                let source = db.analysis_source("/b/Manifest.db").unwrap().unwrap();
                start(&mut db, id, &source, InputRole::Database);
                db.add_parsed(id, &batch()).unwrap();
                db.add_backup(id, "/b/Manifest.plist", keys).unwrap();
                let entry = NewBackupFile {
                    row_id: 1,
                    lost: false,
                    domain: "HomeDomain".to_owned(),
                    path: name.to_owned(),
                    folded: String::new(),
                    object_id: Some(listed.clone()),
                    size_bytes: None,
                    modified_ms: None,
                    file_key: keys.map(|_| vec![1]),
                };
                db.add_backup_files(id, &[entry]).unwrap();
                let read = ArtifactNote {
                    code: "READ".to_owned(),
                    subject: String::new(),
                    count: 1,
                };
                db.add_artifacts(id, &[], &[read]).unwrap();
                stop(&mut db, id, STOPPED);
            }
            let encrypted = if keys.is_some() { 3 } else { 0 };
            assert_eq!(uncompared(&db, None, true), Some(encrypted));
            // Com uma lista de hashes é o mesmo.
            let compared = FileFilter {
                listed: Some(&[]),
                ..FileFilter::default()
            };
            let page = db.files(&compared, 0, 9).unwrap();
            assert_eq!((page.total, page.incomparable), (0, Some(encrypted)));
            let file = of(&db, &listed);
            assert_eq!(file.original.as_deref(), Some("HomeDomain/Foto Férias.JPG"));
            for (path, wanted) in [(&*listed, wanted), (&unlisted, wanted), ("/x.jpg", None)] {
                assert_eq!(of(&db, path).incomparable, wanted, "{path} {keys:?}");
            }
            for (part, found) in [("Férias", 1), ("velho", 0), ("aaaa", 0), ("bbbb", 1)] {
                let serves = |name: &str| name.contains(part);
                let filter = FileFilter {
                    name: Some(&serves),
                    ..FileFilter::default()
                };
                assert_eq!(db.files(&filter, 0, 9).unwrap().total, found, "{part}");
            }
        }
    }

    /// O que se identificou antes desta versão também só conta uma vez.
    #[test]
    fn earlier_identities_are_marked_as_repeated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        let (before, after) = MIGRATIONS.split_at(18);
        for migration in before {
            db.execute_batch(migration).unwrap();
        }
        db.execute_batch(
            "DROP TRIGGER file_identity_once;
             INSERT INTO file_identity (id, job_number, object_id, position, state, format, encryption, name_match) VALUES
               (1, 1, 'a', 0, 'UNREADABLE', NULL, 'NOT_SEEN', 'UNKNOWN'), (2, 2, 'a', 0, 'READ', 'PDF', 'NOT_SEEN', 'MATCH'),
               (3, 3, 'a', 0, 'READ', 'PDF', 'NOT_SEEN', 'MATCH'), (4, 3, 'b', 1, 'READ', 'PDF', 'NOT_SEEN', 'MATCH');",
        )
        .unwrap();
        for migration in after {
            db.execute_batch(migration).unwrap();
        }
        let mut found = db
            .prepare("SELECT id FROM file_identity WHERE again = 1")
            .unwrap();
        let found = found.query_map([], |row| row.get(0)).unwrap();
        assert_eq!(found.map(Result::unwrap).collect::<Vec<i64>>(), [3]);
    }
}
