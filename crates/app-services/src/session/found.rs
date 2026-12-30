//! As imagens, os ficheiros e os documentos que a pesquisa e a timeline juntam às mensagens, só quando se pedem.
//!
//! Uma fotografia pode aparecer duas vezes: como imagem, quando foi tirada, e como ficheiro, quando mudou. São duas
//! datas diferentes, e cada uma diz de que é.

use std::collections::{HashMap, HashSet};

use domain_processing::files::{Category, category};
use parser_sqlite::wire::Owned;
use serde_json::{Value, json};
use storage_sqlite::{CaseDb, DatedFile, DocumentData, ReadDocument, is_image_format};

use super::{
    artifacts::content,
    cases::change_error,
    documents::{self, ENTRIES, TEXT, visible},
    files::file_view,
    images,
    index::IndexedDocuments,
    search::{Found, plain},
};
use crate::command::{
    CommandError, DocumentTotalsView, FoundView, Included, SearchInput, SearchedFilesView,
    TextPieceView, TextPlaceView,
};

/// Quantas linhas de um documento se leem de cada vez.
const ROWS: u32 = 16;
/// O que se guarda, no máximo, do fim de um pedaço de texto, para uma palavra que continue no seguinte.
const TAIL: usize = 4096;
/// De quantos tipos de texto se guarda o fim, no máximo: são uns quinze.
const PLACES: usize = 64;
/// Os caracteres que se mostram antes e depois da palavra.
const BEFORE: usize = 60;
const AFTER: usize = 160;

/// O que se procurou, e o que se encontra pelo caminho.
pub(super) struct Search<'a> {
    pub file: &'a CaseDb,
    pub input: &'a SearchInput,
    /// `None` se não se pediram palavras.
    pub words: Option<&'a [String]>,
}

impl Search<'_> {
    fn wants(&self, what: Included) -> bool {
        self.input.include.contains(&what)
    }

    const fn bounded(&self) -> bool {
        self.input.from_ms.is_some() || self.input.until_ms.is_some()
    }

    fn inside(&self, time: i64) -> bool {
        self.input.from_ms.is_none_or(|from| time >= from)
            && self.input.until_ms.is_none_or(|until| time < until)
    }

    /// Encontra tudo o que não é um registo. `add` recebe a data, o lugar do ficheiro e o que é; `undated` conta os que
    /// ficam de fora porque se pediram datas e não têm uma. `None` se não se pediu nada, ou se o que se pediu não se
    /// aplica a ficheiros: de quem são, ou de que aplicação.
    pub fn find(
        &self,
        undated: &mut u64,
        add: &mut dyn FnMut(Option<i64>, i64, Found),
    ) -> Result<Option<SearchedFilesView>, CommandError> {
        let (images, unplaced) = (
            self.wants(Included::Images),
            self.wants(Included::ImagesWithoutZone),
        );
        let files = self.wants(Included::Files);
        let input = self.input;
        if !(images || unplaced || files)
            || !input.person.trim().is_empty()
            || input.application.is_some()
        {
            return Ok(None);
        }
        let (file, session) = (self.file, input.session_id.as_deref());
        let mut view = SearchedFilesView::default();
        let marked = if input.marked {
            Some(file.marked_entries().map_err(change_error)?)
        } else {
            None
        };
        let marked = |entry: &i64| marked.as_ref().is_none_or(|marked| marked.contains(entry));

        // O texto primeiro: um ficheiro que se encontra por ele não volta a aparecer só pelo nome.
        let mut read = HashSet::new();
        if let Some(words) = self.words.filter(|_| files) {
            let index = IndexedDocuments::new(file, words)?;
            for document in file.read_documents(session, None).map_err(change_error)? {
                if marked(&document.entry)
                    && index.may_have(&document)
                    && passage(file, &document, words)?.is_some()
                {
                    read.insert(document.entry);
                }
            }
            view.documents = Some(DocumentTotalsView::default());
        }
        if images || unplaced || view.documents.is_some() {
            self.count(&mut view, images || unplaced)?;
        }

        let mut named = HashSet::new();
        if files || self.words.is_some() {
            let serves = |name: &str| self.words.is_none_or(|words| says(words, name));
            let visit = &mut |found: DatedFile| {
                if found.named && self.words.is_some() && (images || unplaced) {
                    named.insert(found.entry);
                }
                let in_text = read.contains(&found.entry);
                if !files || !marked(&found.entry) || !(in_text || found.named) {
                    return;
                }
                match found.modified_ms {
                    None if self.bounded() => *undated += 1,
                    Some(time) if !self.inside(time) => {}
                    time => {
                        view.total += 1;
                        let what = if in_text {
                            Found::Document
                        } else {
                            Found::File
                        };
                        add(time, found.entry, what);
                    }
                }
            };
            let scan = file.dated_files(session, &serves, visit);
            scan.map_err(change_error)?;
        }
        if !images && !unplaced {
            return Ok(Some(view));
        }

        let scan = file.dated_images(session, &mut |found| {
            let entry = found.entry;
            if !marked(&entry) || self.words.is_some() && !named.contains(&entry) {
                return;
            }
            // Se só uma das horas é de entre as datas, é essa que conta: o ecrã mostra as duas.
            let mut times = [found.taken_ms, found.gps_ms].into_iter().flatten();
            if found.taken_ms.or(found.gps_ms).is_some() {
                if let Some(time) = times.find(|time| self.inside(*time)).filter(|_| images) {
                    view.total += 1;
                    add(Some(time), entry, Found::Image);
                }
            } else if !found.taken {
                view.without_date += 1;
            } else {
                view.without_zone += 1;
                if unplaced && self.bounded() {
                    *undated += 1;
                } else if unplaced {
                    view.total += 1;
                    add(None, entry, Found::Image);
                }
            }
        });
        scan.map_err(change_error)?;
        Ok(Some(view))
    }

    /// O que não se pôde ver em todas as importações em que se procurou.
    fn count(&self, view: &mut SearchedFilesView, images: bool) -> Result<(), CommandError> {
        let (file, session) = (self.file, self.input.session_id.as_deref());
        for session in file.sessions(session).map_err(change_error)? {
            let files = file.file_totals(&session).map_err(change_error)?;
            // Os que já se tentaram também estão em `pending`.
            view.unidentified +=
                files.pending.saturating_sub(files.unreadable) + files.not_opened + files.no_key;
            view.unreadable += files.unreadable;
            if let Some(all) = &mut view.documents {
                let own = file.document_totals(&session, &files);
                all.add(&documents::totals(own.map_err(change_error)?));
            }
            if images {
                let (_, unread) = file.import_images(&session).map_err(change_error)?;
                view.images_unread += unread;
                let groups = files.groups.iter().filter(|group| {
                    category(&group.format) == Some(Category::Image)
                        && !is_image_format(&group.format)
                });
                view.images_unsupported += groups.map(|group| group.count).sum::<u64>();
            }
        }
        if images {
            let unknown = file.unrecognised_images(session);
            view.images_unsupported += unknown.map_err(change_error)?;
        }
        Ok(())
    }

    /// O que se mostra destes, por lugar.
    pub fn views(
        &self,
        page: &[(Option<i64>, i64, Found)],
    ) -> Result<HashMap<(i64, Found), FoundView>, CommandError> {
        let file = self.file;
        let entries: HashSet<_> = page
            .iter()
            .filter(|(_, _, what)| !matches!(what, Found::Record(_)))
            .map(|(_, entry, _)| *entry)
            .collect();
        let records = file.files_at(entries.into_iter().collect());
        let records = records.map_err(change_error)?.into_iter();
        let records: HashMap<_, _> = records.map(|one| (one.entry, file_view(one))).collect();
        let mut views = HashMap::new();
        for (time_ms, entry, what) in page {
            let Some(own) = records.get(entry).cloned() else {
                continue;
            };
            let time_ms = *time_ms;
            let view = match what {
                Found::Record(_) => continue,
                Found::File => FoundView::File { file: own, time_ms },
                Found::Image => {
                    let Some(image) = file.image(*entry).map_err(change_error)? else {
                        continue;
                    };
                    FoundView::Image {
                        file: own,
                        time_ms,
                        image: Box::new(images::view(image)),
                    }
                }
                Found::Document => {
                    let session = self.input.session_id.as_deref();
                    let read = file.read_documents(session, Some(*entry));
                    let read = read.map_err(change_error)?.pop();
                    let Some(passage) = read
                        .map(|read| passage(file, &read, self.words.unwrap_or_default()))
                        .transpose()?
                        .flatten()
                    else {
                        continue;
                    };
                    FoundView::Document {
                        file: own,
                        time_ms,
                        place: passage.place,
                        excerpt: passage.excerpt,
                    }
                }
            };
            views.insert((*entry, *what), view);
        }
        Ok(views)
    }
}

/// Se este nome tem todas as palavras.
fn says(words: &[String], name: &str) -> bool {
    super::search::has_all(words, std::iter::once(name))
}

/// Onde, num documento, está a primeira palavra que se encontrou.
struct Passage {
    place: TextPlaceView,
    excerpt: String,
}

/// O fim do último pedaço de um lugar, no caso de o seguinte ser a continuação.
pub(super) struct Tail {
    place: TextPlaceView,
    text: String,
}

/// Os pedaços do texto de um documento, ou os nomes do que um ZIP tem dentro, cada um a seguir ao fim do anterior do
/// mesmo lugar: um texto muito comprido vem em pedaços, que podem partir uma palavra.
pub(super) struct Pieces {
    zip: bool,
    /// Os bytes que se guardam do fim de cada um, depois de `plain`.
    keep: usize,
    /// O texto de uma linha, se é dos que se querem.
    piece: fn(&(i64, Vec<Owned>)) -> Option<TextPieceView>,
    pub left: Vec<Tail>,
}

impl Pieces {
    pub fn new(
        document: &DocumentData,
        keep: usize,
        piece: fn(&(i64, Vec<Owned>)) -> Option<TextPieceView>,
        left: Vec<Tail>,
    ) -> Self {
        Self {
            zip: document.format.as_deref() == Some("ZIP"),
            keep,
            piece,
            left,
        }
    }

    /// A tabela do parser em que estão.
    pub const fn table(&self) -> usize {
        if self.zip { ENTRIES } else { TEXT }
    }

    /// Onde está o pedaço desta linha, e o texto dele com o fim do anterior. `None` se não é um.
    pub fn join(&mut self, row: &(i64, Vec<Owned>)) -> Option<(TextPlaceView, String)> {
        if self.zip {
            return documents::entry(row).map(|entry| (TextPlaceView::entry(), entry.name));
        }
        let piece = (self.piece)(row)?;
        let place = TextPlaceView {
            kind: piece.kind,
            part: piece.part,
            name: piece.name,
        };
        let at = self
            .left
            .iter()
            .position(|tail| tail.place.kind == place.kind);
        let before = at.map(|at| self.left.swap_remove(at));
        let text = match before.filter(|tail| tail.place == place) {
            Some(tail) => tail.text + &piece.text,
            None => piece.text,
        };
        let start = tail_of(&text, self.keep);
        self.left.push(Tail {
            place: place.clone(),
            text: text.get(start..).unwrap_or_default().to_owned(),
        });
        // Os tipos são poucos. Um parser estragado que invente muitos não enche a memória.
        if self.left.len() > PLACES {
            self.left.remove(0);
        }
        Some((place, text))
    }

    /// `left`, para continuar noutra altura. `None` se não há nada.
    pub fn kept(left: &[Tail]) -> Option<String> {
        let all = left
            .iter()
            .map(|Tail { place, text }| json!([place.kind, place.part, place.name, text]));
        (!left.is_empty()).then(|| Value::Array(all.collect()).to_string())
    }

    /// O contrário de [`Self::kept`].
    pub fn tails(kept: Option<&str>) -> Option<Vec<Tail>> {
        type Kept = Vec<(String, Option<u64>, Option<String>, String)>;
        let Some(kept) = kept else {
            return Some(Vec::new());
        };
        let all: Kept = serde_json::from_str(kept).ok()?;
        let tail = |(kind, part, name, text)| Tail {
            place: TextPlaceView { kind, part, name },
            text,
        };
        Some(all.into_iter().map(tail).collect())
    }
}

/// Procura as palavras no texto de um documento, ou nos nomes do que um ZIP tem dentro. Têm de lá estar todas, contando
/// com as do nome dele. `None` se falta alguma, ou se só estão no nome.
fn passage(
    file: &CaseDb,
    document: &ReadDocument,
    words: &[String],
) -> Result<Option<Passage>, CommandError> {
    let Some(longest) = words.iter().map(String::len).max() else {
        return Ok(None);
    };
    // Com o que se mostra antes de uma palavra que comece no fim de um pedaço.
    let mut pieces = Pieces::new(
        &document.data,
        longest + 4 * BEFORE,
        documents::piece,
        Vec::new(),
    );
    let table = pieces.table();
    let mut left: Vec<&String> = words.iter().collect();
    let mut first = None;
    let mut after = 0;
    'reading: while !left.is_empty() {
        let rows = file.document_rows(&document.job_id, document.data.rows, table, after, ROWS);
        let rows = rows.map_err(change_error)?;
        let Some(last) = rows.last() else { break };
        after = last.id;
        for row in rows {
            let values = (row.id, content(&row)?);
            let Some((place, text)) = pieces.join(&values) else {
                continue;
            };
            let all = plain(&text);
            left.retain(|word| {
                let found = all.find(&**word);
                if let Some(at) = found
                    && first.is_none()
                {
                    first = Some(Passage {
                        place: place.clone(),
                        excerpt: excerpt(&text, at),
                    });
                }
                found.is_none()
            });
            if left.is_empty() {
                break 'reading;
            }
        }
    }
    let name = plain(&document.name);
    Ok(first.filter(|_| left.iter().all(|word| name.contains(&**word))))
}

/// Onde começa o fim de `text` que, sem acentos, ainda tem `bytes`.
fn tail_of(text: &str, bytes: usize) -> usize {
    let mut kept = 0;
    let mut letters = text.char_indices().rev();
    let start = letters.find(|(at, letter)| {
        kept += width(*letter);
        // O que só tem acentos não acaba: chega o que cabe em `TAIL`.
        kept >= bytes || text.len() - at >= TAIL
    });
    start.map_or(0, |(at, _)| at)
}

/// Quantos bytes tem uma letra depois de `plain`.
fn width(letter: char) -> usize {
    if letter.is_ascii() {
        1
    } else {
        plain(letter.encode_utf8(&mut [0; 4])).len()
    }
}

/// O texto à volta do que está em `at` depois de `plain`, numa linha só, e com o que não se vê à vista.
fn excerpt(text: &str, at: usize) -> String {
    let mut seen = 0;
    let hit = text
        .char_indices()
        .find(|(_, letter)| {
            seen += width(*letter);
            seen > at
        })
        .map_or(text.len(), |(at, _)| at);
    let (before, after) = text.split_at(hit);
    let start = before.char_indices().rev().nth(BEFORE - 1);
    let end = after.char_indices().nth(AFTER);
    let line = |text: &str| {
        let words: Vec<_> = text.split_whitespace().collect();
        visible(&words.join(" "))
    };
    let shown = start.map_or(0, |(at, _)| at)..end.map_or(text.len(), |(at, _)| hit + at);
    let shown = text.get(shown).unwrap_or_default();
    let mark = |cut| if cut { "…" } else { "" };
    let (open, close) = (
        mark(start.is_some_and(|(at, _)| at > 0)),
        mark(end.is_some()),
    );
    format!("{open}{}{close}", line(shown))
}
