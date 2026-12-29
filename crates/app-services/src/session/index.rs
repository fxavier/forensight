//! O índice da pesquisa: fazê-lo aos poucos, quando nada corre, e usá-lo para não ler o que não pode ser.
//!
//! Só diz o que vale a pena ler. Se um registo ou um documento se encontra, quem o diz é a comparação de sempre, com o
//! que está na base. Uma análise com o índice a meio, ou uma palavra que ele não conhece, lê-se toda.

use std::collections::HashMap;

use storage_sqlite::{
    CaseDb, IndexPart, IndexState, ReadDocument, ScannedArtifact, SearchParty, StorageError,
};

use super::{
    Core, Work,
    artifacts::content,
    cases::change_error,
    found::Pieces,
    report,
    search::{Person, has_all, is_anonymous, places, plain},
};
use crate::command::{CommandError, CommandErrorCode, SearchInput};

/// Muda sempre que [`plain`] passar a escrever alguma coisa de outra maneira: o que se fez com a anterior apaga-se, e
/// faz-se outra vez.
pub(super) const RULE: u32 = 1;

/// O que se junta de cada vez, no máximo: enquanto isso, os comandos esperam.
const RECORDS: usize = 1000;
const BYTES: usize = 64 << 10;
/// Linhas de documentos de cada vez.
const ROWS: u32 = 4;
/// Os bytes da maior palavra que se procura no índice, e o que se guarda do fim de um pedaço para a encontrar no
/// seguinte.
const LONGEST: usize = 256;
/// Ler um registo aqui e outro ali custa mais do que os ler de seguida: se são mais do que um em cada tantos, lê-se
/// tudo.
const SPARSE: u64 = 20;

/// O índice de um caso, que se vai fazendo.
pub(super) struct Indexing {
    case_id: String,
    /// As análises que faltam, com a primeira no fim. `None` se ainda não se viu.
    left: Option<Vec<(String, IndexPart)>>,
}

impl Indexing {
    pub const fn new(case_id: String) -> Self {
        Self {
            case_id,
            left: None,
        }
    }

    pub fn is_for(&self, case_id: &str) -> bool {
        self.case_id == case_id
    }
}

impl Core {
    /// Um pouco mais do índice do último caso que se abriu ou analisou. `false` se não há mais, ou se agora não pode ser:
    /// o cofre está fechado, ou corre um trabalho.
    ///
    /// Os comandos esperam só por um pouco de cada vez. Falhar não faz falta a ninguém: lê-se tudo, como antes.
    pub(super) fn index(&self, work: &mut Work) -> bool {
        let unlocked = self.session().is_ok_and(|session| !session.locked);
        if work.running.is_some() || !unlocked {
            return false;
        }
        let Some(mut indexing) = work.indexing.take() else {
            return false;
        };
        match self.index_some(work, &mut indexing) {
            Ok(more) => {
                work.indexing = more.then_some(indexing);
                more
            }
            Err(error) => {
                report("search not indexed", &error);
                false
            }
        }
    }

    fn index_some(&self, work: &mut Work, indexing: &mut Indexing) -> Result<bool, CommandError> {
        let db = self.db(&mut work.db)?;
        let mut file = self.open_case(db, &indexing.case_id)?.file;
        let left = match &mut indexing.left {
            Some(left) => left,
            None => {
                if file.has_old_index(RULE).map_err(change_error)? {
                    file.forget_index().map_err(change_error)?;
                }
                indexing.left.insert(left(&file)?)
            }
        };
        let Some((id, part)) = left.last() else {
            return Ok(false);
        };
        let state = file.index_state(id, RULE).map_err(change_error)?;
        match (state, part) {
            (None, part) => file.start_index(id, RULE, *part).map_err(change_error)?,
            (Some(state), _) if state.is_complete() => {
                left.pop();
            }
            (Some(state), IndexPart::Artifacts) => file
                .index_artifacts(id, &state, (RECORDS, BYTES), &own_text)
                .map_err(change_error)?,
            (Some(state), IndexPart::Documents) => index_documents(&mut file, id, &state)?,
        }
        Ok(true)
    }
}

/// O que falta no índice, com o que se faz primeiro no fim: as mensagens, das análises mais recentes, que são as que a
/// pesquisa usa.
fn left(file: &CaseDb) -> Result<Vec<(String, IndexPart)>, CommandError> {
    let documents = file.document_analyses().map_err(change_error)?;
    let mut all: Vec<_> = documents
        .into_iter()
        .map(|id| (id, IndexPart::Documents))
        .collect();
    let places = places(file, None, None, false, &mut 0)?.into_iter().rev();
    let ended = places.filter(|place| place.record.status != "RUNNING");
    all.extend(ended.map(|place| (place.record.id, IndexPart::Artifacts)));
    let mut left = Vec::new();
    for (id, part) in all {
        let state = file.index_state(&id, RULE).map_err(change_error)?;
        if !state.is_some_and(|state| state.is_complete()) {
            left.push((id, part));
        }
    }
    Ok(left)
}

/// O texto como se procura. O índice só lê até um zero: uma palavra que o tenha não se procura nele.
fn indexed_text(text: &str) -> String {
    plain(text).replace('\0', "\n")
}

/// O que se procura num registo, sem os nomes nem os endereços, que ficam em [`SearchParty`].
fn own_text(found: &ScannedArtifact<'_>) -> String {
    let texts: Vec<_> = [found.text, found.subject, found.files]
        .into_iter()
        .flatten()
        .collect();
    indexed_text(&texts.join("\n"))
}

fn index_documents(file: &mut CaseDb, id: &str, state: &IndexState) -> Result<(), CommandError> {
    let mut through = state.through;
    let tails = Pieces::tails(state.tails.as_deref());
    let mut tails = tails.ok_or(CommandErrorCode::CaseUnreadable)?;
    let (mut rows, mut size) = (Vec::new(), 0);
    while size < BYTES && rows.len() < RECORDS {
        let document = file.document_after(id, through).map_err(change_error)?;
        let Some(document) = document else {
            through = state.ids.1;
            break;
        };
        if through <= document.rows.0 {
            through = document.rows.0;
            tails.clear();
        }
        let mut pieces = Pieces::new(&document, LONGEST, std::mem::take(&mut tails));
        let found = file.document_rows(id, document.rows, pieces.table(), through, ROWS);
        let found = found.map_err(change_error)?;
        if found.is_empty() {
            through = document.rows.1 - 1;
            continue;
        }
        for row in found {
            through = row.id;
            if let Some((_, text)) = pieces.join(&(row.id, content(&row)?)) {
                let text = indexed_text(&text);
                size += text.len();
                rows.push((row.id, text));
            }
        }
        tails = pieces.left;
    }
    let tails = Pieces::kept(&tails);
    file.index_rows(id, state.through, &rows, through, tails.as_deref())
        .map_err(change_error)
}

/// Se o índice sabe dizer onde está esta palavra. Com menos de três letras não sabe; e troca por outro sinal os que o
/// Unicode reserva.
fn is_indexable(word: &str) -> bool {
    word.chars().nth(2).is_some()
        && word.len() <= LONGEST
        && !word.contains(|c| matches!(c, '\0' | '\u{fffd}'..='\u{ffff}'))
}

/// O que se quer dos registos de uma análise.
pub(super) struct Wanted<'a> {
    pub input: &'a SearchInput,
    pub kinds: &'a [&'a str],
    pub words: Option<&'a [String]>,
    pub person: Option<&'a Person>,
    pub by_name: bool,
}

impl Wanted<'_> {
    /// Passa a `visit` pelo menos todos os registos que se encontram, ou que se contam por não se saber. `false` se tem
    /// de se ler a análise toda, e então não passou por nenhum.
    pub fn visit(
        &self,
        file: &CaseDb,
        id: &str,
        visit: &mut dyn FnMut(ScannedArtifact<'_>),
    ) -> Result<bool, CommandError> {
        let state = file.index_state(id, RULE).map_err(change_error)?;
        let Some(state) = state.filter(IndexState::is_complete) else {
            return Ok(false);
        };
        let mut parties = file.search_parties(id).map_err(change_error)?;
        parties.retain(|party| self.kinds.contains(&&*party.kind));
        let theirs = |party: &&SearchParty| {
            let found = party.scanned();
            let is_theirs = |person: &Person| person.matches(&found);
            self.person
                .is_none_or(|person| is_theirs(person) || is_anonymous(&found, self.by_name))
        };
        let theirs: Vec<_> = parties.iter().filter(theirs).collect();
        let Some(words) = self.words else {
            // De quem é já se sabe, e não falta mais nada: não é preciso ler o texto.
            let each = file.records_of(&theirs, &mut |party, record| {
                visit(ScannedArtifact {
                    id: record.id,
                    time_ms: record.time_ms,
                    incomplete: record.incomplete,
                    ..party.scanned()
                });
            });
            each.map_err(change_error)?;
            return Ok(true);
        };
        let ids = self
            .candidates(file, state.ids, &parties, &theirs, words)
            .map_err(change_error)?;
        let Some(ids) = ids else {
            return Ok(false);
        };
        let counts = file.artifact_counts(id).map_err(change_error)?;
        let counts = counts.iter().filter(|of| self.kinds.contains(&&*of.kind));
        let all: u64 = counts.map(|of| of.count).sum();
        if ids.len() as u64 > all / SPARSE {
            return Ok(false);
        }
        file.scan_some(&ids, self.kinds, visit)
            .map_err(change_error)?;
        Ok(true)
    }

    /// Os registos que podem ter as palavras, por ordem. `None` se não se afasta nenhum.
    fn candidates(
        &self,
        file: &CaseDb,
        range: (i64, i64),
        parties: &[SearchParty],
        theirs: &[&SearchParty],
        words: &[String],
    ) -> Result<Option<Vec<i64>>, StorageError> {
        let (from, until) = (self.input.from_ms, self.input.until_ms);
        let mut allowed = None;
        if self.person.is_some() || from.is_some() || until.is_some() {
            let mut ids = Vec::new();
            file.records_of(theirs, &mut |_, record| {
                // Os sem data contam-se à parte.
                if record.time_ms.is_none_or(|time| {
                    from.is_none_or(|from| time >= from) && until.is_none_or(|until| time < until)
                }) {
                    ids.push(record.id);
                }
            })?;
            ids.sort_unstable();
            allowed = Some(ids);
        }
        let mut having: Option<Vec<i64>> = None;
        for word in words.iter().filter(|word| is_indexable(word)) {
            let mut ids = file.indexed(IndexPart::Artifacts, word, range)?;
            let named =
                |party: &&SearchParty| has_all(std::slice::from_ref(word), party.scanned().texts());
            let named: Vec<_> = parties.iter().filter(named).collect();
            file.records_of(&named, &mut |_, record| ids.push(record.id))?;
            ids.sort_unstable();
            ids.dedup();
            if let Some(before) = &having {
                ids.retain(|id| before.binary_search(id).is_ok());
            }
            having = Some(ids);
        }
        let Some(mut ids) = having else {
            return Ok(allowed);
        };
        // O que falta a um registo pode ser a palavra.
        ids.extend(file.incomplete_records(range)?);
        ids.sort_unstable();
        ids.dedup();
        if let Some(allowed) = allowed {
            ids.retain(|id| allowed.binary_search(id).is_ok());
        }
        Ok(Some(ids))
    }
}

/// O que o índice diz dos documentos, para as palavras que se procuram.
pub(super) struct IndexedDocuments {
    /// As linhas em que está cada palavra que ele conhece.
    words: Vec<(String, Vec<i64>)>,
    /// Até onde vai o de cada análise.
    through: HashMap<String, i64>,
}

impl IndexedDocuments {
    pub fn new(file: &CaseDb, words: &[String]) -> Result<Self, CommandError> {
        let mut all = Self {
            words: Vec::new(),
            through: HashMap::new(),
        };
        for id in file.document_analyses().map_err(change_error)? {
            if let Some(state) = file.index_state(&id, RULE).map_err(change_error)? {
                all.through.insert(id, state.through);
            }
        }
        if all.through.is_empty() {
            return Ok(all);
        }
        for word in words.iter().filter(|word| is_indexable(word)) {
            let rows = file.indexed(IndexPart::Documents, word, (i64::MIN, i64::MAX));
            all.words.push((word.clone(), rows.map_err(change_error)?));
        }
        Ok(all)
    }

    /// Se vale a pena ler este documento: tem todas as palavras, no texto ou no nome, ou não se sabe.
    pub fn may_have(&self, document: &ReadDocument) -> bool {
        let (after, until) = document.data.rows;
        let through = self.through.get(&document.job_id);
        if through.is_none_or(|through| through + 1 < until) {
            return true;
        }
        let name = plain(&document.name);
        self.words.iter().all(|(word, rows)| {
            let next = rows.partition_point(|row| *row <= after);
            rows.get(next).is_some_and(|row| *row < until) || name.contains(&**word)
        })
    }
}
