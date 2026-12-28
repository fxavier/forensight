//! Quem comunicou com quem, e quando: as contagens por ligação, por dia e por hora de todas as análises do caso.
//!
//! ponytail: lê tudo de cada vez, como a pesquisa, também para cada página dos registos de uma ligação. Se numa máquina
//! básica demorar demais, guarda-se o que se contou.

use std::{
    collections::{BTreeMap, HashMap, hash_map::RandomState},
    hash::BuildHasher as _,
};

use domain_processing::{
    links::{Said, Tie, is_group, ties},
    records::Kind,
};
use storage_sqlite::ScannedArtifact;

use super::{
    Core, Work, artifacts,
    cases::change_error,
    search::{self, found_views, places, what_is_missing},
};
use crate::command::{CommandError, CountsView, DayView, LinkRef, LinkView, LinksInput, LinksView};

/// Ligações de cada vez no ecrã.
const PAGE: usize = 200;
/// Dias que se dão, os mais recentes: mais de cinquenta anos. Mais do que isto só numa base com datas inventadas.
const DAYS: usize = 20_000;
const HOUR: i64 = 3_600_000;

#[derive(Default)]
struct Tally {
    counts: CountsView,
    outgoing: u64,
    incoming: u64,
    first_ms: Option<i64>,
    last_ms: Option<i64>,
    /// O nome do grupo.
    name: Option<String>,
    /// Uma análise desta importação, para os nomes.
    place: usize,
}

fn add(counts: &mut CountsView, call: bool) {
    if call {
        counts.calls += 1;
    } else {
        counts.messages += 1;
    }
}

fn said<'a>(found: &ScannedArtifact<'a>) -> Said<'a> {
    Said {
        conversation: found.conversation,
        // Ao que está na base, uma linha apagada não dá um número.
        number: found
            .number
            .filter(|_| found.lost || !found.number_recovered),
        recipients: found.recipients,
        outgoing: found.outgoing,
    }
}

impl Core {
    /// Uma página das ligações, da que tem mais registos para a que tem menos. Com uma escolhida, só os números dela, e
    /// uma página dos registos que a provam.
    pub(super) fn list_links(
        &self,
        work: &mut Work,
        input: &LinksInput,
    ) -> Result<LinksView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let file = &case.file;
        let mut view = LinksView {
            hours: vec![CountsView::default(); 24],
            ..LinksView::default()
        };
        let only = input.link.as_ref();
        let wanted = only.map(|link| Tie {
            person: link.person.clone(),
            other: link.other.clone(),
            group: is_group(&link.other),
        });
        let session = only
            .map(|link| &link.session_id)
            .or(input.session_id.as_ref());
        let application = only.map_or(input.application.as_ref(), |link| link.application.as_ref());
        let places = places(file, session, application, false, &mut view.repeated)?;
        (view.partial, view.gaps) = what_is_missing(file, &places, None, false, true)?;

        let kinds = [Kind::Message, Kind::Call];
        let bounded = input.from_ms.is_some() || input.until_ms.is_some();
        let mut found_ties: HashMap<(&str, Option<&'static str>, Tie), Tally> = HashMap::new();
        let mut days: BTreeMap<i64, CountsView> = BTreeMap::new();
        // A mesma mensagem em duas cópias. A chave é ao acaso, para ninguém fabricar duas iguais.
        let hasher = RandomState::new();
        let mut seen: HashMap<u64, usize> = HashMap::new();
        let mut proof = Vec::new();
        for (index, place) in places.iter().enumerate() {
            if !place.wanted {
                continue;
            }
            for kind in &kinds {
                let call = *kind == Kind::Call;
                let visit = &mut |found: ScannedArtifact<'_>| {
                    let inside = found.time_ms.is_none_or(|time| {
                        input.from_ms.is_none_or(|from| time >= from)
                            && input.until_ms.is_none_or(|until| time < until)
                    });
                    if !inside {
                        return;
                    }
                    let ties = ties(&said(&found));
                    if wanted.as_ref().is_some_and(|wanted| !ties.contains(wanted)) {
                        return;
                    }
                    if found.lost {
                        view.lost_total += 1;
                        return;
                    }
                    let Some(time) = found.time_ms else {
                        view.undated += 1;
                        if bounded {
                            return;
                        }
                        count(
                            &mut view,
                            &mut found_ties,
                            &ties,
                            &found,
                            call,
                            place,
                            index,
                        );
                        proof.push((None, found.id, index));
                        return;
                    };
                    let same = hasher.hash_one((
                        call,
                        time,
                        found.outgoing,
                        found.conversation,
                        found.number,
                        found.text,
                    ));
                    view.copies += u64::from(*seen.entry(same).or_insert(index) != index);
                    add(days.entry(time.div_euclid(24 * HOUR)).or_default(), call);
                    let hour = usize::try_from(time.div_euclid(HOUR).rem_euclid(24));
                    if let Some(counts) = hour.ok().and_then(|hour| view.hours.get_mut(hour)) {
                        add(counts, call);
                    }
                    count(
                        &mut view,
                        &mut found_ties,
                        &ties,
                        &found,
                        call,
                        place,
                        index,
                    );
                    proof.push((Some(time), found.id, index));
                };
                let scan =
                    file.scan_artifacts(&place.record.id, &[kind.as_str()], true, false, visit);
                scan.map_err(change_error)?;
            }
        }

        let skip = usize::try_from(input.skip).unwrap_or(usize::MAX);
        let mut links: Vec<_> = found_ties.into_iter().collect();
        if let Some(wanted) = &wanted {
            links.retain(|((_, _, tie), _)| tie == wanted);
            proof.sort_unstable_by(|one, other| other.cmp(one));
            let page: Vec<_> = proof.into_iter().skip(skip).take(search::PAGE).collect();
            view.found = found_views(file, &places, &page)?;
        }
        view.total = links.len() as u64;
        let order = |(session, application, tie): &(&str, Option<&'static str>, Tie)| {
            let who = (tie.other.clone(), tie.person.clone());
            (who, (*session).to_owned(), *application)
        };
        links.sort_by_cached_key(|(key, tally)| {
            let all = tally.counts.messages + tally.counts.calls;
            (std::cmp::Reverse(all), order(key))
        });
        let skip = if only.is_some() { 0 } else { skip };
        for ((session, application, tie), tally) in links.into_iter().skip(skip).take(PAGE) {
            let numbers = tie.person.iter().chain([&tie.other]).map(String::as_str);
            let job = places.get(tally.place).map_or("", |place| &place.record.id);
            let mut names = artifacts::names(file, job, std::iter::once(numbers.collect()))?;
            view.links.push(LinkView {
                link: LinkRef {
                    session_id: session.to_owned(),
                    application: application.map(str::to_owned),
                    person: tie.person,
                    other: tie.other,
                },
                group: tie.group,
                name: tally.name.map(artifacts::short),
                names: names.pop().unwrap_or_default(),
                counts: tally.counts,
                outgoing: tally.outgoing,
                incoming: tally.incoming,
                first_ms: tally.first_ms,
                last_ms: tally.last_ms,
            });
        }
        let left = days.len().saturating_sub(DAYS);
        view.days_left = days
            .values()
            .take(left)
            .map(|one| one.messages + one.calls)
            .sum();
        let shown = days.into_iter().skip(left);
        view.days = shown.map(|(day, counts)| DayView { day, counts }).collect();
        Ok(view)
    }
}

/// Junta um registo às ligações que ele prova.
fn count<'a>(
    view: &mut LinksView,
    all: &mut HashMap<(&'a str, Option<&'static str>, Tie), Tally>,
    ties: &[Tie],
    found: &ScannedArtifact<'_>,
    call: bool,
    place: &'a search::Place,
    index: usize,
) {
    add(&mut view.counts, call);
    if ties.is_empty() {
        view.nobody += 1;
    }
    for tie in ties {
        let key = (&*place.record.session_id, place.application, tie.clone());
        let tally = all.entry(key).or_insert_with(|| Tally {
            place: index,
            ..Tally::default()
        });
        add(&mut tally.counts, call);
        tally.outgoing += u64::from(found.outgoing);
        tally.incoming += u64::from(found.incoming);
        if let Some(time) = found.time_ms {
            tally.first_ms = Some(tally.first_ms.map_or(time, |first| first.min(time)));
            tally.last_ms = Some(tally.last_ms.map_or(time, |last| last.max(time)));
        }
        if tie.group && tally.name.is_none() {
            tally.name = found.chat_name.map(str::to_owned);
        }
    }
}
