//! A pesquisa em todas as mensagens, chamadas e contactos do caso. Sem nada para procurar, é a timeline.
//!
//! ponytail: lê tudo de cada vez, sem um índice, e com os comandos à espera. Meio milhão de mensagens são 2,5
//! segundos no computador de desenvolvimento. Um índice de palavras não encontra pedaços delas nem emojis, e encarece
//! cada análise; se numa máquina básica demorar demais, junta-se um.

use std::collections::{HashMap, HashSet};

use domain_processing::{
    links::is_group,
    records::{self, Kind, Table, person_key},
};
use storage_sqlite::{AnalysisRecord, ArtifactCount, ArtifactNote, CaseDb, ScannedArtifact};

use super::{Core, Work, analyses, artifacts, backups::fold, cases::change_error};
use crate::command::{
    ArtifactKind, ArtifactView, CommandError, CommandErrorCode, FoundView, SearchInput, SearchView,
    TimePrecision,
};

/// Resultados de cada vez no ecrã.
pub(super) const PAGE: usize = 50;

/// Uma análise em que se procura.
pub(super) struct Place {
    pub record: AnalysisRecord,
    pub application: Option<&'static str>,
    /// É da aplicação que se pediu, ou não se sabe de que aplicação é.
    pub wanted: bool,
    /// Pode ter contactos.
    contacts: bool,
}

/// De quem são as mensagens que se querem.
struct Person {
    /// O número, como em `conversation`.
    key: String,
    /// Uma parte de um número, só com algarismos.
    part: Option<String>,
    /// As palavras de um nome.
    words: Vec<String>,
    /// Os números a que os contactos desta importação dão esse nome.
    named: HashSet<String>,
}

impl Person {
    fn new(written: &str) -> Self {
        let key = number_key(written);
        let number = written
            .chars()
            .all(|c| c.is_ascii_digit() || " -().+".contains(c));
        let digits: String = written.chars().filter(char::is_ascii_digit).collect();
        Self {
            // Um número inteiro só é ele próprio, e não o fim de outro mais comprido.
            part: (number && !digits.is_empty() && !person_key(written).starts_with('+'))
                .then_some(digits),
            words: if number { Vec::new() } else { words(written) },
            key,
            named: HashSet::new(),
        }
    }

    /// Se um destes nomes, sozinho, é o que se procura: o de quem escreveu e o do grupo não são de uma pessoa só.
    fn is_named(&self, names: [Option<&str>; 2]) -> bool {
        let mut names = names.into_iter().flatten();
        names.any(|name| has_all(&self.words, [name].into_iter()))
    }

    fn matches(&self, found: &ScannedArtifact<'_>) -> bool {
        self.is_named([found.name, found.chat_name])
            || addresses(found).any(|address| {
                let key = number_key(address);
                key == self.key
                    // Sem o `+`, que há quem não escreva.
                    || self.key.strip_prefix('+') == Some(&*key)
                    || self.named.contains(&key)
                    || self.named.contains(&format!("+{key}"))
                    || has_all(&self.words, [address].into_iter())
                    || self.part.as_ref().is_some_and(|part| {
                        let digits: String = address.chars().filter(char::is_ascii_digit).collect();
                        // Os algarismos de um grupo, ou de um identificador, não são os de um número.
                        !is_group(address) && !address.ends_with("@lid") && digits.contains(part)
                    })
            })
    }
}

fn addresses<'a>(found: &ScannedArtifact<'a>) -> impl Iterator<Item = &'a str> {
    let lists = [found.number, found.chat, found.recipients];
    lists.into_iter().flatten().flat_map(|all| all.split(", "))
}

/// Se não se sabe ao certo de quem é: pode ser da pessoa que se procura, por nome ou por número.
fn is_anonymous(found: &ScannedArtifact<'_>, by_name: bool) -> bool {
    // Pode ter um nome, que não é o que os contactos dão ao número que não se conhece.
    if addresses(found).any(|address| address.ends_with("@lid")) {
        return true;
    }
    if by_name && found.name.is_some() {
        return false;
    }
    if found.outgoing {
        // De uma enviada para um grupo só há o grupo, e isso é dito no ecrã.
        addresses(found).next().is_none()
    } else {
        // Sem o número de quem a escreveu, pode estar lá o do grupo.
        found.number.or(found.chat).is_none_or(is_group)
    }
}

/// Como em `conversation`, e com `00` igual a `+`: aqui não se junta nada, e o número vê-se.
fn number_key(address: &str) -> String {
    let key = person_key(address);
    match key.strip_prefix("00") {
        Some(rest) if rest.bytes().all(|digit| digit.is_ascii_digit()) => format!("+{rest}"),
        _ => key,
    }
}

/// Como em `fold`, e sem o que só diz a cor de um símbolo.
fn plain(text: &str) -> String {
    let mut text = fold(text);
    text.retain(|c| !matches!(c, '\u{fe0e}' | '\u{fe0f}'));
    text
}

pub(super) fn words(text: &str) -> Vec<String> {
    plain(text).split_whitespace().map(str::to_owned).collect()
}

/// Se estes textos, juntos, têm todas as palavras. Sem nenhuma, não têm.
pub(super) fn has_all<'a>(words: &[String], texts: impl Iterator<Item = &'a str>) -> bool {
    if words.is_empty() {
        return false;
    }
    let mut all = String::new();
    for text in texts {
        all.push_str(&plain(text));
        // Uma palavra não começa num texto e acaba noutro.
        all.push('\n');
    }
    words.iter().all(|word| all.contains(word))
}

impl Core {
    /// Uma página do que se encontra, da data mais recente para a mais antiga; o que não tem data vem no fim.
    pub(super) fn search_artifacts(
        &self,
        work: &mut Work,
        input: &SearchInput,
    ) -> Result<SearchView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let file = &case.file;
        let mut view = SearchView::default();
        let (session, application) = (input.session_id.as_ref(), input.application.as_ref());
        let places = places(file, session, application, input.marked, &mut view.repeated)?;

        let text = (!input.text.trim().is_empty()).then(|| words(&input.text));
        let mut person =
            (!input.person.trim().is_empty()).then(|| Person::new(input.person.trim()));
        let kinds: &[&str] = match input.kind {
            None if input.marked => &[
                Kind::Message.as_str(),
                Kind::Call.as_str(),
                Kind::Member.as_str(),
                Kind::Contact.as_str(),
            ],
            None => &[Kind::Message.as_str(), Kind::Call.as_str()],
            Some(ref kind) => &[artifacts::kind(*kind)],
        };
        let bounded = input.from_ms.is_some() || input.until_ms.is_some();
        let everything = text.is_none() && person.is_none();
        let by_name = person
            .as_ref()
            .is_some_and(|person| !person.words.is_empty());
        let named = match &person {
            Some(person) if !person.words.is_empty() => named(file, &places, person)?,
            _ => HashMap::new(),
        };

        let marked = if input.marked {
            Some(file.bookmarks().map_err(change_error)?)
        } else {
            None
        };
        if !input.marked {
            (view.partial, view.gaps) =
                what_is_missing(file, &places, input.kind, by_name, person.is_some())?;
        } else if person.is_some() {
            // O que se marcou sabe-se todo, mas não de quem é.
            let best = self::places(file, session, application, false, &mut 0)?;
            (view.partial, view.gaps) = what_is_missing(file, &best, input.kind, by_name, true)?;
        }
        // A data, o `id` e a análise de cada um.
        let mut matched = Vec::new();
        for (index, place) in places.iter().enumerate() {
            let record = &place.record;
            if !place.wanted {
                continue;
            }
            if let Some(person) = &mut person {
                let named = named.get(&*record.session_id);
                person.named = named.cloned().unwrap_or_default();
            }
            let visit = &mut |found: ScannedArtifact<'_>| {
                let inside = found.time_ms.is_none_or(|time| {
                    input.from_ms.is_none_or(|from| time >= from)
                        && input.until_ms.is_none_or(|until| time < until)
                });
                let marked = marked
                    .as_ref()
                    .is_none_or(|marked| marked.contains_key(&found.id));
                if !inside || !marked {
                    return;
                }
                let is_theirs = person.as_ref().is_none_or(|person| person.matches(&found));
                if !is_theirs && !is_anonymous(&found, by_name) {
                    return;
                }
                let says = text
                    .as_ref()
                    .is_none_or(|words| has_all(words, found.texts()));
                if !is_theirs {
                    view.anonymous += u64::from(says || found.incomplete);
                } else if !says {
                    view.unread += u64::from(found.incomplete);
                } else if bounded && found.time_ms.is_none() {
                    view.undated += 1;
                } else {
                    if found.lost {
                        view.lost_total += 1;
                    } else {
                        view.total += 1;
                    }
                    if found.lost == input.lost {
                        matched.push((found.time_ms, found.id, index));
                    }
                }
            };
            let scan = file.scan_artifacts(&record.id, kinds, !everything, text.is_some(), visit);
            scan.map_err(change_error)?;
        }
        matched.sort_unstable_by(|one, other| other.cmp(one));
        let skip = usize::try_from(input.skip).unwrap_or(usize::MAX);
        let page: Vec<_> = matched.into_iter().skip(skip).take(PAGE).collect();
        view.found = found_views(file, &places, &page)?;
        Ok(view)
    }
}

/// Os números a que os contactos de cada importação dão este nome. De outra não: pode ser outro telefone.
fn named(
    file: &CaseDb,
    places: &[Place],
    person: &Person,
) -> Result<HashMap<String, HashSet<String>>, CommandError> {
    let mut all: HashMap<String, HashSet<String>> = HashMap::new();
    for place in places {
        let numbers = all.entry(place.record.session_id.clone()).or_default();
        let visit = &mut |found: ScannedArtifact<'_>| {
            let names = [found.name, found.chat_name];
            if let Some(number) = found.number
                // Os dois são da mesma pessoa.
                && has_all(&person.words, names.into_iter().flatten())
            {
                numbers.insert(number_key(number));
            }
        };
        let contact = [Kind::Contact.as_str()];
        let scan = file.scan_artifacts(&place.record.id, &contact, true, false, visit);
        scan.map_err(change_error)?;
    }
    Ok(all)
}

/// As análises que não encontraram tudo, e as outras a que pode faltar alguma coisa. Com `by_name`, também os nomes têm
/// de estar todos; com `people`, também de quem é cada registo.
pub(super) fn what_is_missing(
    file: &CaseDb,
    places: &[Place],
    kind: Option<ArtifactKind>,
    by_name: bool,
    people: bool,
) -> Result<(Vec<String>, Vec<String>), CommandError> {
    let (mut all_partial, mut all_gaps) = (Vec::new(), Vec::new());
    for place in places {
        let id = &place.record.id;
        let without_names =
            by_name && place.contacts && !artifacts::whole(file, id, Some(ArtifactKind::Contact))?;
        let has = |code: &str| {
            let notes = file.artifact_notes(id).map_err(change_error);
            notes.map(|notes| notes.iter().any(|note| note.code == code))
        };
        let partial = place.wanted
            && (!artifacts::whole(file, id, kind)?
            // Chamadas em que pode ter estado a pessoa que se procura.
            // De uma versão do programa que não conhecia tudo o que esta conhece, nem o dizia.
            || !has(artifacts::CONTACTS)?
            || people && has("GROUP_CALL_PEOPLE")?);
        let paths = if partial || without_names {
            &mut all_partial
        } else if place.wanted && (analyses::has_gaps(file, id)? || has("ROWS_WITHOUT_TABLE")?) {
            &mut all_gaps
        } else {
            continue;
        };
        paths.push(shown_path(&place.record));
    }
    Ok((all_partial, all_gaps))
}

pub(super) fn shown_path(record: &AnalysisRecord) -> String {
    record.original.as_ref().unwrap_or(&record.path).clone()
}

/// A análise mais completa de cada base, também das que só servem para os nomes. As outras contam-se em `repeated`: sem
/// isto, cada mensagem aparecia tantas vezes quantas a base foi analisada. Com `all`, vêm todas.
pub(super) fn places(
    file: &CaseDb,
    session: Option<&String>,
    application: Option<&String>,
    all: bool,
    repeated: &mut u32,
) -> Result<Vec<Place>, CommandError> {
    let mut places: Vec<Place> = Vec::new();
    let mut same: HashMap<String, usize> = HashMap::new();
    // Da mais recente para a mais antiga.
    for record in file.analyses(None).map_err(change_error)? {
        if !matches!(record.parser_name.as_str(), "sqlite" | "content")
            || session.is_some_and(|only| *only != record.session_id)
        {
            continue;
        }
        if let Some(place) = same
            .get(&record.object_id)
            .and_then(|at| places.get_mut(*at))
        {
            *repeated += u32::from(place.wanted);
            if completeness(file, &record)? > completeness(file, &place.record)? {
                *place = self::place(file, record, application)?;
            }
            continue;
        }
        // O que se marcou numa análise continua lá, mesmo que haja outra mais completa.
        if !all {
            same.insert(record.object_id.clone(), places.len());
        }
        places.push(place(file, record, application)?);
    }
    Ok(places)
}

/// Quanto mais alto, mais se encontrou.
fn completeness(file: &CaseDb, record: &AnalysisRecord) -> Result<Rank, CommandError> {
    let id = &record.id;
    let counts = file.artifact_counts(id).map_err(change_error)?;
    let notes = file.artifact_notes(id).map_err(change_error)?;
    let ended = record.status == "COMPLETED";
    Ok(rank(
        &notes,
        &counts,
        ended,
        artifacts::whole(file, id, None)?,
    ))
}

type Rank = (bool, u64, bool, bool);

/// Uma análise que não diz que lhe falta alguma coisa pode ser de uma versão do programa que não sabia que faltava: o
/// que conta é o que se encontrou. Só na base, porque do que foi apagado uma versão antiga repetia as cópias.
/// Com o mesmo na base, ganha a que chegou ao fim: a outra pode não ter procurado o que foi apagado.
fn rank(notes: &[ArtifactNote], counts: &[ArtifactCount], ended: bool, whole: bool) -> Rank {
    let live = counts.iter().filter(|found| !found.lost);
    let live = live.map(|found| found.count).sum();
    (artifacts::was_read(notes), live, ended, whole)
}

/// A aplicação de uma base, que se vê pelas tabelas dela, e se pode ter contactos.
pub(super) fn application(
    file: &CaseDb,
    id: &str,
) -> Result<(Option<&'static str>, bool), CommandError> {
    let found = file.table_layouts(id).map_err(change_error)?;
    let columns = |columns: Option<&String>| {
        let columns = columns.map(|columns| serde_json::from_str::<Vec<String>>(columns));
        columns.transpose()
    };
    let columns: Result<Vec<_>, _> = found.iter().map(|(_, all)| columns(all.as_ref())).collect();
    let columns = columns.map_err(|_| CommandErrorCode::CaseUnreadable)?;
    let tables: Vec<_> = found
        .iter()
        .zip(&columns)
        .map(|((name, _), columns)| Table {
            name,
            columns: columns.as_deref(),
        })
        .collect();
    let plan = records::plan(&tables);
    let contacts = !plan.unknown.is_empty()
        || plan
            .sources
            .iter()
            .any(|source| source.kind == Kind::Contact);
    Ok((plan.application(), contacts))
}

fn place(
    file: &CaseDb,
    record: AnalysisRecord,
    wanted: Option<&String>,
) -> Result<Place, CommandError> {
    let (application, contacts) = application(file, &record.id)?;
    Ok(Place {
        // De uma que não se sabe de que aplicação é, só se diz se ficou por ler.
        wanted: wanted.is_none_or(|wanted| application.is_none_or(|found| found == wanted)),
        contacts,
        application,
        record,
    })
}

/// Sem uma data que se saiba, também não se sabe a precisão.
pub(super) fn precision(artifact: &ArtifactView) -> Option<TimePrecision> {
    let raw = artifact.time_raw.as_deref();
    let raw = raw.filter(|_| artifact.time_ms.is_some())?;
    Some(if records::to_the_millisecond(raw) {
        TimePrecision::Millisecond
    } else {
        TimePrecision::Second
    })
}

/// O que se mostra de cada um, pela mesma ordem.
pub(super) fn found_views(
    file: &CaseDb,
    places: &[Place],
    page: &[(Option<i64>, i64, usize)],
) -> Result<Vec<FoundView>, CommandError> {
    let mut found = HashMap::new();
    for (index, place) in places.iter().enumerate() {
        let ids = page.iter().filter(|(_, _, of)| *of == index);
        let ids: Vec<_> = ids.map(|(_, id, _)| *id).collect();
        if ids.is_empty() {
            continue;
        }
        let records = file.artifacts_by_id(&ids).map_err(change_error)?;
        for artifact in artifacts::views(file, &place.record.id, records)? {
            let view = FoundView {
                path: shown_path(&place.record),
                application: place.application.map(str::to_owned),
                time_precision: precision(&artifact),
                artifact,
            };
            found.insert(view.artifact.id, view);
        }
    }
    Ok(page
        .iter()
        .filter_map(|(_, id, _)| found.remove(id))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(number: &str) -> ScannedArtifact<'_> {
        ScannedArtifact {
            number: Some(number),
            ..ScannedArtifact::default()
        }
    }

    #[test]
    fn a_whole_number_is_only_itself_and_a_part_is_any_that_has_it() {
        let whole = Person::new("84 123 4567");
        for same in [
            "+258841234567",
            "258841234567@s.whatsapp.net",
            "1, 841234567",
        ] {
            assert!(whole.matches(&of(same)), "{same}");
        }
        assert!(!whole.matches(&of("+27841234567")));
        for (person, address) in [
            ("+27841234567", "0027841234567"),
            ("0027841234567", "+27841234567"),
            ("+27841234567", "27841234567"),
        ] {
            assert!(Person::new(person).matches(&of(address)), "{person}");
        }
        assert!(!Person::new("841234").matches(&of("120363841234000001@g.us")));
        assert!(!Person::new("841234").matches(&of("120363841234000001@lid")));
        // O fim de um número também pode começar por zeros.
        assert!(Person::new("0012345").matches(&of("+258840012345")));
        for near in ["+258841234567(smsft)", "tel:+258841234567"] {
            assert!(Person::new("1234567").matches(&of(near)), "{near}");
        }
        for group in ["chat841234567890", "120363841234000001@newsletter"] {
            assert!(!Person::new("841234").matches(&of(group)), "{group}");
        }
        let part = Person::new("1234");
        assert!(part.matches(&of("+258841234567")));
        assert!(!part.matches(&of("+258820000000")));
        // Só sinais não é um número nem um nome.
        assert!(!Person::new("+-").matches(&of("+258841234567")));
    }

    #[test]
    fn a_name_is_found_without_accents_and_in_any_order() {
        let mut person = Person::new("sitoe ÁNA");
        let named = |name| ScannedArtifact {
            name: Some(name),
            ..of("841")
        };
        assert!(person.matches(&named("Ana Maria Sitoe")));
        assert!(!person.matches(&named("Ana")));
        // A Ana do grupo dos Sitoe não é a Ana Sitoe.
        assert!(!person.matches(&ScannedArtifact {
            chat_name: Some("Família Sitoe"),
            ..named("Ana")
        }));
        person.named.insert(person_key("841"));
        assert!(person.matches(&of("841")));
        person.named.insert("+27841234567".to_owned());
        assert!(person.matches(&of("27841234567")));
    }

    #[test]
    fn who_is_not_known_is_told_from_who_is() {
        let none = ScannedArtifact::default();
        let named = |number| ScannedArtifact {
            name: Some("Aninha"),
            ..of(number)
        };
        let sent = |chat| ScannedArtifact {
            chat: Some(chat),
            outgoing: true,
            ..none
        };
        let received = ScannedArtifact {
            recipients: Some("841, 842"),
            ..none
        };
        for unknown in [
            none,
            received,
            of("chat841234567890"),
            of("1@g.us"),
            named("1@lid"),
        ] {
            assert!(is_anonymous(&unknown, true), "{unknown:?}");
        }
        for known in [of("841"), named("841"), sent("1@g.us")] {
            assert!(!is_anonymous(&known, true), "{known:?}");
        }
    }

    #[test]
    fn an_old_analysis_that_found_nothing_does_not_hide_a_new_one() {
        let note = |code: &str| ArtifactNote {
            code: code.to_owned(),
            subject: String::new(),
            count: 1,
        };
        let live = [ArtifactCount {
            kind: "MESSAGE".to_owned(),
            lost: false,
            count: 1,
        }];
        // A nova diz o que não conhece; a antiga nem sabia que não conhecia.
        let new = rank(&[note("READ"), note("UNKNOWN_LAYOUT")], &live, true, false);
        assert!(rank(&[note("READ")], &[], true, true) < new);
        assert!(rank(&[], &live, true, false) < new);
        // Uma repetição que se cancelou tem o mesmo na base, e pode não ter o que foi apagado.
        assert!(rank(&[note("READ")], &live, false, false) < new);
    }

    #[test]
    fn words_do_not_cross_from_one_text_to_the_other() {
        assert!(has_all(
            &words("policia 🚓"),
            ["A POLÍCIA", "vem 🚓"].into_iter()
        ));
        assert!(!has_all(&words("ab"), ["a", "b"].into_iter()));
        assert!(has_all(
            &words("\u{2764}\u{fe0f}"),
            ["\u{2764}"].into_iter()
        ));
        // Um acento sozinho não é nada que se procure, e não encontra tudo.
        assert!(!has_all(&words("\u{301}"), ["a"].into_iter()));
    }
}
