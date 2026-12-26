//! Mensagens e chamadas, tiradas das linhas que um parser leu.
//!
//! Cada formato foi visto no código que o escreve ou que já o lê: as mensagens e as chamadas do
//! Android no AOSP (`MmsSmsDatabaseHelper`, versão 69, e `CallLogDatabaseHelper`, versão 12), e as do
//! iPhone no iLEAPP (iOS 12 a 26). O que não se sabe fica por dizer; nunca se adivinha.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet, hash_map::Entry},
};

use crate::{
    apple::attributed_text,
    contacts::{self, People},
    mms::{self, Mms},
    whatsapp::{self, Facts},
};

/// Um valor de uma coluna.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Null,
    /// A coluna não está gravada: foi criada depois da linha, ou está na parte que falta dela.
    Absent,
    Int(i64),
    Real(f64),
    Text(&'a [u8]),
    Blob(&'a [u8]),
}

/// Uma tabela que o parser leu.
#[derive(Debug, Clone, Copy)]
pub struct Table<'a> {
    pub name: &'a str,
    /// `None` se não se percebeu a declaração.
    pub columns: Option<&'a [String]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Message,
    Call,
    /// Uma pessoa de um grupo.
    Member,
    Contact,
}

impl Kind {
    /// O texto da base.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Message => "MESSAGE",
            Self::Call => "CALL",
            Self::Member => "MEMBER",
            Self::Contact => "CONTACT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Incoming,
    Outgoing,
}

impl Direction {
    /// O texto da base.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Incoming => "INCOMING",
            Self::Outgoing => "OUTGOING",
        }
    }
}

/// O texto de uma mensagem.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum Text {
    #[default]
    None,
    Known(String),
    /// Há um, mas num formato que não se conseguiu ler.
    Unreadable,
}

/// O ficheiro de uma mensagem, como a aplicação o descreve. `None` é «não se sabe».
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Media {
    /// `IMAGE`, `VIDEO`, `AUDIO`, `DOCUMENT`, `GIF`, `STICKER` ou `OTHER`.
    pub kind: &'static str,
    /// Dentro da pasta da aplicação. `None` se o telefone não o tinha guardado.
    pub path: Option<String>,
    /// O nome com que foi enviado.
    pub name: Option<String>,
    /// O que se escreveu com ele. Fica à parte do texto: pode vir de uma linha apagada.
    pub caption: Option<String>,
    pub mime: Option<String>,
    pub size: Option<u64>,
    /// Em hexadecimal.
    pub sha256: Option<String>,
    /// Tudo isto veio de uma linha apagada, e pode não ser desta mensagem.
    pub recovered: bool,
}

/// Uma mensagem, uma chamada, uma pessoa de um grupo ou um contacto. `None` é sempre «não se sabe».
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Record {
    pub direction: Option<Direction>,
    /// O que lhe aconteceu, se não foi o normal.
    pub state: Option<&'static str>,
    /// Apagada no telefone, que ainda a guarda por uns dias.
    pub recently_deleted: bool,
    /// O número, ou o endereço, da outra pessoa ou do grupo.
    pub number: Option<String>,
    /// O número veio de uma linha apagada, e pode não ser o certo.
    pub number_recovered: bool,
    /// `SMS`, `iMessage` ou a aplicação que fez a chamada, como está na base.
    pub service: Option<String>,
    /// A data como está na base.
    pub time_raw: Option<String>,
    /// Milissegundos desde 1970, em UTC. `None` se não houver data ou se ela for impossível.
    pub time_ms: Option<i64>,
    /// Segundos.
    pub duration: Option<i64>,
    pub text: Text,
    /// O endereço da conversa ou do grupo, se a aplicação o distingue do da pessoa.
    pub chat: Option<String>,
    pub chat_name: Option<String>,
    /// O nome da pessoa, como a aplicação o guarda. Num contacto, `chat_name` é o que ela deu a si própria.
    pub name: Option<String>,
    /// Num contacto, os outros endereços da mesma pessoa.
    pub aliases: Vec<String>,
    /// Só nas chamadas.
    pub video: Option<bool>,
    pub media: Option<Media>,
    /// Os outros ficheiros, numa mensagem com vários.
    pub more: Vec<Media>,
    /// Só nas MMS.
    pub subject: Option<String>,
    /// As pessoas que a receberam, se foram várias: uma delas pode ser a deste telefone.
    pub recipients: Option<String>,
    /// `RECOVERED`: o texto só está em linhas apagadas. `PARTIAL`: falta uma parte. `UNKNOWN`: não se
    /// encontrou onde ele estaria. `None` é o normal, e então uma mensagem sem texto não o tinha.
    pub text_note: Option<&'static str>,
    /// Numa parte que ficou sem a mensagem dela, o número que essa tinha.
    pub message: Option<i64>,
    /// O que se sabe da conversa em que o telefone a pôs.
    pub thread: Thread,
}

/// A conversa de uma mensagem ou de uma chamada, como o telefone a guarda.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum Thread {
    /// Não há outra além da que se tem com a pessoa.
    #[default]
    Person,
    /// O Android só lhe dá um número.
    Numbered(i64),
    /// Uma conversa que pode ser de um grupo.
    Chat(Chat),
}

/// O que se conseguiu saber de uma conversa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Chat {
    /// O que a própria mensagem diz dela, que serve mesmo que não se saiba o endereço.
    pub id: Option<String>,
    /// O endereço, e se se soube por uma linha apagada.
    pub address: Option<Address>,
    /// O nome que alguém lhe deu.
    pub name: Option<String>,
}

impl Chat {
    /// O endereço, se se pode confiar nele: ao que está na base não o diz uma linha apagada.
    fn trusted(&self, lost: bool) -> Option<&String> {
        let (address, address_lost) = self.address.as_ref()?;
        (lost || !address_lost).then_some(address)
    }
}

impl Record {
    /// O registo veio de uma linha que já não está na base.
    pub fn recovered(&mut self) {
        // O Android apaga o aviso de uma MMS quando a descarrega: encontrá-lo apagado não diz que ela falta.
        if self.state == Some("NOT_DOWNLOADED") {
            self.state = Some("NOTICE_ONLY");
        }
        // Tudo o que ele tem foi recuperado, e não só o texto. O que não se sabe é se era tudo.
        if self.text_note == Some("RECOVERED") {
            self.text_note = Some("PARTIAL");
        }
    }

    /// O que é igual em tudo o que o telefone mostrava junto. O primeiro carácter diz o que é o resto:
    /// `=` um endereço, `#` o número que o Android dá à conversa, `~` uma conversa de que não se sabe o
    /// endereço, e `?` a pessoa de uma mensagem que não se sabe em que conversa estava. `None` se não se
    /// sabe nada disto. `lost` diz se o registo já não está na base.
    #[must_use]
    pub fn conversation(&self, thread: &Thread, lost: bool) -> Option<String> {
        let number = self.number.as_deref();
        let person = number.filter(|_| lost || !self.number_recovered);
        let person = person.map(whole_number);
        match thread {
            Thread::Person => person.map(|person| format!("={person}")),
            Thread::Numbered(id) => Some(format!("#{id}")),
            // Uma mensagem de um grupo não passa por ser privada só porque não se sabe o grupo.
            Thread::Chat(chat) => (chat.trusted(lost))
                .map(|address| format!("={}", whole_number(address)))
                .or_else(|| chat.id.as_ref().map(|id| format!("~{id}")))
                .or_else(|| person.map(|person| format!("?{person}"))),
        }
    }
}

impl Thread {
    /// O nome da conversa, se se pode confiar nele.
    #[must_use]
    pub fn name(self, lost: bool) -> Option<String> {
        match self {
            Self::Chat(chat) if chat.trusted(lost).is_some() => chat.name,
            _ => None,
        }
    }
}

/// O mesmo número, escrito de uma só maneira: o Android guarda-o como veio da rede ou como foi marcado.
///
/// Só junta o que é de certeza igual: num telefone de Moçambique, `84 123 4567` é `+258841234567`. O
/// resto fica como está, porque dividir uma conversa vê-se, e juntar duas pessoas não.
fn whole_number(number: &str) -> String {
    let written = |c: char| c.is_ascii_digit() || " -().+".contains(c);
    if !number.chars().all(written) || number.rfind('+').is_some_and(|place| place > 0) {
        return number.to_owned();
    }
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let mobile =
        |digits: &str| digits.len() == 9 && matches!(digits.as_bytes(), [b'8', b'2'..=b'7', ..]);
    if number.starts_with('+') {
        return format!("+{digits}");
    }
    if mobile(&digits) {
        return format!("+258{digits}");
    }
    let local = digits.strip_prefix("00").unwrap_or(&digits);
    if local.strip_prefix("258").is_some_and(mobile) {
        return format!("+{local}");
    }
    number.to_owned()
}

/// O que é igual em dois endereços da mesma pessoa: o número de um contacto e o de uma mensagem, mesmo que uma
/// seja do WhatsApp. Também só junta o que é de certeza igual.
#[must_use]
pub fn person_key(address: &str) -> String {
    match address.split_once('@') {
        Some((digits, "s.whatsapp.net"))
            if !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit()) =>
        {
            format!("+{digits}")
        }
        // Um email, ou um grupo.
        Some(_) => address.to_lowercase(),
        None => {
            // Espaços e marcas de direção que não se veem, e que vêm de números copiados ou escritos pelo iPhone.
            let seen = |c: &char| {
                !c.is_whitespace()
                    && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
            };
            // Um número negativo é um código do telefone, e não um número.
            if address.starts_with('-') {
                return address.to_owned();
            }
            let clean: String = address.chars().filter(seen).collect();
            let whole = whole_number(&clean);
            let digits: String = whole.chars().filter(|c| !"-().".contains(*c)).collect();
            if digits.bytes().all(|digit| digit.is_ascii_digit()) && !digits.is_empty() {
                digits
            } else if whole.starts_with('+') {
                whole
            } else {
                address.to_owned()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    AndroidSms,
    AndroidMms,
    /// As partes das que já não se encontram.
    AndroidMmsParts,
    AndroidCalls,
    AppleMessages,
    AppleCalls,
    WhatsApp(whatsapp::Format),
    Contacts(contacts::Format),
}

impl Plan {
    /// A aplicação de que é esta base: `ANDROID` ou `IPHONE` se é do próprio telefone, ou `WHATSAPP`. `None` se
    /// não tem nada que se saiba ler.
    #[must_use]
    pub fn application(&self) -> Option<&'static str> {
        self.sources.first().map(|source| match source.format {
            Format::AndroidSms
            | Format::AndroidMms
            | Format::AndroidMmsParts
            | Format::AndroidCalls
            | Format::Contacts(
                contacts::Format::Android
                | contacts::Format::AndroidPerson
                | contacts::Format::AndroidAnswer,
            ) => "ANDROID",
            Format::AppleMessages
            | Format::AppleCalls
            | Format::Contacts(contacts::Format::Apple | contacts::Format::ApplePerson) => "IPHONE",
            Format::WhatsApp(_)
            | Format::Contacts(contacts::Format::WhatsApp | contacts::Format::AppleWhatsApp) => {
                "WHATSAPP"
            }
        })
    }
}

impl From<contacts::Format> for Format {
    fn from(format: contacts::Format) -> Self {
        Self::Contacts(format)
    }
}

impl From<whatsapp::Format> for Format {
    fn from(format: whatsapp::Format) -> Self {
        Self::WhatsApp(format)
    }
}

impl Format {
    const fn kind(self) -> Kind {
        match self {
            Self::AndroidSms | Self::AndroidMms | Self::AndroidMmsParts | Self::AppleMessages => {
                Kind::Message
            }
            Self::AndroidCalls | Self::AppleCalls => Kind::Call,
            Self::WhatsApp(format) => format.kind(),
            Self::Contacts(_) => Kind::Contact,
        }
    }

    /// As colunas sem as quais não se conhece esta versão, e as que só algumas versões têm.
    const fn columns(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Self::AndroidSms => (&["address", "date", "type", "body"], &["thread_id"]),
            Self::AndroidMms => mms::COLUMNS,
            Self::AndroidMmsParts => mms::PARTS,
            Self::AndroidCalls => (&["number", "date", "duration", "type"], &["name"]),
            Self::AppleMessages => (
                &["text", "handle_id", "date", "is_from_me"],
                &["service", "attributedBody", "item_type", "is_sent", "error"],
            ),
            Self::AppleCalls => (
                &["ZDATE", "ZDURATION", "ZADDRESS", "ZORIGINATED"],
                &["ZANSWERED", "ZSERVICE_PROVIDER"],
            ),
            Self::WhatsApp(format) => format.columns(),
            Self::Contacts(format) => format.columns(),
        }
    }
}

/// Onde estão as colunas de uma tabela, pela ordem de [`Format::columns`].
pub(crate) type Columns = Vec<Option<usize>>;

/// Uma tabela com mensagens ou chamadas.
#[derive(Debug)]
pub struct Source {
    /// Posição na lista de tabelas.
    pub table: usize,
    pub kind: Kind,
    /// Há outra tabela para o mesmo, mais nova, e uma base a meio da passagem pode ter as duas.
    pub old: bool,
    pub(crate) format: Format,
    pub(crate) columns: Columns,
}

/// Para que serve uma tabela que só ajuda a ler as mensagens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Help {
    /// Os endereços: `ROWID` e `id`.
    Handles,
    /// As conversas: `ROWID`, `chat_identifier` e `display_name`.
    Chats,
    /// A conversa de cada mensagem.
    ChatOf,
    /// O mesmo, para as que a pessoa apagou há pouco e o iPhone ainda guarda.
    RecentlyDeleted,
    /// As pessoas de cada MMS.
    MmsPeople,
    /// O texto e os ficheiros de cada MMS.
    MmsParts,
    WhatsApp(whatsapp::Help),
    Contacts(contacts::Help),
}

impl From<contacts::Help> for Help {
    fn from(help: contacts::Help) -> Self {
        Self::Contacts(help)
    }
}

impl From<whatsapp::Help> for Help {
    fn from(help: whatsapp::Help) -> Self {
        Self::WhatsApp(help)
    }
}

#[derive(Debug)]
pub struct Helper {
    pub table: usize,
    pub(crate) help: Help,
    pub(crate) columns: Columns,
}

/// O que há numa base que se saiba ler.
#[derive(Debug, Default)]
pub struct Plan {
    pub sources: Vec<Source>,
    /// Leem-se antes das outras.
    pub helpers: Vec<Helper>,
    /// Tabelas com nome de mensagens ou de chamadas, mas de uma versão que não se conhece.
    pub unknown: Vec<usize>,
    /// Uma tabela auxiliar não se percebe: há números que vão faltar.
    pub helper_missing: bool,
    /// O mesmo, com a tabela dos ficheiros das mensagens.
    pub media_missing: bool,
}

/// O que se pode ler destas tabelas, incluindo as formas que tinham antes do WAL.
#[must_use]
pub fn plan(tables: &[Table<'_>]) -> Plan {
    let mut plan = whatsapp::plan(tables).unwrap_or_else(|| phone_plan(tables));
    contacts::add_to(&mut plan, tables);
    plan
}

fn phone_plan(tables: &[Table<'_>]) -> Plan {
    let has = |name: &str| tables.iter().any(|table| same(table.name, name));
    // `message` é um nome comum: só com `handle` é a base do iPhone.
    let apple = has("handle");
    // Também estes são nomes comuns.
    let mms = has("sms") && has("pdu");
    let mut plan = Plan {
        helper_missing: mms && !has("addr"),
        media_missing: mms && !has("part"),
        ..Plan::default()
    };
    let mut parts = Vec::new();
    for (index, table) in tables.iter().enumerate() {
        let format = match table.name {
            // O que o telefone responde tem as mesmas colunas da base dele.
            name if same(name, "sms") || name == "content://sms" => Format::AndroidSms,
            name if same(name, "calls") || name == "content://call_log/calls" => {
                Format::AndroidCalls
            }
            name if same(name, "message") && apple => Format::AppleMessages,
            name if same(name, "ZCALLRECORD") => Format::AppleCalls,
            // Versões antigas do iPhone, que se reconhecem mas não se sabem ler.
            name if same(name, "message") && maybe(table, &["address", "text", "flags"])
                || same(name, "call") && maybe(table, &["address", "duration", "flags"]) =>
            {
                plan.unknown.push(index);
                continue;
            }
            // Destas respostas só saem as linhas: ainda não se juntam em mensagens.
            "content://mms" | "content://mms/part" => {
                plan.unknown.push(index);
                continue;
            }
            name if same(name, "pdu") && mms => Format::AndroidMms,
            name if mms && (same(name, "addr") || same(name, "part")) => {
                let (help, (wanted, optional)) = if same(name, "addr") {
                    (Help::MmsPeople, mms::PEOPLE)
                } else {
                    (Help::MmsParts, mms::PARTS)
                };
                match find(table, wanted, optional) {
                    Some(columns) => {
                        if help == Help::MmsParts {
                            parts.push(Source {
                                table: index,
                                kind: Kind::Message,
                                old: false,
                                format: Format::AndroidMmsParts,
                                columns: columns.clone(),
                            });
                        }
                        plan.helpers.push(Helper {
                            table: index,
                            help,
                            columns,
                        });
                    }
                    None => plan.unknown.push(index),
                }
                continue;
            }
            name => {
                let (help, wanted): (_, &[&str]) = match name {
                    name if same(name, "handle") => (Help::Handles, &["id"]),
                    name if same(name, "chat") => (Help::Chats, &["chat_identifier"]),
                    name if same(name, "chat_message_join") => {
                        (Help::ChatOf, &["message_id", "chat_id"])
                    }
                    name if same(name, "chat_recoverable_message_join") => {
                        (Help::RecentlyDeleted, &["message_id", "chat_id"])
                    }
                    _ => continue,
                };
                let optional: &[_] = match help {
                    Help::Chats => &["display_name"],
                    _ => &[],
                };
                match find(table, wanted, optional) {
                    Some(columns) if apple => plan.helpers.push(Helper {
                        table: index,
                        help,
                        columns,
                    }),
                    Some(_) => {}
                    None => plan.helper_missing |= apple,
                }
                continue;
            }
        };
        let (wanted, optional) = format.columns();
        match find(table, wanted, optional) {
            Some(columns) => plan.sources.push(Source {
                table: index,
                kind: format.kind(),
                old: false,
                format,
                columns,
            }),
            None => plan.unknown.push(index),
        }
    }
    // Depois das mensagens: só então se sabe quais ficaram sozinhas.
    plan.sources.extend(parts);
    plan
}

/// O SQLite não distingue maiúsculas nos nomes.
pub(crate) fn same(name: &str, known: &str) -> bool {
    name.eq_ignore_ascii_case(known)
}

/// Se tem estas colunas, ou se não se sabe quais tem.
fn maybe(table: &Table<'_>, wanted: &[&str]) -> bool {
    table.columns.is_none() || find(table, wanted, &[]).is_some()
}

pub(crate) fn find(table: &Table<'_>, wanted: &[&str], optional: &[&str]) -> Option<Columns> {
    let columns = table.columns?;
    let place = |name: &&str| columns.iter().position(|column| same(column, name));
    let found: Columns = wanted.iter().map(place).collect();
    if found.contains(&None) {
        return None;
    }
    Some(
        found
            .into_iter()
            .chain(optional.iter().map(place))
            .collect(),
    )
}

/// Bytes que as tabelas auxiliares podem ocupar, para uma máquina básica.
const MAX_LOOKUP: usize = 100 << 20;
/// À parte, para que os ficheiros nunca tirem o lugar às pessoas: chega para uns 450 mil.
const MAX_MEDIA: usize = 200 << 20;

/// Um endereço, e se veio de uma linha apagada.
pub type Address = (String, bool);

/// O que as tabelas auxiliares dizem.
#[derive(Debug, Default)]
pub struct Lookup {
    handles: HashMap<i64, Address>,
    chats: HashMap<i64, Address>,
    /// O nome das conversas que têm um.
    chat_names: HashMap<i64, String>,
    /// A conversa, e se a ligação veio de uma linha apagada.
    chat_of: HashMap<i64, (i64, bool)>,
    recently_deleted: HashSet<i64>,
    whatsapp: Facts,
    mms: Mms,
    contacts: People,
    spent: usize,
    full: bool,
    media_spent: usize,
    media_full: bool,
    reading_lost: Cell<bool>,
}

impl Lookup {
    /// Se as linhas que [`read`] vai receber já não estão na base. As vivas têm de vir primeiro.
    pub fn reading(&self, lost: bool) {
        self.reading_lost.set(lost);
    }

    /// Junta uma linha de uma tabela auxiliar. As vivas têm de vir primeiro: uma apagada nunca as troca.
    pub fn add(&mut self, helper: &Helper, row: Option<i64>, values: &[Value<'_>], lost: bool) {
        let first = at(values, &helper.columns, 0);
        let size = match (helper.help, first) {
            (Help::WhatsApp(_) | Help::Contacts(_) | Help::MmsPeople | Help::MmsParts, _) => {
                Facts::size(values, &helper.columns)
            }
            (_, Value::Text(text) | Value::Blob(text)) => text.len(),
            _ => 0,
        };
        let name = match helper.help {
            Help::Chats => at(values, &helper.columns, 1),
            _ => Value::Null,
        };
        let size = match name {
            Value::Text(text) | Value::Blob(text) => size.saturating_add(text.len()),
            _ => size,
        };
        let (spent, full, most) = match helper.help {
            Help::MmsParts => (&mut self.media_spent, &mut self.media_full, MAX_MEDIA),
            Help::WhatsApp(help) if help.is_media() => {
                (&mut self.media_spent, &mut self.media_full, MAX_MEDIA)
            }
            _ => (&mut self.spent, &mut self.full, MAX_LOOKUP),
        };
        let total = spent.saturating_add(size).saturating_add(64);
        if total > most {
            *full = true;
            return;
        }
        *spent = total;
        match helper.help {
            Help::WhatsApp(help) => {
                self.whatsapp.add(help, &helper.columns, row, values, lost);
            }
            Help::Contacts(help) => {
                (self.contacts).add(help, &helper.columns, row, values, lost);
            }
            Help::MmsPeople => self.mms.add_person(&helper.columns, values, lost),
            Help::MmsParts => self.mms.add_part(&helper.columns, row, values, lost),
            Help::Handles | Help::Chats => {
                let map = match helper.help {
                    Help::Handles => &mut self.handles,
                    _ => &mut self.chats,
                };
                if let (Some(row), Some(address)) = (row, string(first))
                    && let Entry::Vacant(place) = map.entry(row)
                {
                    place.insert((address, lost));
                    // Do mesmo sítio que o endereço: um nome apagado não entra numa conversa que está na base.
                    if helper.help == Help::Chats
                        && let Some(name) = string(name)
                    {
                        self.chat_names.insert(row, name);
                    }
                }
            }
            Help::ChatOf | Help::RecentlyDeleted => {
                let (Some(message), Some(chat)) =
                    (integer(first), integer(at(values, &helper.columns, 1)))
                else {
                    return;
                };
                self.chat_of.entry(message).or_insert((chat, lost));
                if helper.help == Help::RecentlyDeleted && !lost {
                    self.recently_deleted.insert(message);
                }
            }
        }
    }

    /// Ficaram números por saber.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.full || self.mms.people_cut() || self.contacts.unknown() > 0
    }

    /// Ficaram por saber os ficheiros de algumas mensagens.
    #[must_use]
    pub fn is_media_full(&self) -> bool {
        self.media_full || self.mms.parts_cut()
    }

    /// Linhas apagadas iguais ao que uma mensagem já mostra, que [`read`] não deu.
    #[must_use]
    pub const fn copies(&self) -> u64 {
        self.mms.copies().saturating_add(self.contacts.copies())
    }

    /// Grupos, canais e listas que estavam entre os contactos do WhatsApp.
    #[must_use]
    pub const fn not_people(&self) -> u64 {
        self.contacts.not_people()
    }

    /// Chamadas que o iPhone juntou com outras: as pessoas são as de todas.
    #[must_use]
    pub fn shared_calls(&self) -> usize {
        self.whatsapp.shared_calls()
    }

    fn address(&self, handle: Option<i64>, message: Option<i64>) -> Option<Address> {
        if let Some(found) = handle.and_then(|handle| self.handles.get(&handle)) {
            return Some(found.clone());
        }
        self.chat(message).address
    }

    /// A conversa de uma mensagem do iPhone. Sem nada se não se sabe qual é.
    fn chat(&self, message: Option<i64>) -> Chat {
        let link = message.and_then(|message| self.chat_of.get(&message));
        let Some((chat, link_lost)) = link else {
            return Chat::default();
        };
        Chat {
            id: (!link_lost).then(|| format!("chat {chat}")),
            // Basta que um dos dois passos venha de uma linha apagada.
            address: (self.chats.get(chat))
                .map(|(address, lost)| (address.clone(), *lost || *link_lost)),
            name: self.chat_names.get(chat).cloned(),
        }
    }
}

/// A mensagem ou a chamada de uma linha. `None` se a linha não tem nada do que se procura, como um
/// resto de uma linha recuperada. `truncated` se à linha falta uma parte.
#[must_use]
pub fn read(
    source: &Source,
    row: Option<i64>,
    values: &[Value<'_>],
    truncated: bool,
    lookup: &Lookup,
) -> Option<Record> {
    let value = |position| at(values, &source.columns, position);
    // Um texto que ficou na parte que falta não é uma mensagem sem texto.
    let cut = |position| truncated && value(position) == Value::Absent;
    let record = match source.format {
        Format::WhatsApp(format) => whatsapp::read(
            format,
            &source.columns,
            row,
            values,
            truncated,
            &lookup.whatsapp,
        )?,
        Format::Contacts(format) => {
            let lost = lookup.reading_lost.get();
            (lookup.contacts).read(format, &source.columns, row, values, lost)?
        }
        Format::AndroidMmsParts => lookup.mms.read_part(
            &source.columns,
            row,
            values,
            truncated,
            lookup.reading_lost.get(),
        )?,
        Format::AndroidMms => lookup
            .mms
            .read(&source.columns, row, values, lookup.media_full)?,
        Format::AndroidSms => {
            let (direction, state) = match integer(value(2)) {
                Some(1) => (Some(Direction::Incoming), None),
                Some(2) => (Some(Direction::Outgoing), None),
                Some(3) => (Some(Direction::Outgoing), Some("DRAFT")),
                Some(4 | 6) => (Some(Direction::Outgoing), Some("WAITING")),
                Some(5) => (Some(Direction::Outgoing), Some("NOT_SENT")),
                _ => (None, None),
            };
            Record {
                direction,
                state,
                recently_deleted: false,
                number: string(value(0)),
                number_recovered: false,
                service: None,
                time_raw: raw(value(1)),
                time_ms: integer(value(1)).and_then(possible),
                duration: None,
                text: if cut(3) {
                    Text::Unreadable
                } else {
                    plain(value(3))
                },
                thread: match integer(value(4)) {
                    Some(id) if id > 0 => Thread::Numbered(id),
                    _ => Thread::Person,
                },
                ..Record::default()
            }
        }
        Format::AndroidCalls => {
            let (direction, state) = match integer(value(3)) {
                Some(1) => (Some(Direction::Incoming), None),
                Some(2) => (Some(Direction::Outgoing), None),
                Some(3) => (Some(Direction::Incoming), Some("MISSED")),
                Some(4) => (Some(Direction::Incoming), Some("VOICEMAIL")),
                Some(5) => (Some(Direction::Incoming), Some("REJECTED")),
                Some(6) => (Some(Direction::Incoming), Some("BLOCKED")),
                Some(7) => (Some(Direction::Incoming), Some("ANSWERED_ELSEWHERE")),
                _ => (None, None),
            };
            Record {
                direction,
                state,
                recently_deleted: false,
                // Versões antigas escreviam um número negativo em vez de um número escondido.
                number: string(value(0)).filter(|n| !matches!(n.as_str(), "-1" | "-2" | "-3")),
                number_recovered: false,
                service: None,
                time_raw: raw(value(1)),
                time_ms: integer(value(1)).and_then(possible),
                duration: integer(value(2)).filter(|seconds| *seconds >= 0),
                text: Text::None,
                name: string(value(4)),
                ..Record::default()
            }
        }
        Format::AppleMessages => {
            let address = lookup.address(integer(value(1)), row);
            let direction = from_me(value(3));
            let sent = direction == Some(Direction::Outgoing);
            let state = match integer(value(6)) {
                // Alguém entrou ou saiu do grupo, ou o nome dele mudou.
                Some(1..=3) => Some("GROUP_EVENT"),
                // Por exemplo, começar a partilhar a localização.
                Some(kind) if kind != 0 => Some("OTHER_EVENT"),
                _ if sent && integer(value(8)).is_some_and(|error| error != 0) => Some("NOT_SENT"),
                _ if sent && integer(value(7)) == Some(0) => Some("NOT_MARKED_SENT"),
                _ => None,
            };
            let (number, number_recovered) =
                address.map_or((None, false), |(address, lost)| (Some(address), lost));
            Record {
                direction,
                state,
                recently_deleted: row.is_some_and(|row| lookup.recently_deleted.contains(&row)),
                number,
                number_recovered,
                service: string(value(4)),
                time_raw: raw(value(2)),
                time_ms: integer(value(2)).and_then(apple_message_time),
                duration: None,
                text: match (plain(value(0)), value(5)) {
                    (Text::None, Value::Blob(body)) if !body.is_empty() => attributed_text(body)
                        .map_or(Text::Unreadable, |text| {
                            if text.is_empty() {
                                Text::None
                            } else {
                                Text::Known(text)
                            }
                        }),
                    (Text::None, _) if cut(0) || cut(5) => Text::Unreadable,
                    (text, _) => text,
                },
                thread: Thread::Chat(lookup.chat(row)),
                ..Record::default()
            }
        }
        Format::AppleCalls => {
            let direction = from_me(value(3));
            // Numa chamada feita, o iPhone diz sempre que não foi atendida: não quer dizer nada.
            let missed = direction == Some(Direction::Incoming) && integer(value(4)) == Some(0);
            Record {
                direction,
                state: missed.then_some("NOT_ANSWERED"),
                recently_deleted: false,
                number: string(value(2)),
                number_recovered: false,
                service: string(value(5)),
                time_raw: raw(value(0)),
                time_ms: seconds(value(0)).and_then(apple_seconds),
                duration: seconds(value(1))
                    .filter(|seconds| (0.0..1e9).contains(seconds))
                    .map(|seconds| seconds as i64),
                text: Text::None,
                ..Record::default()
            }
        }
    };
    let empty = record.number.is_none()
        && record.media.is_none()
        && record.subject.is_none()
        && (source.kind != Kind::Member || record.chat.is_none())
        && (source.kind != Kind::Contact || record.name.is_none())
        && record.time_raw.is_none()
        && record.text == Text::None
        && record.duration.is_none();
    (!empty).then_some(record)
}

pub(crate) fn at<'a>(values: &[Value<'a>], columns: &Columns, position: usize) -> Value<'a> {
    let column = columns.get(position).copied().flatten();
    let value = column.and_then(|column| values.get(column));
    value.copied().unwrap_or(Value::Null)
}

pub(crate) fn integer(value: Value<'_>) -> Option<i64> {
    match value {
        Value::Int(number) => Some(number),
        // Um inteiro numa coluna sem tipo certo pode vir como texto.
        Value::Text(text) => std::str::from_utf8(text).ok()?.parse().ok(),
        _ => None,
    }
}

pub(crate) fn seconds(value: Value<'_>) -> Option<f64> {
    match value {
        Value::Int(number) => Some(number as f64),
        Value::Real(number) if number.is_finite() => Some(number),
        _ => None,
    }
}

/// Um texto com alguma coisa. O iPhone também guarda números em binário.
pub(crate) fn string(value: Value<'_>) -> Option<String> {
    match value {
        Value::Text(text) | Value::Blob(text) if !text.is_empty() => {
            Some(String::from_utf8_lossy(text).into_owned())
        }
        Value::Int(number) => Some(number.to_string()),
        _ => None,
    }
}

pub(crate) fn plain(value: Value<'_>) -> Text {
    string(value).map_or(Text::None, Text::Known)
}

pub(crate) fn raw(value: Value<'_>) -> Option<String> {
    match value {
        // Zero é o que lá está quando não há data.
        Value::Int(0) => None,
        Value::Real(number) => Some(number.to_string()),
        value => string(value),
    }
}

pub(crate) fn from_me(value: Value<'_>) -> Option<Direction> {
    match integer(value) {
        Some(0) => Some(Direction::Incoming),
        Some(1) => Some(Direction::Outgoing),
        _ => None,
    }
}

/// Entre 1990 e 2100. Fora disso é lixo de uma linha recuperada, e o valor bruto continua a ver-se.
pub(crate) fn possible(ms: i64) -> Option<i64> {
    (631_152_000_000..4_102_444_800_000)
        .contains(&ms)
        .then_some(ms)
}

/// Se a base conta esta data em frações do segundo. Na dúvida, não.
#[must_use]
pub fn to_the_millisecond(raw: &str) -> bool {
    match raw.split_once('.') {
        Some((_, part)) => part.bytes().any(|digit| digit != b'0'),
        // Em segundos, 11 algarismos só depois do ano 2286; em milissegundos, menos do que isso é antes de 1973.
        None => raw.bytes().filter(u8::is_ascii_digit).count() > 11,
    }
}

/// 1 de janeiro de 2001, em milissegundos.
const APPLE_EPOCH: i64 = 978_307_200_000;

/// Segundos até ao iOS 10, e nanossegundos depois.
fn apple_message_time(value: i64) -> Option<i64> {
    let ms = if value.unsigned_abs() > 100_000_000_000 {
        value / 1_000_000
    } else {
        value.checked_mul(1000)?
    };
    possible(ms.checked_add(APPLE_EPOCH)?).filter(|_| value != 0)
}

pub(crate) fn apple_seconds(value: f64) -> Option<i64> {
    let ms = (value * 1000.0).round();
    if value == 0.0 || ms.abs() > 1e13 {
        return None;
    }
    possible(ms as i64 + APPLE_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(columns: &[&str]) -> Vec<String> {
        columns.iter().map(|name| (*name).to_owned()).collect()
    }

    fn single(name: &str, columns: &[&str]) -> Plan {
        let columns = names(columns);
        plan(&[Table {
            name,
            columns: Some(&columns),
        }])
    }

    #[test]
    fn the_precision_is_what_the_database_wrote() {
        for raw in ["1700000000123", "700000000.5", "700000000123456789"] {
            assert!(to_the_millisecond(raw), "{raw}");
        }
        for raw in ["1700000000", "700000000", "700000000.0"] {
            assert!(!to_the_millisecond(raw), "{raw}");
        }
    }

    #[test]
    fn the_tables_say_the_application() {
        let of = |name, columns: &[&str]| single(name, columns).application();
        assert_eq!(
            of("sms", &["address", "date", "type", "body"]),
            Some("ANDROID")
        );
        let call = ["ZDATE", "ZDURATION", "ZADDRESS", "ZORIGINATED"];
        assert_eq!(of("ZCALLRECORD", &call), Some("IPHONE"));
        assert_eq!(of("sms", &["outra"]), None);
        assert_eq!(of("urls", &["url"]), None);
    }

    #[test]
    fn android_messages_say_who_when_and_what() {
        // Por outra ordem, e com uma coluna que não interessa.
        let plan = single("sms", &["_id", "body", "type", "date", "read", "address"]);
        let read = |kind, date| {
            let values = [
                Value::Null,
                Value::Text("Olá".as_bytes()),
                Value::Int(kind),
                Value::Int(date),
                Value::Int(1),
                Value::Text(b"+258841234567"),
            ];
            read(
                &plan.sources[0],
                Some(4),
                &values,
                false,
                &Lookup::default(),
            )
            .unwrap()
        };
        let record = read(1, 1_700_000_000_123);
        assert_eq!(record.direction, Some(Direction::Incoming));
        assert_eq!(record.number.as_deref(), Some("+258841234567"));
        assert_eq!(record.time_ms, Some(1_700_000_000_123));
        assert_eq!(record.text, Text::Known("Olá".to_owned()));
        for (kind, direction, state) in [
            (2, Some(Direction::Outgoing), None),
            (3, Some(Direction::Outgoing), Some("DRAFT")),
            (5, Some(Direction::Outgoing), Some("NOT_SENT")),
            (99, None, None),
        ] {
            let record = read(kind, 1);
            assert_eq!((record.direction, record.state), (direction, state));
            // Uma data impossível não se mostra como data, mas o que lá está vê-se.
            assert_eq!(record.time_ms, None);
            assert_eq!(record.time_raw.as_deref(), Some("1"));
        }
    }

    /// Um número escrito de duas maneiras é uma conversa; dois números diferentes nunca o são.
    #[test]
    fn a_contact_and_a_message_have_the_same_key_only_if_it_is_surely_the_same() {
        for same in [
            "+258841234567",
            "84 123 4567",
            "+258\u{a0}84\u{a0}123\u{a0}4567",
            "\u{202a}+258 84 123 4567\u{202c}",
            "258841234567@s.whatsapp.net",
        ] {
            assert_eq!(person_key(same), "+258841234567", "{same}");
        }
        assert_eq!(person_key("21 300-100"), person_key("21300100"));
        for other in ["841234567@lid", "841234567@g.us", "1234567", "M-Pesa"] {
            assert_ne!(person_key(other), "+258841234567");
        }
        assert_eq!(person_key("M-Pesa"), "M-Pesa");
        assert_ne!(person_key("-1"), person_key("1"));
        assert_eq!(person_key("Ana@X.mz"), "ana@x.mz");
    }

    #[test]
    fn a_conversation_joins_only_what_is_surely_the_same() {
        for same in [
            "841234567",
            "84 123 4567",
            "+258 84-123-4567",
            "258841234567",
            "00258841234567",
        ] {
            assert_eq!(whole_number(same), "+258841234567", "{same}");
        }
        for other in [
            "811234567",
            "0841234567",
            "1234567",
            "M-Pesa",
            "ana@exemplo.mz",
            "84+1234567",
            "",
            "*123#",
        ] {
            assert_eq!(whole_number(other), other);
        }
        assert_eq!(whole_number("+27 84 123 4567"), "+27841234567");

        let plan = single("sms", &["address", "date", "type", "body", "thread_id"]);
        let key = |thread| {
            let values = [
                Value::Text(b"841234567"),
                Value::Int(1),
                Value::Int(1),
                Value::Null,
                thread,
            ];
            let record = read(&plan.sources[0], None, &values, false, &Lookup::default()).unwrap();
            record.conversation(&record.thread, false).unwrap()
        };
        assert_eq!(key(Value::Int(7)), "#7");
        assert_eq!(key(Value::Int(0)), "=+258841234567");
        assert_eq!(key(Value::Null), "=+258841234567");
    }

    #[test]
    fn an_iphone_message_goes_to_its_chat_unless_only_a_deleted_row_says_so() {
        let (plan, lookup) = apple();
        // Sem saber a conversa, uma mensagem de alguém não passa por privada: pode ser de um grupo.
        for (row, handle, lost, conversation) in [
            (50, 1, false, Some("=chat123")),
            (52, 1, false, Some("?+258840000001")),
            (52, 1, true, Some("=chat123")),
            (1, 1, false, Some("?+258840000001")),
            // Enviada: o número veio pelo mesmo caminho apagado, e também não chega.
            (52, 0, false, None),
            (52, 0, true, Some("=chat123")),
        ] {
            let values = message(Value::Text(b"Ola"), handle, 0, Value::Null);
            let record = read(&plan.sources[0], Some(row), &values, false, &lookup).unwrap();
            let found = record.conversation(&record.thread, lost);
            assert_eq!(found.as_deref(), conversation, "{row} {handle} {lost}");
        }
    }

    #[test]
    fn android_calls_say_how_they_ended() {
        let plan = single("calls", &["_id", "number", "date", "duration", "type"]);
        let read = |number: &'static str, kind| {
            let values = [
                Value::Null,
                Value::Text(number.as_bytes()),
                Value::Int(1_700_000_000_000),
                Value::Int(61),
                Value::Int(kind),
            ];
            read(&plan.sources[0], None, &values, false, &Lookup::default()).unwrap()
        };
        let record = read("841234567", 3);
        assert_eq!(record.state, Some("MISSED"));
        assert_eq!(record.duration, Some(61));
        assert_eq!(record.number.as_deref(), Some("841234567"));
        assert_eq!(read("-2", 1).number, None);
    }

    /// As tabelas do iPhone, e o que elas dizem.
    fn apple() -> (Plan, Lookup) {
        let message = names(&[
            "ROWID",
            "text",
            "handle_id",
            "service",
            "date",
            "is_from_me",
            "attributedBody",
            "item_type",
            "is_sent",
            "error",
        ]);
        let id = names(&["ROWID", "id"]);
        let chat = names(&["ROWID", "chat_identifier"]);
        let join = names(&["chat_id", "message_id"]);
        let table = |name, columns| Table {
            name,
            columns: Some(columns),
        };
        let plan = plan(&[
            table("message", &message),
            table("handle", &id),
            table("chat", &chat),
            table("chat_message_join", &join),
            table("chat_recoverable_message_join", &join),
        ]);
        let mut lookup = Lookup::default();
        let text = |text: &'static str| [Value::Null, Value::Text(text.as_bytes())];
        lookup.add(&plan.helpers[0], Some(1), &text("+258840000001"), false);
        // Uma apagada não troca a que lá está, e fica marcada.
        lookup.add(&plan.helpers[0], Some(1), &text("outra pessoa"), true);
        lookup.add(&plan.helpers[0], Some(2), &text("+258840000002"), true);
        lookup.add(&plan.helpers[1], Some(9), &text("chat123"), false);
        lookup.add(
            &plan.helpers[2],
            None,
            &[Value::Int(9), Value::Int(50)],
            false,
        );
        lookup.add(
            &plan.helpers[3],
            None,
            &[Value::Int(9), Value::Int(51)],
            false,
        );
        lookup.add(
            &plan.helpers[2],
            None,
            &[Value::Int(9), Value::Int(52)],
            true,
        );
        (plan, lookup)
    }

    fn message<'a>(text: Value<'a>, handle: i64, date: i64, body: Value<'a>) -> [Value<'a>; 10] {
        let service = Value::Text(b"iMessage");
        let mine = Value::Int(i64::from(handle == 0));
        let date = Value::Int(date);
        [
            Value::Null,
            text,
            Value::Int(handle),
            service,
            date,
            mine,
            body,
            Value::Int(0),
            Value::Int(1),
            Value::Int(0),
        ]
    }

    #[test]
    fn iphone_messages_find_the_number_the_date_and_the_text() {
        let (plan, lookup) = apple();
        let read = |row, values: [Value<'_>; 10]| {
            read(&plan.sources[0], Some(row), &values, false, &lookup).unwrap()
        };
        let hello = Value::Text(b"Ola");
        let record = read(1, message(hello, 1, 721_692_800_000_000_000, Value::Null));
        assert_eq!(record.number.as_deref(), Some("+258840000001"));
        assert!(!record.number_recovered);
        assert_eq!(record.time_ms, Some(1_700_000_000_000));
        assert_eq!(record.direction, Some(Direction::Incoming));
        assert_eq!(record.service.as_deref(), Some("iMessage"));
        // Em segundos, como nos antigos.
        let record = read(1, message(hello, 2, 721_692_800, Value::Null));
        assert_eq!(record.time_ms, Some(1_700_000_000_000));
        assert!(record.number_recovered);
        // Enviada: o número é o da conversa.
        let record = read(50, message(hello, 0, 0, Value::Null));
        assert_eq!(record.number.as_deref(), Some("chat123"));
        assert_eq!((record.time_ms, record.time_raw), (None, None));
        assert_eq!(record.direction, Some(Direction::Outgoing));
        let record = read(51, message(hello, 0, 0, Value::Null));
        assert!(record.recently_deleted);
        // A ligação à conversa também pode vir de uma linha apagada.
        let record = read(52, message(hello, 0, 0, Value::Null));
        assert_eq!(record.number.as_deref(), Some("chat123"));
        assert!(record.number_recovered && !record.recently_deleted);
        for (item, sent, error, state) in [
            (0, 1, 0, None),
            (0, 0, 0, Some("NOT_MARKED_SENT")),
            (0, 0, 22, Some("NOT_SENT")),
            (2, 0, 0, Some("GROUP_EVENT")),
            (4, 0, 0, Some("OTHER_EVENT")),
        ] {
            let mut values = message(hello, 0, 0, Value::Null);
            for (place, value) in values[7..].iter_mut().zip([item, sent, error]) {
                *place = Value::Int(value);
            }
            assert_eq!(read(1, values).state, state);
        }

        // O texto pode estar só no outro campo. Um que não se lê não passa por vazio.
        let body = b"\x04\x0bstreamtyped\x08NSString\x01\x94\x84\x01+\x02ok\x86";
        let record = read(1, message(Value::Null, 1, 1, Value::Blob(body)));
        assert_eq!(record.text, Text::Known("ok".to_owned()));
        let record = read(1, message(Value::Null, 1, 1, Value::Blob(b"bplist")));
        assert_eq!(record.text, Text::Unreadable);
    }

    #[test]
    fn iphone_calls_only_say_unanswered_of_the_ones_received() {
        let columns = [
            "Z_PK",
            "ZANSWERED",
            "ZORIGINATED",
            "ZDATE",
            "ZDURATION",
            "ZADDRESS",
            "ZSERVICE_PROVIDER",
        ];
        let plan = single("ZCALLRECORD", &columns);
        let read = |originated| {
            let values = [
                Value::Null,
                Value::Int(0),
                Value::Int(originated),
                Value::Real(721_692_800.5),
                Value::Real(61.9),
                Value::Blob(b"+258840000001"),
                Value::Text(b"com.apple.Telephony"),
            ];
            read(&plan.sources[0], None, &values, false, &Lookup::default()).unwrap()
        };
        let record = read(0);
        assert_eq!(record.state, Some("NOT_ANSWERED"));
        assert_eq!(record.time_ms, Some(1_700_000_000_500));
        assert_eq!(record.duration, Some(61));
        assert_eq!(record.number.as_deref(), Some("+258840000001"));
        assert_eq!(read(1).state, None);
    }

    /// ART-001: uma versão que não se conhece diz-se, e nunca parece uma lista vazia.
    #[test]
    fn an_unknown_version_is_named_and_other_applications_are_left_alone() {
        let short = names(&["_id", "body"]);
        let table = |name, columns| Table { name, columns };
        let found = plan(&[
            table("sms", Some(&short)),
            table("calls", None),
            table("pdu", Some(&short)),
            // Sem `handle`, é a `message` de outra aplicação.
            table("message", Some(&short)),
        ]);
        assert!(found.sources.is_empty());
        assert_eq!(found.unknown, [0, 1, 2]);
        let found = plan(&[table("message", Some(&short)), table("handle", None)]);
        assert_eq!(found.unknown, [0]);
        // Sem os contactos, faltam números, e isso diz-se.
        assert!(found.helper_missing);
        // As do iPhone antes do iOS 6 e do iOS 8.
        let message = names(&["ROWID", "address", "date", "text", "flags"]);
        let call = names(&["ROWID", "address", "date", "duration", "flags"]);
        let found = plan(&[table("message", Some(&message)), table("call", Some(&call))]);
        assert_eq!(found.unknown, [0, 1]);
    }

    #[test]
    fn a_text_in_the_missing_part_is_not_an_empty_one() {
        let sms = single("sms", &["address", "date", "type", "body"]);
        let number = Value::Text(b"84");
        let text = |body, truncated| {
            let values = [number, Value::Int(1), Value::Int(1), body];
            let lookup = Lookup::default();
            read(&sms.sources[0], None, &values, truncated, &lookup)
                .unwrap()
                .text
        };
        assert_eq!(text(Value::Absent, true), Text::Unreadable);
        assert_eq!(text(Value::Null, true), Text::None);
        assert_eq!(text(Value::Absent, false), Text::None);
        let (apple, lookup) = apple();
        let values = message(Value::Null, 1, 1, Value::Absent);
        let record = read(&apple.sources[0], None, &values, true, &lookup).unwrap();
        assert_eq!(record.text, Text::Unreadable);
    }

    #[test]
    fn hostile_values_give_nothing_false() {
        let (apple, lookup) = apple();
        let calls = single(
            "ZCALLRECORD",
            &["ZDATE", "ZDURATION", "ZADDRESS", "ZORIGINATED"],
        );
        let sms = single("sms", &["address", "date", "type", "body"]);
        let odd = [
            Value::Null,
            Value::Int(i64::MIN),
            Value::Int(i64::MAX),
            Value::Real(f64::NAN),
            Value::Real(f64::INFINITY),
            Value::Real(-1e300),
            Value::Text(b"\xff"),
            Value::Blob(b""),
        ];
        for value in odd {
            let values = [value; 10];
            for source in [&apple.sources[0], &calls.sources[0], &sms.sources[0]] {
                let record = read(source, Some(1), &values, true, &lookup);
                assert!(record.is_none_or(|record| record.time_ms.is_none()));
                // Faltam colunas à linha.
                let _ = read(source, None, &values[..1], true, &lookup);
            }
        }
        assert_eq!(read(&sms.sources[0], None, &[], false, &lookup), None);
    }
}
