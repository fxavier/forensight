//! O índice da pesquisa: onde está cada três letras do que se pode procurar, e de quem é cada registo.
//!
//! Não é evidência. Só diz o que vale a pena ler: quem decide se um registo se encontra é quem o lê a seguir. O texto
//! chega aqui já escrito como se procura, e `rule` diz de que maneira: com outra, nada do que cá está serve.

use rusqlite::{OptionalExtension as _, params};

use super::{
    CaseDb, DocumentData, ScannedArtifact,
    analyses::VISIBLE,
    artifacts::{CONTENTS, scanned},
    documents::{READING, reading},
};
use crate::connection::StorageError;

const NUMBER: &str = "(SELECT number FROM processing_job WHERE id = ?1)";

/// A combinação de endereços e nomes, se já lá está.
fn party_query() -> String {
    format!(
        "SELECT id FROM search_party INDEXED BY search_party_number
         WHERE job_number = {NUMBER} AND number IS ?5 AND chat IS ?6 AND recipients IS ?7 AND name IS ?8
           AND chat_name IS ?9 AND kind = ?2 AND lost = ?3 AND outgoing = ?4"
    )
}

/// O que está em cada índice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexPart {
    /// O texto das mensagens, por `id` do registo.
    Artifacts,
    /// O texto dos documentos e os nomes dentro dos ZIP, por `id` da linha.
    Documents,
}

impl IndexPart {
    const fn table(self) -> &'static str {
        match self {
            Self::Artifacts => "search_artifact",
            Self::Documents => "search_document",
        }
    }
}

/// Até onde vai o índice de uma análise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexState {
    /// O primeiro e o último `id` que lhe pertencem.
    pub ids: (i64, i64),
    /// O último que já lá está.
    pub through: i64,
    /// O que se tem de saber para continuar um documento.
    pub tails: Option<String>,
}

impl IndexState {
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.through == self.ids.1
    }
}

/// Uma combinação de endereços e nomes, que muitos registos podem ter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchParty {
    pub id: i64,
    pub kind: String,
    pub lost: bool,
    pub outgoing: bool,
    pub number: Option<String>,
    pub chat: Option<String>,
    pub recipients: Option<String>,
    pub name: Option<String>,
    pub chat_name: Option<String>,
}

impl SearchParty {
    /// Um registo com isto, sem o que é só dele.
    #[must_use]
    pub fn scanned(&self) -> ScannedArtifact<'_> {
        ScannedArtifact {
            lost: self.lost,
            outgoing: self.outgoing,
            number: self.number.as_deref(),
            chat: self.chat.as_deref(),
            recipients: self.recipients.as_deref(),
            name: self.name.as_deref(),
            chat_name: self.chat_name.as_deref(),
            ..ScannedArtifact::default()
        }
    }
}

/// O que se sabe de um registo sem o ler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Searched {
    pub id: i64,
    pub time_ms: Option<i64>,
    pub incomplete: bool,
}

impl CaseDb {
    /// O índice de uma análise. `None` se ainda não começou, ou se foi feito com outra regra.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn index_state(&self, id: &str, rule: u32) -> Result<Option<IndexState>, StorageError> {
        let found = self.connection.query_row(
            &format!(
                "SELECT first_id, last_id, through, tails FROM search_index
                 WHERE job_number = {NUMBER} AND rule = ?2"
            ),
            params![id, rule],
            |row| {
                Ok(IndexState {
                    ids: (row.get(0)?, row.get(1)?),
                    through: row.get(2)?,
                    tails: row.get(3)?,
                })
            },
        );
        Ok(found.optional()?)
    }

    /// Se há um índice feito com outra regra.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn has_old_index(&self, rule: u32) -> Result<bool, StorageError> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM search_index WHERE rule <> ?1)",
            [rule],
            |row| row.get(0),
        )?)
    }

    /// Apaga o índice todo. Nada se perde: faz-se outra vez.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn forget_index(&mut self) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        transaction.execute_batch(
            "INSERT INTO search_artifact (search_artifact) VALUES ('delete-all');
             INSERT INTO search_document (search_document) VALUES ('delete-all');
             DELETE FROM search_record; DELETE FROM search_party; DELETE FROM search_index;",
        )?;
        Ok(transaction.commit()?)
    }

    /// Começa o índice de uma análise que já acabou, ainda sem nada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se ela ainda corre; ou se a escrita falhar, como quando já há um.
    pub fn start_index(
        &mut self,
        id: &str,
        rule: u32,
        part: IndexPart,
    ) -> Result<(), StorageError> {
        let ids = match part {
            IndexPart::Artifacts => "MIN(id), MAX(id) FROM artifact WHERE",
            IndexPart::Documents => {
                "MIN(rows_after) + 1, MAX(rows_until) - 1 FROM document WHERE format IS NOT NULL AND"
            }
        };
        let (first, last): (Option<i64>, Option<i64>) = self.connection.query_row(
            &format!("SELECT {ids} job_number = {NUMBER}"),
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let (first, last) = first.zip(last).unwrap_or((1, 0));
        super::imports::one(self.connection.execute(
            "INSERT INTO search_index (job_number, rule, first_id, last_id, through)
             SELECT number, ?2, ?3, ?4, ?3 - 1 FROM processing_job WHERE id = ?1 AND status <> 'RUNNING'",
            params![id, rule, first, last],
        )?)
    }

    /// Junta ao índice os registos que se seguem, até `most`, ou até terem `bytes` de texto. `text` diz o que neles se
    /// procura, sem os nomes nem os endereços. Tudo ou nada.
    ///
    /// # Errors
    /// Se a leitura ou a escrita falhar.
    pub fn index_artifacts(
        &mut self,
        id: &str,
        state: &IndexState,
        (most, bytes): (usize, usize),
        text: &dyn Fn(&ScannedArtifact<'_>) -> String,
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        let mut through = state.ids.1;
        {
            let mut read = transaction.prepare(&format!(
                "SELECT id, lost, time_ms {CONTENTS}, kind FROM artifact
                 WHERE id > ?2 AND id <= ?4 AND +job_number = {NUMBER} ORDER BY id"
            ))?;
            let mut find = transaction.prepare(&party_query())?;
            let mut meet = transaction.prepare(&format!(
                "INSERT INTO search_party (job_number, kind, lost, outgoing, number, chat, recipients, name, chat_name)
                 VALUES ({NUMBER}, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
            ))?;
            let mut record = transaction.prepare(
                "INSERT INTO search_record (party_id, artifact_id, time_ms, incomplete) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut add =
                transaction.prepare("INSERT INTO search_artifact (rowid, text) VALUES (?1, ?2)")?;
            let (mut count, mut size) = (0, 0);
            let mut rows = read.query(params![id, state.through, true, state.ids.1])?;
            while let Some(row) = rows.next()? {
                let found = scanned(row, true)?;
                let kind = row.get_ref(17)?.as_str().map_err(rusqlite::Error::from)?;
                let party = params![
                    id,
                    kind,
                    found.lost,
                    found.outgoing,
                    found.number,
                    found.chat,
                    found.recipients,
                    found.name,
                    found.chat_name,
                ];
                let known = find.query_row(party, |row| row.get(0)).optional()?;
                let party: i64 = match known {
                    Some(known) => known,
                    None => meet.insert(party)?,
                };
                record.execute(params![party, found.id, found.time_ms, found.incomplete])?;
                let text = text(&found);
                if !text.is_empty() {
                    add.execute(params![found.id, text])?;
                }
                count += 1;
                size += text.len();
                if count >= most || size >= bytes {
                    through = found.id;
                    break;
                }
            }
        }
        advance(&transaction, id, state.through, through, None)?;
        Ok(transaction.commit()?)
    }

    /// As análises que leram documentos, já acabadas e de importações que contam.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn document_analyses(&self) -> Result<Vec<String>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT j.id {VISIBLE} WHERE j.status <> 'RUNNING'
               AND EXISTS (SELECT 1 FROM document AS d WHERE d.job_number = j.number)
             ORDER BY j.number"
        ))?;
        let found = found.query_map([], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O documento de uma análise em que se vai, ou o primeiro, se até `through` já está tudo.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn document_after(
        &self,
        id: &str,
        through: i64,
    ) -> Result<Option<DocumentData>, StorageError> {
        let found = self.connection.query_row(
            &format!(
                "SELECT {READING} FROM document AS d JOIN processing_job AS j ON j.number = d.job_number
                 WHERE j.id = ?1 AND d.format IS NOT NULL AND d.rows_until > ?2 + 1
                 ORDER BY d.rows_until LIMIT 1"
            ),
            params![id, through],
            |row| Ok(reading(row)?.1),
        );
        Ok(found.optional()?)
    }

    /// Junta ao índice estas linhas de documentos, que passa a ir até `through`. Tudo ou nada.
    ///
    /// # Errors
    /// Se a escrita falhar.
    pub fn index_rows(
        &mut self,
        id: &str,
        before: i64,
        rows: &[(i64, String)],
        through: i64,
        tails: Option<&str>,
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        {
            let mut add =
                transaction.prepare("INSERT INTO search_document (rowid, text) VALUES (?1, ?2)")?;
            for (row, text) in rows {
                add.execute(params![row, text])?;
            }
        }
        advance(&transaction, id, before, through, tails)?;
        Ok(transaction.commit()?)
    }

    /// Os `id` entre estes dois cujo texto tem `word`, por ordem. Uma palavra com menos de três letras não está em
    /// nenhum.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn indexed(
        &self,
        part: IndexPart,
        word: &str,
        ids: (i64, i64),
    ) -> Result<Vec<i64>, StorageError> {
        let table = part.table();
        let mut found = self.connection.prepare(&format!(
            "SELECT rowid FROM {table} WHERE {table} MATCH ?1 AND rowid BETWEEN ?2 AND ?3 ORDER BY rowid"
        ))?;
        // Entre aspas é um texto, e não uma pergunta.
        let word = format!("\"{}\"", word.replace('"', "\"\""));
        let found = found.query_map(params![word, ids.0, ids.1], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// De quem são os registos de uma análise.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn search_parties(&self, id: &str) -> Result<Vec<SearchParty>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT id, kind, lost, outgoing, number, chat, recipients, name, chat_name FROM search_party
             WHERE job_number = {NUMBER}"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(SearchParty {
                id: row.get(0)?,
                kind: row.get(1)?,
                lost: row.get(2)?,
                outgoing: row.get(3)?,
                number: row.get(4)?,
                chat: row.get(5)?,
                recipients: row.get(6)?,
                name: row.get(7)?,
                chat_name: row.get(8)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Passa pelos registos destas pessoas.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn records_of<'a>(
        &self,
        parties: &[&'a SearchParty],
        visit: &mut dyn FnMut(&'a SearchParty, Searched),
    ) -> Result<(), StorageError> {
        let mut found = self.connection.prepare(
            "SELECT artifact_id, time_ms, incomplete FROM search_record WHERE party_id = ?1",
        )?;
        for party in parties {
            let mut rows = found.query([party.id])?;
            while let Some(row) = rows.next()? {
                let record = Searched {
                    id: row.get(0)?,
                    time_ms: row.get(1)?,
                    incomplete: row.get(2)?,
                };
                visit(party, record);
            }
        }
        Ok(())
    }

    /// Os registos entre estes dois a que falta texto, ou pode faltar, por ordem.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn incomplete_records(&self, ids: (i64, i64)) -> Result<Vec<i64>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT artifact_id FROM search_record INDEXED BY search_record_incomplete
             WHERE incomplete = 1 AND artifact_id BETWEEN ?1 AND ?2 ORDER BY artifact_id",
        )?;
        let found = found.query_map([ids.0, ids.1], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }
}

/// O índice passa a ir até `through`, se ainda ia até `before`.
fn advance(
    transaction: &rusqlite::Transaction<'_>,
    id: &str,
    before: i64,
    through: i64,
    tails: Option<&str>,
) -> Result<(), StorageError> {
    super::imports::one(transaction.execute(
        &format!(
            "UPDATE search_index SET through = ?3, tails = ?4 WHERE job_number = {NUMBER} AND through = ?2"
        ),
        params![id, before, through, tails],
    )?)
}

#[cfg(test)]
mod tests {
    use super::{super::tests::database, *};

    /// Muitos nomes no mesmo número não obrigam cada registo a percorrê-los.
    #[test]
    fn a_party_is_found_by_everything_that_makes_it() {
        let (_folder, db) = database();
        let plan = format!("EXPLAIN QUERY PLAN {}", party_query());
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map([""; 9], |row| row.get::<_, String>(3));
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        let steps = steps.join("\n");
        let all =
            "(job_number=? AND number=? AND chat=? AND name=? AND recipients=? AND chat_name=?)";
        assert!(steps.contains(all), "{steps}");
    }
}
