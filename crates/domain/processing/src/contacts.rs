//! Contactos: os do telefone (`contacts2.db` do Android e `AddressBook.sqlitedb` do iPhone) e os do WhatsApp
//! (`wa.db` e `ContactsV2.sqlite`).
//!
//! As tabelas do Android foram vistas no AOSP (`ContactsDatabaseHelper`); as outras, no ALEAPP e no iLEAPP. A
//! Apple não diz o que é cada `property`: 3 é o telefone e 4 o email em todos os casos que o iLEAPP viu.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

use crate::records::{
    Columns, Helper, Plan, Record, Source, Table, Value, at, find, integer, person_key, same,
    string,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// Um número ou um email de uma pessoa.
    Android,
    /// Uma pessoa sem nenhum deles.
    AndroidPerson,
    /// O que o telefone responde: cada linha já tem o nome da pessoa.
    AndroidAnswer,
    Apple,
    ApplePerson,
    WhatsApp,
    AppleWhatsApp,
}

type Wanted = (&'static [&'static str], &'static [&'static str]);

impl Format {
    pub(crate) const fn columns(self) -> Wanted {
        match self {
            Self::Android => (&["mimetype_id", "raw_contact_id", "data1"], &[]),
            Self::AndroidPerson => (&["display_name"], &["deleted"]),
            Self::AndroidAnswer => (&["mimetype", "contact_id", "display_name", "data1"], &[]),
            Self::Apple => (&["property", "record_id", "value"], &[]),
            Self::ApplePerson => (
                &["First", "Last"],
                &["Middle", "Organization", "DisplayName", "Nickname"],
            ),
            Self::WhatsApp => (
                &["jid"],
                &[
                    "display_name",
                    "given_name",
                    "family_name",
                    "wa_name",
                    "number",
                ],
            ),
            Self::AppleWhatsApp => (&["ZFULLNAME", "ZWHATSAPPID"], &["ZPHONENUMBER", "ZLID"]),
        }
    }
}

/// O que se lê antes dos números.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Help {
    /// O que é cada linha de `data`.
    Kinds,
    AndroidPeople,
    ApplePeople,
    /// Quem tem um número ou um email, numa resposta do telefone.
    Reachable,
}

#[derive(Debug, Clone)]
struct Person {
    name: Option<String>,
    /// O Android marca o contacto, e só o tira da base depois de o sincronizar.
    deleted: bool,
    lost: bool,
}

#[derive(Debug, Default)]
pub(crate) struct People {
    /// Se é um telefone ou um email, e se isso só se sabe por uma linha apagada.
    kinds: HashMap<i64, (bool, bool)>,
    people: HashMap<i64, Person>,
    /// As pessoas que já se mostraram com um número ou um email.
    shown: RefCell<HashSet<i64>>,
    /// Números que não se sabe se são telefones.
    unknown: Cell<u64>,
    /// Grupos, canais e listas do WhatsApp.
    not_people: Cell<u64>,
    /// Linhas apagadas iguais ao que já se mostrou.
    copies: Cell<u64>,
}

fn add_one(count: &Cell<u64>) {
    count.set(count.get().saturating_add(1));
}

/// Caracteres de um nome. Cada número leva uma cópia do nome da pessoa: um enorme multiplicava-se por todos.
const NAME: usize = 1000;

/// Um nome, com «…» se não coube.
fn named(value: Value<'_>) -> Option<String> {
    let mut name = string(value)?;
    if let Some((end, _)) = name.char_indices().nth(NAME) {
        name.truncate(end);
        name.push('…');
    }
    Some(name)
}

/// Junta o que houver de contactos nestas tabelas.
pub(crate) fn add_to(plan: &mut Plan, tables: &[Table<'_>]) {
    let has = |name: &str| tables.iter().any(|table| same(table.name, name));
    // `data` é um nome comum.
    let android = has("raw_contacts") && has("data") && has("mimetypes");
    let apple = has("ABPerson") && has("ABMultiValue");
    // Sem uma delas, há contactos que não se mostram.
    plan.helper_missing |= !android && has("raw_contacts") && (has("data") || has("mimetypes"))
        || !apple && (has("ABPerson") || has("ABMultiValue"));
    let mut people = Vec::new();
    for (index, table) in tables.iter().enumerate() {
        let is = |name| same(table.name, name);
        let (format, help) = match table.name {
            _ if is("data") && android => (Some(Format::Android), None),
            _ if is("mimetypes") && android => (None, Some(Help::Kinds)),
            _ if is("raw_contacts") && android => {
                (Some(Format::AndroidPerson), Some(Help::AndroidPeople))
            }
            _ if is("ABMultiValue") && apple => (Some(Format::Apple), None),
            _ if is("ABPerson") && apple => (Some(Format::ApplePerson), Some(Help::ApplePeople)),
            _ if table.name == "content://com.android.contacts/data" => {
                (Some(Format::AndroidAnswer), Some(Help::Reachable))
            }
            _ if is("wa_contacts") => (Some(Format::WhatsApp), None),
            _ if is("ZWAADDRESSBOOKCONTACT") => (Some(Format::AppleWhatsApp), None),
            _ => continue,
        };
        let (wanted, optional) = format.map_or((&["mimetype"][..], &[][..]), Format::columns);
        let Some(columns) = find(table, wanted, optional) else {
            plan.unknown.push(index);
            continue;
        };
        if let Some(help) = help {
            plan.helpers.push(Helper {
                table: index,
                help: help.into(),
                columns: columns.clone(),
            });
        }
        if let Some(format) = format {
            let source = Source {
                table: index,
                kind: crate::records::Kind::Contact,
                old: false,
                format: format.into(),
                columns,
            };
            if help.is_some() {
                people.push(source);
            } else {
                plan.sources.push(source);
            }
        }
    }
    // Só depois dos números se sabe quem não tem nenhum.
    plan.sources.extend(people);
}

/// Os nomes que houver, separados por espaços.
fn joined<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl People {
    /// As vivas têm de vir primeiro: uma apagada nunca as troca.
    pub(crate) fn add(
        &mut self,
        help: Help,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
        lost: bool,
    ) {
        let Some(row) = row else { return };
        if help == Help::Kinds {
            if let Some(kind) = string(at(values, columns, 0)) {
                let wanted = is_reach(&kind);
                self.kinds.entry(row).or_insert((wanted, lost));
            }
            return;
        }
        if help == Help::Reachable {
            let id = integer(at(values, columns, 1));
            // Sem o número, a linha não mostra ninguém.
            let reaches =
                reaches(at(values, columns, 0)) && string(at(values, columns, 3)).is_some();
            if let (Some(id), true) = (id, reaches) {
                self.shown.borrow_mut().insert(id);
            }
            return;
        }
        let person = person(help == Help::ApplePeople, columns, values, lost);
        self.people.entry(row).or_insert(person);
    }

    /// Um contacto. `None` se a linha é de outra coisa, ou se já se mostrou.
    pub(crate) fn read(
        &self,
        format: Format,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
        lost: bool,
    ) -> Option<Record> {
        let value = |place| at(values, columns, place);
        let text = |place| string(value(place));
        let name = |place| named(value(place));
        match format {
            Format::Android | Format::Apple => {
                let kind = integer(value(0))?;
                let (wanted, kind_lost) = if format == Format::Android {
                    let Some(kind) = self.kinds.get(&kind) else {
                        // Um resto de uma linha apagada pode ter aqui qualquer coisa.
                        if !lost {
                            add_one(&self.unknown);
                        }
                        return None;
                    };
                    *kind
                } else {
                    (matches!(kind, 3 | 4), false)
                };
                if !wanted {
                    return None;
                }
                let number = text(2)?;
                let id = integer(value(1));
                let person = id.and_then(|id| self.people.get(&id));
                if let (Some(id), Some(_)) = (id, person) {
                    self.shown.borrow_mut().insert(id);
                }
                Some(Record {
                    number: Some(number),
                    name: person.and_then(|person| person.name.clone()),
                    number_recovered: kind_lost || person.is_some_and(|person| person.lost),
                    state: person
                        .is_some_and(|person| person.deleted)
                        .then_some("CONTACT_DELETED"),
                    ..Record::default()
                })
            }
            Format::AndroidPerson | Format::ApplePerson => {
                let found = person(format == Format::ApplePerson, columns, values, false);
                let name = found.name?;
                // Com outro nome, é o que o contacto tinha antes.
                let known =
                    row.and_then(|row| self.people.get(&row).filter(|_| self.is_shown(row)));
                if known.is_some_and(|known| known.name.as_ref() == Some(&name)) {
                    if lost {
                        add_one(&self.copies);
                    }
                    return None;
                }
                Some(Record {
                    name: Some(name),
                    state: found.deleted.then_some("CONTACT_DELETED"),
                    ..Record::default()
                })
            }
            Format::AndroidAnswer => {
                let person = integer(value(1));
                if reaches(value(0)) {
                    return Some(Record {
                        number: Some(text(3)?),
                        name: name(2),
                        ..Record::default()
                    });
                }
                // Quem não tem número nem email mostra-se uma vez, pela linha do nome.
                let is_name = text(0).is_some_and(|kind| kind.ends_with("/name"));
                let alone = !person.is_some_and(|person| self.is_shown(person));
                (is_name && alone).then_some(())?;
                Some(Record {
                    name: Some(name(2)?),
                    ..Record::default()
                })
            }
            Format::WhatsApp => {
                let number = text(0).or_else(|| text(5))?;
                if ["@g.us", "@broadcast", "@newsletter"]
                    .iter()
                    .any(|end| number.ends_with(end))
                {
                    if !lost {
                        add_one(&self.not_people);
                    }
                    return None;
                }
                Some(Record {
                    number: Some(number),
                    name: name(1).or_else(|| joined([name(2), name(3)])),
                    chat_name: name(4),
                    service: Some("WhatsApp".to_owned()),
                    ..Record::default()
                })
            }
            Format::AppleWhatsApp => {
                // Num grupo, o WhatsApp pode dar só este identificador, e não o número.
                let lid = text(3).map(|lid| match lid.contains('@') {
                    true => lid,
                    false => lid + "@lid",
                });
                let name = name(0);
                let mut keys = HashSet::new();
                // O do WhatsApp diz o país. O outro, sem ele, passava por ser de Moçambique.
                let id = text(1);
                let phone = text(2).filter(|phone| id.is_none() || phone.contains('+'));
                let mut numbers = [id, phone, lid].into_iter().flatten();
                let mut numbers = numbers.by_ref().filter(|one| keys.insert(person_key(one)));
                let number = numbers.next();
                if number.is_none() && name.is_none() {
                    return None;
                }
                Some(Record {
                    aliases: numbers.collect(),
                    number,
                    name,
                    service: Some("WhatsApp".to_owned()),
                    ..Record::default()
                })
            }
        }
    }

    /// Números que ficaram por mostrar.
    pub(crate) const fn unknown(&self) -> u64 {
        self.unknown.get()
    }

    pub(crate) const fn not_people(&self) -> u64 {
        self.not_people.get()
    }

    pub(crate) const fn copies(&self) -> u64 {
        self.copies.get()
    }

    fn is_shown(&self, person: i64) -> bool {
        self.shown.borrow().contains(&person)
    }
}

/// Se é um telefone ou um email.
fn is_reach(kind: &str) -> bool {
    kind.ends_with("/phone_v2") || kind.ends_with("/email_v2")
}

fn reaches(kind: Value<'_>) -> bool {
    string(kind).is_some_and(|kind| is_reach(&kind))
}

fn person(apple: bool, columns: &Columns, values: &[Value<'_>], lost: bool) -> Person {
    let text = |place| named(at(values, columns, place));
    Person {
        name: if apple {
            joined([text(0), text(2), text(1)])
                .or_else(|| text(4))
                .or_else(|| text(3))
                .or_else(|| text(5))
        } else {
            text(0)
        },
        deleted: !apple && integer(at(values, columns, 1)) == Some(1),
        lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::{Kind, Lookup, plan, read};
    use Value::{Int, Null};

    fn t(text: &str) -> Value<'_> {
        Value::Text(text.as_bytes())
    }

    /// Uma tabela, as colunas dela, e as linhas: o número, os valores, e se estão apagadas.
    type Rows<'a> = (&'a str, &'a str, Vec<(i64, Vec<Value<'a>>, bool)>);

    fn contacts(tables: &[Rows<'_>]) -> Vec<(Record, bool)> {
        let names = |all: &str| -> Vec<String> { all.split(' ').map(str::to_owned).collect() };
        let columns: Vec<_> = tables.iter().map(|table| names(table.1)).collect();
        let all: Vec<_> = tables
            .iter()
            .zip(&columns)
            .map(|(table, columns)| Table {
                name: table.0,
                columns: Some(columns),
            })
            .collect();
        let plan = plan(&all);
        assert!(plan.unknown.is_empty() && !plan.helper_missing);
        let mut lookup = Lookup::default();
        for wanted in [false, true] {
            for helper in &plan.helpers {
                for (row, values, lost) in &tables[helper.table].2 {
                    if *lost == wanted {
                        lookup.add(helper, Some(*row), values, *lost);
                    }
                }
            }
        }
        let mut found = Vec::new();
        for wanted in [false, true] {
            for source in &plan.sources {
                assert_eq!(source.kind, Kind::Contact);
                for (row, values, lost) in &tables[source.table].2 {
                    if *lost == wanted {
                        let record = read(source, Some(*row), values, false, &lookup);
                        found.extend(record.map(|record| (record, *lost)));
                    }
                }
            }
        }
        found
    }

    fn seen(found: &[(Record, bool)]) -> Vec<(Option<&str>, Option<&str>, bool)> {
        found
            .iter()
            .map(|(one, lost)| (one.name.as_deref(), one.number.as_deref(), *lost))
            .collect()
    }

    /// O que o telefone responde: cada linha já tem o nome, e quem não tem número mostra-se uma vez.
    #[test]
    fn the_answer_of_a_phone_has_every_contact_once() {
        let kind = |end| match end {
            "phone_v2" => t("vnd.android.cursor.item/phone_v2"),
            "email_v2" => t("vnd.android.cursor.item/email_v2"),
            _ => t("vnd.android.cursor.item/name"),
        };
        let row = |id, person, end, name, data| {
            let values = vec![Int(id), Int(person), kind(end), t(name), t(data)];
            (id, values, false)
        };
        let found = contacts(&[(
            "content://com.android.contacts/data",
            "_id contact_id mimetype display_name data1",
            vec![
                row(1, 1, "name", "Ana", "Ana"),
                row(2, 1, "phone_v2", "Ana", "84 123 4567"),
                row(3, 1, "email_v2", "Ana", "ana@exemplo.mz"),
                row(4, 2, "name", "Só nome", "Só nome"),
                row(5, 3, "name", "Rui", "Rui"),
                (
                    6,
                    vec![Int(6), Int(3), kind("phone_v2"), t("Rui"), Null],
                    false,
                ),
            ],
        )]);
        let expected = [
            (Some("Ana"), Some("84 123 4567"), false),
            (Some("Ana"), Some("ana@exemplo.mz"), false),
            (Some("Só nome"), None, false),
            (Some("Rui"), None, false),
        ];
        assert_eq!(seen(&found), expected);
    }

    #[test]
    fn android_contacts_have_their_numbers_and_the_deleted_ones_stay_apart() {
        let found = contacts(&[
            (
                "mimetypes",
                "_id mimetype",
                vec![
                    (5, vec![Null, t("vnd.android.cursor.item/phone_v2")], false),
                    (6, vec![Null, t("vnd.android.cursor.item/name")], false),
                    (7, vec![Null, t("vnd.android.cursor.item/email_v2")], false),
                ],
            ),
            (
                "raw_contacts",
                "_id display_name deleted",
                vec![
                    (1, vec![Null, t("Ana"), Int(0)], false),
                    (2, vec![Null, t("Só nome"), Int(0)], false),
                    (3, vec![Null, t("Apagado"), Int(1)], false),
                    (1, vec![Null, t("Ana antiga"), Int(0)], true),
                    (1, vec![Null, t("Ana"), Int(0)], true),
                    (4, vec![Null, t("Rui"), Int(0)], true),
                ],
            ),
            (
                "data",
                "_id mimetype_id raw_contact_id data1",
                vec![
                    (1, vec![Null, Int(5), Int(1), t("84 123 4567")], false),
                    (2, vec![Null, Int(6), Int(1), t("Ana")], false),
                    (3, vec![Null, Int(7), Int(1), t("ana@x.mz")], false),
                    (4, vec![Null, Int(5), Int(3), t("85")], false),
                    // A pessoa deste só está numa linha apagada.
                    (5, vec![Null, Int(5), Int(4), t("86")], false),
                    (6, vec![Null, Int(5), Int(1), t("87")], true),
                ],
            ),
        ]);
        assert_eq!(
            seen(&found),
            [
                (Some("Ana"), Some("84 123 4567"), false),
                (Some("Ana"), Some("ana@x.mz"), false),
                (Some("Apagado"), Some("85"), false),
                (Some("Rui"), Some("86"), false),
                (Some("Só nome"), None, false),
                (Some("Ana"), Some("87"), true),
                (Some("Ana antiga"), None, true),
            ]
        );
        assert_eq!(found[2].0.state, Some("CONTACT_DELETED"));
        assert!(found[3].0.number_recovered && !found[0].0.number_recovered);
    }

    #[test]
    fn iphone_contacts_have_the_whole_name() {
        let found = contacts(&[
            (
                "ABPerson",
                "ROWID First Last Middle Organization",
                vec![
                    (1, vec![Null, t("Ana"), t("Sitoe"), t("M."), t("X")], false),
                    (2, vec![Null, Null, Null, Null, t("Oficina")], false),
                ],
            ),
            (
                "ABMultiValue",
                "UID record_id property value",
                vec![
                    (1, vec![Null, Int(1), Int(3), t("841")], false),
                    (2, vec![Null, Int(1), Int(22), t("http://x")], false),
                ],
            ),
        ]);
        assert_eq!(
            seen(&found),
            [
                (Some("Ana M. Sitoe"), Some("841"), false),
                (Some("Oficina"), None, false),
            ]
        );
    }

    #[test]
    fn whatsapp_contacts_keep_apart_the_name_that_people_gave_themselves() {
        let found = contacts(&[(
            "wa_contacts",
            "_id jid display_name given_name family_name wa_name number",
            vec![
                (
                    1,
                    vec![
                        Null,
                        t("1@s.whatsapp.net"),
                        t("Ana"),
                        Null,
                        Null,
                        t("aninha"),
                        Null,
                    ],
                    false,
                ),
                (
                    2,
                    vec![Null, t("2@lid"), Null, Null, Null, t("zé"), Null],
                    false,
                ),
                (
                    4,
                    vec![Null, t("5@newsletter"), t("canal"), Null, Null, Null, Null],
                    false,
                ),
                (
                    3,
                    vec![Null, t("status@broadcast"), Null, Null, Null, Null, Null],
                    false,
                ),
            ],
        )]);
        assert_eq!(
            seen(&found),
            [
                (Some("Ana"), Some("1@s.whatsapp.net"), false),
                (None, Some("2@lid"), false),
            ]
        );
        assert_eq!(found[1].0.chat_name.as_deref(), Some("zé"));

        let found = contacts(&[(
            "ZWAADDRESSBOOKCONTACT",
            "Z_PK ZFULLNAME ZWHATSAPPID ZPHONENUMBER ZLID",
            vec![
                (
                    1,
                    vec![
                        Null,
                        t("Ana"),
                        t("1@s.whatsapp.net"),
                        t("+1555"),
                        t("99@lid"),
                    ],
                    false,
                ),
                (2, vec![Null, t("Rui"), Null, t("+2"), Null], false),
            ],
        )]);
        assert_eq!(
            seen(&found),
            [
                (Some("Ana"), Some("1@s.whatsapp.net"), false),
                (Some("Rui"), Some("+2"), false),
            ]
        );
        assert_eq!(found[0].0.aliases, ["+1555", "99@lid"]);
        // Um número de Espanha que, escrito sem o país, parece de Moçambique.
        let spanish = vec![
            Null,
            t("Pilar"),
            t("34841234567@s.whatsapp.net"),
            t("841 23 45 67"),
            Null,
        ];
        let found = contacts(&[(
            "ZWAADDRESSBOOKCONTACT",
            "Z_PK ZFULLNAME ZWHATSAPPID ZPHONENUMBER ZLID",
            vec![(1, spanish, false)],
        )]);
        assert_eq!(found[0].0.aliases, [""; 0]);
    }

    #[test]
    fn what_cannot_be_read_is_counted_and_a_name_has_a_limit() {
        let mut people = People::default();
        let columns: Columns = (0..3).map(Some).collect();
        let number = |kind| [Int(kind), Int(1), t("84")];
        let read = |people: &People, kind, lost| {
            people.read(Format::Android, &columns, Some(1), &number(kind), lost)
        };
        assert_eq!(read(&people, 5, false), None);
        assert_eq!(read(&people, 5, true), None);
        assert_eq!(people.unknown(), 1);
        let phone = [t("vnd.android.cursor.item/phone_v2")];
        people.add(Help::Kinds, &columns, Some(5), &phone, true);
        let long = "é".repeat(NAME + 1);
        people.add(Help::AndroidPeople, &columns, Some(1), &[t(&long)], false);
        let found = read(&people, 5, false).unwrap();
        assert!(found.number_recovered);
        assert_eq!(found.name.unwrap().chars().count(), NAME + 1);
    }

    #[test]
    fn a_table_of_an_unknown_version_is_named() {
        let columns = ["x".to_owned()];
        let table = |name| Table {
            name,
            columns: Some(&columns),
        };
        assert_eq!(plan(&[table("wa_contacts")]).unknown, [0]);
        assert!(plan(&[table("ABPerson")]).helper_missing);
        // Só com este nome, não é a base dos contactos.
        let data = plan(&[table("data")]);
        assert!(data.unknown.is_empty() && !data.helper_missing);
    }
}
