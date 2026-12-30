//! O que a pesquisa e a timeline precisam de saber dos ficheiros selados: o nome, as datas e o que se leu deles.
//!
//! Só conta o que está selado e não é de uma importação anulada. Um ficheiro é o seu lugar em `evidence_object`, como
//! no catálogo.

use std::collections::{HashMap, HashSet};

use rusqlite::OptionalExtension as _;

use super::{
    CaseDb, DocumentData, FileRecord, ImageRecord,
    backups::ORIGINAL,
    catalog::{SESSIONS, latest_identity},
    documents::{READING, reading},
    images::{FORMATS, image, image_columns},
};
use crate::connection::StorageError;

/// Um ficheiro, e quando mudou pela última vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatedFile {
    pub entry: i64,
    /// O nome serve. É o do telefone, se se conhece.
    pub named: bool,
    /// Num backup de iPhone já aberto é a data que ele diz, e nunca a da cópia. Senão, a que tinha na origem.
    pub modified_ms: Option<i64>,
}

/// As datas de uma imagem já lida. Sem o fuso não se sabe a hora em UTC, e `taken_ms` é `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatedImage {
    pub entry: i64,
    /// A câmara escreveu uma hora.
    pub taken: bool,
    pub taken_ms: Option<i64>,
    pub gps_ms: Option<i64>,
}

/// Um documento lido, ou um ZIP listado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadDocument {
    pub entry: i64,
    /// O do telefone, se se conhece.
    pub name: String,
    pub job_id: String,
    pub data: DocumentData,
}

/// Só dos backups destas importações. Com os `+`, lê-se a lista pela ordem do disco, e parte-se dos backups, que são
/// poucos, e não de cada ficheiro da importação.
fn backed_up_query() -> String {
    format!(
        "SELECT object_id, domain || '/' || path, modified_ms FROM backup_file
         WHERE lost = 0 AND +object_id IS NOT NULL AND +job_number IN (
           SELECT i.job_number FROM backup AS b JOIN job_input AS i ON i.job_number = b.job_number
           JOIN evidence_object AS e ON e.id = i.object_id
           WHERE i.role = 'DATABASE' AND +e.session_id IN {SESSIONS})
         ORDER BY id"
    )
}

/// As que pareciam imagens, e que o leitor não reconheceu. Uma que depois se identificou como outra coisa não é uma.
fn unrecognised_query() -> String {
    format!(
        "SELECT COUNT(*) FROM image AS i CROSS JOIN evidence_object AS e ON e.id = i.object_id
         WHERE i.state = 'UNKNOWN' AND e.state = 'SEALED' AND e.session_id IN {SESSIONS}
           AND NOT EXISTS (SELECT 1 FROM image AS n
                           WHERE n.object_id = i.object_id AND n.state <> 'UNREADABLE' AND n.id > i.id)
           AND COALESCE((SELECT f.format FROM file_identity AS f WHERE f.id = ({})), 'UNKNOWN')
             IN ('UNKNOWN', '{}')",
        latest_identity("i.object_id"),
        FORMATS.join("', '")
    )
}

/// Pela ordem em que entraram: um índice, que não tem tudo, obrigava a saltar de um lado para o outro da tabela.
fn files_query() -> String {
    format!(
        "SELECT rowid, id, source_path, plan_item_id FROM evidence_object NOT INDEXED
         WHERE state = 'SEALED' AND session_id IN {SESSIONS}"
    )
}

/// Quando cada ficheiro mudou, na origem. Só vem o que se sabe.
fn dates_query() -> String {
    format!(
        "SELECT t.id, t.descriptor_json ->> '$.modifiedAtMs' AS modified
         FROM plan AS p JOIN plan_item AS t ON t.plan_id = p.id
         WHERE p.session_id IN {SESSIONS} AND modified IS NOT NULL"
    )
}

/// O que se leu das imagens, da primeira leitura para a última. As que não eram imagens dizem-no.
const IMAGES: &str =
    "SELECT object_id, state IN ('READ', 'PARTIAL'), taken_raw IS NOT NULL, taken_ms, gps_ms
     FROM image WHERE state <> 'UNREADABLE' ORDER BY id";

fn documents_query(chosen: &str) -> String {
    format!(
        "SELECT {READING}, e.rowid, COALESCE({ORIGINAL}, e.source_path)
         FROM document AS d JOIN processing_job AS j ON j.number = d.job_number
         JOIN evidence_object AS e ON e.id = d.object_id
         WHERE e.state = 'SEALED' AND e.session_id IN {SESSIONS} AND d.state <> 'UNREADABLE' {chosen}
           AND NOT EXISTS (SELECT 1 FROM document AS n
                           WHERE n.object_id = d.object_id AND n.state <> 'UNREADABLE' AND n.id > d.id)"
    )
}

impl CaseDb {
    /// As importações que contam: só esta, ou todas.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn sessions(&self, session: Option<&str>) -> Result<Vec<String>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT id FROM ingest_session WHERE id IN {SESSIONS}"
        ))?;
        let found = found.query_map([session], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Passa por todos os ficheiros, com a data de cada um e se o nome serve.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn dated_files(
        &self,
        session: Option<&str>,
        serves: &dyn Fn(&str) -> bool,
        visit: &mut dyn FnMut(DatedFile),
    ) -> Result<(), StorageError> {
        // Junta-se aqui, como em [`CaseDb::files`]: procurar cada ficheiro na lista do backup demora mais.
        let mut backed_up: HashMap<String, (bool, Option<i64>)> = HashMap::new();
        let mut rows = self.connection.prepare(&backed_up_query())?;
        let mut rows = rows.query([session])?;
        while let Some(row) = rows.next()? {
            let name = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            backed_up.insert(row.get(0)?, (serves(name), row.get(2)?));
        }
        // O mesmo com o plano. São umas dezenas de bytes por ficheiro na memória, e só até ao fim.
        let mut dates: HashMap<String, i64> = HashMap::new();
        let mut rows = self.connection.prepare(&dates_query())?;
        let mut rows = rows.query([session])?;
        while let Some(row) = rows.next()? {
            dates.insert(row.get(0)?, row.get(1)?);
        }
        let mut rows = self.connection.prepare(&files_query())?;
        let mut rows = rows.query([session])?;
        while let Some(row) = rows.next()? {
            let id = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            let (named, modified_ms) = match backed_up.get(id) {
                Some(known) => *known,
                None => {
                    let path = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
                    let item = row.get_ref(3)?.as_str().map_err(rusqlite::Error::from)?;
                    (serves(path), dates.get(item).copied())
                }
            };
            visit(DatedFile {
                entry: row.get(0)?,
                named,
                modified_ms,
            });
        }
        Ok(())
    }

    /// Passa por todas as imagens já lidas.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn dated_images(
        &self,
        session: Option<&str>,
        visit: &mut dyn FnMut(DatedImage),
    ) -> Result<(), StorageError> {
        // Como em [`CaseDb::dated_files`]. A última leitura de cada uma fica no lugar das outras.
        let mut images: HashMap<String, Option<DatedImage>> = HashMap::new();
        let mut rows = self.connection.prepare(IMAGES)?;
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            let image = DatedImage {
                entry: 0,
                taken: row.get(2)?,
                taken_ms: row.get(3)?,
                gps_ms: row.get(4)?,
            };
            images.insert(row.get(0)?, row.get::<_, bool>(1)?.then_some(image));
        }
        if images.is_empty() {
            return Ok(());
        }
        let mut rows = self.connection.prepare(&files_query())?;
        let mut rows = rows.query([session])?;
        while let Some(row) = rows.next()? {
            let id = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            if let Some(Some(image)) = images.get(id) {
                visit(DatedImage {
                    entry: row.get(0)?,
                    ..*image
                });
            }
        }
        Ok(())
    }

    /// Quantas pareciam imagens, e o leitor não as reconheceu.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn unrecognised_images(&self, session: Option<&str>) -> Result<u64, StorageError> {
        let query = unrecognised_query();
        Ok(self
            .connection
            .query_row(&query, [session], |row| row.get(0))?)
    }

    /// Uma marca do que já se analisou e do que está anulado. Enquanto for a mesma, os ficheiros que já estavam selados
    /// têm os mesmos nomes e datas e, se `texts`, os mesmos textos. O que se sela depois não a muda, nem o que não muda
    /// a ordem, como identificar: senão, durante um trabalho longo nunca se via a página seguinte.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn revision(&self, texts: bool) -> Result<String, StorageError> {
        // Conta-se logo, com o trabalho ainda a meio.
        let tables = ["backup_file", "image", "document"];
        let newest: Vec<_> = tables[..if texts { 3 } else { 2 }]
            .iter()
            .map(|table| format!("COALESCE((SELECT MAX(id) FROM {table}), 0)"))
            .collect();
        let newest = newest.join(" || ':' || ");
        let query = format!(
            "SELECT {newest} || ':' || COALESCE((SELECT group_concat(number, ',') FROM (
                 SELECT rowid AS number FROM ingest_session WHERE voided_at IS NOT NULL ORDER BY rowid)), '')"
        );
        Ok(self.connection.query_row(&query, [], |row| row.get(0))?)
    }

    /// Os documentos de que se leu alguma coisa, cada um na última leitura; ou só o deste lugar.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn read_documents(
        &self,
        session: Option<&str>,
        entry: Option<i64>,
    ) -> Result<Vec<ReadDocument>, StorageError> {
        // O lugar é um número: não há nada para escapar.
        let chosen = entry.map_or(String::new(), |entry| format!("AND e.rowid = {entry}"));
        let mut found = self.connection.prepare(&documents_query(&chosen))?;
        let found = found.query_map([session], |row| {
            let (job_id, data) = reading(row)?;
            Ok(ReadDocument {
                entry: row.get(11)?,
                name: row.get(12)?,
                job_id,
                data,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O que uma imagem diz de si própria, na última vez que se leu.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn image(&self, entry: i64) -> Result<Option<ImageRecord>, StorageError> {
        let found = self.connection.query_row(
            &format!(
                "SELECT {} FROM evidence_object AS e JOIN image AS i ON i.object_id = e.id
                 WHERE e.rowid = ?1 AND i.state <> 'UNREADABLE' ORDER BY i.id DESC LIMIT 1",
                image_columns()
            ),
            [entry],
            image,
        );
        Ok(found.optional()?)
    }

    /// Os lugares dos ficheiros marcados.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn marked_entries(&self) -> Result<HashSet<i64>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT e.rowid FROM file_bookmark AS m JOIN evidence_object AS e ON e.id = m.object_id
             WHERE m.marked = 1 AND m.id = (SELECT MAX(id) FROM file_bookmark WHERE object_id = m.object_id)",
        )?;
        let found = found.query_map([], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O que se sabe dos ficheiros destes lugares, pela ordem em que entraram.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn files_at(&self, entries: Vec<i64>) -> Result<Vec<FileRecord>, StorageError> {
        self.file_page(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            FileData, ImageData, ImportChange, InputRole, NewBackupFile,
            analyses::tests::batch,
            files::tests::{KNOWN, STOPPED, UNREADABLE, identify, plan, sealed, start, stop},
            tests::{database, event},
        },
        *,
    };

    const S0: Option<&str> = Some("s0");

    fn dates(db: &CaseDb, session: Option<&str>) -> Vec<(String, bool, Option<i64>)> {
        let mut found = Vec::new();
        let serves = |name: &str| name.contains('a');
        db.dated_files(session, &serves, &mut |file| found.push(file))
            .unwrap();
        let named = |file: DatedFile| {
            let record = db.files_at(vec![file.entry]).unwrap().remove(0);
            (record.object_id, file.named, file.modified_ms)
        };
        let mut found: Vec<_> = found.into_iter().map(named).collect();
        found.sort();
        found
    }

    /// A data de um ficheiro de um backup é a que ele diz: a do plano é a de quando se copiou.
    #[test]
    fn a_file_of_a_backup_has_the_name_and_the_date_of_the_phone() {
        let (_folder, mut db) = database();
        let own = [
            ("/b/Manifest.db", 5),
            ("/b/01", 5),
            ("/b/02", 5),
            ("/b/a3", 5),
        ];
        sealed(&db, &[&own, &[("/x", 5)]]);
        db.connection
            .execute_batch(
                "DROP TRIGGER plan_item_no_change;
                 UPDATE plan_item SET descriptor_json = json_set(descriptor_json, '$.modifiedAtMs', 7)
                 WHERE id <> '1-0'",
            )
            .unwrap();
        let source = db.analysis_source("/b/Manifest.db").unwrap().unwrap();
        start(&mut db, "j1", &source, InputRole::Database);
        db.add_parsed("j1", &batch()).unwrap();
        db.add_backup("j1", "/b/01", None).unwrap();
        let entry = |row_id, object: &str, modified_ms| NewBackupFile {
            row_id,
            lost: false,
            domain: "HomeDomain".to_owned(),
            path: if row_id == 1 { "nota" } else { "x" }.to_owned(),
            folded: String::new(),
            object_id: Some(object.to_owned()),
            size_bytes: None,
            modified_ms,
            file_key: None,
        };
        let entries = [entry(1, "/b/02", Some(-5)), entry(2, "/b/a3", None)];
        db.add_backup_files("j1", &entries).unwrap();
        stop(&mut db, "j1", STOPPED);

        let one = |id: &str, named, date| (id.to_owned(), named, date);
        // `HomeDomain/` também tem um `a`.
        let mut expected = vec![
            one("/b/01", false, Some(7)),
            one("/b/02", true, Some(-5)),
            one("/b/Manifest.db", true, Some(7)),
            // Não a disse: não se mostra a da cópia como se fosse dela.
            one("/b/a3", true, None),
        ];
        assert_eq!(dates(&db, S0), expected);
        expected.push(one("/x", false, None));
        assert_eq!(dates(&db, None), expected);
        assert_eq!(db.sessions(None).unwrap(), ["s0", "s1"]);

        // Os nomes dos backups de outra importação, ou de uma anulada, nem se leem.
        let asked = |db: &CaseDb, session| {
            let names = std::cell::RefCell::new(Vec::new());
            let serves = |name: &str| {
                names.borrow_mut().push(name.to_owned());
                false
            };
            db.dated_files(session, &serves, &mut |_| ()).unwrap();
            names.into_inner()
        };
        assert_eq!(asked(&db, S0).len(), 4);
        assert_eq!(asked(&db, Some("s1")), ["/x"]);
        let voided = ImportChange::Voided {
            session_id: "s0",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert_eq!(asked(&db, None), ["/x"]);
    }

    /// O que se anulou, ou ficou em quarentena, não se encontra de maneira nenhuma.
    #[test]
    fn only_what_is_sealed_and_not_voided_is_found() {
        let (_folder, mut db) = database();
        sealed(
            &db,
            &[&[("a.jpg", 5), ("b.jpg", 5), ("c.jpg", 5)], &[("d", 5)]],
        );
        let image = |state: &str, taken_ms: Option<i64>| ImageData {
            state: state.to_owned(),
            taken_raw: (state == "READ").then(|| "x".to_owned()),
            taken_kind: (state == "READ").then(|| "ORIGINAL".to_owned()),
            taken_offset: taken_ms.map(|_| "Z".to_owned()),
            taken_ms,
            ..ImageData::default()
        };
        // Lê-se duas vezes: vale a última, menos se falhou.
        for (id, second) in [
            ("j1", image("READ", Some(1))),
            ("j2", image("UNREADABLE", None)),
        ] {
            let source = db.analysis_source("a.jpg").unwrap().unwrap();
            let all = ["b.jpg", "c.jpg"].map(|id| db.analysis_source(id).unwrap().unwrap().object);
            let source = super::super::AnalysisSource {
                more: all.into(),
                ..source
            };
            start(&mut db, id, &source, InputRole::Image);
            let images = [
                (0, image("READ", None)),
                (1, second),
                (2, image("UNKNOWN", None)),
            ];
            db.add_images(id, &images).unwrap();
            stop(&mut db, id, STOPPED);
        }
        let images = |db: &CaseDb| {
            let mut found = Vec::new();
            db.dated_images(None, &mut |image| found.push((image.taken, image.taken_ms)))
                .unwrap();
            found.sort_unstable();
            found
        };
        assert_eq!(images(&db), [(true, None), (true, Some(1))]);
        // A que o leitor não reconheceu não aparece, e conta-se.
        assert_eq!(db.unrecognised_images(None), Ok(1));
        assert_eq!(db.unrecognised_images(Some("s1")), Ok(0));
        assert_eq!(dates(&db, None).len(), 4);

        db.connection
            .execute_batch(
                "DROP TRIGGER evidence_object_no_update;
                 UPDATE evidence_object SET state = 'QUARANTINED', hash_value = NULL, size_bytes = NULL
                 WHERE id = 'b.jpg'",
            )
            .unwrap();
        assert_eq!(images(&db), [(true, None)]);
        assert_eq!(dates(&db, None).len(), 3);
        let voided = ImportChange::Voided {
            session_id: "s0",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert!(images(&db).is_empty() && dates(&db, S0).is_empty());
        assert_eq!(db.unrecognised_images(None), Ok(0));
        assert_eq!(dates(&db, None).len(), 1);
        assert_eq!(db.sessions(None).unwrap(), ["s1"]);
    }

    /// Só conta como imagem por reconhecer se o conteúdo não disser que é outra coisa.
    #[test]
    fn what_is_known_to_be_something_else_is_not_an_unrecognised_image() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("a.jpg", 5), ("b.jpg", 5), ("c.jpg", 5)]]);
        let source = db.image_source("s0", 100_000).unwrap().unwrap();
        start(&mut db, "j1", &source, InputRole::Image);
        let unknown = ImageData {
            state: "UNKNOWN".to_owned(),
            ..ImageData::default()
        };
        let images = [0, 1, 2].map(|at| (at, unknown.clone()));
        let before = db.revision(false).unwrap();
        db.add_images("j1", &images).unwrap();
        // O que já se leu conta, mesmo antes de o trabalho acabar.
        assert_ne!(db.revision(false).unwrap(), before);
        stop(&mut db, "j1", STOPPED);
        assert_eq!(db.unrecognised_images(None), Ok(3));
        let of = |format| FileData {
            format: Some(format),
            ..KNOWN
        };
        identify(&mut db, "j2", &[of("TEXT"), of("JPEG"), of("UNKNOWN")]);
        stop(&mut db, "j2", STOPPED);
        assert_eq!(db.unrecognised_images(None), Ok(2));
    }

    #[test]
    fn a_file_that_was_never_read_is_told_from_one_that_was_not_tried() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("a", 5), ("b", 5), ("c", 5)]]);
        let known = FileData {
            format: Some("PDF"),
            ..KNOWN
        };
        identify(&mut db, "j1", &[known, UNREADABLE]);
        stop(&mut db, "j1", STOPPED);
        let found = db.files_at(vec![1, 2, 3]).unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|file| (file.identity.is_some(), file.unreadable))
            .collect();
        assert_eq!(found, [(true, false), (false, true), (false, false)]);
    }

    /// Com centenas de milhares de ficheiros, só se lê do princípio ao fim o que se junta de uma vez na memória.
    #[test]
    fn nothing_is_read_whole_for_each_file() {
        let (_folder, db) = database();
        for query in [dates_query(), documents_query("")] {
            let plan = plan(&db, &query, &[""]);
            for table in [
                "SCAN e",
                "SCAN t",
                "SCAN n",
                "SCAN j",
                "SCAN evidence_object",
            ] {
                assert!(
                    !plan.lines().any(|line| line == table),
                    "{table} em:\n{plan}"
                );
            }
        }
        // Parte-se dos backups, e não de todos os ficheiros da importação.
        let backed_up = plan(&db, &backed_up_query(), &[""]);
        assert!(
            backed_up.contains("SEARCH e ") && !backed_up.contains("evidence_object_session"),
            "{backed_up}"
        );
        let one = plan(&db, &documents_query("AND e.rowid = 5"), &[""]);
        assert!(one.contains("SEARCH e USING INTEGER PRIMARY KEY"), "{one}");
    }
}
