//! Quem comunicou com quem: as ligações que cada mensagem ou chamada prova.
//!
//! As pessoas distinguem-se como nas conversas, e nunca se juntam duas por um palpite. Estar no mesmo grupo não liga
//! ninguém a ninguém: liga cada um ao grupo.

use crate::records::person_key;

/// O que se sabe de uma mensagem ou de uma chamada que está na base.
#[derive(Debug, Clone, Copy, Default)]
pub struct Said<'a> {
    /// Como em `Record::conversation`.
    pub conversation: Option<&'a str>,
    /// Quem está do outro lado, se o diz a própria base. Uma chamada pode ter vários.
    pub number: Option<&'a str>,
    /// As pessoas que a receberam, se foram várias.
    pub recipients: Option<&'a str>,
    pub outgoing: bool,
    /// Como em `Record::state`.
    pub state: Option<&'a str>,
}

/// As pessoas a que um só registo pode ligar. Com mais, ou com um endereço maior do que o de um correio eletrónico, não é
/// o que um telefone escreve.
const PEOPLE: usize = 200;
const ADDRESS: usize = 254;

/// Se isto não foi de ninguém para ninguém: o que não chegou a sair do telefone, ou um aviso que a própria conversa tem.
/// Do que não se sabe se saiu, não se diz que não.
#[must_use]
pub fn is_no_contact(state: Option<&str>) -> bool {
    matches!(
        state,
        Some("DRAFT" | "WAITING" | "NOT_SENT" | "GROUP_EVENT" | "OTHER_EVENT" | "CALL_NOTICE")
    )
}

/// Uma ligação entre dois.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tie {
    /// `None` é o telefone. Uma pessoa só está aqui se `other` for um grupo.
    pub person: Option<String>,
    /// A outra pessoa, ou o grupo.
    pub other: String,
    pub group: bool,
}

/// Se este endereço é de um grupo, e não de uma pessoa.
#[must_use]
pub fn is_group(address: &str) -> bool {
    let groups = ["@g.us", "@newsletter", "@broadcast"];
    groups.iter().any(|end| address.ends_with(end))
        // O iPhone.
        || address.strip_prefix("chat").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|digit| digit.is_ascii_digit())
        })
}

/// As pessoas de uma lista. Um identificador do WhatsApp não diz de quem é.
fn people(all: Option<&str>) -> impl Iterator<Item = String> {
    all.into_iter()
        .flat_map(|all| all.split(", "))
        .filter(|one| {
            !one.is_empty() && one.len() <= ADDRESS && !one.ends_with("@lid") && !is_group(one)
        })
        .map(person_key)
}

/// As ligações que isto prova. Vazio se não se sabe ao certo de quem é, ou se não foi uma comunicação.
#[must_use]
pub fn ties(said: &Said<'_>) -> Vec<Tie> {
    let mut ties = some_ties(said);
    if ties.len() > PEOPLE {
        ties.clear();
    }
    ties
}

/// Para em `PEOPLE` e mais uma: uma só linha de uma base hostil pode ter milhares.
fn some_ties(said: &Said<'_>) -> Vec<Tie> {
    let mut ties: Vec<Tie> = Vec::new();
    let mut add = |tie: Tie| {
        if ties.len() <= PEOPLE && !ties.contains(&tie) {
            ties.push(tie);
        }
    };
    if is_no_contact(said.state) {
        return ties;
    }
    let with = |other| Tie {
        person: None,
        other,
        group: false,
    };
    // O que não começa assim é uma conversa de que não se sabe o endereço.
    let address = match said.conversation {
        Some(key) if key.starts_with('#') => None,
        Some(key) => match key.strip_prefix('=') {
            Some(address) => Some(address),
            None => return ties,
        },
        None => return ties,
    };
    if let Some(group) = address.filter(|address| address.len() <= ADDRESS && is_group(address)) {
        let of = |person| Tie {
            person,
            other: group.to_lowercase(),
            group: true,
        };
        if said.outgoing {
            add(of(None));
        } else {
            people(said.number).for_each(|person| add(of(Some(person))));
        }
        return ties;
    }
    // Quem a recebeu além do telefone não se liga a quem a escreveu: um dos números pode ser o deste telefone.
    let several = said.recipients.filter(|_| said.outgoing);
    if several.is_some() {
        people(several).for_each(|person| add(with(person)));
    } else {
        people(address.or(said.number)).for_each(|person| add(with(person)));
    }
    ties
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(said: &Said<'_>) -> Vec<(Option<String>, String, bool)> {
        let ties = ties(said).into_iter();
        ties.map(|tie| (tie.person, tie.other, tie.group)).collect()
    }
    fn person(number: &str) -> (Option<String>, String, bool) {
        (None, number.to_owned(), false)
    }

    #[test]
    fn the_same_number_is_one_person_and_two_are_never_joined() {
        for conversation in ["=+258841234567", "=258841234567@s.whatsapp.net"] {
            let said = Said {
                conversation: Some(conversation),
                ..Said::default()
            };
            assert_eq!(found(&said), [person("+258841234567")]);
        }
        // O número que o Android dá à conversa não diz de quem é: diz o da mensagem.
        let said = Said {
            conversation: Some("#7"),
            number: Some("841234567"),
            ..Said::default()
        };
        assert_eq!(found(&said), [person("+258841234567")]);
        // Pode ser o mesmo, mas não se sabe.
        let said = Said {
            conversation: Some("=1234567"),
            ..Said::default()
        };
        assert_eq!(found(&said), [person("1234567")]);
    }

    #[test]
    fn people_are_linked_to_a_group_and_not_to_each_other() {
        let group = |number, outgoing| {
            found(&Said {
                conversation: Some("=12036@g.us"),
                number,
                recipients: Some("841234567, 851234567"),
                outgoing,
                state: None,
            })
        };
        let of = |person: Option<&str>| (person.map(str::to_owned), "12036@g.us".to_owned(), true);
        assert_eq!(group(Some("841234567"), false), [of(Some("+258841234567"))]);
        assert_eq!(group(None, true), [of(None)]);
        // Não se sabe quem a escreveu.
        assert_eq!(group(None, false), []);
        assert_eq!(group(Some("99@lid"), false), []);
    }

    #[test]
    fn what_is_not_known_links_nobody() {
        for conversation in [
            None,
            Some("~12"),
            Some("?841234567"),
            Some("=99@lid"),
            Some("#7"),
        ] {
            let said = Said {
                conversation,
                number: (conversation != Some("#7")).then_some("841234567"),
                ..Said::default()
            };
            assert_eq!(found(&said), [], "{conversation:?}");
        }
    }

    #[test]
    fn what_did_not_leave_the_phone_and_a_notice_link_nobody() {
        let with = |state| {
            found(&Said {
                conversation: Some("=841234567"),
                state,
                ..Said::default()
            })
        };
        for state in [
            "DRAFT",
            "WAITING",
            "NOT_SENT",
            "GROUP_EVENT",
            "OTHER_EVENT",
            "CALL_NOTICE",
        ] {
            assert_eq!(with(Some(state)), [], "{state}");
        }
        for state in [
            None,
            Some("MAYBE_NOT_SENT"),
            Some("MISSED"),
            Some("REVOKED"),
        ] {
            assert_eq!(with(state), [person("+258841234567")], "{state:?}");
        }
    }

    #[test]
    fn a_row_with_thousands_of_addresses_links_nobody_and_does_not_take_long() {
        let list = |count: u32| -> String {
            let all: Vec<_> = (0..count)
                .map(|one| (10_000_000 + one).to_string())
                .collect();
            format!("={}", all.join(", "))
        };
        let count = |key: &str| {
            found(&Said {
                conversation: Some(key),
                ..Said::default()
            })
            .len()
        };
        assert_eq!((count(&list(200)), count(&list(201))), (200, 0));
        let started = std::time::Instant::now();
        assert_eq!(count(&list(200_000)), 0);
        assert!(started.elapsed().as_secs() < 5);
        assert_eq!(count(&format!("={}", "9".repeat(300))), 0);
        assert_eq!(count(&format!("={}@g.us", "9".repeat(300))), 0);
    }

    #[test]
    fn one_sent_to_several_is_for_each_and_one_received_is_only_from_who_wrote_it() {
        let said = |outgoing| Said {
            conversation: Some("#7"),
            number: Some("841234567"),
            recipients: Some("841234567, 851234567, 841234567"),
            outgoing,
            state: None,
        };
        assert_eq!(
            found(&said(true)),
            [person("+258841234567"), person("+258851234567")]
        );
        assert_eq!(found(&said(false)), [person("+258841234567")]);
        // Uma chamada com vários.
        let call = Said {
            conversation: Some("=841234567, 851234567"),
            ..Said::default()
        };
        assert_eq!(found(&call).len(), 2);
    }
}
