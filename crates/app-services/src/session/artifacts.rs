//! Mensagens e chamadas, tiradas das linhas que uma análise acabou de guardar.

use std::{
    collections::{HashMap, HashSet, hash_map::RandomState},
    hash::BuildHasher as _,
};

use domain_processing::records::{self, Kind, Lookup, Table, Text, Value, person_key};
use parser_sqlite::wire::{self, Layout, Owned};
use storage_sqlite::{
    ArtifactMedia, ArtifactNote, ArtifactRecord, CaseDb, ConversationRecord, MediaFile, NAMES,
    NewArtifact, RawRow,
};

use super::{Core, Work, analyses, bookmarks, cases::change_error, imports::count};
use crate::command::{
    ArtifactCounts, ArtifactKind, ArtifactNoteView, ArtifactView, ArtifactsInput, CommandError,
    CommandErrorCode, CompareInput, ComparisonView, ConversationInput, ConversationView,
    ConversationsInput, ConversationsView, KnownName, MediaState, MediaView,
};

/// Linhas de cada vez, a ler e a escrever.
const BATCH: u32 = 5_000;
/// Mensagens de cada vez no ecrã.
const PAGE: u32 = 50;
/// Caracteres de uma mensagem no ecrã. O que não cabe é dito.
const TEXT_SHOWN: usize = 5_000;

/// A nota de que se procuraram mensagens e chamadas em todas as linhas.
const READ: &str = "READ";
/// A de que se sabe a conversa de cada uma. As análises de versões anteriores do programa não a têm.
const CONVERSATIONS: &str = "CONVERSATIONS";
/// A de que se procuraram contactos. As análises de versões anteriores do programa não os procuravam.
pub(super) const CONTACTS: &str = "CONTACTS";
/// Números de cada registo de que se procura o nome. Ninguém escreve a tantos: é para uma base feita para isto.
const NUMBERS: usize = 200;
/// Conversas de cada vez no ecrã.
const CONVERSATIONS_PAGE: u32 = 200;

/// Tira as mensagens e as chamadas das linhas guardadas, antes de se registar o fim da análise.
///
/// ponytail: corre de uma vez, com os comandos à espera. Se bases maiores do que as dos telefones o
/// tornarem lento, faz-se por partes à medida que as linhas chegam.
///
/// `notes` é o que já ficou por dizer, e guarda-se com o resto.
pub(super) fn derive(
    file: &mut CaseDb,
    id: &str,
    layouts: &[Layout],
    mut notes: Vec<ArtifactNote>,
) -> Result<(), CommandError> {
    // Antes de tudo: também o que ficar a meio diz a conversa de cada mensagem.
    let first = [CONVERSATIONS, CONTACTS].map(|code| ArtifactNote {
        code: code.to_owned(),
        subject: String::new(),
        count: 1,
    });
    file.add_artifacts(id, &[], &first).map_err(change_error)?;
    let tables: Vec<_> = layouts
        .iter()
        .map(|layout| Table {
            name: &layout.name,
            columns: layout.columns.as_deref(),
        })
        .collect();
    let plan = records::plan(&tables);
    let name = |table: usize| layouts.get(table).map_or("", |layout| &*layout.name);

    let mut lookup = Lookup::default();
    for lost in [false, true] {
        for helper in &plan.helpers {
            each_batch(file, id, helper.table, lost, |_, rows| {
                for row in rows {
                    let values = content(&row)?;
                    lookup.add(helper, row.row_number, &borrowed(&values), lost);
                }
                Ok(())
            })?;
        }
    }

    // A mesma mensagem volta muitas vezes do espaço livre: mostra-se uma vez, e conta-se o resto. A
    // chave é ao acaso, para ninguém fabricar uma mensagem que esconda outra.
    let hasher = RandomState::new();
    let mut seen = HashSet::new();
    let mut copies = 0;
    // Chamadas de grupo de que só se sabe de uma pessoa, ou de nenhuma.
    let mut alone = 0;
    // Mensagens e pessoas que estão na base, nas tabelas antigas e nas novas.
    let mut versions = [[0_u64; 2]; 2];
    for lost in [false, true] {
        lookup.reading(lost);
        for source in &plan.sources {
            each_batch(file, id, source.table, lost, |file, rows| {
                let mut found = Vec::new();
                for row in rows {
                    let values = content(&row)?;
                    let values = borrowed(&values);
                    let Some(mut record) =
                        records::read(source, row.row_number, &values, row.truncated, &lookup)
                    else {
                        continue;
                    };
                    // À parte: uma cópia apagada é igual, mesmo que já não se saiba a conversa dela.
                    let thread = std::mem::take(&mut record.thread);
                    let contact = source.kind == Kind::Contact;
                    let conversation = if contact {
                        record.number.as_deref().map(person_key)
                    } else {
                        record.conversation(&thread, lost)
                    };
                    let aliases = std::mem::take(&mut record.aliases);
                    if source.kind == Kind::Call
                        && record.chat.is_some()
                        && record.number.as_ref().is_none_or(|all| !all.contains(", "))
                    {
                        alone += 1;
                    }
                    if !lost && matches!(source.kind, Kind::Message | Kind::Member) {
                        let kind = usize::from(source.kind == Kind::Member);
                        versions[kind][usize::from(source.old)] += 1;
                    }
                    let text_unreadable = record.text == Text::Unreadable;
                    // Se falta alguma coisa, duas que parecem iguais podem ser mesmo duas.
                    if (contact
                        || record.message.is_some()
                        || (record.time_ms.is_some() || source.kind == Kind::Member)
                            && (record.number.is_some() || record.chat.is_some()))
                        && !text_unreadable
                        && !row.truncated
                    {
                        // O Android escreve e muda o nome de uma chamada depois dela: a linha antiga é a mesma.
                        let name = (source.kind == Kind::Call).then(|| record.name.take());
                        let new = seen.insert(hasher.hash_one((source.kind.as_str(), &record)));
                        if let Some(name) = name {
                            record.name = name;
                        }
                        if lost && !new {
                            copies += 1;
                            continue;
                        }
                    }
                    // Depois de comparada: a que está na base não diz o mesmo.
                    if lost {
                        record.recovered();
                    }
                    found.push(NewArtifact {
                        row_id: row.id,
                        kind: source.kind.as_str(),
                        lost,
                        direction: record.direction.map(records::Direction::as_str),
                        state: record.state,
                        recently_deleted: record.recently_deleted,
                        number: record.number,
                        number_recovered: record.number_recovered,
                        service: record.service,
                        time_raw: record.time_raw,
                        time_ms: record.time_ms,
                        duration: record.duration,
                        text: match record.text {
                            Text::Known(text) => Some(text),
                            Text::None | Text::Unreadable => None,
                        },
                        text_unreadable,
                        chat: record.chat,
                        chat_name: record.chat_name.or_else(|| thread.name(lost)),
                        conversation,
                        name: record.name,
                        video: record.video,
                        media: record.media.map(new_media),
                        more: record.more.into_iter().map(new_media).collect(),
                        subject: record.subject,
                        recipients: record.recipients,
                        text_note: record.text_note,
                    });
                    // A mesma pessoa, com o outro endereço dela.
                    for alias in aliases {
                        found.extend(found.last().cloned().map(|last| NewArtifact {
                            conversation: Some(person_key(&alias)),
                            number: Some(alias),
                            ..last
                        }));
                    }
                }
                file.add_artifacts(id, &found, &[]).map_err(change_error)
            })?;
        }
    }

    let mut note = |code: &str, subject: &str, count: u64| {
        let same = notes
            .iter_mut()
            .find(|note| note.code == code && note.subject == subject);
        match same {
            Some(note) => note.count += count,
            None => notes.push(ArtifactNote {
                code: code.to_owned(),
                subject: subject.to_owned(),
                count,
            }),
        }
    };
    for table in &plan.unknown {
        // Um telefone que respondeu que não tem nenhuma não esconde nada.
        let answer = name(*table).starts_with("content://");
        if answer
            && file
                .raw_rows(id, *table, false, 0, 1)
                .map_err(change_error)?
                .is_empty()
        {
            continue;
        }
        note("UNKNOWN_LAYOUT", name(*table), 1);
    }
    copies += lookup.copies();
    if copies > 0 {
        note("COPIES_HIDDEN", "", copies);
    }
    if !plan.sources.is_empty() || !plan.unknown.is_empty() {
        let rows = file.count_rows(id, None).map_err(change_error)?;
        if rows > 0 {
            note("ROWS_WITHOUT_TABLE", "", rows);
        }
    }
    if lookup.is_full() || plan.helper_missing {
        note("NUMBERS_MISSING", "", 1);
    }
    if lookup.is_media_full() || plan.media_missing {
        note("MEDIA_MISSING", "", 1);
    }
    if lookup.not_people() > 0 {
        note("NOT_PEOPLE", "", lookup.not_people());
    }
    if alone > 0 {
        note("GROUP_CALL_PEOPLE", "", alone);
    }
    let shared = count(lookup.shared_calls());
    if shared > 0 {
        note("CALL_SETS", "", shared.into());
    }
    if versions.iter().any(|[new, old]| *new > 0 && *old > 0) {
        note("TWO_VERSIONS", "", 1);
    }
    // A última coisa: sem isto, não se sabe se se procurou em tudo.
    note(READ, "", 1);
    file.add_artifacts(id, &[], &notes).map_err(change_error)
}

fn new_media(media: records::Media) -> ArtifactMedia {
    ArtifactMedia {
        kind: media.kind.to_owned(),
        path: media.path,
        name: media.name,
        caption: media.caption,
        mime: media.mime,
        size: media.size.filter(|size| i64::try_from(*size).is_ok()),
        sha256: media.sha256,
        recovered: media.recovered,
    }
}

pub(super) fn each_batch(
    file: &mut CaseDb,
    id: &str,
    table: usize,
    lost: bool,
    mut work: impl FnMut(&mut CaseDb, Vec<RawRow>) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let mut after = 0;
    loop {
        let rows = file.raw_rows(id, table, lost, after, BATCH);
        let rows = rows.map_err(change_error)?;
        let Some(last) = rows.last() else {
            return Ok(());
        };
        after = last.id;
        work(file, rows)?;
    }
}

pub(super) fn content(row: &RawRow) -> Result<Vec<Owned>, CommandError> {
    wire::values(&row.content).ok_or_else(|| CommandErrorCode::CaseUnreadable.into())
}

pub(super) fn borrowed(values: &[Owned]) -> Vec<Value<'_>> {
    let value = |value| match value {
        &Owned::Null => Value::Null,
        &Owned::Absent => Value::Absent,
        &Owned::Int(number) => Value::Int(number),
        &Owned::Real(bits) => Value::Real(f64::from_bits(bits)),
        Owned::Text(text) => Value::Text(text),
        Owned::Blob(bytes) => Value::Blob(bytes),
    };
    values.iter().map(value).collect()
}

/// Se se procurou em todas as linhas.
pub(super) fn was_read(notes: &[ArtifactNote]) -> bool {
    notes.iter().any(|note| note.code == READ)
}

/// Se uma análise encontrou tudo o que a base tem deste tipo.
pub(super) fn whole(
    file: &CaseDb,
    id: &str,
    kind: Option<ArtifactKind>,
) -> Result<bool, CommandError> {
    let notes = file.artifact_notes(id).map_err(change_error)?;
    let unknown = [
        "UNKNOWN_LAYOUT",
        "NUMBERS_MISSING",
        "NOT_READ",
        // As MMS, ou o texto de algumas.
        "MMS_NOT_SHOWN",
        "MEDIA_MISSING",
    ];
    Ok(analyses::read_all(file, id)?
        && was_read(&notes)
        && (kind != Some(ArtifactKind::Contact) || notes.iter().any(|note| note.code == CONTACTS))
        && !notes.iter().any(|note| unknown.contains(&&*note.code)))
}

/// Quantas há de cada.
pub(super) fn counts(file: &CaseDb, id: &str) -> Result<ArtifactCounts, CommandError> {
    let counts = file.artifact_counts(id).map_err(change_error)?;
    let of = |kind: Kind, lost| {
        let mut counts = counts.iter();
        let found = counts.find(|found| found.kind == kind.as_str() && found.lost == lost);
        found.map_or(0, |found| found.count)
    };
    Ok(ArtifactCounts {
        messages: of(Kind::Message, false),
        lost_messages: of(Kind::Message, true),
        calls: of(Kind::Call, false),
        lost_calls: of(Kind::Call, true),
        members: of(Kind::Member, false),
        lost_members: of(Kind::Member, true),
        contacts: of(Kind::Contact, false),
        lost_contacts: of(Kind::Contact, true),
    })
}

/// Quantas há de cada, e o que ficou por dizer.
pub(super) fn summary(
    file: &CaseDb,
    id: &str,
) -> Result<(ArtifactCounts, Vec<ArtifactNoteView>), CommandError> {
    let counts = counts(file, id)?;
    let mut notes = file.artifact_notes(id).map_err(change_error)?;
    // Uma análise interrompida, ou feita antes de se saber procurar.
    if !was_read(&notes) {
        notes.push(ArtifactNote {
            code: "NOT_READ".to_owned(),
            subject: String::new(),
            count: 1,
        });
    }
    if was_read(&notes) && !notes.iter().any(|note| note.code == CONTACTS) {
        notes.push(ArtifactNote {
            code: "NO_CONTACTS".to_owned(),
            subject: String::new(),
            count: 1,
        });
    }
    if counts != ArtifactCounts::default() && !notes.iter().any(|note| note.code == CONVERSATIONS) {
        notes.push(ArtifactNote {
            code: "NO_CONVERSATIONS".to_owned(),
            subject: String::new(),
            count: 1,
        });
    }
    let notes = notes
        .into_iter()
        .filter(|note| ![READ, CONVERSATIONS, CONTACTS].contains(&&*note.code))
        .map(|note| ArtifactNoteView {
            code: note.code,
            subject: note.subject,
            count: note.count,
        });
    Ok((counts, notes.collect()))
}

impl Core {
    /// Uma página de mensagens ou de chamadas: as que estão na base, ou as outras.
    pub(super) fn job_artifacts(
        &self,
        work: &mut Work,
        input: &ArtifactsInput,
    ) -> Result<Vec<ArtifactView>, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let kind = kind(input.kind);
        let found = case
            .file
            .artifacts(&input.job_id, kind, input.lost, input.skip, PAGE);
        views(&case.file, &input.job_id, found.map_err(change_error)?)
    }

    /// Uma página das conversas de uma análise.
    pub(super) fn conversations(
        &self,
        work: &mut Work,
        input: &ConversationsInput,
    ) -> Result<ConversationsView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let found = case
            .file
            .conversations(&input.job_id, input.skip, CONVERSATIONS_PAGE);
        let (total, found) = found.map_err(change_error)?;
        Ok(ConversationsView {
            total,
            conversations: conversation_views(&case.file, &input.job_id, found)?,
        })
    }

    /// Uma página das mensagens e das chamadas de uma conversa, juntas.
    pub(super) fn conversation(
        &self,
        work: &mut Work,
        input: &ConversationInput,
    ) -> Result<Vec<ArtifactView>, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let key = input.key.as_deref();
        let found = case
            .file
            .conversation(&input.job_id, key, input.lost, input.skip, PAGE);
        views(&case.file, &input.job_id, found.map_err(change_error)?)
    }

    /// Uma página do que está na base de uma cópia sem uma igual na base da outra.
    pub(super) fn compare_artifacts(
        &self,
        work: &mut Work,
        input: &CompareInput,
    ) -> Result<ComparisonView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let file = &case.file;
        for id in [&input.job_id, &input.other_job_id] {
            // Sem esta análise, faltava tudo.
            if file.analyses(Some(id)).map_err(change_error)?.is_empty() {
                return Err(CommandErrorCode::NothingToAnalyse.into());
            }
        }
        let found = file.missing_artifacts(
            &input.job_id,
            &input.other_job_id,
            kind(input.kind),
            input.skip.into(),
            PAGE as usize,
        );
        let found = found.map_err(change_error)?;
        let other = &input.other_job_id;
        let counts = file.artifact_counts(other).map_err(change_error)?;
        let mut same_kind = counts
            .iter()
            .filter(|found| !found.lost && found.kind == kind(input.kind));
        Ok(ComparisonView {
            total: found.total,
            readdressed_total: found.readdressed_total,
            readdressed: found.readdressed,
            other_total: same_kind.next().map_or(0, |found| found.count),
            other_read: whole(file, other, Some(input.kind))?,
            artifacts: views(file, &input.job_id, found.page)?,
        })
    }
}

pub(super) const fn kind(kind: ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::Message => Kind::Message,
        ArtifactKind::Call => Kind::Call,
        ArtifactKind::Member => Kind::Member,
        ArtifactKind::Contact => Kind::Contact,
    }
    .as_str()
}

/// Os nomes que os contactos dão a cada lista de números.
pub(super) fn names<'a>(
    file: &CaseDb,
    job_id: &str,
    lists: impl Iterator<Item = Vec<&'a str>>,
) -> Result<Vec<Vec<KnownName>>, CommandError> {
    let lists: Vec<Vec<&str>> = lists.collect();
    let mut keys: Vec<_> = lists.iter().flatten().map(|one| person_key(one)).collect();
    keys.sort_unstable();
    keys.dedup();
    let found = file.contact_names(job_id, &keys).map_err(change_error)?;
    let found: HashMap<_, _> = keys.into_iter().zip(found).collect();
    let views = lists.into_iter().map(|numbers| {
        let mut seen = HashSet::new();
        let names = numbers.into_iter().filter_map(|number| {
            let key = person_key(number);
            let names = found.get(&key)?;
            Some((number, key, names))
        });
        let names = names.filter(|(_, key, _)| seen.insert(key.clone()));
        let names = names.flat_map(|(number, key, names)| {
            // Sem nome, o Android põe o número no lugar dele.
            let more = names.len() > NAMES;
            let names = names.iter().take(NAMES);
            let names = names.filter(move |one| person_key(&one.name) != key);
            names.map(move |one| KnownName {
                number: number.to_owned(),
                name: one.name.clone(),
                own: one.own,
                uncertain: one.uncertain,
                path: one.path.clone(),
                elsewhere: one.elsewhere,
                more,
            })
        });
        names.collect()
    });
    Ok(views.collect())
}

fn split(numbers: &str) -> impl Iterator<Item = &str> {
    numbers.split(", ")
}

fn conversation_views(
    file: &CaseDb,
    job_id: &str,
    found: Vec<ConversationRecord>,
) -> Result<Vec<ConversationView>, CommandError> {
    let mut views: Vec<_> = found.into_iter().map(conversation_view).collect();
    let numbers = views.iter().map(|view| {
        let people = view.people.iter().map(String::as_str);
        view.address.as_deref().into_iter().chain(people).collect()
    });
    let names = names(file, job_id, numbers)?;
    for (view, names) in views.iter_mut().zip(names) {
        view.names = names;
    }
    Ok(views)
}

fn conversation_view(found: ConversationRecord) -> ConversationView {
    let key = found.key.as_deref().unwrap_or_default();
    let known = key.strip_prefix('=').or_else(|| key.strip_prefix('?'));
    ConversationView {
        // O número que o telefone dá a uma conversa não diz nada a ninguém.
        address: known.map(str::to_owned),
        uncertain: !key.starts_with(['=', '#']),
        key: found.key,
        name: found.name,
        people: found.people,
        names: Vec::new(),
        people_total: found.people_total,
        messages: found.messages,
        calls: found.calls,
        lost_messages: found.lost_messages,
        lost_calls: found.lost_calls,
        first_ms: found.first_ms,
        last_ms: found.last_ms,
    }
}

/// O que se mostra destes registos da análise `job_id`, com o ficheiro de cada mensagem se está no caso.
pub(super) fn views(
    file: &CaseDb,
    job_id: &str,
    found: Vec<ArtifactRecord>,
) -> Result<Vec<ArtifactView>, CommandError> {
    let mut views = whole_views(file, job_id, found, None)?;
    for view in &mut views {
        let (text, cut) = view.text.take().map(shorten).unzip();
        (view.text, view.cut) = (text, cut.unwrap_or_default());
        let media = view.media.iter_mut().chain(&mut view.more);
        let captions = media.map(|media| &mut media.caption);
        let names = [&mut view.chat_name, &mut view.name, &mut view.subject];
        for text in names.into_iter().chain(captions) {
            *text = text.take().map(short);
        }
    }
    Ok(views)
}

/// O mesmo, com os textos inteiros. Com `only`, os ficheiros só se procuram nessas importações.
pub(super) fn whole_views(
    file: &CaseDb,
    job_id: &str,
    found: Vec<ArtifactRecord>,
    only: Option<&[String]>,
) -> Result<Vec<ArtifactView>, CommandError> {
    let read_all = analyses::read_all(file, job_id)?;
    let media: Vec<_> = found
        .iter()
        .flat_map(|record| record.media.iter().chain(&record.more))
        .collect();
    let files = file.media_files(job_id, &media, only);
    let mut files = files.map_err(change_error)?.into_iter();
    let numbers = found.iter().map(|record| {
        // Um contacto já é o nome.
        let all = (record.number.iter().chain(&record.recipients))
            .filter(|_| record.kind != Kind::Contact.as_str());
        all.flat_map(|all| split(all)).take(NUMBERS).collect()
    });
    let names = names(file, job_id, numbers)?;
    let mut bookmarks = file.bookmarks().map_err(change_error)?;
    let views = found.into_iter().zip(names).map(|(mut record, names)| {
        let mut shown = |media| media_view(media, files.next().unwrap_or(MediaFile::Missing));
        let media = record.media.take().map(&mut shown);
        let more = std::mem::take(&mut record.more);
        let more = more.into_iter().map(shown).collect();
        let bookmark = bookmarks.remove(&record.id).map(bookmarks::view);
        ArtifactView {
            bookmark,
            ..view(record, media, more, names, read_all)
        }
    });
    Ok(views.collect())
}

/// O que cabe no ecrã, e se havia mais.
fn shorten(text: String) -> (String, bool) {
    match text.char_indices().nth(TEXT_SHOWN) {
        Some((end, _)) => (text.get(..end).unwrap_or_default().to_owned(), true),
        None => (text, false),
    }
}

pub(super) fn short(text: String) -> String {
    match shorten(text) {
        (text, true) => text + "…",
        (text, false) => text,
    }
}

fn media_view(media: ArtifactMedia, file: MediaFile) -> MediaView {
    let (state, object_id, file, confirmed) = match file {
        MediaFile::Missing => (MediaState::Missing, None, None, None),
        MediaFile::Ambiguous => (MediaState::Ambiguous, None, None, None),
        MediaFile::Found {
            object_id,
            path,
            confirmed,
        } => (MediaState::Present, Some(object_id), Some(path), confirmed),
    };
    MediaView {
        kind: media.kind,
        path: media.path,
        name: media.name,
        caption: media.caption,
        mime: media.mime,
        size: media.size,
        recovered: media.recovered,
        state,
        object_id,
        file,
        confirmed,
    }
}

fn view(
    record: ArtifactRecord,
    media: Option<MediaView>,
    more: Vec<MediaView>,
    names: Vec<KnownName>,
    read_all: bool,
) -> ArtifactView {
    let size = record.text.as_ref().map_or(0, |text| count(text.len()));
    ArtifactView {
        id: record.id,
        kind: match &*record.kind {
            "CALL" => ArtifactKind::Call,
            "MEMBER" => ArtifactKind::Member,
            "CONTACT" => ArtifactKind::Contact,
            _ => ArtifactKind::Message,
        },
        direction: record.direction,
        state: record.state,
        recently_deleted: record.recently_deleted,
        number: record.number,
        number_recovered: record.number_recovered,
        service: record.service,
        time_raw: record.time_raw,
        time_ms: record.time_ms,
        duration: record.duration,
        text: record.text,
        text_unreadable: record.text_unreadable,
        cut: false,
        size,
        chat: record.chat,
        chat_name: record.chat_name,
        name: record.name,
        names,
        video: record.video,
        media,
        more,
        recipients: record.recipients,
        text_note: record.text_note,
        subject: record.subject,
        table: record.table,
        origin: record.origin,
        row_number: record.row_number.map(|number| number.to_string()),
        page: record.page,
        offset: record.offset,
        truncated: record.truncated,
        version: record.version.map(analyses::version_view),
        still_live: record.still_live.filter(|live| *live || read_all),
        bookmark: None,
    }
}
