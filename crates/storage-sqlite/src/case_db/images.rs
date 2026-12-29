//! O que as imagens dizem de si próprias, e as que falta ler.

use rusqlite::{OptionalExtension as _, Row, params};

use super::{
    CaseDb,
    analyses::{AnalysisSource, BesideRecord, SourceObject, VISIBLE},
    backups::ORIGINAL,
    catalog::{LATEST, SESSIONS, count_query, identified_query, jobs},
    files::{IN_ORDER, keyless},
};
use crate::connection::StorageError;

/// O fim do nome das imagens que o leitor de EXIF sabe abrir. O conteúdo só ele o vê.
pub(super) const ENDINGS: [&str; 11] = [
    ".jpg", ".jpeg", ".heic", ".heif", ".hif", ".avif", ".png", ".webp", ".tif", ".tiff", ".dng",
];
/// Os formatos que ele sabe abrir, quando o conteúdo já se conhece.
pub(super) const FORMATS: [&str; 6] = ["JPEG", "PNG", "WEBP", "TIFF", "HEIF", "AVIF"];
/// O que um objeto ocupa no pedido ao broker, sem contar com as chaves.
const ENTRY: usize = 160;

/// Se um ficheiro é uma imagem, pelo nome.
#[must_use]
pub fn is_image(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ENDINGS.iter().any(|end| name.ends_with(end))
}

/// Se o leitor de EXIF abre este formato.
#[must_use]
pub fn is_image_format(format: &str) -> bool {
    FORMATS.contains(&format)
}

/// Uma imagem, com o que dela se percebeu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageData {
    /// `READ`, `PARTIAL`, `UNKNOWN` ou `UNREADABLE`.
    pub state: String,
    pub format: Option<String>,
    pub tags: u32,
    pub taken_raw: Option<String>,
    pub taken_kind: Option<String>,
    pub taken_offset: Option<String>,
    pub taken_ms: Option<i64>,
    pub gps_ms: Option<i64>,
    pub place: Option<(f64, f64)>,
    pub altitude: Option<f64>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub software: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageRecord {
    pub object_id: String,
    pub path: String,
    /// Como em [`AnalysisSource`].
    pub original: Option<String>,
    /// O lugar dela na análise, a partir de zero.
    pub position: u32,
    pub data: ImageData,
}

/// Quantas imagens leu uma análise, e quantas dizem cada coisa.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImageCounts {
    pub total: u64,
    pub dated: u64,
    pub placed: u64,
    pub with_camera: u64,
    /// Lidas, e sem nenhum campo de EXIF.
    pub bare: u64,
    /// Não se leram, ou só em parte.
    pub damaged: u64,
}

/// As colunas de [`image`], com `i` como a imagem e `e` como o objeto.
pub(super) fn image_columns() -> String {
    format!(
        "e.id, e.source_path, {ORIGINAL} AS original, i.state, i.format, i.tags, i.taken_raw, i.taken_kind,
         i.taken_offset, i.taken_ms, i.gps_ms, i.latitude, i.longitude, i.altitude, i.make, i.model, i.software,
         i.position"
    )
}

pub(super) fn image(row: &Row<'_>) -> Result<ImageRecord, rusqlite::Error> {
    let latitude: Option<f64> = row.get(11)?;
    Ok(ImageRecord {
        object_id: row.get(0)?,
        path: row.get(1)?,
        original: row.get(2)?,
        position: row.get(17)?,
        data: ImageData {
            state: row.get(3)?,
            format: row.get(4)?,
            tags: row.get(5)?,
            taken_raw: row.get(6)?,
            taken_kind: row.get(7)?,
            taken_offset: row.get(8)?,
            taken_ms: row.get(9)?,
            gps_ms: row.get(10)?,
            place: latitude.zip(row.get(12)?),
            altitude: row.get(13)?,
            make: row.get(14)?,
            model: row.get(15)?,
            software: row.get(16)?,
        },
    })
}

/// Se ainda ninguém a leu, e há com que a ler.
const UNREAD: &str = "NOT named.keyless AND NOT EXISTS (SELECT 1 FROM image AS i
                       WHERE i.object_id = named.id AND i.state <> 'UNREADABLE')";

/// As imagens seladas de uma importação: pelo conteúdo, se já se sabe o que é, e senão pelo nome que tinham no
/// telefone. `known` é o formato, se é o conteúdo que o diz. `keyless` diz que é de um backup cifrado que não tem a
/// chave dela: não se pode ler, e não é o cofre que está estragado.
pub(super) fn sealed(select: &str, endings: &[&str], formats: &[&str]) -> String {
    let endings: Vec<_> = endings
        .iter()
        .map(|end| format!("name GLOB '*{end}'"))
        .collect();
    let endings = endings.join(" OR ");
    let formats: Vec<_> = formats.iter().map(|format| format!("'{format}'")).collect();
    let formats = formats.join(", ");
    let by_name = |files: &str| {
        format!(
            "SELECT id, NULL, {} FROM (
               SELECT e.id AS id, e.size_bytes AS size, lower(COALESCE({ORIGINAL}, e.source_path)) AS name
               FROM {files}) AS own
             WHERE {endings}",
            keyless("own.id", "own.size")
        )
    };
    let unknown = by_name(
        "content CROSS JOIN evidence_object AS e ON e.id = content.object_id
         WHERE content.format = 'UNKNOWN'",
    );
    // Os ficheiros da importação só se percorrem se faltar identificar algum: a comparação faz-se uma vez, antes.
    let unidentified = by_name(&format!(
        "{IN_ORDER}
         WHERE e.state = 'SEALED' AND e.session_id IN {SESSIONS} AND ({}) > ({})
           AND e.id NOT IN (SELECT object_id FROM content)",
        count_query(),
        identified_query()
    ));
    format!(
        "WITH content AS (
           SELECT i.object_id, i.format FROM file_identity AS i
           WHERE i.job_number IN ({}) AND {LATEST}),
         named (id, known, keyless) AS (
           SELECT object_id, format, 0 FROM content WHERE format IN ({formats})
           UNION ALL {unknown}
           UNION ALL {unidentified})
         SELECT {select} FROM named",
        jobs()
    )
}

/// As imagens de um pedido ao broker, até não caber mais nenhuma.
pub(super) struct Request {
    first: Option<AnalysisSource>,
    size: usize,
    most: usize,
    last_keys: Option<String>,
}

impl Request {
    pub(super) const fn new(most: usize) -> Self {
        Self {
            first: None,
            size: 0,
            most,
            last_keys: None,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.first.as_ref().map_or(0, |first| first.more.len() + 1)
    }

    /// `false` se já não cabe. A primeira cabe sempre.
    pub(super) fn add(&mut self, source: AnalysisSource) -> bool {
        self.size += ENTRY;
        if let Some(cipher) = &source.object.cipher {
            self.size += cipher.file_key.len();
            // Só se enviam quando mudam.
            if self.last_keys.as_ref() != Some(&cipher.keys) {
                self.size += cipher.keys.len();
                self.last_keys = Some(cipher.keys.clone());
            }
        }
        match &mut self.first {
            None => self.first = Some(source),
            Some(_) if self.size > self.most => return false,
            Some(first) => first.more.push(source.object),
        }
        true
    }

    pub(super) fn into_source(self) -> Option<AnalysisSource> {
        self.first
    }
}

impl CaseDb {
    /// Quantas imagens tem uma importação, e quantas delas falta ler. As que não têm chave não contam: dizem-se nos
    /// totais dos ficheiros.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn import_images(&self, session_id: &str) -> Result<(u64, u64), StorageError> {
        let query = sealed(
            &format!("COUNT(*) FILTER (WHERE NOT named.keyless), COUNT(*) FILTER (WHERE {UNREAD})"),
            &ENDINGS,
            &FORMATS,
        );
        Ok(self
            .connection
            .query_row(&query, [session_id], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    /// As próximas imagens por ler de uma importação, as que couberem em `most` bytes de um pedido ao
    /// broker. `None` se não falta nenhuma. São todas escolhidas pelo conteúdo, ou todas pelo nome: a custódia
    /// diz qual foi.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn image_source(
        &self,
        session_id: &str,
        most: usize,
    ) -> Result<Option<AnalysisSource>, StorageError> {
        // As que já falharam ficam para o fim: podiam ocupar o pedido todo, e as outras nunca se liam.
        let query = format!(
            "{} WHERE {UNREAD} ORDER BY EXISTS (SELECT 1 FROM image AS i WHERE i.object_id = named.id),
               known IS NULL, id",
            sealed("id, known", &ENDINGS, &FORMATS)
        );
        let mut found = self.connection.prepare(&query)?;
        let found = found.query_map([session_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        let mut batch = Request::new(most);
        for image in found {
            let (id, format) = image?;
            if batch
                .first
                .as_ref()
                .is_some_and(|first| first.format.is_some() != format.is_some())
            {
                break;
            }
            let Some(source) = self.object(&id, format)? else {
                continue;
            };
            if !batch.add(source) {
                break;
            }
        }
        Ok(batch.into_source())
    }

    /// Um objeto selado, sem nada do que possa estar ao lado.
    pub(super) fn object(
        &self,
        object_id: &str,
        format: Option<String>,
    ) -> Result<Option<AnalysisSource>, StorageError> {
        let found = self.connection.query_row(
            "SELECT hash_value, size_bytes, source_path FROM evidence_object WHERE id = ?1",
            [object_id],
            |row| Ok((row.get(0)?, row.get::<_, u64>(1)?, row.get(2)?)),
        );
        let Some((sha256, size_bytes, path)) = found.optional()? else {
            return Ok(None);
        };
        let entry = self.backup_entry(object_id)?;
        Ok(Some(AnalysisSource {
            path,
            object: SourceObject {
                object_id: object_id.to_owned(),
                sha256,
                size_bytes,
                // De um ficheiro vazio não há nada para decifrar.
                cipher: entry
                    .as_ref()
                    .and_then(|entry| entry.cipher.clone())
                    .filter(|_| size_bytes > 0),
            },
            more: Vec::new(),
            wal: BesideRecord::None,
            journal: BesideRecord::None,
            original_recovered: entry.as_ref().is_some_and(|entry| entry.lost),
            original: entry.map(|entry| entry.name()),
            manifest: None,
            format,
        }))
    }

    /// Escreve o que se percebeu de cada imagem, com o lugar dela na análise.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr, ou se não recebeu essa imagem; ou
    /// se a escrita falhar.
    pub fn add_images(
        &mut self,
        id: &str,
        images: &[(u32, ImageData)],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO image (job_number, object_id, state, format, tags, taken_raw, taken_kind,
                   taken_offset, taken_ms, gps_ms, latitude, longitude, altitude, make, model, software, position)
                 SELECT i.job_number, i.object_id, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                        ?15, ?16, i.position
                 FROM processing_job AS j JOIN job_input AS i ON i.job_number = j.number
                 WHERE j.id = ?1 AND j.status = 'RUNNING' AND i.role = 'IMAGE' AND i.position = ?2",
            )?;
            for (position, image) in images {
                super::imports::one(insert.execute(params![
                    id,
                    position,
                    image.state,
                    image.format,
                    image.tags,
                    image.taken_raw,
                    image.taken_kind,
                    image.taken_offset,
                    image.taken_ms,
                    image.gps_ms,
                    image.place.map(|(latitude, _)| latitude),
                    image.place.map(|(_, longitude)| longitude),
                    image.altitude,
                    image.make,
                    image.model,
                    image.software,
                ])?)?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// Quantas imagens leu uma análise. Zero se não era uma análise de imagens.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn image_counts(&self, id: &str) -> Result<ImageCounts, StorageError> {
        Ok(self.connection.query_row(
            &format!(
                "SELECT COUNT(*), COUNT(taken_raw), COUNT(latitude), COUNT(COALESCE(make, model)),
                        COUNT(*) FILTER (WHERE state = 'READ' AND tags = 0),
                        COUNT(*) FILTER (WHERE state <> 'READ')
                 FROM image WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)"
            ),
            [id],
            |row| {
                Ok(ImageCounts {
                    total: row.get(0)?,
                    dated: row.get(1)?,
                    placed: row.get(2)?,
                    with_camera: row.get(3)?,
                    bare: row.get(4)?,
                    damaged: row.get(5)?,
                })
            },
        )?)
    }

    /// Uma página das imagens de uma análise: primeiro as que dizem onde ou quando, pelo caminho.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn images(
        &self,
        id: &str,
        skip: u32,
        limit: u32,
    ) -> Result<Vec<ImageRecord>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT {}
             FROM image AS i JOIN evidence_object AS e ON e.id = i.object_id
             WHERE i.job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             ORDER BY latitude IS NULL, taken_raw IS NULL, tags = 0,
                      COALESCE(original, e.source_path), i.id
             LIMIT ?3 OFFSET ?2",
            image_columns()
        ))?;
        let found = found.query_map(params![id, skip, limit], image)?;
        Ok(found.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::{
        super::{
            FileData, InputRole, MIGRATIONS,
            files::tests::{KNOWN, STOPPED, sealed, start, stop},
            tests::database,
        },
        *,
    };

    /// O conteúdo, quando se conhece, mostra as imagens que o nome esconde e tira as que não o são.
    #[test]
    fn what_is_known_of_the_content_says_which_are_images() {
        let (_folder, mut db) = database();
        sealed(
            &db,
            &[&[
                ("/a", 5),
                ("/b.jpg", 5),
                ("/c.jpg", 5),
                ("/d", 5),
                ("/e.png", 5),
                ("/f.jpg", 5),
            ]],
        );
        let next = |db: &CaseDb| {
            let source = db.image_source("s0", 100_000).unwrap().unwrap();
            let all = std::iter::once(&source.object).chain(&source.more);
            let all: Vec<_> = all.map(|object| object.object_id.clone()).collect();
            (all, source)
        };
        assert_eq!(db.import_images("s0"), Ok((4, 4)));
        assert_eq!(next(&db).0, ["/b.jpg", "/c.jpg", "/e.png", "/f.jpg"]);

        let files = db.file_source("s0", None, 5, 100_000).unwrap().unwrap();
        start(&mut db, "j1", &files, InputRole::File);
        let of = |format| FileData {
            format: Some(format),
            ..KNOWN
        };
        let found = ["JPEG", "SQLITE", "UNKNOWN", "PDF", "PNG"].map(of);
        let found: Vec<_> = (0..).zip(found).collect();
        db.add_files("j1", &found).unwrap();
        stop(&mut db, "j1", STOPPED);

        // Primeiro as que o conteúdo diz, e à parte as que só têm o nome.
        assert_eq!(db.import_images("s0"), Ok((4, 4)));
        let (first, source) = next(&db);
        assert_eq!(first, ["/a", "/e.png"]);
        assert_eq!(source.format.as_deref(), Some("JPEG"));
        start(&mut db, "j2", &source, InputRole::Image);
        let read = ImageData {
            state: "READ".to_owned(),
            ..ImageData::default()
        };
        db.add_images("j2", &[(0, read.clone()), (1, read)])
            .unwrap();
        stop(&mut db, "j2", STOPPED);
        assert_eq!(db.import_images("s0"), Ok((4, 2)));
        let (rest, source) = next(&db);
        assert_eq!(rest, ["/c.jpg", "/f.jpg"]);
        assert_eq!(source.format, None);
    }

    /// As análises já feitas guardam as suas fontes quando a tabela muda, e as regras dela voltam.
    #[test]
    fn earlier_analyses_keep_their_sources() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        let (before, after) = MIGRATIONS.split_at(11);
        for migration in before {
            db.execute_batch(migration).unwrap();
        }
        db.execute_batch(
            "DROP TRIGGER job_input_once;
             INSERT INTO job_input (job_number, role, object_id)
               VALUES (1, 'DATABASE', 'a'), (1, 'WAL', 'b'), (2, 'DATABASE', 'a');",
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
        assert_eq!(found, ["1DATABASE0a", "1WAL0b", "2DATABASE0a"]);
        for change in [
            "UPDATE job_input SET object_id = 'c'",
            "DELETE FROM job_input",
            "INSERT INTO job_input VALUES (3, 'DATABASE', 0, 'a')",
        ] {
            let refused = db.execute_batch(change).unwrap_err();
            assert!(refused.to_string().contains("does not change"), "{change}");
        }
    }
}
