//! O que é cada ficheiro da evidência, pelos bytes e não pelo nome; e a fila de lotes, que também serve aos documentos e às
//! imagens que se comparam.
//!
//! Podem ser centenas de milhares: vão em lotes, um a seguir ao outro, até não faltar nenhum ou até alguém parar.
//! Um ficheiro que faça falhar o parser não impede os outros.

use std::collections::BTreeMap;

use domain_processing::{
    files::{self as rules, Category, NameMatch},
    likeness::ALGORITHM,
};
use parser_sqlite::wire::{Layout, Owned};
use protocol::Parser;
use storage_sqlite::{
    CaseDb, FileData, FileFilter, FileIdentity, FileRecord, FileTotals, ListedIn,
};

use super::{
    Core, Work,
    analyses::{Asked, Follow, Next},
    artifacts::{content, each_batch},
    bookmarks,
    cases::change_error,
    imports::{Job, Running},
    lock, report,
    search::{has_all, words},
    verifications::incident_view,
};
use crate::command::{
    ActivityKind, CommandError, EvidenceView, FileCategoryView, FileIdentityView, FileTotalsView,
    FileView, FilesInput, FilesView, ImportItemView, Incomparable, ListedInView,
};

/// Bytes que cabem num pedido ao broker, com folga para o resto da mensagem.
const REQUEST: usize = 800_000;

/// As paragens do parser: outro lote, mais pequeno, pode correr bem.
const PARSER_STOPS: [&str; 8] = [
    "CRASHED",
    "MEMORY",
    "INSTRUCTIONS",
    "TIME",
    "OUTPUT",
    "WORKER_FAILED",
    "MALFORMED",
    "NO_END",
];

/// Ficheiros de cada vez no ecrã, e os que se dão no máximo (menos nos testes), para voltar a ler uma lista já comprida.
const PAGE: u32 = 50;
const MOST: u32 = if cfg!(test) { 55 } else { 1_000 };

/// Ficheiros seguidos que fazem falhar o parser sozinhos, até se desistir: o problema já não é deles.
const GIVE_UP: u8 = 8;

/// O que se faz a muitos ficheiros de uma importação, ou do caso todo, em lotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Task {
    /// Dizer o que são.
    Identify,
    /// Ler o texto dos documentos já identificados, e a lista do que há nos ZIP.
    Read,
    /// Resumir as imagens do caso, para as comparar.
    Compare,
}

impl Task {
    const fn parser(self) -> Parser {
        match self {
            Self::Identify => Parser::Signature,
            Self::Read => Parser::Documents,
            Self::Compare => Parser::Likeness,
        }
    }

    /// Ficheiros num lote; poucos nos testes, para haver mais do que um. De um documento lê-se tudo: com menos em
    /// cada lote, perde-se menos quando ele não chega ao fim.
    const fn batch(self) -> usize {
        match self {
            _ if cfg!(test) => 4,
            Self::Identify => 5_000,
            Self::Read => 200,
            // São muito mais lentas de ler do que os ficheiros por identificar.
            Self::Compare => 1_000,
        }
    }

    pub(super) const fn activity(self) -> ActivityKind {
        match self {
            Self::Identify => ActivityKind::Identification,
            Self::Read => ActivityKind::Documents,
            Self::Compare => ActivityKind::Comparison,
        }
    }
}

/// Que parte de um pedido é um lote, em ficheiros.
#[derive(Debug, Clone, Copy)]
pub(super) struct Span {
    pub(super) before: u64,
    pub(super) own: u64,
    pub(super) whole: u64,
}

impl Span {
    /// A percentagem do pedido todo, com `done` de `total` deste lote.
    pub(super) fn percent(self, done: u64, total: u64) -> u8 {
        let [before, own, whole, done, total] =
            [self.before, self.own, self.whole, done, total].map(u128::from);
        let passed = before * total + own * done.min(total);
        let percent = (passed * 100).checked_div(whole * total).unwrap_or(0);
        u8::try_from(percent.min(100)).unwrap_or(100)
    }
}

/// Os ficheiros que alguém pediu para identificar, ler ou comparar, e até onde já se chegou.
pub(super) struct Files {
    pub(super) task: Task,
    /// A importação, ou o caso se são as imagens dele todo.
    pub(super) scope: String,
    /// O último a que já se chegou, pelo identificador: cada um só se tenta uma vez em cada pedido.
    after: Option<String>,
    /// Quantos já passaram, e quantos eram.
    done: u64,
    whole: u64,
    /// Quantos vão no próximo lote.
    most: usize,
    /// Quantos lotes seguidos eram de um só, e falharam.
    failed_alone: u8,
    sent: Option<Sent>,
}

/// O lote que está a correr.
struct Sent {
    job_id: String,
    count: usize,
    last: String,
}

impl Files {
    const fn new(task: Task, scope: String) -> Self {
        Self {
            task,
            scope,
            after: None,
            done: 0,
            whole: 0,
            most: task.batch(),
            failed_alone: 0,
            sent: None,
        }
    }

    /// Prepara o lote a seguir ao que acabou. `done` diz quantos desse se identificaram sem falhar nenhum, e o
    /// último deles. `false` se não vale a pena continuar.
    fn goes_on(&mut self, stop: Option<&str>, done: Option<(usize, String)>) -> bool {
        let Some(sent) = self.sent.take() else {
            return false;
        };
        let (passed, last) = match stop {
            // Acabou bem, e nada se guardou.
            None if done.is_none() => return false,
            None => {
                self.most = self.most.saturating_mul(2).min(self.task.batch());
                self.failed_alone = 0;
                (sent.count, Some(sent.last))
            }
            Some(stop) if !PARSER_STOPS.contains(&stop) => return false,
            Some(_) => match done {
                Some((passed, last)) => {
                    self.most = (sent.count / 2).max(1);
                    self.failed_alone = 0;
                    (passed, Some(last))
                }
                None if sent.count > 1 => {
                    self.most = sent.count / 2;
                    (0, None)
                }
                // O seguinte também vai sozinho: os maus costumam estar juntos.
                None => {
                    self.failed_alone += 1;
                    if self.failed_alone == GIVE_UP {
                        self.after = Some(sent.last);
                        return false;
                    }
                    (1, Some(sent.last))
                }
            },
        };
        self.after = last.or(self.after.take());
        self.done = self.done.saturating_add(passed as u64);
        self.done < self.whole
    }

    /// A percentagem do pedido, entre dois lotes.
    pub(super) fn percent(&self) -> u8 {
        let span = Span {
            before: self.done,
            own: 0,
            whole: self.whole,
        };
        span.percent(0, 1)
    }
}

impl Core {
    /// Começa a identificar os ficheiros de uma importação que ainda não se identificaram, ou a ler os documentos
    /// que ainda não se leram. O primeiro lote começa já, e os outros seguem-se.
    pub(super) fn start_files(
        &self,
        work: &mut Work,
        task: Task,
        case_id: String,
        scope: String,
    ) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        let mut files = Files::new(task, scope);
        let key = (files.scope.clone(), task);
        // Depois dos que fizeram desistir: se voltassem a ser os primeiros, nunca se chegava aos outros.
        files.after = work.gave_up.get(&key).cloned();
        let mut started = self.next_files(work, &case_id, &mut files);
        let ended = |error: &CommandError| error.code == crate::CommandErrorCode::NothingToAnalyse;
        if files.after.is_some() && started.as_ref().is_err_and(ended) {
            files = Files::new(task, files.scope);
            started = self.next_files(work, &case_id, &mut files);
        }
        started?;
        work.gave_up.remove(&key);
        // Um pedido novo toma o lugar do que esperava: também volta aos que falharam.
        work.follow.retain(|follow| {
            follow.user_id != user_id
                || !matches!(&follow.next, Next::Files(old) if (&old.scope, old.task) == (&key.0, task))
        });
        work.follow.push(Follow {
            case_id,
            user_id,
            next: Next::Files(files),
        });
        Ok(())
    }

    /// Começa o próximo lote.
    pub(super) fn next_files(
        &self,
        work: &mut Work,
        case_id: &str,
        files: &mut Files,
    ) -> Result<(), CommandError> {
        let asked = Asked {
            // Nunca pelo nome do primeiro: uma cópia ou um backup não se abrem aqui.
            parser: Some(files.task.parser()),
            ..Asked::default()
        };
        let mut chosen = None;
        self.start_analysis(work, case_id, &asked, |file| {
            if files.whole == 0 {
                files.whole = match files.task {
                    Task::Identify => file.file_totals(&files.scope)?.pending,
                    Task::Read => {
                        let totals = file.file_totals(&files.scope)?;
                        file.document_totals(&files.scope, &totals)?.pending
                    }
                    Task::Compare => file.likeness_pending(ALGORITHM)?,
                };
            }
            // Sem procurar no fim da lista o que já se sabe que não há.
            let left = usize::try_from(files.whole.saturating_sub(files.done));
            let most = files.most.min(left.unwrap_or(usize::MAX));
            if most == 0 {
                return Ok(None);
            }
            let after = files.after.as_deref();
            let found = match files.task {
                Task::Identify => file.file_source(&files.scope, after, most, REQUEST),
                Task::Read => file.document_source(&files.scope, after, most, REQUEST),
                Task::Compare => file.likeness_source(ALGORITHM, after, most, REQUEST),
            }?;
            chosen = found.as_ref().map(|source| {
                let last = source.more.last().unwrap_or(&source.object);
                (source.more.len() + 1, last.object_id.clone())
            });
            Ok(found)
        })?;
        if let Some((count, last)) = chosen
            && let Some(running) = &mut work.running
            && let Job::Analysis(analysis) = &mut running.job
        {
            let span = Span {
                before: files.done,
                own: count as u64,
                whole: files.whole,
            };
            analysis.files = Some((files.task, span));
            files.sent = Some(Sent {
                job_id: String::from(running.session_id),
                count,
                last,
            });
            if let Some(shown) = &mut lock(&self.view).activity {
                shown.kind = files.task.activity();
                shown.percent = span.percent(0, 1);
            }
        }
        Ok(())
    }
}

/// Um lote acabou, e `stop` diz porque não chegou ao fim: decide-se o que vem a seguir. Se alguém cancelou, já
/// ninguém espera por ele.
pub(super) fn batch_ended(work: &mut Work, running: &Running, stop: Option<&str>) {
    let id = String::from(running.session_id);
    let mut waiting = work.follow.iter_mut().enumerate();
    let found = waiting.find_map(|(index, follow)| match &mut follow.next {
        Next::Files(files) if files.sent.as_ref().is_some_and(|sent| sent.job_id == id) => {
            Some((index, files))
        }
        _ => None,
    });
    let Some((index, files)) = found else { return };
    let done = match files.task {
        Task::Identify => running.file.files_done(&id),
        Task::Read => running.file.documents_done(&id),
        Task::Compare => running.file.likeness_done(&id),
    };
    let done = done.map_err(|error| report("read files not counted", &change_error(error)));
    if !done.is_ok_and(|done| files.goes_on(stop, done)) {
        let ended = work.follow.remove(index);
        if let Next::Files(Files {
            task,
            scope,
            after: Some(after),
            failed_alone: GIVE_UP,
            ..
        }) = ended.next
        {
            work.gave_up.insert((scope, task), after);
        }
    }
}

impl Core {
    /// Uma página dos ficheiros selados do caso, com o que se sabe deles e as suas cópias.
    pub(super) fn files(
        &self,
        work: &mut Work,
        input: &FilesInput,
    ) -> Result<FilesView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let formats = input.category.as_deref().map(rules::formats);
        let words = words(&input.name);
        let named = |name: &str| has_all(&words, std::iter::once(name));
        let filter = FileFilter {
            session_id: input.session_id.as_deref(),
            formats: formats.as_deref(),
            mismatched: input.mismatched,
            encryption: input.encryption.as_deref(),
            copied: input.copied,
            same_as: input.copies_of.as_deref(),
            listed: input.hash_lists.as_deref(),
            name: (!words.is_empty()).then_some(&named),
        };
        let limit = input.limit.clamp(PAGE, MOST);
        let page = case.file.files(&filter, input.after, limit as usize);
        let page = page.map_err(change_error)?;
        Ok(FilesView {
            total: page.total,
            unidentified: page.unidentified,
            incomparable: page.incomparable,
            files: page.files.into_iter().map(file_view).collect(),
        })
    }
}

pub(super) fn file_view(file: FileRecord) -> FileView {
    FileView {
        entry: file.entry,
        session_id: file.session_id,
        item: ImportItemView {
            path: file.path,
            original: file.original,
            size_bytes: file.size_bytes,
            outcome: "ACQUIRED".to_owned(),
            reason_code: None,
            evidence: Some(EvidenceView {
                object_id: file.object_id,
                quarantined: false,
                sha256: Some(file.sha256),
                acquired_at: file.acquired_at,
                incident: file.incident.map(incident_view),
                identity: file.identity.map(identity),
                unreadable: file.unreadable,
                bookmark: file.mark.map(bookmarks::view),
            }),
        },
        copies: file.copies,
        incomparable: file.incomparable.map(|why| match why {
            storage_sqlite::Incomparable::EncryptedBackup => Incomparable::EncryptedBackup,
            storage_sqlite::Incomparable::UnopenedBackup => Incomparable::UnopenedBackup,
        }),
        hash_lists: file.listed.into_iter().map(listed_view).collect(),
    }
}

fn listed_view(list: ListedIn) -> ListedInView {
    ListedInView {
        id: list.id,
        name: list.name,
        version: list.version,
    }
}

pub(super) fn identity(found: FileIdentity) -> FileIdentityView {
    let category = rules::category(&found.format).unwrap_or(Category::Unknown);
    let mime = rules::mime(&found.format).unwrap_or("application/octet-stream");
    FileIdentityView {
        category: category.as_str().to_owned(),
        format: found.format,
        mime: mime.to_owned(),
        partial: found.partial,
        encryption: found.encryption,
        proof: found.proof,
        name_match: found.name_match,
    }
}

/// Guarda o que o parser disse de cada ficheiro, com o nome comparado. O que ele não viu fica por identificar.
pub(super) fn derive(file: &mut CaseDb, id: &str, layouts: &[Layout]) -> Result<(), CommandError> {
    let Some(table) = layouts.iter().position(|layout| layout.name == "files") else {
        return Ok(());
    };
    let names = file.file_names(id).map_err(change_error)?;
    let mut next = 0;
    each_batch(file, id, table, false, |file, rows| {
        let mut found = Vec::with_capacity(rows.len());
        for row in rows {
            let read = read(&content(&row)?, &names);
            // Uma linha por ficheiro, pela ordem deles: um que viesse duas vezes contava duas vezes.
            if let Some((position, data)) = read.filter(|(position, _)| *position >= next) {
                next = position.saturating_add(1);
                found.push((position, data));
            }
        }
        file.add_files(id, &found).map_err(change_error)
    })
}

/// O lugar do ficheiro e o que se percebeu dele. `None` se não for o que o parser pode dizer: não se guarda.
fn read(values: &[Owned], names: &[String]) -> Option<(u32, FileData)> {
    let [
        Owned::Int(number),
        format,
        encryption,
        proof,
        entropy,
        state,
    ] = values
    else {
        return None;
    };
    let known = |value: &Owned, all: &[&'static str]| match value {
        Owned::Text(text) => all.iter().find(|one| one.as_bytes() == &**text).copied(),
        _ => None,
    };
    // Contam-se a partir de 1.
    let position = u32::try_from(number.checked_sub(1)?).ok()?;
    let name = names.get(usize::try_from(position).ok()?)?;
    let state = known(state, &["READ", "PARTIAL", "UNREADABLE"])?;
    let encryption = known(encryption, &["ENCRYPTED", "POSSIBLE", "NOT_SEEN"])?;
    let format = match format {
        Owned::Null => None,
        Owned::Text(text) => Some(rules::known(std::str::from_utf8(text).ok()?)?),
        _ => return None,
    };
    let proof = match proof {
        Owned::Null => None,
        proof => Some(known(proof, &rules::PROOFS)?),
    };
    let entropy = match entropy {
        Owned::Null => None,
        Owned::Int(value) => Some(u16::try_from(*value).ok().filter(|value| *value <= 8_000)?),
        _ => return None,
    };
    let encrypted = encryption == "ENCRYPTED";
    let agrees = format.is_none() == (state == "UNREADABLE")
        && encrypted == proof.is_some()
        && (encryption != "POSSIBLE" || format == Some(rules::UNKNOWN))
        && (format.is_some() || encryption == "NOT_SEEN");
    let name_match = rules::name_match(format, state == "PARTIAL", encrypted, name);
    agrees.then_some((
        position,
        FileData {
            state,
            format,
            encryption,
            proof,
            entropy,
            name_match: name_match.as_str(),
        },
    ))
}

pub(super) fn view(totals: FileTotals) -> FileTotalsView {
    let mut view = FileTotalsView {
        pending: totals.pending,
        unreadable: totals.unreadable,
        not_opened: totals.not_opened,
        no_key: totals.no_key,
        ..FileTotalsView::default()
    };
    let mut categories: BTreeMap<Category, u64> = BTreeMap::new();
    for group in totals.groups {
        let count = group.count;
        let category = rules::category(&group.format).unwrap_or(Category::Unknown);
        *categories.entry(category).or_default() += count;
        view.identified += count;
        let add = |found: bool, total: &mut u64| *total += if found { count } else { 0 };
        add(category == Category::Empty, &mut view.empty);
        let named = |name: NameMatch| group.name_match == name.as_str();
        add(named(NameMatch::NoExtension), &mut view.no_extension);
        add(named(NameMatch::Mismatch), &mut view.mismatched);
        add(group.encryption == "ENCRYPTED", &mut view.encrypted);
        add(group.encryption == "POSSIBLE", &mut view.possible);
        add(group.partial, &mut view.partial);
    }
    let categories = categories.into_iter();
    view.categories = categories
        .map(|(category, count)| FileCategoryView {
            category: category.as_str().to_owned(),
            count,
        })
        .collect();
    view
}
