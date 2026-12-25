//! A pesquisa em todas as mensagens, chamadas e contactos do caso. Sem nada para procurar, é a timeline.
//!
//! ponytail: lê tudo de cada vez, sem um índice, e com os comandos à espera. Meio milhão de mensagens são 2,5
//! segundos no computador de desenvolvimento. Um índice de palavras não encontra pedaços delas nem emojis, e encarece
//! cada análise; se numa máquina básica demorar demais, junta-se um.

use std::collections::{HashMap, HashSet};

use domain_processing::records::{self, Kind, Table, person_key};
use storage_sqlite::{AnalysisRecord, CaseDb, ScannedArtifact};

use super::{Core, Work, artifacts, backups::fold, cases::change_error};
use crate::command::{
    CommandError, CommandErrorCode, FoundView, SearchInput, SearchView, TimePrecision,
};

/// Resultados de cada vez no ecrã.
const PAGE: usize = 50;

/// Uma análise em que se procura.
struct Place {
    record: AnalysisRecord,
    application: Option<&'static str>,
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
        let key = person_key(written);
        let number = written
            .chars()
            .all(|c| c.is_ascii_digit() || " -().+".contains(c));
        let digits: String = written.chars().filter(char::is_ascii_digit).collect();
        Self {
            // Um número inteiro só é ele próprio, e não o fim de outro mais comprido.
            part: (number && !digits.is_empty() && !key.starts_with('+')).then_some(digits),
            words: if number { Vec::new() } else { words(written) },
            key,
            named: HashSet::new(),
        }
    }

    fn is_named(&self, names: [Option<&str>; 2]) -> bool {
        let names = names.into_iter().flatten();
        has_all(&self.words, names)
    }

    fn matches(&self, found: &ScannedArtifact<'_>) -> bool {
        let lists = [found.number, found.chat, found.recipients];
        let mut addresses = lists.into_iter().flatten().flat_map(|all| all.split(", "));
        self.is_named([found.name, found.chat_name])
            || addresses.any(|address| {
                let key = person_key(address);
                key == self.key
                    || self.named.contains(&key)
                    || has_all(&self.words, [address].into_iter())
                    || self.part.as_ref().is_some_and(|part| {
                        let digits: String = address.chars().filter(char::is_ascii_digit).collect();
                        digits.contains(part)
                    })
            })
    }
}

fn words(text: &str) -> Vec<String> {
    fold(text).split_whitespace().map(str::to_owned).collect()
}

/// Se estes textos, juntos, têm todas as palavras. Sem nenhuma, não têm.
fn has_all<'a>(words: &[String], texts: impl Iterator<Item = &'a str>) -> bool {
    if words.is_empty() {
        return false;
    }
    let mut all = String::new();
    for text in texts {
        all.push_str(&fold(text));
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
        let (places, contacts, repeated) = places(file, input)?;

        let text = (!input.text.trim().is_empty()).then(|| words(&input.text));
        let mut person =
            (!input.person.trim().is_empty()).then(|| Person::new(input.person.trim()));
        let kinds: &[&str] = match input.kind {
            None => &[Kind::Message.as_str(), Kind::Call.as_str()],
            Some(ref kind) => &[artifacts::kind(*kind)],
        };
        let bounded = input.from_ms.is_some() || input.until_ms.is_some();
        let everything = text.is_none() && person.is_none();

        let mut view = SearchView::default();
        let mut named: HashMap<&str, HashSet<String>> = HashMap::new();
        if let Some(person) = person.as_ref().filter(|person| !person.words.is_empty()) {
            for contact in &contacts {
                // De outra importação não: pode ser outro telefone.
                let named = named.entry(&contact.session_id).or_default();
                let visit = &mut |found: ScannedArtifact<'_>| {
                    if let Some(number) = found.number
                        && person.is_named([found.name, found.chat_name])
                    {
                        named.insert(person_key(number));
                    }
                };
                let scan =
                    file.scan_artifacts(&contact.id, &[Kind::Contact.as_str()], true, false, visit);
                scan.map_err(change_error)?;
            }
        }
        // A data, o `id` e a análise de cada um.
        let mut matched = Vec::new();
        for (index, place) in places.iter().enumerate() {
            let record = &place.record;
            if let Some(person) = &mut person {
                let named = named.get(&*record.session_id);
                person.named = named.cloned().unwrap_or_default();
            }
            let visit = &mut |found: ScannedArtifact<'_>| {
                let inside = found.time_ms.is_none_or(|time| {
                    input.from_ms.is_none_or(|from| time >= from)
                        && input.until_ms.is_none_or(|until| time < until)
                });
                if !inside
                    || person
                        .as_ref()
                        .is_some_and(|person| !person.matches(&found))
                {
                    return;
                }
                if let Some(words) = &text
                    && !has_all(words, found.texts())
                {
                    view.unread += u64::from(found.incomplete);
                    return;
                }
                if bounded && found.time_ms.is_none() {
                    view.undated += 1;
                    return;
                }
                if found.lost {
                    view.lost_total += 1;
                } else {
                    view.total += 1;
                }
                if found.lost == input.lost {
                    matched.push((found.time_ms, found.id, index));
                }
            };
            let scan = file.scan_artifacts(&record.id, kinds, !everything, text.is_some(), visit);
            scan.map_err(change_error)?;
            if !artifacts::whole(file, &record.id, input.kind)? {
                view.partial.push(shown_path(record));
            }
        }
        view.repeated = repeated;
        matched.sort_unstable_by(|one, other| other.cmp(one));
        let skip = usize::try_from(input.skip).unwrap_or(usize::MAX);
        let page: Vec<_> = matched.into_iter().skip(skip).take(PAGE).collect();
        view.found = found_views(file, &places, &page)?;
        Ok(view)
    }
}

fn shown_path(record: &AnalysisRecord) -> String {
    record.original.as_ref().unwrap_or(&record.path).clone()
}

/// O que [`places`] dá.
type Places = (Vec<Place>, Vec<AnalysisRecord>, u32);

/// As análises em que se procura, aquelas de que se tiram os nomes, e quantas ficaram de fora por serem da mesma
/// base que uma mais recente, que se leu toda. Sem isto, cada mensagem aparecia duas vezes.
fn places(file: &CaseDb, input: &SearchInput) -> Result<Places, CommandError> {
    let (mut places, mut contacts) = (Vec::new(), Vec::new());
    let (mut covered, mut repeated) = (HashSet::new(), 0);
    // Da mais recente para a mais antiga.
    for record in file.analyses(None).map_err(change_error)? {
        let session = input.session_id.as_ref();
        if record.parser_name != "sqlite" || session.is_some_and(|only| *only != record.session_id)
        {
            continue;
        }
        let application = application(file, &record.id)?;
        let wanted = input.application.as_ref();
        // De uma que não se sabe de que aplicação é, só se diz se ficou por ler.
        let wanted = wanted.is_none_or(|wanted| application.is_none_or(|found| found == wanted));
        if covered.contains(&record.object_id) {
            repeated += u32::from(wanted);
            continue;
        }
        if artifacts::whole(file, &record.id, None)? {
            covered.insert(record.object_id.clone());
        }
        contacts.push(record.clone());
        if wanted {
            places.push(Place {
                record,
                application,
            });
        }
    }
    Ok((places, contacts, repeated))
}

/// A aplicação de uma base, pelas tabelas dela.
fn application(file: &CaseDb, job_id: &str) -> Result<Option<&'static str>, CommandError> {
    let found = file.table_layouts(job_id).map_err(change_error)?;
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
    Ok(records::plan(&tables).application())
}

/// O que se mostra de cada um, pela mesma ordem.
fn found_views(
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
            let raw = artifact.time_raw.as_deref();
            let raw = raw.filter(|_| artifact.time_ms.is_some());
            let view = FoundView {
                path: shown_path(&place.record),
                application: place.application.map(str::to_owned),
                time_precision: raw.map(|raw| {
                    if records::to_the_millisecond(raw) {
                        TimePrecision::Millisecond
                    } else {
                        TimePrecision::Second
                    }
                }),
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
        person.named.insert(person_key("841"));
        assert!(person.matches(&of("841")));
    }

    #[test]
    fn words_do_not_cross_from_one_text_to_the_other() {
        assert!(has_all(
            &words("policia 🚓"),
            ["A POLÍCIA", "vem 🚓"].into_iter()
        ));
        assert!(!has_all(&words("ab"), ["a", "b"].into_iter()));
        // Um acento sozinho não é nada que se procure, e não encontra tudo.
        assert!(!has_all(&words("\u{301}"), ["a"].into_iter()));
    }
}
