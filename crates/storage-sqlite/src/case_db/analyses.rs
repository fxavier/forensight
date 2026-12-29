//! Análises da evidência, e as linhas que os parsers leram.

use rusqlite::{OptionalExtension as _, Transaction, params};

use super::{
    CaseDb, CustodyEvent,
    backups::{ORIGINAL, ObjectCipher},
    imports::one,
};
use crate::connection::StorageError;

/// Um objeto que se pode analisar, e o que veio com ele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisSource {
    pub path: String,
    pub object: SourceObject,
    /// Os outros ficheiros, se se leem muitos de uma vez: imagens, ou ficheiros por identificar.
    pub more: Vec<SourceObject>,
    pub wal: BesideRecord,
    pub journal: BesideRecord,
    /// O domínio e o caminho que tinha no telefone, se é de um backup já aberto.
    pub original: Option<String>,
    /// Esse nome veio de uma linha recuperada da lista do backup, e pode ter erros.
    pub original_recovered: bool,
    /// O `Manifest.plist` que está ao lado, se isto é o `Manifest.db` de um backup de iPhone.
    pub manifest: Option<SourceObject>,
    /// O que o conteúdo é, se já se identificou. Com muitos ficheiros, o do primeiro.
    pub format: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceObject {
    pub object_id: String,
    pub sha256: String,
    pub size_bytes: u64,
    /// Só num ficheiro de um backup cifrado.
    pub cipher: Option<ObjectCipher>,
}

/// O `-wal` ou o `-journal` de uma base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BesideRecord {
    /// Não veio nenhum, ou veio vazio.
    None,
    Sealed(SourceObject),
    /// Estava na mesma importação, mas não ficou selado; ou pode lá estar, e não se sabe qual é.
    Unavailable,
}

impl BesideRecord {
    /// O texto da base.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Sealed(_) => "INCLUDED",
            Self::Unavailable => "UNAVAILABLE",
        }
    }

    /// O objeto, se se pode ler.
    #[must_use]
    pub const fn sealed(&self) -> Option<&SourceObject> {
        match self {
            Self::Sealed(object) => Some(object),
            Self::None | Self::Unavailable => None,
        }
    }
}

/// O princípio ou o fim de uma análise. Fica na custódia, na mesma transação.
#[derive(Debug)]
pub enum AnalysisChange<'a> {
    Started(NewAnalysis<'a>),
    Ended {
        id: &'a str,
        /// O que ainda não tinha sido escrito.
        rest: &'a Batch,
        end: AnalysisEnd<'a>,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct NewAnalysis<'a> {
    pub id: &'a str,
    pub parser_name: &'a str,
    pub parser_version: &'a str,
    pub module_hash: &'a str,
    pub role: InputRole,
    pub source: &'a AnalysisSource,
}

/// O que se lê: uma base, ou outro ficheiro só; muitas imagens; ou muitos ficheiros de que se quer saber o formato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRole {
    Database,
    Image,
    File,
}

#[derive(Debug, Clone, Copy)]
pub enum AnalysisEnd<'a> {
    Completed {
        rows: u64,
        warnings: u64,
        output_hash: &'a str,
    },
    Incomplete {
        reason: &'a str,
    },
}

/// O que um parser entregou, para escrever de uma vez.
#[derive(Debug, Default)]
pub struct Batch {
    pub tables: Vec<NewTable>,
    pub rows: Vec<NewRow>,
    pub warnings: Vec<NewWarning>,
}

#[derive(Debug)]
pub struct NewTable {
    pub position: usize,
    pub name: String,
    pub previous: bool,
    /// Uma lista em JSON. `None` se não se percebeu a declaração.
    pub columns: Option<String>,
}

#[derive(Debug)]
pub struct NewRow {
    pub table: Option<usize>,
    pub origin: &'static str,
    pub row_number: Option<i64>,
    pub page: u32,
    pub offset: u16,
    pub truncated: bool,
    /// Se veio de uma versão antiga de uma página: em que ficheiro, e o byte onde ela começa.
    pub version: Option<(&'static str, u64)>,
    pub content: Vec<u8>,
}

#[derive(Debug)]
pub struct NewWarning {
    pub code: &'static str,
    pub table: Option<usize>,
    pub page: u32,
    pub detail: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisRecord {
    pub id: String,
    pub object_id: String,
    /// A importação de onde veio.
    pub session_id: String,
    pub path: String,
    /// Como em [`AnalysisSource`].
    pub original: Option<String>,
    /// Quantas imagens recebeu. Zero se não era de imagens.
    pub images: u32,
    /// Quantos ficheiros recebeu para identificar.
    pub files: u32,
    /// `RUNNING`, `COMPLETED` ou `INCOMPLETE`.
    pub status: String,
    pub stop_reason: Option<String>,
    pub parser_name: String,
    pub parser_version: String,
    pub module_hash: String,
    /// `NONE`, `INCLUDED` ou `UNAVAILABLE`.
    pub wal: String,
    /// O mesmo.
    pub journal: String,
    /// Procurou nas versões antigas das páginas. As análises de versões anteriores do programa não o faziam.
    pub versions_searched: bool,
    pub started_by: String,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRecord {
    /// `None` para as linhas que não se sabe de que tabela são.
    pub position: Option<u32>,
    pub name: Option<String>,
    pub previous: bool,
    pub columns: Option<String>,
    /// Linhas na base tal como estava, com o WAL.
    pub live: u64,
    pub lost: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarningRecord {
    pub code: String,
    /// Quantas vezes, entre as que o parser mostrou.
    pub count: u64,
    /// A soma dos pormenores: o que são depende do código.
    pub detail: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowRecord {
    /// Para pedir as seguintes.
    pub id: i64,
    pub origin: String,
    pub row_number: Option<i64>,
    pub page: u32,
    pub offset: u32,
    pub truncated: bool,
    /// Como em [`NewRow`].
    pub version: Option<(String, u64)>,
    pub content: Vec<u8>,
    /// Numa linha que não está viva: há uma viva na mesma tabela com o mesmo número. `None` se não
    /// tem número, ou se já não há uma tabela com este nome: pode só ter mudado de nome.
    pub still_live: Option<bool>,
}

/// Se há uma linha viva, na mesma tabela, com o número da linha `r`. Se o WAL mudou a tabela, as vivas
/// estão na forma nova. `NULL` se já não há uma tabela com aquele nome.
pub(super) const STILL_LIVE: &str = "(
     SELECT MAX(EXISTS (
       SELECT 1 FROM parsed_row AS alive
       WHERE alive.job_number = now.job_number AND alive.table_position = now.position
         AND alive.row_number = r.row_number AND alive.lost = 0))
     FROM parsed_table AS own CROSS JOIN parsed_table AS now
       ON now.job_number = own.job_number AND now.name = own.name AND now.previous = 0
     WHERE own.job_number = r.job_number AND own.position = r.table_position)";

/// Uma análise e o seu primeiro ficheiro; se são muitos, são todos da mesma importação. O que vem de uma
/// importação anulada não se abre.
pub(super) const VISIBLE: &str = "FROM processing_job AS j
     JOIN job_input AS i ON i.job_number = j.number AND i.role IN ('DATABASE', 'IMAGE', 'FILE') AND i.position = 0
     JOIN evidence_object AS e ON e.id = i.object_id
     JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL";

impl CaseDb {
    /// O que se pode analisar a partir deste objeto. `None` se não está selado, se não é deste caso
    /// ou se a importação foi anulada.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn analysis_source(&self, object_id: &str) -> Result<Option<AnalysisSource>, StorageError> {
        let found = self
            .connection
            .query_row(
                "SELECT e.hash_value, e.size_bytes, json_extract(p.descriptor_json, '$.path'),
                        json_extract(p.descriptor_json, '$.groupId'), p.plan_id
                 FROM evidence_object AS e JOIN plan_item AS p ON p.id = e.plan_item_id
                 JOIN ingest_session AS s ON s.id = e.session_id
                 WHERE e.id = ?1 AND e.state = 'SEALED' AND s.voided_at IS NULL",
                [object_id],
                |row| {
                    Ok((
                        SourceObject {
                            object_id: object_id.to_owned(),
                            sha256: row.get(0)?,
                            size_bytes: row.get(1)?,
                            cipher: None,
                        },
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((mut object, path, group, plan)) = found else {
            return Ok(None);
        };
        let format = self.known_format(object_id)?;
        // Num backup, os companheiros só se conhecem pelo nome que tinham no telefone.
        if let Some(entry) = self.backup_entry(object_id)? {
            object.cipher.clone_from(&entry.cipher);
            let not_found = if entry.whole && !entry.lost {
                BesideRecord::None
            } else {
                BesideRecord::Unavailable
            };
            let journal = self.beside_in_backup(&entry, "-journal")?;
            return Ok(Some(AnalysisSource {
                path,
                object,
                more: Vec::new(),
                wal: self.beside_in_backup(&entry, "-wal")?.unwrap_or(not_found),
                journal: journal.unwrap_or(BesideRecord::None),
                original_recovered: entry.lost,
                original: Some(entry.name()),
                manifest: None,
                format,
            }));
        }
        let (mut wal, mut journal) = (BesideRecord::None, BesideRecord::None);
        if let Some(group) = group {
            let beside = |suffix: &str| {
                let mut found = self.connection.prepare(
                    "SELECT e.id, e.hash_value, e.size_bytes, e.state
                     FROM plan_item AS p LEFT JOIN evidence_object AS e ON e.plan_item_id = p.id
                     WHERE p.plan_id = ?1 AND json_extract(p.descriptor_json, '$.groupId') = ?2
                       AND json_extract(p.descriptor_json, '$.path') = ?3",
                )?;
                found
                    .query_row([&plan, &group, &format!("{path}{suffix}")], |row| {
                        // Um recusado no plano também tem zero bytes, mas não se sabe o que tinha.
                        if row.get::<_, Option<String>>(3)?.as_deref() != Some("SEALED") {
                            return Ok(BesideRecord::Unavailable);
                        }
                        if row.get::<_, u64>(2)? == 0 {
                            return Ok(BesideRecord::None);
                        }
                        Ok(BesideRecord::Sealed(SourceObject {
                            object_id: row.get(0)?,
                            sha256: row.get(1)?,
                            size_bytes: row.get(2)?,
                            cipher: None,
                        }))
                    })
                    .optional()
                    .map(|found| found.unwrap_or(BesideRecord::None))
            };
            wal = beside("-wal")?;
            journal = beside("-journal")?;
        }
        if self.is_in_backup(object_id, &path)? {
            wal = BesideRecord::Unavailable;
        }
        let manifest = self.manifest(object_id, &path)?;
        Ok(Some(AnalysisSource {
            path,
            object,
            more: Vec::new(),
            wal,
            journal,
            original: None,
            original_recovered: false,
            manifest,
            format,
        }))
    }

    /// O `Manifest.plist` da mesma pasta e da mesma importação, se `path` é o de um `Manifest.db`.
    fn manifest(&self, object_id: &str, path: &str) -> Result<Option<SourceObject>, StorageError> {
        let folder = path.strip_suffix("Manifest.db");
        let Some(folder) = folder.filter(|folder| folder.ends_with(['/', '\\'])) else {
            return Ok(None);
        };
        let found = self.connection.query_row(
            "SELECT e.id, hash_value, size_bytes
             FROM evidence_object AS e JOIN plan_item AS p ON p.id = e.plan_item_id
             WHERE session_id = (SELECT session_id FROM evidence_object WHERE id = ?1)
               AND source_path = ?2 AND state = 'SEALED'
             ORDER BY p.position DESC LIMIT 1",
            [object_id, &format!("{folder}Manifest.plist")],
            |row| {
                Ok(SourceObject {
                    object_id: row.get(0)?,
                    sha256: row.get(1)?,
                    size_bytes: row.get(2)?,
                    cipher: None,
                })
            },
        );
        Ok(found.optional()?)
    }

    /// Regista o princípio ou o fim de uma análise.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já tiver acabado, ou se o caso não estiver aberto
    /// quando começa; ou se a escrita falhar.
    pub fn change_analysis(
        &mut self,
        change: &AnalysisChange<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| match change {
            AnalysisChange::Started(analysis) => start(transaction, analysis, event),
            AnalysisChange::Ended { id, rest, end } => {
                add(transaction, id, rest)?;
                // Na mesma transação em que a análise deixa de mudar.
                transaction.execute(
                    "INSERT INTO artifact_total (job_number, kind, lost, count)
                     SELECT job_number, kind, lost, COUNT(*) FROM artifact
                     WHERE job_number = (SELECT number FROM processing_job
                                         WHERE id = ?1 AND status = 'RUNNING')
                     GROUP BY job_number, kind, lost",
                    [id],
                )?;
                let (status, reason, rows, warnings, hash) = match *end {
                    AnalysisEnd::Completed {
                        rows,
                        warnings,
                        output_hash,
                    } => (
                        "COMPLETED",
                        None,
                        Some(rows),
                        Some(warnings),
                        Some(output_hash),
                    ),
                    AnalysisEnd::Incomplete { reason } => {
                        ("INCOMPLETE", Some(reason), None, None, None)
                    }
                };
                one(transaction.execute(
                    "UPDATE processing_job SET status = ?2, stop_reason = ?3, row_count = ?4,
                       warning_count = ?5, output_hash = ?6, finished_at = ?7
                     WHERE id = ?1 AND status = 'RUNNING'",
                    params![id, status, reason, rows, warnings, hash, event.occurred_at],
                )?)
            }
        })
    }

    /// Escreve uma parte do que o parser entregou. Sem evento: só o princípio e o fim ficam na
    /// custódia, e o que ficar por escrever deixa a análise por acabar.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr; ou se a escrita falhar.
    pub fn add_parsed(&mut self, id: &str, batch: &Batch) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        add(&transaction, id, batch)?;
        Ok(transaction.commit()?)
    }

    /// As análises do caso, da mais recente para a mais antiga.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn analyses(&self, only: Option<&str>) -> Result<Vec<AnalysisRecord>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT j.id, e.id, e.source_path, j.status, stop_reason, parser_name, parser_version,
                    parser_module_hash, wal,
                    CASE WHEN journal THEN 'UNAVAILABLE'
                      WHEN EXISTS (SELECT 1 FROM job_input AS beside
                        WHERE beside.job_number = j.number AND beside.role = 'JOURNAL')
                      THEN 'INCLUDED' ELSE 'NONE' END, versions_searched,
                    started_by_name, j.started_at,
                    j.finished_at, {ORIGINAL},
                    (SELECT COUNT(*) FROM job_input AS image
                     WHERE image.job_number = j.number AND image.role = 'IMAGE'),
                    e.session_id,
                    (SELECT COUNT(*) FROM job_input AS file
                     WHERE file.job_number = j.number AND file.role = 'FILE')
             {VISIBLE} WHERE ?1 IS NULL OR j.id = ?1 ORDER BY j.number DESC"
        ))?;
        let found = found.query_map([only], |row| {
            Ok(AnalysisRecord {
                id: row.get(0)?,
                object_id: row.get(1)?,
                path: row.get(2)?,
                status: row.get(3)?,
                stop_reason: row.get(4)?,
                parser_name: row.get(5)?,
                parser_version: row.get(6)?,
                module_hash: row.get(7)?,
                wal: row.get(8)?,
                journal: row.get(9)?,
                versions_searched: row.get(10)?,
                started_by: row.get(11)?,
                started_at: row.get(12)?,
                finished_at: row.get(13)?,
                original: row.get(14)?,
                images: row.get(15)?,
                session_id: row.get(16)?,
                files: row.get(17)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O nome de cada tabela de uma análise, e as colunas dela em JSON se se souberem, sem contar as linhas.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn table_layouts(&self, id: &str) -> Result<Vec<(String, Option<String>)>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT name, columns_json FROM parsed_table
             WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) ORDER BY position"
        ))?;
        let found = found.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// As tabelas de uma análise com as linhas de cada uma, e no fim as linhas sem tabela, se as
    /// houver.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn parsed_tables(&self, id: &str) -> Result<Vec<TableRecord>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "WITH job AS (SELECT j.number AS number {VISIBLE} WHERE j.id = ?1),
             counted AS (
               SELECT table_position AS position,
                      COUNT(*) FILTER (WHERE lost = 0) AS live,
                      COUNT(*) FILTER (WHERE lost = 1) AS lost
               FROM parsed_row WHERE job_number = (SELECT number FROM job)
               GROUP BY table_position)
             SELECT t.position, name, previous, columns_json, COALESCE(live, 0),
                    COALESCE(lost, 0)
             FROM parsed_table AS t LEFT JOIN counted AS c ON c.position = t.position
             WHERE job_number = (SELECT number FROM job)
             UNION ALL
             SELECT NULL, NULL, 0, NULL, live, lost
             FROM counted WHERE position IS NULL"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(TableRecord {
                position: row.get(0)?,
                name: row.get(1)?,
                previous: row.get(2)?,
                columns: row.get(3)?,
                live: row.get(4)?,
                lost: row.get(5)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Os avisos de uma análise, juntos por código.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn parser_warnings(&self, id: &str) -> Result<Vec<WarningRecord>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT code, COUNT(*), CAST(MIN(TOTAL(detail), 9e15) AS INTEGER) FROM parser_warning
             WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             GROUP BY code ORDER BY MIN(id)"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(WarningRecord {
                code: row.get(0)?,
                count: row.get(1)?,
                detail: row.get(2)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// As linhas de uma tabela, ou as que não têm tabela, pela ordem em que o parser as leu. As que
    /// não estão vivas vêm só se `lost`, e nunca com as outras.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn parsed_rows(
        &self,
        id: &str,
        table: Option<u32>,
        lost: bool,
        after: i64,
        limit: u32,
    ) -> Result<Vec<RowRecord>, StorageError> {
        let mut found = self.connection.prepare(&rows_query())?;
        let found = found.query_map(params![id, table, lost, after, limit], |row| {
            Ok(RowRecord {
                id: row.get(0)?,
                origin: row.get(1)?,
                row_number: row.get(2)?,
                page: row.get(3)?,
                offset: row.get(4)?,
                truncated: row.get(5)?,
                content: row.get(6)?,
                still_live: row.get(7)?,
                version: version(row.get(8)?, row.get(9)?),
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }
}

/// O lugar e o byte vão sempre juntos: a base obriga.
pub(super) fn version(place: Option<String>, offset: Option<u64>) -> Option<(String, u64)> {
    place.zip(offset)
}

fn rows_query() -> String {
    format!(
        "WITH job AS (SELECT j.number AS number {VISIBLE} WHERE j.id = ?1)
             SELECT r.id, origin, row_number, page, page_offset, truncated, content,
                    CASE WHEN ?3 AND row_number IS NOT NULL THEN {STILL_LIVE} END,
                    version_place, version_offset
             FROM parsed_row AS r
             WHERE job_number = (SELECT number FROM job) AND table_position IS ?2
               AND r.lost = ?3 AND r.id > ?4
             ORDER BY r.id LIMIT ?5"
    )
}

fn start(
    transaction: &Transaction<'_>,
    analysis: &NewAnalysis<'_>,
    event: &CustodyEvent,
) -> Result<(), StorageError> {
    // Só num caso aberto.
    one(transaction.execute(
        "INSERT INTO processing_job (id, status, parser_name, parser_version, parser_module_hash,
           wal, started_by, started_by_name, started_at, journal, versions_searched)
         SELECT ?1, 'RUNNING', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1 FROM case_info WHERE status = 'OPEN'",
        params![
            analysis.id,
            analysis.parser_name,
            analysis.parser_version,
            analysis.module_hash,
            analysis.source.wal.as_str(),
            event.actor_id,
            event.actor_name,
            event.occurred_at,
            analysis.source.journal == BesideRecord::Unavailable,
        ],
    )?)?;
    let number = transaction.last_insert_rowid();
    let mut insert = transaction.prepare(
        "INSERT INTO job_input (job_number, role, position, object_id) VALUES (?1, ?2, ?3, ?4)",
    )?;
    let mut input = |role, position: usize, object: &SourceObject| {
        insert
            .execute(params![number, role, position, object.object_id])
            .map(|_| ())
    };
    let role = match analysis.role {
        InputRole::Database => "DATABASE",
        InputRole::Image => "IMAGE",
        InputRole::File => "FILE",
    };
    let all = std::iter::once(&analysis.source.object).chain(&analysis.source.more);
    for (position, object) in all.enumerate() {
        input(role, position, object)?;
    }
    for (role, beside) in [
        ("WAL", &analysis.source.wal),
        ("JOURNAL", &analysis.source.journal),
    ] {
        if let Some(object) = beside.sealed() {
            input(role, 0, object)?;
        }
    }
    Ok(())
}

fn add(transaction: &Transaction<'_>, id: &str, batch: &Batch) -> Result<(), StorageError> {
    let number: Option<i64> = transaction
        .query_row(
            "SELECT number FROM processing_job WHERE id = ?1 AND status = 'RUNNING'",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    let number = number.ok_or(StorageError::Conflict)?;
    let mut tables = transaction.prepare(
        "INSERT INTO parsed_table (job_number, position, name, previous, columns_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for table in &batch.tables {
        tables.execute(params![
            number,
            table.position,
            table.name,
            table.previous,
            table.columns
        ])?;
    }
    let mut rows = transaction.prepare(
        "INSERT INTO parsed_row (job_number, table_position, origin, row_number, page, page_offset,
           truncated, content, version_place, version_offset)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for row in &batch.rows {
        rows.execute(params![
            number,
            row.table,
            row.origin,
            row.row_number,
            row.page,
            row.offset,
            row.truncated,
            row.content,
            row.version.map(|(place, _)| place),
            row.version.map(|(_, offset)| offset)
        ])?;
    }
    let mut warnings = transaction.prepare(
        "INSERT INTO parser_warning (job_number, code, table_position, page, detail)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for warning in &batch.warnings {
        // O pormenor vem de bytes hostis: um que não caiba fica no máximo.
        let detail = i64::try_from(warning.detail).unwrap_or(i64::MAX);
        warnings.execute(params![
            number,
            warning.code,
            warning.table,
            warning.page,
            detail
        ])?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::{
        super::{
            CaseFileChange, ImportChange,
            imports::tests::{STARTED, evidence, import, with_evidence},
            tests::{database, event},
        },
        *,
    };
    use serde_json::json;

    const HASH: &str = "sha256:00";

    pub(in super::super) fn started(
        db: &mut CaseDb,
        id: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        let source = db.analysis_source("o1").unwrap().unwrap();
        let analysis = NewAnalysis {
            id,
            parser_name: "sqlite",
            parser_version: "0.1.0",
            module_hash: HASH,
            role: InputRole::Database,
            source: &source,
        };
        db.change_analysis(&AnalysisChange::Started(analysis), &event(at))
    }

    fn row(table: Option<usize>, origin: &'static str, row_number: Option<i64>) -> NewRow {
        NewRow {
            table,
            origin,
            row_number,
            page: 2,
            offset: 100,
            truncated: false,
            version: None,
            content: vec![b'n'],
        }
    }

    pub(in super::super) fn batch() -> Batch {
        let table = |position, name: &str, previous| NewTable {
            position,
            name: name.to_owned(),
            previous,
            columns: Some("[\"a\"]".to_owned()),
        };
        Batch {
            tables: vec![
                table(0, "sms", false),
                table(1, "sms", true),
                table(2, "antiga", true),
            ],
            rows: vec![
                row(Some(0), "LIVE", Some(1)),
                row(Some(0), "WAL_ONLY", Some(2)),
                row(Some(1), "SUPERSEDED", Some(2)),
                row(Some(0), "RECOVERED", Some(1)),
                NewRow {
                    version: Some(("JOURNAL", 512)),
                    ..row(Some(0), "RECOVERED", Some(9))
                },
                row(Some(0), "RECOVERED", None),
                row(None, "RECOVERED", Some(1)),
                row(Some(2), "SUPERSEDED", Some(1)),
            ],
            warnings: vec![
                NewWarning {
                    code: "BAD_CELL",
                    table: Some(0),
                    page: 2,
                    detail: u64::MAX,
                },
                NewWarning {
                    code: "BAD_CELL",
                    table: None,
                    page: 3,
                    detail: 1,
                },
            ],
        }
    }

    pub(in super::super) const COMPLETED: AnalysisEnd<'_> = AnalysisEnd::Completed {
        rows: 7,
        warnings: 2,
        output_hash: HASH,
    };

    pub(in super::super) fn end<'a>(
        id: &'a str,
        rest: &'a Batch,
        end: AnalysisEnd<'a>,
    ) -> AnalysisChange<'a> {
        AnalysisChange::Ended { id, rest, end }
    }

    #[test]
    fn what_was_read_comes_back_with_its_origin() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        assert_eq!(db.analyses(None).unwrap()[0].status, "RUNNING");
        db.add_parsed("j1", &batch()).unwrap();
        let rest = Batch::default();
        db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
            .unwrap();

        let found = db.analyses(Some("j1")).unwrap().remove(0);
        assert_eq!((&*found.status, &*found.object_id), ("COMPLETED", "o1"));
        assert_eq!((&*found.wal, &*found.module_hash), ("NONE", HASH));
        let tables = db.parsed_tables("j1").unwrap();
        let counts: Vec<_> = tables
            .iter()
            .map(|t| (t.position, t.live, t.lost))
            .collect();
        let expected = [
            (Some(0), 2, 3),
            (Some(1), 0, 1),
            (Some(2), 0, 1),
            (None, 0, 1),
        ];
        assert_eq!(counts, expected);

        let rows = |table, lost| -> Vec<_> {
            let rows = db.parsed_rows("j1", table, lost, 0, 9).unwrap().into_iter();
            rows.map(|r| (r.origin, r.row_number, r.still_live))
                .collect()
        };
        let made = |origin: &str, number, live| (origin.to_owned(), number, live);
        assert_eq!(
            rows(Some(0), false),
            [made("LIVE", Some(1), None), made("WAL_ONLY", Some(2), None)]
        );
        assert_eq!(
            rows(Some(0), true),
            [
                made("RECOVERED", Some(1), Some(true)),
                made("RECOVERED", Some(9), Some(false)),
                made("RECOVERED", None, None)
            ]
        );
        let versions = db.parsed_rows("j1", Some(0), true, 0, 9).unwrap();
        let versions: Vec<_> = versions.into_iter().map(|row| row.version).collect();
        assert_eq!(versions, [None, Some(("JOURNAL".to_owned(), 512)), None]);
        // A forma antiga compara-se com a nova.
        assert_eq!(
            rows(Some(1), true),
            [made("SUPERSEDED", Some(2), Some(true))]
        );
        assert_eq!(rows(None, true), [made("RECOVERED", Some(1), None)]);
        // Pode só ter mudado de nome.
        assert_eq!(rows(Some(2), true), [made("SUPERSEDED", Some(1), None)]);
        // Por páginas.
        let first = db.parsed_rows("j1", Some(0), true, 0, 2).unwrap();
        let next = db.parsed_rows("j1", Some(0), true, first[1].id, 2).unwrap();
        assert_eq!((first.len(), next.len()), (2, 1));

        let warnings = db.parser_warnings("j1").unwrap();
        assert_eq!((warnings.len(), warnings[0].count), (1, 2));
        let (events, intact) = db.custody().unwrap();
        assert_eq!((events.len(), intact), (7, Ok(())));
    }

    /// Uma página de linhas perdidas não pode ler todas as vivas por cada uma.
    #[test]
    fn a_page_of_rows_goes_through_the_indexes() {
        let (_folder, db) = with_evidence();
        let plan = format!("EXPLAIN QUERY PLAN {}", rows_query());
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map(params!["j1", 0, true, 0, 9], |row| row.get::<_, String>(3));
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        let has = |step: &str| steps.iter().any(|found| found.contains(step));
        assert!(
            has(
                "alive USING INDEX parsed_row_number (job_number=? AND table_position=? AND row_number=?)"
            ),
            "{steps:#?}"
        );
        assert!(
            has(
                "r USING INDEX parsed_row_table (job_number=? AND table_position=? AND lost=? AND rowid>?)"
            ),
            "{steps:#?}"
        );
        assert!(!has("TEMP B-TREE"), "{steps:#?}");
    }

    /// O que veio ao lado da base: selado, vazio, recusado no plano ou por selar.
    #[test]
    fn what_came_beside_the_database_is_never_lost_in_silence() {
        for (suffix, item, sealed, wal, journal) in [
            ("-wal", json!({"sizeBytes": 5}), Some(5), "INCLUDED", "NONE"),
            ("-wal", json!({"sizeBytes": 0}), Some(0), "NONE", "NONE"),
            ("-wal", json!({"sizeBytes": 5}), None, "UNAVAILABLE", "NONE"),
            (
                "-wal",
                json!({"sizeBytes": 0, "rejected": "UNREADABLE"}),
                None,
                "UNAVAILABLE",
                "NONE",
            ),
            (
                "-journal",
                json!({"sizeBytes": 5}),
                Some(5),
                "NONE",
                "INCLUDED",
            ),
            ("-journal", json!({"sizeBytes": 0}), Some(0), "NONE", "NONE"),
            (
                "-journal",
                json!({"sizeBytes": 5}),
                None,
                "NONE",
                "UNAVAILABLE",
            ),
        ] {
            let (_folder, mut db) = database();
            let descriptor = |path: &str, mut rest: serde_json::Value| {
                rest["path"] = path.into();
                rest["groupId"] = "g".into();
                rest.to_string()
            };
            let items = [
                (
                    "i1".to_owned(),
                    descriptor("/a.db", json!({"sizeBytes": 5})),
                ),
                (
                    "i2".to_owned(),
                    descriptor(&format!("/a.db{suffix}"), item.clone()),
                ),
            ];
            db.change_import(&import(&items), &event("2")).unwrap();
            db.change_import(&STARTED, &event("3")).unwrap();
            let base = ImportChange::Sealed(evidence("i1", true));
            db.change_import(&base, &event("4")).unwrap();
            if let Some(size) = sealed {
                let mut beside = evidence("i2", true);
                beside.sealed = beside.sealed.map(|(hash, _)| (hash, size));
                db.change_import(&ImportChange::Sealed(beside), &event("5"))
                    .unwrap();
            }
            let found = db.analysis_source("o1").unwrap().unwrap();
            assert_eq!(
                (found.wal.as_str(), found.journal.as_str()),
                (wal, journal),
                "{suffix} {item} {sealed:?}"
            );
            // E a análise diz o mesmo.
            started(&mut db, "j1", "6").unwrap();
            let job = db.analyses(None).unwrap().remove(0);
            assert_eq!(
                (&*job.wal, &*job.journal),
                (wal, journal),
                "{suffix} {item}"
            );
        }
    }

    #[test]
    fn a_finished_analysis_does_not_change() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        db.change_analysis(&end("j1", &batch(), COMPLETED), &event("7"))
            .unwrap();
        let more = db.add_parsed("j1", &Batch::default());
        assert_eq!(more, Err(StorageError::Conflict));
        let again = AnalysisEnd::Incomplete { reason: "TIME" };
        let rest = Batch::default();
        let again = db.change_analysis(&end("j1", &rest, again), &event("8"));
        assert_eq!(again, Err(StorageError::Conflict));
        for change in [
            "UPDATE processing_job SET row_count = 0",
            "DELETE FROM processing_job",
            "INSERT OR REPLACE INTO processing_job SELECT * FROM processing_job",
            "UPDATE job_input SET role = 'WAL'",
            "DELETE FROM job_input",
            "INSERT INTO job_input SELECT job_number, 'WAL', 0, object_id FROM job_input",
            "INSERT INTO image (job_number, object_id, position, state, tags)
               SELECT number, 'o1', 0, 'READ', 0 FROM processing_job",
            "INSERT INTO file_identity (job_number, object_id, position, state, format, encryption, name_match)
               SELECT number, 'o1', 0, 'READ', 'JPEG', 'NOT_SEEN', 'MATCH' FROM processing_job",
            "INSERT INTO image_likeness (job_number, object_id, position, state, algorithm)
               SELECT number, 'o1', 0, 'FLAT', 'x' FROM processing_job",
            "INSERT OR REPLACE INTO parsed_table SELECT * FROM parsed_table",
            "INSERT INTO parsed_table VALUES (1, 9, 'x', 0, NULL)",
            "INSERT OR REPLACE INTO parsed_row (id, job_number, table_position, origin, page,
               page_offset, truncated, content) VALUES (1, 1, 0, 'LIVE', 1, 1, 0, x'')",
            "INSERT INTO parsed_row (job_number, table_position, origin, page, page_offset,
               truncated, content) VALUES (1, 0, 'LIVE', 1, 1, 0, x'')",
            "INSERT INTO parser_warning (job_number, code, page, detail) VALUES (1, 'x', 0, 0)",
            "UPDATE parsed_table SET name = 'x'",
            "DELETE FROM parsed_table",
            "UPDATE parsed_row SET origin = 'LIVE'",
            "DELETE FROM parsed_row",
            "UPDATE parser_warning SET code = 'x'",
            "DELETE FROM parser_warning",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        assert_eq!(db.custody().unwrap().0.len(), 7);
    }

    #[test]
    fn only_sealed_evidence_of_an_open_case_is_analysed() {
        let (_folder, mut db) = with_evidence();
        // Em quarentena, ou de outro caso.
        assert_eq!(db.analysis_source("o2"), Ok(None));
        assert_eq!(db.analysis_source("o9"), Ok(None));
        started(&mut db, "j1", "6").unwrap();
        let finished = ImportChange::Finished {
            session_id: "s",
            status: "PARTIAL",
        };
        db.change_import(&finished, &event("7")).unwrap();
        let voided = ImportChange::Voided {
            session_id: "s",
            reason: "engano",
        };
        db.change_import(&voided, &event("8")).unwrap();
        // Anulada a importação, nada do que veio dela se abre.
        assert_eq!(db.analysis_source("o1"), Ok(None));
        assert_eq!(db.analyses(None), Ok(vec![]));
        assert_eq!(db.parsed_tables("j1"), Ok(vec![]));
        assert_eq!(db.parser_warnings("j1"), Ok(vec![]));
        assert_eq!(db.parsed_rows("j1", None, true, 0, 9), Ok(vec![]));
        let restored = ImportChange::Restored { session_id: "s" };
        db.change_import(&restored, &event("9")).unwrap();
        assert_eq!(db.analyses(None).unwrap().len(), 1);
        let close = CaseFileChange::Status {
            from: "OPEN",
            to: "CLOSED",
        };
        db.change(&close, &event("10")).unwrap();
        assert_eq!(started(&mut db, "j2", "11"), Err(StorageError::Conflict));
        assert_eq!(db.analyses(None).unwrap().len(), 1);
    }
}
