//! Mensagens, chamadas e grupos do WhatsApp.
//!
//! Os formatos são os que o ALEAPP, o iLEAPP e o `WhatsApp-Chat-Exporter` leem: a `msgstore.db` do Android
//! antes e depois de 2022, e a `ChatStorage.sqlite` e a `CallHistory.sqlite` do iPhone. O WhatsApp não
//! publica o que os números querem dizer: os que essas ferramentas não conhecem ficam ditos como tal.

use std::collections::{HashMap, HashSet};

use crate::records::{
    Chat, Columns, Direction, Helper, Kind, Media, Plan, Record, Source, Table, Text, Thread,
    Value, apple_seconds, at, find, from_me, integer, plain, possible, raw, same, seconds, string,
};

const SERVICE: &str = "WhatsApp";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Messages,
    /// Antes de 2022, numa tabela só.
    OldMessages,
    Calls,
    Members,
    OldMembers,
    AppleMessages,
    AppleCalls,
    AppleMembers,
}

type Wanted = (&'static [&'static str], &'static [&'static str]);

impl Format {
    pub(crate) const fn kind(self) -> Kind {
        match self {
            Self::Messages | Self::OldMessages | Self::AppleMessages => Kind::Message,
            Self::Calls | Self::AppleCalls => Kind::Call,
            Self::Members | Self::OldMembers | Self::AppleMembers => Kind::Member,
        }
    }

    /// As colunas sem as quais não se conhece esta versão, e as que só algumas versões têm.
    pub(crate) const fn columns(self) -> Wanted {
        match self {
            Self::Messages => (
                &[
                    "chat_row_id",
                    "from_me",
                    "timestamp",
                    "message_type",
                    "text_data",
                ],
                &["sender_jid_row_id", "status"],
            ),
            Self::OldMessages => (
                &["key_remote_jid", "key_from_me", "timestamp", "data"],
                &[
                    "remote_resource",
                    "media_wa_type",
                    "status",
                    "media_caption",
                    "media_name",
                    "media_mime_type",
                    "media_size",
                    "media_hash",
                    "edit_version",
                ],
            ),
            Self::Calls => (
                &["jid_row_id", "from_me", "timestamp", "duration"],
                &["video_call", "call_result", "group_jid_row_id"],
            ),
            Self::Members => (&["group_jid_row_id", "user_jid_row_id"], &["rank"]),
            Self::OldMembers => (&["gjid", "jid"], &["admin"]),
            Self::AppleMessages => (
                &[
                    "ZCHATSESSION",
                    "ZISFROMME",
                    "ZMESSAGEDATE",
                    "ZMESSAGETYPE",
                    "ZTEXT",
                ],
                &[
                    "ZGROUPMEMBER",
                    "ZFROMJID",
                    "ZTOJID",
                    "ZMESSAGESTATUS",
                    "ZMESSAGEERRORSTATUS",
                ],
            ),
            Self::AppleCalls => (
                &["ZDATE", "ZDURATION"],
                &[
                    "ZOUTCOME",
                    "Z1CALLEVENTS",
                    "ZGROUPJIDSTRING",
                    "ZGROUPCALLCREATORUSERJIDSTRING",
                ],
            ),
            Self::AppleMembers => (
                &["ZCHATSESSION", "ZMEMBERJID"],
                &["ZCONTACTNAME", "ZISADMIN", "ZISACTIVE"],
            ),
        }
    }
}

/// Uma tabela que diz quem, onde ou o quê das outras.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Help {
    /// Os endereços, pelo número da linha.
    Jids,
    /// O número de telefone de um endereço que o esconde (`@lid`).
    JidMap,
    Chats,
    /// O nome dos grupos, antes de 2022.
    OldChats,
    /// O ficheiro de cada mensagem.
    Media,
    AppleChats,
    AppleMembers,
    /// O nome que cada pessoa deu a si própria.
    AppleNames,
    AppleMedia,
    /// As pessoas, pelo conjunto de chamadas e não por cada chamada.
    AppleParticipants,
    AppleCallGroups,
    /// As chamadas de cada conjunto.
    AppleCallSets,
}

impl Help {
    /// Se diz os ficheiros, e não as pessoas.
    pub(crate) const fn is_media(self) -> bool {
        matches!(self, Self::Media | Self::AppleMedia)
    }

    /// As colunas, e se a primeira é a chave. Se não for, é o número da linha.
    const fn columns(self) -> (Wanted, bool) {
        match self {
            Self::Jids => ((&["raw_string"], &[]), false),
            Self::JidMap => ((&["lid_row_id", "jid_row_id"], &[]), true),
            Self::Chats => ((&["jid_row_id"], &["subject"]), false),
            Self::OldChats => ((&["key_remote_jid", "subject"], &[]), true),
            Self::Media => (
                (
                    &["message_row_id"],
                    &[
                        "file_path",
                        "mime_type",
                        "file_size",
                        "file_hash",
                        "media_name",
                        "media_caption",
                    ],
                ),
                true,
            ),
            Self::AppleChats => ((&["ZCONTACTJID"], &["ZPARTNERNAME"]), false),
            Self::AppleMembers => ((&["ZMEMBERJID"], &["ZCONTACTNAME"]), false),
            Self::AppleNames => ((&["ZJID", "ZPUSHNAME"], &[]), true),
            // O iPhone põe o tipo e o SHA-256 em colunas que têm nome de cartão de visita.
            Self::AppleMedia => (
                (
                    &["ZMESSAGE"],
                    &[
                        "ZMEDIALOCALPATH",
                        "ZVCARDSTRING",
                        "ZFILESIZE",
                        "ZVCARDNAME",
                        "ZTITLE",
                    ],
                ),
                true,
            ),
            Self::AppleParticipants => ((&["Z1PARTICIPANTS", "ZJIDSTRING"], &[]), true),
            Self::AppleCallGroups => ((&["ZINCOMING"], &["ZVIDEO"]), false),
            Self::AppleCallSets => ((&["Z1CALLEVENTS"], &[]), true),
        }
    }
}

/// O que se pode ler destas tabelas. `None` se não são de uma base do WhatsApp.
pub(crate) fn plan(tables: &[Table<'_>]) -> Option<Plan> {
    let has = |name: &str| tables.iter().any(|table| same(table.name, name));
    let old = tables.iter().any(|table| {
        same(table.name, "messages") && find(table, &["key_remote_jid"], &[]).is_some()
    });
    let android = old || has("jid") && has("chat");
    if !android && !has("ZWAMESSAGE") && !has("ZWACDCALLEVENT") {
        return None;
    }
    let mut plan = Plan::default();
    for (index, table) in tables.iter().enumerate() {
        let is = |name| same(table.name, name);
        let format = match table.name {
            _ if is("message") && android => Some(Format::Messages),
            _ if is("messages") && android => Some(Format::OldMessages),
            _ if is("call_log") && android => Some(Format::Calls),
            _ if is("group_participant_user") && android => Some(Format::Members),
            _ if is("group_participants") && android => Some(Format::OldMembers),
            _ if is("ZWAMESSAGE") => Some(Format::AppleMessages),
            _ if is("ZWACDCALLEVENT") => Some(Format::AppleCalls),
            _ if is("ZWAGROUPMEMBER") => Some(Format::AppleMembers),
            _ => None,
        };
        if let Some(format) = format {
            let (wanted, optional) = format.columns();
            match find(table, wanted, optional) {
                Some(columns) => plan.sources.push(Source {
                    table: index,
                    kind: format.kind(),
                    format: format.into(),
                    old: matches!(format, Format::OldMessages | Format::OldMembers),
                    columns,
                }),
                None => plan.unknown.push(index),
            }
        }
        let help = match table.name {
            _ if is("jid") => Help::Jids,
            _ if is("jid_map") => Help::JidMap,
            _ if is("chat") => Help::Chats,
            _ if is("chat_list") && android => Help::OldChats,
            _ if is("message_media") => Help::Media,
            _ if is("ZWACHATSESSION") => Help::AppleChats,
            _ if is("ZWAGROUPMEMBER") => Help::AppleMembers,
            _ if is("ZWAPROFILEPUSHNAME") => Help::AppleNames,
            _ if is("ZWAMEDIAITEM") => Help::AppleMedia,
            _ if is("ZWACDCALLEVENTPARTICIPANT") => Help::AppleParticipants,
            _ if is("ZWAAGGREGATECALLEVENT") => Help::AppleCallGroups,
            _ if is("ZWACDCALLEVENT") => Help::AppleCallSets,
            _ => continue,
        };
        let ((wanted, optional), _) = help.columns();
        match find(table, wanted, optional) {
            Some(columns) => plan.helpers.push(Helper {
                table: index,
                help: help.into(),
                columns,
            }),
            // Já se disse que a tabela das chamadas não se conhece, ou não diz o conjunto de nenhuma.
            None if help == Help::AppleCallSets => {}
            None if help.is_media() => plan.media_missing = true,
            None => plan.helper_missing = true,
        }
    }
    Some(plan)
}

/// Uma linha de uma tabela que ajuda, e se veio de uma linha apagada.
#[derive(Debug)]
struct Fact {
    /// Sem a chave, pela ordem das colunas.
    values: Vec<Option<String>>,
    lost: bool,
}

/// O que as tabelas que ajudam dizem.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    rows: HashMap<(Help, i64), Fact>,
    /// Pelo endereço.
    names: HashMap<String, (String, bool)>,
    /// O nome de um grupo, pelo número da linha do seu endereço.
    subjects: HashMap<i64, (String, bool)>,
    /// As linhas das chamadas de cada conjunto.
    sets: HashMap<i64, HashSet<i64>>,
}

/// O que se foi buscar às outras tabelas, e se alguma parte veio de uma linha apagada.
#[derive(Default)]
struct Found {
    lost: bool,
}

impl Found {
    fn take<T>(&mut self, found: Option<(T, bool)>) -> Option<T> {
        let (value, lost) = found?;
        self.lost |= lost;
        Some(value)
    }
}

impl Facts {
    /// Bytes que esta linha vai ocupar.
    pub(crate) fn size(values: &[Value<'_>], columns: &Columns) -> usize {
        let sizes = (0..columns.len()).map(|place| match at(values, columns, place) {
            Value::Text(text) | Value::Blob(text) => text.len().saturating_add(32),
            _ => 32,
        });
        sizes.fold(64, usize::saturating_add)
    }

    /// As vivas têm de vir primeiro: uma apagada nunca as troca.
    pub(crate) fn add(
        &mut self,
        help: Help,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
        lost: bool,
    ) {
        let value = |place| at(values, columns, place);
        if matches!(help, Help::AppleNames | Help::OldChats) {
            if let (Some(jid), Some(name)) = (string(value(0)), string(value(1))) {
                self.names.entry(jid).or_insert((name, lost));
            }
            return;
        }
        let (_, keyed) = help.columns();
        let key = if keyed { integer(value(0)) } else { row };
        let Some(key) = key else { return };
        if help == Help::AppleCallSets {
            // Sem o número da linha, uma apagada pode ser uma cópia de outra que já se contou.
            self.sets.entry(key).or_default().extend(row);
            return;
        }
        let fact = Fact {
            values: (usize::from(keyed)..columns.len())
                .map(|place| string(value(place)))
                .collect(),
            lost,
        };
        if help == Help::Chats
            && let (Some(jid), Some(Some(subject))) = (integer(value(0)), fact.values.get(1))
        {
            let subject = (subject.clone(), lost);
            self.subjects.entry(jid).or_insert(subject);
        }
        match self.rows.get_mut(&(help, key)) {
            None => {
                self.rows.insert((help, key), fact);
            }
            // Uma chamada pode ter várias pessoas.
            Some(known) if help == Help::AppleParticipants && known.lost == lost => {
                if let (Some(Some(all)), Some(Some(one))) =
                    (known.values.first_mut(), fact.values.first())
                {
                    // Uma chamada tem até 32 pessoas; uma base feita para isto teria milhões.
                    if all.len() < 4096 && all.split(", ").all(|known| known != one) {
                        all.push_str(", ");
                        all.push_str(one);
                    }
                }
            }
            Some(_) => {}
        }
    }

    fn text(&self, help: Help, key: Option<i64>, place: usize) -> Option<(String, bool)> {
        let fact = self.rows.get(&(help, key?))?;
        Some((fact.values.get(place)?.clone()?, fact.lost))
    }

    fn number(&self, help: Help, key: Option<i64>, place: usize) -> Option<(i64, bool)> {
        let (text, lost) = self.text(help, key, place)?;
        Some((text.parse().ok()?, lost))
    }

    /// O endereço da linha `row`, com o número de telefone se se souber.
    fn person(&self, row: Option<i64>) -> Option<(String, bool)> {
        let known = self
            .number(Help::JidMap, row, 0)
            .and_then(|(phone, lost)| Some((self.text(Help::Jids, Some(phone), 0)?, lost)));
        match known {
            Some(((phone, phone_lost), lost)) => Some((phone, lost || phone_lost)),
            None => self.text(Help::Jids, row, 0),
        }
    }

    /// Se o que se diz deste conjunto de chamadas é de várias, e não de uma só.
    fn is_shared(&self, set: Option<i64>) -> bool {
        set.and_then(|set| self.sets.get(&set))
            .is_some_and(|calls| calls.len() > 1)
    }

    /// Chamadas de um conjunto com mais do que uma.
    pub(crate) fn shared_calls(&self) -> usize {
        let sizes = self.sets.values().map(HashSet::len);
        sizes.filter(|size| *size > 1).sum()
    }

    /// O ficheiro de uma mensagem. Num tipo que não se conhece, pode estar tudo por dizer: ver
    /// [`Media::says_something`].
    fn media(&self, help: Help, row: Option<i64>, kind: Type) -> Option<Media> {
        let fact = row.and_then(|row| self.rows.get(&(help, row)));
        let get = |place: usize| {
            let value = fact.and_then(|fact| fact.values.get(place));
            value.cloned().flatten()
        };
        let path = get(0);
        let (kind, unknown) = match kind {
            Type::Media(kind) => (Some(kind), false),
            Type::Other("OTHER_KIND") => (None, true),
            _ => (None, false),
        };
        if kind.is_none() && path.is_none() && !unknown {
            return None;
        }
        let title = get(4);
        // No iPhone, o título é o nome de um documento, ou o que se escreveu com uma imagem.
        let (name, caption) = match help {
            Help::AppleMedia if kind == Some("DOCUMENT") => (title, None),
            Help::AppleMedia => (None, title),
            _ => (title, get(5)),
        };
        Some(Media {
            kind: kind.unwrap_or("OTHER"),
            path,
            name,
            caption,
            mime: get(1),
            size: get(2).and_then(|size| size.parse().ok()),
            sha256: get(3).as_deref().and_then(sha256),
            recovered: fact.is_some_and(|fact| fact.lost),
        })
    }
}

impl Media {
    /// Se é mesmo um ficheiro: o tipo conhece-se, ou a base diz alguma coisa dele.
    fn says_something(&self) -> bool {
        self.kind != "OTHER"
            || [&self.path, &self.name, &self.caption, &self.sha256]
                .iter()
                .any(|value| value.is_some())
    }
}

/// Um SHA-256 em base64, como o WhatsApp o guarda, em hexadecimal.
fn sha256(text: &str) -> Option<String> {
    use std::fmt::Write as _;
    let text = text.strip_suffix('=')?;
    if text.len() != 43 {
        return None;
    }
    let (mut hex, mut bits, mut held) = (String::with_capacity(64), 0_u32, 0_u32);
    for letter in text.bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            write!(hex, "{:02x}", bits >> held & 0xff).ok()?;
            bits &= (1 << held) - 1;
        }
    }
    Some(hex)
}

/// O que é uma mensagem, pelo número do tipo.
#[derive(Clone, Copy)]
enum Type {
    Text,
    Media(&'static str),
    /// Não é bem uma mensagem.
    Event(&'static str),
    /// É uma mensagem, mas falta dizer uma coisa.
    Other(&'static str),
}

const fn android_type(number: Option<i64>) -> Type {
    match number {
        Some(0) => Type::Text,
        Some(1 | 42) => Type::Media("IMAGE"),
        Some(2 | 82) => Type::Media("AUDIO"),
        Some(3 | 43 | 81) => Type::Media("VIDEO"),
        Some(9) => Type::Media("DOCUMENT"),
        Some(13) => Type::Media("GIF"),
        Some(20) => Type::Media("STICKER"),
        Some(4 | 14) => Type::Other("CONTACT_CARD"),
        Some(5 | 16) => Type::Other("LOCATION"),
        Some(15 | 64) => Type::Other("REVOKED"),
        Some(66) => Type::Other("POLL"),
        Some(8 | 10 | 90) => Type::Event("CALL_NOTICE"),
        Some(7 | 36 | 112) => Type::Event("OTHER_EVENT"),
        None => Type::Text,
        Some(_) => Type::Other("OTHER_KIND"),
    }
}

const fn apple_type(number: Option<i64>) -> Type {
    match number {
        // 7 é um texto com uma ligação.
        Some(0 | 7) => Type::Text,
        Some(1 | 38) => Type::Media("IMAGE"),
        Some(2 | 39 | 54) => Type::Media("VIDEO"),
        Some(3 | 53) => Type::Media("AUDIO"),
        Some(8) => Type::Media("DOCUMENT"),
        Some(11) => Type::Media("GIF"),
        Some(15) => Type::Media("STICKER"),
        Some(4) => Type::Other("CONTACT_CARD"),
        Some(5) => Type::Other("LOCATION"),
        Some(14) => Type::Other("REVOKED"),
        Some(46) => Type::Other("POLL"),
        Some(59) => Type::Event("CALL_NOTICE"),
        Some(6 | 10 | 28 | 73) => Type::Event("OTHER_EVENT"),
        None => Type::Text,
        Some(_) => Type::Other("OTHER_KIND"),
    }
}

/// Uma conversa com mais do que uma pessoa.
fn is_group(chat: Option<&String>) -> bool {
    let ends = |end: &&str| chat.is_some_and(|chat| chat.ends_with(*end));
    ["@g.us", "@broadcast", "@newsletter"].iter().any(ends)
}

/// O que uma mensagem diz de quem a mandou e de onde.
struct Parties {
    chat: Option<String>,
    chat_name: Option<String>,
    sender: Option<String>,
    name: Option<String>,
}

/// Junta o que é igual em todas as versões.
fn message(
    kind: Type,
    from_me: Option<Direction>,
    parties: Parties,
    text: Text,
    media: Option<Media>,
    lost: bool,
) -> Record {
    let group = is_group(parties.chat.as_ref());
    let (direction, state) = match kind {
        Type::Event(state) => (None, Some(state)),
        Type::Other(state) => (from_me, Some(state)),
        Type::Text | Type::Media(_) => (from_me, None),
    };
    let sender = parties
        .sender
        .filter(|_| direction != Some(Direction::Outgoing));
    // Num grupo, o endereço da conversa não é o de ninguém.
    let person = parties.chat.clone().filter(|_| !group);
    Record {
        direction,
        state,
        number: sender.or(person),
        number_recovered: lost,
        service: Some(SERVICE.to_owned()),
        // Sem o endereço não se sabe se o nome é de uma pessoa ou de um grupo.
        chat_name: (parties.chat_name.clone()).filter(|_| group || parties.chat.is_none()),
        name: if group || parties.chat.is_none() {
            parties.name
        } else {
            parties.name.or(parties.chat_name)
        },
        chat: parties.chat,
        text,
        media: media.filter(Media::says_something),
        ..Record::default()
    }
}

pub(crate) fn read(
    format: Format,
    columns: &Columns,
    row: Option<i64>,
    values: &[Value<'_>],
    truncated: bool,
    facts: &Facts,
) -> Option<Record> {
    let value = |place| at(values, columns, place);
    let mut found = Found::default();
    // Um texto que ficou na parte que falta não é uma mensagem sem texto.
    let text = |place| {
        if truncated && value(place) == Value::Absent {
            Text::Unreadable
        } else {
            plain(value(place))
        }
    };
    // O mesmo com o grupo de uma chamada: não passa por ser com uma só pessoa.
    let alone = |place| {
        if truncated && value(place) == Value::Absent {
            Thread::Chat(Chat::default())
        } else {
            Thread::Person
        }
    };
    let record = match format {
        Format::Messages => {
            let chat = integer(value(0));
            // As versões de passagem têm aqui uma linha que não é de conversa nenhuma.
            if chat == Some(-1) {
                return None;
            }
            let kind = android_type(integer(value(3)));
            let jid = facts.number(Help::Chats, chat, 0);
            let address = jid.and_then(|(jid, jid_lost)| {
                let (address, lost) = facts.person(Some(jid))?;
                Some((address, lost || jid_lost))
            });
            let thread = Chat {
                id: chat.map(|chat| format!("chat {chat}")),
                address: address.clone(),
                name: None,
            };
            let parties = Parties {
                chat: found.take(address),
                chat_name: found.take(facts.text(Help::Chats, chat, 1)),
                sender: found.take(facts.person(integer(value(5)))),
                name: None,
            };
            let media = facts.media(Help::Media, row, kind);
            let direction = from_me(value(1));
            let mut record = message(kind, direction, parties, text(4), media, found.lost);
            record.waiting(integer(value(6)));
            Record {
                thread: Thread::Chat(thread),
                time_raw: raw(value(2)),
                time_ms: integer(value(2)).and_then(possible),
                ..record
            }
        }
        Format::OldMessages => {
            let chat = string(value(0)).filter(|chat| chat != "-1")?;
            let status = integer(value(6));
            let thread = Chat {
                address: Some((chat.clone(), false)),
                ..Chat::default()
            };
            let kind = match (android_type(integer(value(5))), status) {
                (kind @ Type::Event(_), _) => kind,
                // O nome do grupo mudou, ou alguém entrou: ninguém escreveu isto.
                (_, Some(6)) => Type::Event("OTHER_EVENT"),
                // Foi enviada e chegou, e depois apagada para todos.
                (_, Some(0 | 5)) if integer(value(12)) == Some(7) => Type::Other("REVOKED"),
                (kind, _) => kind,
            };
            let parties = Parties {
                chat_name: found.take(facts.names.get(&chat).cloned()),
                chat: Some(chat),
                sender: string(value(4)),
                name: None,
            };
            let get = |place| string(value(place));
            let media = facts.media(Help::Media, row, kind).map(|media| Media {
                caption: media.caption.or_else(|| get(7)),
                name: media.name.or_else(|| get(8)),
                mime: media.mime.or_else(|| get(9)),
                size: media
                    .size
                    .or_else(|| integer(value(10)).and_then(|size| u64::try_from(size).ok())),
                sha256: media.sha256.or_else(|| get(11).as_deref().and_then(sha256)),
                ..media
            });
            // Num texto, `data` é o texto. Nos outros, só o é às vezes.
            let direction = from_me(value(1));
            let mut record = message(kind, direction, parties, text(3), media, found.lost);
            record.waiting(status);
            Record {
                thread: Thread::Chat(thread),
                time_raw: raw(value(2)),
                time_ms: integer(value(2)).and_then(possible),
                ..record
            }
        }
        Format::Calls => {
            let group = integer(value(6)).filter(|row| *row > 0);
            let state = match integer(value(5)) {
                Some(0 | 2 | 3 | 4 | 7) => Some("NOT_ANSWERED"),
                Some(5 | 8) | None => None,
                Some(_) => Some("UNKNOWN_RESULT"),
            };
            Record {
                direction: from_me(value(1)),
                state,
                number: found.take(facts.person(integer(value(0)))),
                thread: group.map_or_else(
                    || alone(6),
                    |group| {
                        Thread::Chat(Chat {
                            id: Some(format!("jid {group}")),
                            address: facts.person(Some(group)),
                            name: None,
                        })
                    },
                ),
                chat: found.take(facts.person(group)),
                chat_name: found.take(group.and_then(|group| facts.subjects.get(&group)).cloned()),
                service: Some(SERVICE.to_owned()),
                time_raw: raw(value(2)),
                time_ms: integer(value(2)).and_then(possible),
                duration: integer(value(3)).filter(|seconds| *seconds >= 0),
                video: flag(value(4)),
                number_recovered: found.lost,
                ..Record::default()
            }
        }
        Format::Members => {
            let group = integer(value(0));
            let chat = found.take(facts.person(group))?;
            Record {
                state: match integer(value(2)) {
                    Some(1 | 2) => Some("ADMIN"),
                    _ => None,
                },
                number: found.take(facts.person(integer(value(1)))),
                chat_name: found.take(group.and_then(|group| facts.subjects.get(&group)).cloned()),
                chat: Some(chat),
                service: Some(SERVICE.to_owned()),
                number_recovered: found.lost,
                ..Record::default()
            }
        }
        Format::OldMembers => Record {
            chat_name: found
                .take(string(value(0)).and_then(|chat| facts.names.get(&chat).cloned())),
            chat: Some(string(value(0))?),
            state: match (value(1), integer(value(2))) {
                // Vazio é a própria pessoa do telefone.
                (Value::Text(b""), _) => Some("SELF"),
                (_, Some(1 | 2)) => Some("ADMIN"),
                _ => None,
            },
            number: string(value(1)),
            service: Some(SERVICE.to_owned()),
            number_recovered: found.lost,
            ..Record::default()
        },
        Format::AppleMessages => {
            let session = integer(value(0));
            let kind = apple_type(integer(value(3)));
            let member = integer(value(5));
            let other = || string(value(6)).or_else(|| string(value(7)));
            let address = facts.text(Help::AppleChats, session, 0);
            // O que a própria mensagem diz vale mais do que uma linha apagada.
            let address = match address {
                Some((_, false)) => address,
                _ => other().map(|jid| (jid, false)).or(address),
            };
            let thread = Chat {
                id: session.map(|session| format!("chat {session}")),
                address: address.clone(),
                name: None,
            };
            let chat = found.take(address);
            let sender = found.take(facts.text(Help::AppleMembers, member, 0));
            let name = found.take(facts.text(Help::AppleMembers, member, 1));
            let own = sender
                .as_ref()
                .and_then(|jid| facts.names.get(jid))
                .cloned();
            let parties = Parties {
                chat,
                chat_name: found.take(facts.text(Help::AppleChats, session, 1)),
                sender,
                name: name.or_else(|| found.take(own)),
            };
            let media = facts.media(Help::AppleMedia, row, kind);
            let direction = from_me(value(1));
            let mut record = message(kind, direction, parties, text(4), media, found.lost);
            // Só se sabe o que querem dizer os valores normais. Com estes, pode não ter saído do telefone.
            if record.direction == Some(Direction::Outgoing)
                && record.state.is_none()
                && (integer(value(8)) == Some(0)
                    || integer(value(9)).is_some_and(|error| error != 0))
            {
                record.state = Some("MAYBE_NOT_SENT");
            }
            Record {
                thread: Thread::Chat(thread),
                time_raw: raw(value(2)),
                time_ms: seconds(value(2)).and_then(apple_seconds),
                ..record
            }
        }
        Format::AppleCalls => {
            let event = integer(value(3));
            let people = found.take(facts.text(Help::AppleParticipants, event, 0));
            // De um conjunto com várias chamadas não se sabe o que é de cada uma.
            let set = event.filter(|_| !facts.is_shared(event));
            let incoming = found.take(facts.number(Help::AppleCallGroups, set, 0));
            let video = found.take(facts.number(Help::AppleCallGroups, set, 1));
            Record {
                direction: match incoming {
                    Some(1) => Some(Direction::Incoming),
                    Some(0) => Some(Direction::Outgoing),
                    _ => string(value(5))
                        .zip(people.as_ref())
                        .and_then(|(from, people)| started_by(&from, people)),
                },
                state: match integer(value(2)) {
                    Some(0) | None => None,
                    Some(1) => Some("NOT_ANSWERED"),
                    Some(4) => Some("REJECTED"),
                    Some(_) => Some("UNKNOWN_RESULT"),
                },
                number: people,
                thread: string(value(4)).map_or_else(
                    || alone(4),
                    |group| {
                        Thread::Chat(Chat {
                            address: Some((group, false)),
                            ..Chat::default()
                        })
                    },
                ),
                chat: string(value(4)),
                service: Some(SERVICE.to_owned()),
                time_raw: raw(value(0)),
                time_ms: seconds(value(0)).and_then(apple_seconds),
                duration: seconds(value(1))
                    .filter(|seconds| (0.0..1e9).contains(seconds))
                    .map(|seconds| seconds as i64),
                video: video.map(|video| video != 0),
                number_recovered: found.lost,
                ..Record::default()
            }
        }
        Format::AppleMembers => {
            let session = integer(value(0));
            let jid = string(value(1));
            let own = jid.as_ref().and_then(|jid| facts.names.get(jid)).cloned();
            Record {
                state: match (integer(value(4)), integer(value(3))) {
                    (Some(0), _) => Some("NOT_ACTIVE"),
                    (_, Some(1)) => Some("ADMIN"),
                    _ => None,
                },
                chat: found.take(facts.text(Help::AppleChats, session, 0)),
                chat_name: found.take(facts.text(Help::AppleChats, session, 1)),
                name: string(value(2)).or_else(|| found.take(own)),
                number: jid,
                service: Some(SERVICE.to_owned()),
                number_recovered: found.lost,
                ..Record::default()
            }
        }
    };
    Some(record)
}

/// Se quem começou a chamada foi uma das outras pessoas.
fn started_by(from: &str, people: &str) -> Option<Direction> {
    let mut people = people.split(", ");
    if people.clone().any(|one| one == from) {
        return Some(Direction::Incoming);
    }
    // Um endereço que esconde o número pode ser o de uma delas: só se comparam os do mesmo género.
    let domain = |jid: &str| jid.rsplit_once('@').map(|(_, domain)| domain.to_owned());
    let own = domain(from)?;
    people
        .all(|one| domain(one).as_ref() == Some(&own))
        .then_some(Direction::Outgoing)
}

impl Record {
    /// Enquanto não sai do telefone, uma mensagem não foi enviada.
    fn waiting(&mut self, status: Option<i64>) {
        if self.direction == Some(Direction::Outgoing)
            && self.state.is_none()
            && matches!(status, Some(0 | 1))
        {
            self.state = Some("WAITING");
        }
    }
}

fn flag(value: Value<'_>) -> Option<bool> {
    integer(value).map(|value| value != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::{self, Lookup};

    /// Uma tabela com as suas linhas: a primeira é o número da linha.
    type Rows<'a> = (&'a str, &'a [&'a str], &'a [(i64, &'a [Value<'a>])]);

    fn t(text: &str) -> Value<'_> {
        Value::Text(text.as_bytes())
    }

    /// Lê tudo, com as linhas auxiliares de `lost` como apagadas.
    fn all(tables: &[Rows<'_>], lost: &[Rows<'_>]) -> Vec<Record> {
        let names: Vec<Vec<String>> = tables
            .iter()
            .map(|(_, columns, _)| columns.iter().map(|name| (*name).to_owned()).collect())
            .collect();
        let shapes: Vec<_> = tables
            .iter()
            .zip(&names)
            .map(|((name, ..), columns)| Table {
                name,
                columns: Some(columns),
            })
            .collect();
        let plan = records::plan(&shapes);
        assert!(
            plan.unknown.is_empty() && !plan.helper_missing && !plan.media_missing,
            "{plan:?}"
        );
        let mut lookup = Lookup::default();
        for helper in &plan.helpers {
            for (row, values) in tables[helper.table].2 {
                lookup.add(helper, Some(*row), values, false);
            }
        }
        for helper in &plan.helpers {
            for (name, _, rows) in lost {
                if *name == tables[helper.table].0 {
                    for (row, values) in *rows {
                        lookup.add(helper, Some(*row), values, true);
                    }
                }
            }
        }
        let mut found = Vec::new();
        for source in &plan.sources {
            for (row, values) in tables[source.table].2 {
                found.extend(records::read(source, Some(*row), values, false, &lookup));
            }
        }
        found
    }

    const NULL: Value<'static> = Value::Null;
    const HASH: &str = "ifpVZXzctIhXd8QgF3VKSjdC/FiEBX/3vBJuhhxkGQk=";
    const HEX: &str = "89fa55657cdcb4885777c42017754a4a3742fc5884057ff7bc126e861c641909";

    #[test]
    fn the_new_android_base_gives_people_groups_and_files() {
        use Value::Int;
        let jids: &[(i64, &[Value<'_>])] = &[
            (1, &[t("258841@s.whatsapp.net")]),
            (2, &[t("99@lid")]),
            (3, &[t("258842@s.whatsapp.net")]),
            (4, &[t("120363@g.us")]),
        ];
        let message = [
            "chat_row_id",
            "from_me",
            "timestamp",
            "message_type",
            "text_data",
            "sender_jid_row_id",
            "status",
        ];
        let at = Int(1_700_000_000_000);
        let tables: &[Rows<'_>] = &[
            ("jid", &["raw_string"], jids),
            (
                "jid_map",
                &["lid_row_id", "jid_row_id"],
                &[(2, &[Int(2), Int(3)])],
            ),
            (
                "chat",
                &["jid_row_id", "subject"],
                &[(1, &[Int(1), NULL]), (2, &[Int(4), t("Família")])],
            ),
            (
                "message_media",
                &["message_row_id", "file_path", "file_hash", "media_caption"],
                &[(
                    3,
                    &[Int(3), t("Media/WhatsApp Images/a.jpg"), t(HASH), t("vê")],
                )],
            ),
            (
                "message",
                &message,
                &[
                    (1, &[Int(1), Int(0), at, Int(0), t("olá"), Int(0), Int(0)]),
                    // Num grupo, quem escreveu tem o número escondido.
                    (2, &[Int(2), Int(0), at, Int(0), t("eu"), Int(2), Int(0)]),
                    (3, &[Int(2), Int(1), at, Int(1), NULL, Int(0), Int(0)]),
                    (4, &[Int(1), Int(1), at, Int(3), NULL, Int(0), Int(13)]),
                    (5, &[Int(2), Int(0), at, Int(7), NULL, Int(2), Int(6)]),
                    (6, &[Int(1), Int(0), at, Int(15), NULL, Int(0), Int(0)]),
                    (7, &[Int(1), Int(0), at, Int(777), NULL, Int(0), Int(0)]),
                    // Não é de conversa nenhuma.
                    (8, &[Int(-1), Int(0), at, Int(-1), NULL, Int(0), Int(0)]),
                ],
            ),
            (
                "call_log",
                &[
                    "jid_row_id",
                    "from_me",
                    "timestamp",
                    "duration",
                    "video_call",
                    "call_result",
                    "group_jid_row_id",
                ],
                &[
                    (1, &[Int(2), Int(0), at, Int(61), Int(1), Int(5), Int(0)]),
                    (2, &[Int(1), Int(1), at, Int(0), Int(0), Int(2), Int(4)]),
                ],
            ),
            (
                "group_participant_user",
                &["group_jid_row_id", "user_jid_row_id", "rank"],
                &[
                    (1, &[Int(4), Int(1), Int(2)]),
                    (2, &[Int(4), Int(2), Int(0)]),
                ],
            ),
        ];
        let found = all(tables, &[]);
        let person = |record: &Record| record.number.clone().unwrap_or_default();
        assert_eq!(found.len(), 11);
        assert_eq!(person(&found[0]), "258841@s.whatsapp.net");
        assert_eq!(found[0].direction, Some(Direction::Incoming));
        assert_eq!(found[0].text, Text::Known("olá".to_owned()));
        assert_eq!(found[0].time_ms, Some(1_700_000_000_000));
        assert_eq!(person(&found[1]), "258842@s.whatsapp.net");
        assert_eq!(found[1].chat.as_deref(), Some("120363@g.us"));
        assert_eq!(found[1].chat_name.as_deref(), Some("Família"));
        // Ainda não saiu do telefone, e num grupo não há um destinatário.
        assert_eq!((found[2].state, &found[2].number), (Some("WAITING"), &None));
        let media = found[2].media.as_ref().unwrap();
        assert_eq!((media.kind, media.sha256.as_deref()), ("IMAGE", Some(HEX)));
        assert_eq!(media.caption.as_deref(), Some("vê"));
        // Um vídeo de que a base não sabe o ficheiro continua a ser um vídeo.
        let media = found[3].media.as_ref().unwrap();
        assert_eq!((media.kind, &media.path), ("VIDEO", &None));
        assert_eq!(found[3].state, None);
        let states: Vec<_> = found[4..7].iter().map(|found| found.state).collect();
        assert_eq!(
            states,
            [Some("OTHER_EVENT"), Some("REVOKED"), Some("OTHER_KIND")]
        );
        assert_eq!(found[4].direction, None);
        assert_eq!((found[7].video, found[7].state), (Some(true), None));
        assert_eq!(person(&found[7]), "258842@s.whatsapp.net");
        assert_eq!(found[8].state, Some("NOT_ANSWERED"));
        assert_eq!(found[8].chat_name.as_deref(), Some("Família"));
        assert_eq!((found[9].state, found[10].state), (Some("ADMIN"), None));
        assert!(found.iter().all(|found| !found.number_recovered));
    }

    #[test]
    fn what_a_deleted_row_says_is_marked_and_never_replaces_a_live_one() {
        use Value::Int;
        let row = |chat| [Int(chat), Int(0), Int(1_700_000_000_000), Int(1), NULL];
        let (one, two) = (row(1), row(2));
        let tables: &[Rows<'_>] = &[
            ("jid", &["raw_string"], &[(1, &[t("a@s.whatsapp.net")])]),
            ("chat", &["jid_row_id"], &[(1, &[Int(1)]), (2, &[Int(2)])]),
            ("message_media", &["message_row_id", "file_path"], &[]),
            (
                "message",
                &[
                    "chat_row_id",
                    "from_me",
                    "timestamp",
                    "message_type",
                    "text_data",
                ],
                &[(1, &one), (2, &two)],
            ),
        ];
        let lost: &[Rows<'_>] = &[
            ("jid", &[], &[(1, &[t("x")]), (2, &[t("b@s.whatsapp.net")])]),
            ("message_media", &[], &[(1, &[Int(1), t("Media/b.jpg")])]),
        ];
        let found = all(tables, lost);
        assert_eq!(found[0].number.as_deref(), Some("a@s.whatsapp.net"));
        assert!(!found[0].number_recovered);
        assert!(found[0].media.as_ref().unwrap().recovered);
        assert_eq!(found[1].number.as_deref(), Some("b@s.whatsapp.net"));
        assert!(found[1].number_recovered);
    }

    /// Nem uma linha apagada nem um palpite põem o que está na base numa conversa.
    #[test]
    fn a_chat_that_is_not_known_is_not_the_private_one_of_who_wrote() {
        use Value::Int;
        let at = Int(1_700_000_000_000);
        let message = |chat, sender| [Int(chat), Int(0), at, Int(0), t("olá"), Int(sender)];
        let (known, deleted, unknown) = (message(1, 0), message(2, 1), message(3, 1));
        let tables: &[Rows<'_>] = &[
            (
                "jid",
                &["raw_string"],
                &[(1, &[t("a@s.whatsapp.net")]), (4, &[t("1@g.us")])],
            ),
            (
                "chat",
                &["jid_row_id", "subject"],
                &[(1, &[Int(1), NULL]), (3, &[Int(8), t("Obra")])],
            ),
            ("message_media", &["message_row_id", "file_path"], &[]),
            (
                "message",
                &[
                    "chat_row_id",
                    "from_me",
                    "timestamp",
                    "message_type",
                    "text_data",
                    "sender_jid_row_id",
                ],
                &[(1, &known), (2, &deleted), (3, &unknown)],
            ),
            (
                "call_log",
                &[
                    "jid_row_id",
                    "from_me",
                    "timestamp",
                    "duration",
                    "video_call",
                    "call_result",
                    "group_jid_row_id",
                ],
                &[
                    (1, &[Int(1), Int(0), at, Int(1), Int(0), Int(5), Int(0)]),
                    (2, &[Int(1), Int(0), at, Int(1), Int(0), Int(5), Int(77)]),
                    (3, &[Int(9), Int(0), at, Int(1), Int(0), Int(5), Int(0)]),
                ],
            ),
        ];
        let lost: &[Rows<'_>] = &[
            ("jid", &[], &[(9, &[t("b@s.whatsapp.net")])]),
            ("chat", &[], &[(2, &[Int(4)])]),
        ];
        let found = all(tables, lost);
        let keys = |lost| -> Vec<_> {
            let keys = found.iter();
            keys.map(|record| {
                record
                    .conversation(&record.thread, lost)
                    .unwrap_or_default()
            })
            .collect()
        };
        // O nome é da conversa, e não de quem escreveu.
        let names = (found[2].chat_name.as_deref(), found[2].name.as_deref());
        assert_eq!(names, (Some("Obra"), None));
        // Falta à linha a parte que diria o grupo.
        let columns: Columns = (0..7).map(Some).collect();
        let cut = [Int(1), Int(0), at, Int(1), Int(0), Int(5)];
        for (truncated, conversation) in [(true, "?a@s.whatsapp.net"), (false, "=a@s.whatsapp.net")]
        {
            let mut values = cut.to_vec();
            values.push(Value::Absent);
            let mut facts = Facts::default();
            let jid: Columns = vec![Some(0)];
            facts.add(Help::Jids, &jid, Some(1), &[t("a@s.whatsapp.net")], false);
            let call = read(Format::Calls, &columns, None, &values, truncated, &facts).unwrap();
            let found = call.conversation(&call.thread, true);
            assert_eq!(found.as_deref(), Some(conversation));
        }
        let person = "=a@s.whatsapp.net";
        assert_eq!(
            keys(false),
            [person, "~chat 2", "~chat 3", person, "~jid 77", ""]
        );
        let gone = [
            person,
            "=1@g.us",
            "~chat 3",
            person,
            "~jid 77",
            "=b@s.whatsapp.net",
        ];
        assert_eq!(keys(true), gone);
    }

    #[test]
    fn the_old_android_base_has_everything_in_one_table() {
        use Value::Int;
        let at = Int(1_500_000_000_000);
        let old = |from_me, data, kind, status, edited| {
            let name = if kind == t("777") { t("x.bin") } else { NULL };
            let chat = t("841@s.whatsapp.net");
            [
                chat, from_me, at, data, NULL, kind, name, NULL, status, edited,
            ]
        };
        let tables: &[Rows<'_>] = &[
            (
                "chat_list",
                &["key_remote_jid", "subject"],
                &[(1, &[t("1-2@g.us"), t("Obra")])],
            ),
            (
                "group_participants",
                &["gjid", "jid", "admin"],
                &[
                    (1, &[t("1-2@g.us"), t("841@s.whatsapp.net"), Int(1)]),
                    (2, &[t("1-2@g.us"), t(""), Int(0)]),
                ],
            ),
            (
                "messages",
                &[
                    "key_remote_jid",
                    "key_from_me",
                    "timestamp",
                    "data",
                    "remote_resource",
                    "media_wa_type",
                    "media_name",
                    "media_hash",
                    "status",
                    "edit_version",
                ],
                &[
                    (
                        1,
                        &[
                            t("-1"),
                            Int(0),
                            Int(0),
                            NULL,
                            NULL,
                            NULL,
                            NULL,
                            NULL,
                            NULL,
                            NULL,
                        ],
                    ),
                    (
                        2,
                        &[
                            t("1-2@g.us"),
                            Int(0),
                            at,
                            NULL,
                            t("841@s.whatsapp.net"),
                            t("1"),
                            t("IMG.jpg"),
                            t(HASH),
                            Int(0),
                            Int(0),
                        ],
                    ),
                    // O grupo mudou de nome.
                    (3, &old(Int(1), t("Obra"), t("0"), Int(6), Int(0))),
                    (4, &old(Int(1), NULL, t("0"), Int(5), Int(7))),
                    // De um tipo que não se conhece, mas com o nome do ficheiro.
                    (5, &old(Int(0), NULL, t("777"), Int(0), Int(0))),
                ],
            ),
        ];
        let found = all(tables, &[]);
        assert_eq!(
            (found[0].state, found[1].state),
            (Some("ADMIN"), Some("SELF"))
        );
        assert_eq!(found.len(), 6);
        assert_eq!(
            (found[3].direction, found[3].state),
            (None, Some("OTHER_EVENT"))
        );
        assert_eq!(found[4].state, Some("REVOKED"));
        let media = found[5].media.as_ref().unwrap();
        assert_eq!(
            (media.kind, media.name.as_deref()),
            ("OTHER", Some("x.bin"))
        );
        assert_eq!(found[2].chat_name.as_deref(), Some("Obra"));
        assert_eq!(found[2].number.as_deref(), Some("841@s.whatsapp.net"));
        let media = found[2].media.as_ref().unwrap();
        assert_eq!(media.name.as_deref(), Some("IMG.jpg"));
        assert_eq!(media.sha256.as_deref(), Some(HEX));
    }

    #[test]
    fn the_iphone_base_gives_people_calls_and_files() {
        use Value::{Int, Real};
        let tables: &[Rows<'_>] = &[
            (
                "ZWACHATSESSION",
                &["ZCONTACTJID", "ZPARTNERNAME"],
                &[
                    (1, &[t("841@s.whatsapp.net"), t("Ana")]),
                    (2, &[t("9@g.us"), t("Obra")]),
                ],
            ),
            (
                "ZWAGROUPMEMBER",
                &["ZCHATSESSION", "ZMEMBERJID", "ZISADMIN", "ZISACTIVE"],
                &[(5, &[Int(2), t("842@s.whatsapp.net"), Int(1), Int(0)])],
            ),
            (
                "ZWAPROFILEPUSHNAME",
                &["ZJID", "ZPUSHNAME"],
                &[(1, &[t("842@s.whatsapp.net"), t("Rui")])],
            ),
            (
                "ZWAMEDIAITEM",
                &["ZMESSAGE", "ZMEDIALOCALPATH", "ZTITLE"],
                &[(1, &[Int(2), t("Media/x/a.pdf"), t("conta.pdf")])],
            ),
            (
                "ZWAMESSAGE",
                &[
                    "ZCHATSESSION",
                    "ZISFROMME",
                    "ZMESSAGEDATE",
                    "ZMESSAGETYPE",
                    "ZTEXT",
                    "ZGROUPMEMBER",
                    "ZMESSAGESTATUS",
                ],
                &[
                    (
                        1,
                        &[Int(1), Int(1), Real(5e8), Int(0), t("sim"), NULL, Int(8)],
                    ),
                    (
                        2,
                        &[Int(2), Int(0), Real(5e8), Int(8), NULL, Int(5), Int(0)],
                    ),
                    (
                        3,
                        &[Int(1), Int(1), Real(5e8), Int(0), t("já"), NULL, Int(0)],
                    ),
                ],
            ),
        ];
        let found = all(tables, &[]);
        assert_eq!(found.len(), 4);
        assert_eq!((found[1].state, found[2].state), (None, None));
        assert_eq!(found[3].state, Some("MAYBE_NOT_SENT"));
        assert_eq!(found[0].state, Some("NOT_ACTIVE"));
        assert_eq!(found[0].name.as_deref(), Some("Rui"));
        assert_eq!(found[1].name.as_deref(), Some("Ana"));
        assert_eq!(found[1].number.as_deref(), Some("841@s.whatsapp.net"));
        assert_eq!(found[1].time_ms, Some(1_478_307_200_000));
        assert_eq!(found[2].name.as_deref(), Some("Rui"));
        assert_eq!(found[2].chat_name.as_deref(), Some("Obra"));
        let media = found[2].media.as_ref().unwrap();
        assert_eq!(media.name.as_deref(), Some("conta.pdf"));

        let calls: &[Rows<'_>] = &[
            (
                "ZWAAGGREGATECALLEVENT",
                &["ZINCOMING", "ZVIDEO"],
                &[(1, &[Int(1), Int(1)])],
            ),
            (
                "ZWACDCALLEVENTPARTICIPANT",
                &["Z1PARTICIPANTS", "ZJIDSTRING"],
                &[
                    (1, &[Int(1), t("a")]),
                    (2, &[Int(1), t("b")]),
                    (3, &[Int(2), t("c")]),
                ],
            ),
            (
                "ZWACDCALLEVENT",
                &["ZDATE", "ZDURATION", "ZOUTCOME", "Z1CALLEVENTS"],
                &[
                    (1, &[Real(5e8), Real(9.9), Int(0), Int(1)]),
                    (2, &[Real(5e8), Real(0.0), Int(1), Int(2)]),
                ],
            ),
        ];
        let found = all(calls, &[]);
        assert_eq!(found[0].number.as_deref(), Some("a, b"));
        assert_eq!(found[0].direction, Some(Direction::Incoming));
        assert_eq!((found[0].duration, found[0].video), (Some(9), Some(true)));
        assert_eq!(found[1].number.as_deref(), Some("c"));
        assert_eq!(
            (found[1].direction, found[1].state),
            (None, Some("NOT_ANSWERED"))
        );
    }

    /// O iPhone junta várias chamadas num conjunto, e o que diz dele não é de nenhuma em especial.
    #[test]
    fn what_is_said_of_several_calls_is_not_said_of_each() {
        use Value::{Int, Real};
        let row = |from| [Real(5e8), Real(1.0), Int(3), t(from)];
        let (one, two, hidden) = (row("a@s.x"), row("eu@s.x"), row("9@lid"));
        let tables: &[Rows<'_>] = &[
            (
                "ZWAAGGREGATECALLEVENT",
                &["ZINCOMING", "ZVIDEO"],
                &[(3, &[Int(1), Int(1)])],
            ),
            (
                "ZWACDCALLEVENTPARTICIPANT",
                &["Z1PARTICIPANTS", "ZJIDSTRING"],
                &[(1, &[Int(3), t("a@s.x")])],
            ),
            (
                "ZWACDCALLEVENT",
                &[
                    "ZDATE",
                    "ZDURATION",
                    "Z1CALLEVENTS",
                    "ZGROUPCALLCREATORUSERJIDSTRING",
                ],
                &[(1, &one), (2, &two), (3, &hidden)],
            ),
        ];
        let found = all(tables, &[]);
        let directions: Vec<_> = found.iter().map(|found| found.direction).collect();
        assert_eq!(
            directions,
            [Some(Direction::Incoming), Some(Direction::Outgoing), None]
        );
        assert!(found.iter().all(|found| found.video.is_none()));
    }

    #[test]
    fn files_that_do_not_fit_never_take_the_place_of_people() {
        let names = ["message_row_id", "file_path"].map(str::to_owned);
        let jid = ["raw_string".to_owned()];
        let table = |name, columns| Table { name, columns };
        let plan = records::plan(&[
            table("chat", None),
            table("message_media", Some(&names)),
            table("jid", Some(&jid)),
        ]);
        let mut lookup = Lookup::default();
        let long = vec![b'a'; 200 << 20];
        lookup.add(
            &plan.helpers[0],
            None,
            &[Value::Int(1), Value::Text(&long)],
            false,
        );
        lookup.add(&plan.helpers[1], Some(1), &[t("a@s.x")], false);
        assert!(lookup.is_media_full() && !lookup.is_full());
    }

    #[test]
    fn a_hash_that_is_not_a_sha256_is_unknown() {
        assert_eq!(sha256(HASH).as_deref(), Some(HEX));
        for bad in ["", "=", "abc=", &HASH[1..], &HASH.replace('/', "-")] {
            assert_eq!(sha256(bad), None, "{bad}");
        }
    }
}
