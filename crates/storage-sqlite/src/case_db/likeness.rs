//! As imagens parecidas do caso: o resumo de cada uma, as que falta resumir e as que estão perto de uma escolhida.

use rusqlite::{OptionalExtension as _, params};
use serde_json::json;

use super::{
    CaseDb,
    analyses::AnalysisSource,
    backups::ORIGINAL,
    catalog::{count_query, identified_query, jobs},
    images,
};
use crate::connection::StorageError;

/// O que o conversor também sabe abrir, e o leitor de EXIF não.
const ENDINGS: [&str; 2] = [".gif", ".bmp"];
const FORMATS: [&str; 2] = ["GIF", "BMP"];

/// O que se percebeu de uma imagem: `state` diz porque não há resumo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Likeness {
    /// `READ`, `FLAT`, `UNSUPPORTED`, `DAMAGED`, `TOO_LARGE`, `FAILED` ou `UNREADABLE`.
    pub state: &'static str,
    /// Só se é `READ`.
    pub hash: Option<u64>,
}

/// Quantas imagens do caso se podem comparar, e porque não as outras.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LikenessTotals {
    /// Pelo estado, como em [`Likeness`], sem as que não se leram.
    pub states: Vec<(String, u64)>,
    /// As que falta resumir, com as `unreadable`.
    pub pending: u64,
    /// Já se tentaram, e não se conseguiram ler.
    pub unreadable: u64,
    /// De um backup cifrado que não tem a chave delas: não se podem ler, e não faltam.
    pub keyless: u64,
    /// Ficheiros por identificar: podem ser imagens com outro nome.
    pub unidentified: u64,
    /// O que falta à escolhida, se ainda não tem estado.
    pub chosen: Untried,
}

/// Uma imagem que ninguém tentou comparar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Untried {
    /// Falta resumi-la.
    Pending,
    /// Como em [`LikenessTotals::keyless`].
    NoKey,
    /// Nem o conteúdo nem o nome dizem que é uma das imagens que se comparam.
    #[default]
    NotAnImage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimilarImage {
    /// Bits diferentes.
    pub distance: u32,
    /// O mesmo SHA-256 e o mesmo tamanho. Só isto diz que é a mesma.
    pub identical: bool,
    pub object_id: String,
    pub path: String,
    /// Como em [`AnalysisSource`].
    pub original: Option<String>,
    pub session_id: String,
    /// A descrição e a data da importação.
    pub source: String,
    pub imported_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SimilarPage {
    /// O estado da escolhida. `None` se ainda não se tentou.
    pub state: Option<String>,
    /// Quantas são ao todo.
    pub total: u64,
    /// Quantas imagens do caso têm resumo, com a escolhida: se mudar entre duas páginas, a lista já é outra. Zero se a
    /// escolhida não o tem.
    pub compared: u64,
    pub images: Vec<SimilarImage>,
}

/// Se falta resumir a imagem `named`, e há com que a ler. `?2` é o algoritmo.
const PENDING: &str = "NOT named.keyless AND NOT EXISTS (SELECT 1 FROM image_likeness AS l
                       WHERE l.object_id = named.id AND l.algorithm = ?2 AND l.state <> 'UNREADABLE')";

fn sealed(select: &str) -> String {
    let endings: Vec<_> = images::ENDINGS.iter().chain(&ENDINGS).copied().collect();
    let formats: Vec<_> = images::FORMATS.iter().chain(&FORMATS).copied().collect();
    images::sealed(select, &endings, &formats)
}

/// Pela ordem em que entraram no caso, a seguir a `?3`: as de uma importação vêm juntas.
fn source_query() -> String {
    format!(
        "{} CROSS JOIN evidence_object AS e ON e.id = named.id
         WHERE {PENDING} AND e.rowid > COALESCE((SELECT rowid FROM evidence_object WHERE id = ?3), 0)
         ORDER BY e.rowid",
        sealed("named.id, e.session_id")
    )
}

/// `?3` é a escolhida.
fn pending_query() -> String {
    sealed(&format!(
        "COUNT(*) FILTER (WHERE {PENDING}),
         COUNT(*) FILTER (WHERE {PENDING} AND EXISTS (
           SELECT 1 FROM image_likeness AS l
           WHERE l.object_id = named.id AND l.algorithm = ?2 AND l.state = 'UNREADABLE')),
         COUNT(*) FILTER (WHERE named.keyless),
         COUNT(*) FILTER (WHERE named.id = ?3 AND {PENDING}),
         COUNT(*) FILTER (WHERE named.id = ?3 AND named.keyless)"
    ))
}

fn states_query() -> String {
    format!(
        "SELECT state, COUNT(*) FROM image_likeness
         WHERE job_number IN ({}) AND algorithm = ?2 AND state <> 'UNREADABLE' GROUP BY state",
        jobs()
    )
}

/// Todos os resumos do caso: são poucos bytes cada um, e percorrê-los é mais simples do que um índice próprio.
fn hashes_query() -> String {
    format!(
        "SELECT id, hash FROM image_likeness WHERE job_number IN ({}) AND algorithm = ?2 AND state = 'READ'",
        jobs()
    )
}

/// `?1` são as linhas, numa lista em JSON, pela ordem em que se mostram; `?2` é a escolhida.
fn page_query() -> String {
    format!(
        "SELECT e.id, e.source_path, {ORIGINAL}, s.id, s.source_description, s.created_at,
                (e.hash_value, e.size_bytes) = (own.hash_value, own.size_bytes)
         FROM json_each(?1) AS p CROSS JOIN image_likeness AS l ON l.id = p.value
         CROSS JOIN evidence_object AS e ON e.id = l.object_id
         CROSS JOIN ingest_session AS s ON s.id = e.session_id
         CROSS JOIN evidence_object AS own ON own.id = ?2
         ORDER BY p.key"
    )
}

/// Corre em cada abertura do caso. São duas condições, e não um `OR`, que faria ler a tabela inteira por cada linha;
/// o `+` faz procurar pela imagem, e não por todas as ilegíveis da análise.
const LEFT_QUERY: &str = "SELECT j.id FROM processing_job AS j
     WHERE j.parser_name = 'likeness' AND j.status = 'RUNNING' AND j.parser_version = ?2
       AND EXISTS (
         SELECT 1 FROM parsed_row AS r
         JOIN job_input AS i ON i.job_number = r.job_number AND i.role = 'FILE' AND i.position = r.row_number - 1
         WHERE r.job_number = j.number AND r.table_position = 0 AND r.lost = 0
           AND NOT EXISTS (SELECT 1 FROM image_likeness AS l
                           WHERE l.object_id = i.object_id AND l.algorithm = ?1 AND l.state <> 'UNREADABLE')
           AND NOT EXISTS (SELECT 1 FROM image_likeness AS l
                           WHERE l.object_id = i.object_id AND l.algorithm = ?1 AND l.state = 'UNREADABLE'
                             AND +l.job_number = j.number))
     ORDER BY j.number";

impl CaseDb {
    /// As próximas imagens do caso por resumir, a seguir a `after`: até `most`, até `bytes` de um pedido ao broker, e
    /// todas da mesma importação. `None` se não falta nenhuma.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn likeness_source(
        &self,
        algorithm: &str,
        after: Option<&str>,
        most: usize,
        bytes: usize,
    ) -> Result<Option<AnalysisSource>, StorageError> {
        let mut found = self.connection.prepare(&source_query())?;
        let mut found = found.query(params![None::<&str>, algorithm, after])?;
        let mut session: Option<String> = None;
        let mut batch = images::Request::new(bytes);
        while batch.count() < most
            && let Some(row) = found.next()?
        {
            let own: String = row.get(1)?;
            if *session.get_or_insert_with(|| own.clone()) != own {
                break;
            }
            let id: String = row.get(0)?;
            if let Some(source) = self.object(&id, None)?
                && !batch.add(source)
            {
                break;
            }
        }
        Ok(batch.into_source())
    }

    /// Quantas imagens do caso falta resumir.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn likeness_pending(&self, algorithm: &str) -> Result<u64, StorageError> {
        Ok(self.waiting(algorithm, "")?.pending)
    }

    /// Os totais, menos os que não são das que faltam.
    fn waiting(&self, algorithm: &str, object_id: &str) -> Result<LikenessTotals, StorageError> {
        let found = params![None::<&str>, algorithm, object_id];
        let counts = self.connection.query_row(&pending_query(), found, |row| {
            let chosen: (bool, bool) = (row.get(3)?, row.get(4)?);
            Ok(LikenessTotals {
                pending: row.get(0)?,
                unreadable: row.get(1)?,
                keyless: row.get(2)?,
                chosen: match chosen {
                    (true, _) => Untried::Pending,
                    (_, true) => Untried::NoKey,
                    _ => Untried::NotAnImage,
                },
                ..LikenessTotals::default()
            })
        });
        Ok(counts?)
    }

    /// Quantas imagens se podem comparar, porque não as outras, e o que falta a `object_id`. Percorre os nomes do caso:
    /// demora muito mais do que comparar.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn likeness_totals(
        &self,
        algorithm: &str,
        object_id: &str,
    ) -> Result<LikenessTotals, StorageError> {
        let mut states = self.connection.prepare(&states_query())?;
        let states = states.query_map(params![None::<&str>, algorithm], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        let states = states.collect::<Result<_, _>>()?;
        let count = |query: &str| -> Result<u64, StorageError> {
            Ok(self
                .connection
                .query_row(query, [None::<&str>], |row| row.get(0))?)
        };
        let sealed = count(&count_query())?;
        Ok(LikenessTotals {
            states,
            unidentified: sealed.saturating_sub(count(&identified_query())?),
            ..self.waiting(algorithm, object_id)?
        })
    }

    /// As análises destas que ficaram sem fim, porque a aplicação morreu, e têm imagens que ninguém resumiu ainda. Só as
    /// desta versão do parser: as linhas não dizem o algoritmo, e as de outra podiam ficar com o nome do atual.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn likeness_left(
        &self,
        algorithm: &str,
        parser_version: &str,
    ) -> Result<Vec<String>, StorageError> {
        let mut found = self.connection.prepare(LEFT_QUERY)?;
        let found = found.query_map([algorithm, parser_version], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O lugar a seguir à última imagem que esta análise já escreveu.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn likeness_next(&self, id: &str) -> Result<u32, StorageError> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM image_likeness
             WHERE job_number = (SELECT number FROM processing_job WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?)
    }

    /// Escreve o que se percebeu de cada imagem, com o lugar dela na análise. Salta as que outra análise já resumiu.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se não for uma análise destas a correr, ou se não recebeu essa imagem; ou se a
    /// escrita falhar.
    pub fn add_likeness(
        &mut self,
        id: &str,
        algorithm: &str,
        images: &[(u32, Likeness)],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO image_likeness (job_number, object_id, position, state, algorithm, hash)
                 SELECT i.job_number, i.object_id, i.position, ?3, ?4, ?5
                 FROM processing_job AS j JOIN job_input AS i ON i.job_number = j.number
                 WHERE j.id = ?1 AND j.status = 'RUNNING' AND j.parser_name = 'likeness'
                   AND i.role = 'FILE' AND i.position = ?2",
            )?;
            let mut known = transaction.prepare(
                "SELECT EXISTS (
                   SELECT 1 FROM processing_job AS j JOIN job_input AS i ON i.job_number = j.number
                   JOIN image_likeness AS l ON l.object_id = i.object_id
                   WHERE j.id = ?1 AND i.role = 'FILE' AND i.position = ?2 AND l.algorithm = ?3
                     AND l.state <> 'UNREADABLE' AND l.job_number <> j.number)",
            )?;
            for (position, image) in images {
                if known.query_row(params![id, position, algorithm], |row| row.get(0))? {
                    continue;
                }
                super::imports::one(insert.execute(params![
                    id,
                    position,
                    image.state,
                    algorithm,
                    image.hash.map(u64::cast_signed),
                ])?)?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// Até onde uma análise resumiu sem falhar nenhuma: quantas, e a última. `None` se nem a primeira.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn likeness_done(&self, id: &str) -> Result<Option<(usize, String)>, StorageError> {
        self.done(id, "image_likeness")
    }

    /// As imagens do caso que diferem desta em `limit` bits ou menos, das mais parecidas para as menos. `None` se não
    /// é um ficheiro selado de uma importação que conte.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn similar_images(
        &self,
        algorithm: &str,
        object_id: &str,
        limit: u32,
        skip: usize,
        most: usize,
    ) -> Result<Option<SimilarPage>, StorageError> {
        let own = self.connection.query_row(
            "SELECT l.id, l.state, l.hash FROM evidence_object AS e
             JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
             LEFT JOIN image_likeness AS l ON l.object_id = e.id AND l.algorithm = ?2
             WHERE e.id = ?1 AND e.state = 'SEALED' ORDER BY l.state = 'UNREADABLE', l.id LIMIT 1",
            [object_id, algorithm],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            },
        );
        let Some((own, state, hash)) = own.optional()? else {
            return Ok(None);
        };
        let mut page = SimilarPage {
            state,
            ..SimilarPage::default()
        };
        let Some(hash) = hash else {
            return Ok(Some(page));
        };
        let mut near: Vec<(u32, i64)> = Vec::new();
        let mut rows = self.connection.prepare(&hashes_query())?;
        let mut rows = rows.query(params![None::<&str>, algorithm])?;
        while let Some(row) = rows.next()? {
            let (id, other): (i64, i64) = (row.get(0)?, row.get(1)?);
            page.compared += 1;
            let distance = (hash ^ other).count_ones();
            if distance <= limit && Some(id) != own {
                near.push((distance, id));
            }
        }
        near.sort_unstable();
        page.total = near.len() as u64;
        let shown: Vec<_> = near.into_iter().skip(skip).take(most).collect();
        let ids: Vec<_> = shown.iter().map(|(_, id)| *id).collect();
        let mut rows = self.connection.prepare(&page_query())?;
        let rows = rows.query_map([&json!(ids).to_string(), object_id], |row| {
            Ok(SimilarImage {
                distance: 0,
                object_id: row.get(0)?,
                path: row.get(1)?,
                original: row.get(2)?,
                session_id: row.get(3)?,
                source: row.get(4)?,
                imported_at: row.get(5)?,
                identical: row.get(6)?,
            })
        })?;
        for (row, (distance, _)) in rows.zip(shown) {
            page.images.push(SimilarImage { distance, ..row? });
        }
        Ok(Some(page))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::{
        super::{
            AnalysisChange, ImportChange, InputRole, NewAnalysis,
            files::tests::{STOPPED, sealed, stop},
            tests::{database, event},
        },
        *,
    };

    const NAME: &str = "TESTE-1";

    const fn read(hash: u64) -> Likeness {
        Likeness {
            state: "READ",
            hash: Some(hash),
        }
    }

    const fn without(state: &'static str) -> Likeness {
        Likeness { state, hash: None }
    }

    fn next(db: &CaseDb, after: Option<&str>, most: usize) -> Vec<String> {
        let found = db.likeness_source(NAME, after, most, 100_000).unwrap();
        found.map_or(Vec::new(), |source| {
            let all = std::iter::once(source.object).chain(source.more);
            all.map(|object| object.object_id).collect()
        })
    }

    fn start(db: &mut CaseDb, id: &str, parser_name: &str) {
        let source = db.likeness_source(NAME, None, 100, 100_000);
        let analysis = NewAnalysis {
            id,
            parser_name,
            parser_version: "1",
            module_hash: "x",
            role: InputRole::File,
            source: &source.unwrap().unwrap(),
        };
        db.change_analysis(&AnalysisChange::Started(analysis), &event(id))
            .unwrap();
    }

    /// Resume as que faltam da primeira importação que as tenha, com estes resultados pela ordem.
    fn compare(db: &mut CaseDb, id: &str, found: &[Likeness]) {
        start(db, id, "likeness");
        let found: Vec<_> = (0..).zip(found.iter().copied()).collect();
        db.add_likeness(id, NAME, &found).unwrap();
        stop(db, id, STOPPED);
    }

    /// O identificador, a distância e se é a mesma.
    fn near(db: &CaseDb, object: &str) -> Vec<(String, u32, bool)> {
        let page = db.similar_images(NAME, object, 10, 0, 100);
        let images = page.unwrap().unwrap().images.into_iter();
        images
            .map(|image| (image.object_id, image.distance, image.identical))
            .collect()
    }

    /// SIM-001: cada pedido leva só imagens de uma importação, pela ordem em que entraram, e só até se resumirem.
    #[test]
    fn images_wait_until_they_have_a_hash() {
        let (_folder, mut db) = database();
        sealed(
            &db,
            &[
                &[("c.jpg", 5), ("a.HEIC", 5), ("nota.txt", 5), ("b.gif", 5)],
                &[("d.bmp", 5)],
            ],
        );
        assert_eq!(next(&db, None, 9), ["c.jpg", "a.HEIC", "b.gif"]);
        assert_eq!(next(&db, None, 2), ["c.jpg", "a.HEIC"]);
        assert_eq!(next(&db, Some("a.HEIC"), 9), ["b.gif"]);
        assert_eq!(next(&db, Some("b.gif"), 9), ["d.bmp"]);
        assert!(next(&db, Some("d.bmp"), 9).is_empty());
        let small = db.likeness_source(NAME, None, 9, 320).unwrap().unwrap();
        assert_eq!(small.more.len(), 1);

        let found = [read(1), without("UNSUPPORTED"), without("UNREADABLE")];
        compare(&mut db, "j1", &found);
        assert_eq!(db.likeness_done("j1"), Ok(Some((3, "b.gif".to_owned()))));
        // Só o que não se leu volta.
        assert_eq!(next(&db, None, 9), ["b.gif"]);
        let totals = db.likeness_totals(NAME, "").unwrap();
        assert_eq!((totals.pending, totals.unreadable), (2, 1));
        assert_eq!(totals.unidentified, 5);
        for (id, chosen) in [
            ("d.bmp", Untried::Pending),
            ("nota.txt", Untried::NotAnImage),
            ("de outro caso", Untried::NotAnImage),
        ] {
            assert_eq!(db.likeness_totals(NAME, id).unwrap().chosen, chosen, "{id}");
        }
        let mut states = totals.states;
        states.sort();
        let count = |state: &str| (state.to_owned(), 1);
        assert_eq!(states, [count("READ"), count("UNSUPPORTED")]);
        // Outro algoritmo começa do princípio, e não se compara com este.
        assert_eq!(db.likeness_pending("TESTE-2"), Ok(4));
        let other = db.similar_images("TESTE-2", "c.jpg", 64, 0, 9);
        assert_eq!(other, Ok(Some(SimilarPage::default())));

        compare(&mut db, "j2", &[without("UNREADABLE")]);
        assert_eq!(db.likeness_pending(NAME), Ok(2));
        compare(&mut db, "j3", &[read(1)]);
        assert_eq!(db.likeness_pending(NAME), Ok(1));
        let found = near(&db, "b.gif");
        assert_eq!(found, [("c.jpg".to_owned(), 0, true)]);
    }

    /// SIM-001: das mais perto para as mais longe, e só o SHA-256 diz que é a mesma.
    #[test]
    fn near_images_come_first_and_only_the_same_bytes_are_identical() {
        let (_folder, mut db) = database();
        // Nos testes o hash é sempre o mesmo: é o tamanho que os distingue.
        let files = [
            ("a.jpg", 5),
            ("b.jpg", 5),
            ("c.jpg", 6),
            ("d.jpg", 7),
            ("e.jpg", 8),
            ("f.jpg", 9),
        ];
        sealed(&db, &[&files, &[("g.jpg", 5)]]);
        let high = 1 << 63;
        let found = [
            read(high),
            read(high | 0b11),
            read(high),
            read(high | 0x3ff),
            read(high | 0x7ff),
            without("FLAT"),
        ];
        compare(&mut db, "j1", &found);
        compare(&mut db, "j2", &[read(high | 1)]);
        let of = |id: &str, distance, same| (id.to_owned(), distance, same);
        let expected = [
            of("c.jpg", 0, false),
            of("g.jpg", 1, true),
            of("b.jpg", 2, true),
            of("d.jpg", 10, false),
        ];
        assert_eq!(near(&db, "a.jpg"), expected);
        let page = |skip, most| {
            let page = db.similar_images(NAME, "a.jpg", 10, skip, most);
            page.unwrap().unwrap()
        };
        assert_eq!((page(1, 2).total, page(1, 2).images.len()), (4, 2));
        assert_eq!(page(1, 2).compared, 6);
        assert_eq!(page(1, 1).images[0].object_id, "g.jpg");
        assert_eq!(page(1, 1).images[0].session_id, "s1");
        assert!(page(9, 9).images.is_empty());
        // Lisa: não se compara, e diz-se porquê.
        let flat = db.similar_images(NAME, "f.jpg", 10, 0, 9).unwrap().unwrap();
        assert_eq!((flat.state.as_deref(), flat.total), (Some("FLAT"), 0));
        assert_eq!(db.similar_images(NAME, "de outro caso", 10, 0, 9), Ok(None));

        let voided = ImportChange::Voided {
            session_id: "s1",
            reason: "engano",
        };
        db.change_import(&voided, &event("v")).unwrap();
        assert_eq!(near(&db, "a.jpg").len(), 3);
        assert_eq!(db.similar_images(NAME, "g.jpg", 10, 0, 9), Ok(None));
        let states = db.likeness_totals(NAME, "").unwrap().states;
        assert_eq!(states.iter().map(|(_, count)| count).sum::<u64>(), 6);
    }

    #[test]
    fn a_hash_does_not_change() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("a.jpg", 5), ("b.jpg", 5)]]);
        // Outra análise não escreve resumos.
        start(&mut db, "j0", "signature");
        let refused = db.add_likeness("j0", NAME, &[(0, read(1))]);
        assert_eq!(refused, Err(StorageError::Conflict));
        stop(&mut db, "j0", STOPPED);
        start(&mut db, "j1", "likeness");
        db.add_likeness("j1", NAME, &[(0, read(1))]).unwrap();
        assert_eq!(
            db.add_likeness("j1", NAME, &[(2, read(1))]),
            Err(StorageError::Conflict)
        );
        let insert = |state, hash| {
            format!(
                "INSERT INTO image_likeness (job_number, object_id, position, state, algorithm, hash)
                 SELECT number, 'b.jpg', 1, '{state}', 'x', {hash} FROM processing_job WHERE id = 'j1'"
            )
        };
        for (change, reason) in [
            (
                "UPDATE image_likeness SET hash = 2".to_owned(),
                "does not change",
            ),
            ("DELETE FROM image_likeness".to_owned(), "does not change"),
            (
                "INSERT OR REPLACE INTO image_likeness SELECT * FROM image_likeness".to_owned(),
                "does not change",
            ),
            // A mesma imagem outra vez.
            (
                "INSERT INTO image_likeness (job_number, object_id, position, state, algorithm, hash)
                 SELECT job_number, object_id, 0, 'READ', algorithm, 3 FROM image_likeness"
                    .to_owned(),
                "does not change",
            ),
            (insert("READ", "NULL"), "CHECK"),
            (insert("FLAT", "1"), "CHECK"),
            (insert("SAME", "NULL"), "CHECK"),
        ] {
            let refused = db.connection.execute_batch(&change).unwrap_err();
            assert!(refused.to_string().contains(reason), "{change}: {refused}");
        }
        stop(&mut db, "j1", STOPPED);
        let late = db.add_likeness("j1", NAME, &[(1, read(1))]);
        assert_eq!(late, Err(StorageError::Conflict));
    }

    /// SIM-001: as linhas não dizem o algoritmo. As de outra versão do parser podiam ser de outro, e não se aproveitam.
    #[test]
    fn only_the_rows_of_this_version_are_recovered() {
        let (_folder, mut db) = database();
        sealed(&db, &[&[("a.jpg", 5), ("b.jpg", 5)]]);
        start(&mut db, "j1", "likeness");
        assert_eq!(db.likeness_left(NAME, "1"), Ok(Vec::new()));
        db.connection
            .execute_batch(
                "INSERT INTO parsed_row (job_number, table_position, origin, row_number, page, page_offset,
                   truncated, content) SELECT number, 0, 'LIVE', 1, 1, 0, 0, x'' FROM processing_job",
            )
            .unwrap();
        assert_eq!(db.likeness_left(NAME, "1"), Ok(vec!["j1".to_owned()]));
        assert_eq!(db.likeness_left(NAME, "2"), Ok(Vec::new()));
        db.add_likeness("j1", NAME, &[(0, without("UNREADABLE"))])
            .unwrap();
        assert_eq!(db.likeness_left(NAME, "1"), Ok(Vec::new()));
    }

    /// Comparar lê só o índice dos resumos.
    #[test]
    fn hashes_come_from_the_index() {
        let (_folder, db) = database();
        for query in [hashes_query(), states_query()] {
            let mut plan = db
                .connection
                .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
                .unwrap();
            let steps = plan.query_map(params![None::<&str>, NAME], |row| row.get::<_, String>(3));
            let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
            let steps = steps.join("\n");
            assert!(
                steps.contains("COVERING INDEX image_likeness_job (job_number=? AND algorithm=?"),
                "{steps}"
            );
        }
    }

    /// Procurar o que ficou por recuperar, em cada abertura, não lê os resumos todos.
    #[test]
    fn what_is_left_comes_from_the_indexes() {
        let (_folder, db) = database();
        let plan = format!("EXPLAIN QUERY PLAN {LEFT_QUERY}");
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map([NAME, "1"], |row| row.get::<_, String>(3));
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        let steps = steps.join("\n");
        for table in ["r", "i", "l"] {
            assert!(!steps.contains(&format!("SCAN {table}")), "{steps}");
        }
        for index in ["image_likeness_object", "image_likeness_unreadable"] {
            assert!(
                steps.contains(&format!("{index} (object_id=? AND algorithm=?)")),
                "{steps}"
            );
        }
    }

    /// `cargo test --release -p storage-sqlite -- --ignored --nocapture measure_similar`. `FORENSIGHT_FILES` diz
    /// quantas.
    #[test]
    #[ignore = "mede"]
    fn measure_similar() {
        let many: u64 =
            std::env::var("FORENSIGHT_FILES").map_or(100_000, |many| many.parse().unwrap());
        let (_folder, mut db) = database();
        let names: Vec<_> = (0..many)
            .map(|at| format!("/storage/emulated/0/DCIM/Camera/IMG_{at:08}.jpg"))
            .collect();
        let files: Vec<_> = names.iter().map(|name| (&**name, 5)).collect();
        db.connection.execute_batch("BEGIN").unwrap();
        sealed(&db, &[&files]);
        db.connection.execute_batch("COMMIT").unwrap();
        // xorshift: um resumo qualquer para cada uma.
        let mut random = 0x9e37_79b9_7f4a_7c15_u64;
        let mut hash = || {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random
        };
        let (mut after, mut batches) = (None, 0);
        let (mut slowest, started) = (std::time::Duration::ZERO, Instant::now());
        loop {
            let one = Instant::now();
            let source = db.likeness_source(NAME, after.as_deref(), 1_000, 800_000);
            slowest = slowest.max(one.elapsed());
            let Some(source) = source.unwrap() else {
                break;
            };
            let id = format!("j{batches}");
            let analysis = NewAnalysis {
                id: &id,
                parser_name: "likeness",
                parser_version: "1",
                module_hash: "x",
                role: InputRole::File,
                source: &source,
            };
            db.change_analysis(&AnalysisChange::Started(analysis), &event(&id))
                .unwrap();
            let count = u32::try_from(source.more.len() + 1).unwrap();
            // Um centésimo é quase igual à primeira.
            let found: Vec<_> = (0..count)
                .map(|at| {
                    let hash = if at % 100 == 0 {
                        1 << (at % 64)
                    } else {
                        hash()
                    };
                    (at, read(hash))
                })
                .collect();
            db.add_likeness(&id, NAME, &found).unwrap();
            after = db.likeness_done(&id).unwrap().map(|(_, last)| last);
            stop(&mut db, &id, STOPPED);
            batches += 1;
        }
        println!(
            "{many} imagens em {batches} lotes: {:?}; escolher o mais lento: {slowest:?}",
            started.elapsed()
        );
        for (name, object) in [("muitas", &names[0]), ("nenhuma", &names[1])] {
            for turn in ["primeira", "segunda"] {
                let one = Instant::now();
                let page = db.similar_images(NAME, object, 10, 0, 50).unwrap().unwrap();
                println!("{name}, {turn} vez: {} em {:?}", page.total, one.elapsed());
            }
        }
        let one = Instant::now();
        let totals = db.likeness_totals(NAME, "").unwrap();
        println!(
            "totais: {:?} ({} por resumir)",
            one.elapsed(),
            totals.pending
        );
    }
}
