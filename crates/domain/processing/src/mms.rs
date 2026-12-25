//! As MMS do Android: uma linha em `pdu`, as pessoas em `addr`, e o texto e os ficheiros em `part`.
//!
//! Visto no AOSP, em `MmsSmsDatabaseHelper`, `PduPersister`, `PduHeaders` e `DownloadRequest`.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

use crate::records::{
    Columns, Direction, Media, Record, Text, Thread, Value, at, integer, possible, raw, string,
};

pub(crate) const COLUMNS: (&[&str], &[&str]) = (
    &["date", "msg_box"],
    &["thread_id", "sub", "sub_cs", "m_type"],
);
pub(crate) const PEOPLE: (&[&str], &[&str]) = (&["msg_id", "address", "type"], &[]);
pub(crate) const PARTS: (&[&str], &[&str]) =
    (&["mid", "ct", "_data", "text"], &["fn", "name", "cl"]);

/// Uma MMS tem poucas partes e poucas pessoas; uma base feita para isto teria milhões.
const MOST: usize = 200;

/// O que as outras tabelas dizem de uma mensagem. `lost` se veio de linhas apagadas, que nunca se juntam
/// às que estão na base.
#[derive(Debug)]
struct Kept<T> {
    all: Vec<T>,
    lost: bool,
    /// Havia mais.
    cut: bool,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            lost: false,
            cut: false,
        }
    }
}

impl<T: PartialEq> Kept<T> {
    fn add(&mut self, one: T, lost: bool) {
        if self.all.is_empty() {
            self.lost = lost;
        }
        // A mesma linha volta muitas vezes do espaço livre.
        if self.lost != lost || lost && self.all.contains(&one) {
            return;
        }
        if self.all.len() < MOST {
            self.all.push(one);
        } else {
            self.cut = true;
        }
    }
}

#[derive(Debug, PartialEq)]
enum Part {
    Text(Text),
    File(Media),
}

#[derive(Debug, Default)]
pub(crate) struct Mms {
    /// O papel de cada pessoa, e o endereço dela.
    people: HashMap<i64, Kept<(i64, String)>>,
    parts: HashMap<i64, Kept<Part>>,
    /// A mensagem de cada linha de `part`. As vivas vêm primeiro, e uma apagada não as troca.
    message_of: HashMap<i64, i64>,
    /// As mensagens que já se leram.
    read: RefCell<HashSet<i64>>,
    /// Partes apagadas iguais às que uma mensagem já mostra.
    copies: Cell<u64>,
    /// A mensagem e o lugar das partes apagadas que já se viram na origem delas.
    seen: RefCell<HashSet<(i64, usize)>>,
    people_budget: Budget,
    parts_budget: Budget,
}

/// Bytes que se guardam, e bytes que já se deram a mensagens.
#[derive(Debug, Default)]
struct Budget {
    held: usize,
    given: Cell<usize>,
}

impl Budget {
    const fn hold(&mut self, size: usize) {
        self.held = self.held.saturating_add(size);
    }

    /// Se ainda se pode dar mais isto.
    fn give(&self, size: usize) -> bool {
        self.given.set(self.given.get().saturating_add(size));
        !self.is_over()
    }

    const fn is_over(&self) -> bool {
        self.given.get() > self.held.saturating_mul(4).saturating_add(MOST_GIVEN)
    }
}

const FROM: i64 = 0x89;

/// Bytes que se podem dar além de quatro vezes os que há: numa base feita para isto, milhares
/// de linhas dizem ser a mesma mensagem, e cada uma levava uma cópia de tudo.
const MOST_GIVEN: usize = 64 << 20;

impl Part {
    fn size(&self) -> usize {
        match self {
            Self::Text(Text::Known(text)) => text.len(),
            Self::Text(_) => 0,
            Self::File(file) => [&file.path, &file.name, &file.mime]
                .into_iter()
                .flatten()
                .fold(64, |size, text| size.saturating_add(text.len())),
        }
    }
}

/// O que uma linha de `part` tem: um texto, um ficheiro, ou os dois.
fn parts_of(columns: &Columns, values: &[Value<'_>], lost: bool) -> Vec<Part> {
    let value = |place| at(values, columns, place);
    let mime = string(value(1));
    let path = string(value(2));
    let kind = mime.as_deref().unwrap_or_default().to_ascii_lowercase();
    // Diz como as outras se arrumam no ecrã.
    if kind.starts_with("application/smil") {
        return Vec::new();
    }
    let mut found = Vec::new();
    let plain = kind.starts_with("text/plain");
    let written = plain || kind.starts_with("text/html");
    match value(3) {
        // O texto está na parte que falta da linha.
        Value::Absent if written => found.push(Part::Text(Text::Unreadable)),
        // O de uma parte em HTML também se escreve aqui, e o ficheiro dela fica vazio.
        text => found.extend(string(text).map(|text| Part::Text(Text::Known(text)))),
    }
    if path.is_some() || !plain {
        found.push(Part::File(Media {
            kind: match kind.split(['/', ';']).next().unwrap_or_default() {
                "image" => "IMAGE",
                "video" => "VIDEO",
                "audio" => "AUDIO",
                "" => "OTHER",
                _ => "DOCUMENT",
            },
            // A pasta antes desta muda com a versão do Android e com o utilizador do telefone.
            path: path.map(|path| match path.rfind("app_parts/") {
                Some(start) => path.get(start..).unwrap_or_default().to_owned(),
                None => path,
            }),
            // O terceiro nome escreve-se como o assunto.
            name: string(value(4))
                .or_else(|| string(value(5)))
                .or_else(|| Some(decoded(string(value(6))?, None))),
            caption: None,
            mime,
            size: None,
            sha256: None,
            recovered: lost,
        }));
    }
    found
}

impl Mms {
    pub(crate) fn add_person(&mut self, columns: &Columns, values: &[Value<'_>], lost: bool) {
        let value = |place| at(values, columns, place);
        let (Some(message), Some(address), Some(role)) =
            (integer(value(0)), string(value(1)), integer(value(2)))
        else {
            return;
        };
        // É o que o Android escreve em vez do número do próprio telefone.
        if address != "insert-address-token" {
            self.people_budget.hold(address.len());
            let known = self.people.entry(message).or_default();
            known.add((role, address), lost);
        }
    }

    pub(crate) fn add_part(
        &mut self,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
        lost: bool,
    ) {
        let Some(message) = integer(at(values, columns, 0)) else {
            return;
        };
        // Mesmo que não tenha nada para mostrar: sabe-se que a mensagem não tinha outro texto.
        let known = self.parts.entry(message).or_insert_with(|| Kept {
            lost,
            ..Kept::default()
        });
        if let Some(row) = row {
            self.message_of.entry(row).or_insert(message);
        }
        for part in parts_of(columns, values, lost) {
            self.parts_budget.hold(part.size());
            known.add(part, lost);
        }
    }

    /// Alguma mensagem tinha mais partes do que as que se guardam, ou já não se podiam dar mais.
    pub(crate) fn parts_cut(&self) -> bool {
        self.parts_budget.is_over() || self.parts.values().any(|kept| kept.cut)
    }

    /// O mesmo, com as pessoas.
    pub(crate) fn people_cut(&self) -> bool {
        self.people_budget.is_over() || self.people.values().any(|kept| kept.cut)
    }

    pub(crate) const fn copies(&self) -> u64 {
        self.copies.get()
    }

    /// Se uma mensagem já mostra o que esta linha apagada tem. Conta as que são cópias.
    fn is_shown(
        &self,
        message: Option<i64>,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
    ) -> bool {
        // O Android escreve cada parte com um número de mensagem provisório, e só depois põe o certo: a
        // versão antiga da linha fica no WAL com o outro.
        let now = row.and_then(|row| self.message_of.get(&row).copied());
        let read = self.read.borrow();
        let shown = [message, now].into_iter().flatten().find_map(|message| {
            let known = (self.parts.get(&message)).filter(|_| read.contains(&message))?;
            let found = parts_of(columns, values, known.lost);
            let all = found.iter().all(|part| known.all.contains(part));
            let place = known
                .all
                .iter()
                .position(|part| Some(part) == found.first())?;
            all.then_some((message, place, known.lost))
        });
        let Some((message, place, lost)) = shown else {
            return false;
        };
        // A primeira é a própria linha que deu a parte à mensagem.
        if !(lost && self.seen.borrow_mut().insert((message, place))) {
            self.copies.set(self.copies.get().saturating_add(1));
        }
        true
    }

    /// Uma linha de `part` que nenhuma mensagem mostra: a dela já não se encontra, ou tem agora outra coisa.
    pub(crate) fn read_part(
        &self,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
        truncated: bool,
        lost: bool,
    ) -> Option<Record> {
        let message = integer(at(values, columns, 0));
        if lost {
            if self.is_shown(message, columns, row, values) {
                return None;
            }
        } else if message.is_some_and(|message| self.read.borrow().contains(&message)) {
            // Se não coube na mensagem, ela e a análise dizem que falta.
            return None;
        }
        let mut record = Record {
            state: Some("PART_ONLY"),
            service: Some("MMS".to_owned()),
            thread: Thread::Chat(crate::records::Chat::default()),
            message: Some(message.unwrap_or(-1)),
            ..Record::default()
        };
        for part in parts_of(columns, values, false) {
            match part {
                Part::Text(Text::Unreadable) if !truncated => {}
                Part::Text(text) => record.text = text,
                Part::File(file) => record.media = Some(file),
            }
        }
        (record.text != Text::None || record.media.is_some()).then_some(record)
    }

    /// Uma linha de `pdu`. `None` se não é uma mensagem. `missing` se ficaram partes por guardar.
    pub(crate) fn read(
        &self,
        columns: &Columns,
        row: Option<i64>,
        values: &[Value<'_>],
        missing: bool,
    ) -> Option<Record> {
        let value = |place| at(values, columns, place);
        let kind = integer(value(5));
        // Os avisos de que uma mensagem chegou, ou de que alguém a leu.
        if matches!(kind, Some(0x86..=0x88)) {
            return None;
        }
        let (direction, state) = match integer(value(1)) {
            // Chegou o aviso de que há uma mensagem, e ela nunca se foi buscar.
            Some(1) if kind == Some(0x82) => (Some(Direction::Incoming), Some("NOT_DOWNLOADED")),
            Some(1) => (Some(Direction::Incoming), None),
            Some(2) => (Some(Direction::Outgoing), None),
            Some(3) => (Some(Direction::Outgoing), Some("DRAFT")),
            Some(4) => (Some(Direction::Outgoing), Some("WAITING")),
            Some(5) => (Some(Direction::Outgoing), Some("NOT_SENT")),
            _ => (None, None),
        };
        if let Some(row) = row {
            self.read.borrow_mut().insert(row);
        }
        let people = row.and_then(|row| self.people.get(&row));
        let size = people.map_or(0, |people| {
            people.all.iter().map(|(_, address)| address.len()).sum()
        });
        let people = people.filter(|_| self.people_budget.give(size));
        let outgoing = direction == Some(Direction::Outgoing);
        let of = |from: bool| -> Vec<&str> {
            let all = people.iter().flat_map(|people| &people.all);
            all.filter(|(role, _)| (*role == FROM) == from)
                .map(|(_, address)| address.as_str())
                .collect()
        };
        let (writers, receivers) = (of(true), of(false));
        // Com mais do que um destinatário, a mensagem não foi só para este telefone.
        let recipients = (!outgoing && receivers.len() > 1).then(|| receivers.join(", "));
        let wanted = if outgoing { receivers } else { writers };
        let number = (!wanted.is_empty()).then(|| wanted.join(", "));
        let parts = row.and_then(|row| self.parts.get(&row));
        let size = parts.map_or(0, |parts| parts.all.iter().map(Part::size).sum());
        let parts = parts.filter(|_| self.parts_budget.give(size));
        let (mut texts, mut files, mut unreadable) = (Vec::new(), Vec::new(), false);
        for part in parts.iter().flat_map(|parts| &parts.all) {
            match part {
                Part::Text(Text::Known(text)) => texts.push(text.as_str()),
                Part::Text(Text::Unreadable) => unreadable = true,
                Part::Text(Text::None) => {}
                Part::File(file) => files.push(file.clone()),
            }
        }
        let has_text = !texts.is_empty();
        let text = if unreadable {
            Text::Unreadable
        } else if texts.is_empty() {
            Text::None
        } else {
            Text::Known(texts.join("\n"))
        };
        let mut files = files.into_iter();
        Some(Record {
            direction,
            state,
            number_recovered: (number.is_some() || recipients.is_some())
                && people.is_some_and(|people| people.lost),
            number,
            service: Some("MMS".to_owned()),
            time_raw: raw(value(0)),
            // Em segundos, ao contrário das SMS.
            time_ms: integer(value(0))
                .and_then(|seconds| seconds.checked_mul(1000))
                .and_then(possible),
            subject: string(value(3)).map(|subject| decoded(subject, integer(value(4)))),
            text,
            recipients,
            text_note: match parts {
                // Também não se sabe se não tinha texto nenhum.
                None => Some("UNKNOWN"),
                Some(parts) if parts.lost && has_text => Some("RECOVERED"),
                // Do que só está em linhas apagadas, não se sabe se era tudo.
                Some(parts) if parts.lost || parts.cut || missing => Some("PARTIAL"),
                Some(_) => None,
            },
            media: files.next(),
            more: files.collect(),
            thread: match integer(value(2)) {
                Some(id) if id > 0 => Thread::Numbered(id),
                _ => Thread::Person,
            },
            ..Record::default()
        })
    }
}

/// O Android guarda cada byte do assunto como um carácter, seja qual for a codificação dele.
fn decoded(written: String, charset: Option<i64>) -> String {
    const UTF_16: [i64; 4] = [1000, 1013, 1014, 1015];
    let bytes: Option<Vec<u8>> = written
        .chars()
        .map(|letter| u8::try_from(u32::from(letter)).ok())
        .collect();
    let Some(bytes) = bytes else {
        return written;
    };
    let read = match charset {
        None | Some(106) => String::from_utf8(bytes).ok(),
        Some(charset) if UTF_16.contains(&charset) => {
            let (little, bytes) = match bytes.as_slice() {
                [0xff, 0xfe, rest @ ..] => (true, rest),
                [0xfe, 0xff, rest @ ..] => (false, rest),
                all => (charset == 1014, all),
            };
            let units = bytes.as_chunks::<2>().0.iter().map(|pair| {
                if little {
                    u16::from_le_bytes(*pair)
                } else {
                    u16::from_be_bytes(*pair)
                }
            });
            String::from_utf16(&units.collect::<Vec<_>>()).ok()
        }
        Some(_) => None,
    };
    read.unwrap_or(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::{Lookup, Plan, Table, plan, read};

    const AT: i64 = 1_700_000_000;

    fn t(text: &str) -> Value<'_> {
        Value::Text(text.as_bytes())
    }

    fn mmssms() -> Plan {
        let names = |all: &str| -> Vec<String> { all.split(' ').map(str::to_owned).collect() };
        let sms = names("address date type body");
        let pdu = names("date msg_box thread_id sub sub_cs m_type");
        let addr = names("msg_id address type");
        let part = names("mid ct _data text fn name cl");
        let table = |name, columns| Table {
            name,
            columns: Some(columns),
        };
        let found = plan(&[
            table("sms", &sms),
            table("pdu", &pdu),
            table("addr", &addr),
            table("part", &part),
        ]);
        assert!(found.unknown.is_empty() && !found.media_missing && !found.helper_missing);
        found
    }

    #[test]
    fn an_mms_has_its_people_its_text_and_all_its_files() {
        use Value::{Int, Null};
        let plan = mmssms();
        let mut lookup = Lookup::default();
        let mut row = 0;
        let mut add = |table: usize, values: &[Value<'_>], lost| {
            let helper = plan.helpers.iter().find(|helper| helper.table == table);
            row += 1;
            lookup.add(helper.unwrap(), Some(row), values, lost);
        };
        for (message, address, role) in [
            (1, "+258841111111", FROM),
            (1, "+258842222222", 0x97),
            // Um grupo: a mensagem não foi só para este telefone.
            (4, "+258841111111", FROM),
            (4, "+258842222222", 0x97),
            (4, "+258843333333", 0x97),
            (2, "insert-address-token", FROM),
            (2, "+258842222222", 0x97),
            (2, "+258843333333", 0x82),
        ] {
            add(2, &[Int(message), t(address), Int(role)], false);
        }
        let photo = "/data/user_de/0/com.android.providers.telephony/app_parts/PART_1_a.jpg";
        let part = |message, mime, path, text| {
            let name = if path == Null { Null } else { t("a.jpg") };
            [Int(message), t(mime), path, text, Null, name, Null]
        };
        add(3, &part(1, "application/smil", Null, t("<smil/>")), false);
        add(3, &part(1, "image/jpeg", t(photo), Null), false);
        add(3, &part(1, "text/plain", Null, t("olá")), false);
        add(3, &part(1, "video/3gpp", t("/x/v.3gp"), Null), false);
        // Uma parte apagada não entra numa mensagem que tem as suas, e sozinha fica marcada.
        add(3, &part(1, "text/plain", Null, t("de outra")), true);
        add(3, &part(2, "text/plain", Null, t("apagado")), true);
        add(3, &part(5, "application/smil", Null, t("<smil/>")), true);
        add(3, &part(6, "image/jpeg", t(photo), Null), true);
        add(2, &[Int(6), t("84"), Int(0x97)], true);
        add(2, &[Int(6), t("85"), Int(0x97)], true);
        let mms = plan
            .sources
            .iter()
            .find(|source| source.table == 1)
            .unwrap();
        let find = |row, values: [Value<'_>; 6]| read(mms, Some(row), &values, false, &lookup);

        // «Não» em UTF-8, com cada byte como um carácter.
        let subject = t("N\u{c3}\u{a3}o");
        let sent = |kind, at| [Int(at), Int(1), Int(7), subject, Int(106), Int(kind)];
        let found = find(1, sent(0x84, AT)).unwrap();
        assert_eq!(found.number.as_deref(), Some("+258841111111"));
        assert_eq!(found.time_ms, Some(AT * 1000));
        assert_eq!(found.subject.as_deref(), Some("Não"));
        assert_eq!(found.text, Text::Known("olá".to_owned()));
        assert_eq!((found.text_note, &found.recipients), (None, &None));
        assert_eq!(found.thread, Thread::Numbered(7));
        let media = found.media.unwrap();
        assert_eq!(
            (media.kind, media.name.as_deref()),
            ("IMAGE", Some("a.jpg"))
        );
        assert_eq!(media.path.as_deref(), Some("app_parts/PART_1_a.jpg"));
        assert_eq!((found.more.len(), found.more[0].kind), (1, "VIDEO"));

        let found = find(2, [Int(AT), Int(2), Null, Null, Null, Int(0x80)]).unwrap();
        assert_eq!(
            found.number.as_deref(),
            Some("+258842222222, +258843333333")
        );
        assert_eq!(found.text, Text::Known("apagado".to_owned()));
        assert_eq!(found.text_note, Some("RECOVERED"));

        let found = find(4, sent(0x84, AT)).unwrap();
        assert_eq!(found.number.as_deref(), Some("+258841111111"));
        let all = Some("+258842222222, +258843333333");
        assert_eq!(found.recipients.as_deref(), all);

        // As partes de uma mensagem que já não se encontra mostram-se sozinhas, e as outras não se repetem.
        let source = plan.sources.last().unwrap();
        assert_eq!(source.table, 3);
        let alone = |message, row, text, lost| {
            let values = part(message, "text/plain", Null, t(text));
            lookup.reading(lost);
            read(source, row, &values, false, &lookup)
        };
        assert_eq!(alone(1, None, "olá", false), None);
        // A mesma linha, de quando ainda tinha o número provisório, e outra já sem o dela.
        let row = (1..99).find(|row| alone(AT, Some(*row), "olá", true).is_none());
        assert!(row.is_some() && alone(1, None, "olá", true).is_none());
        // Igual noutra linha é outra mensagem, e o que a parte dizia antes não se perde.
        assert!(alone(AT, Some(99), "olá", true).is_some());
        assert!(alone(1, row, "rascunho", true).is_some());
        let found = alone(77, None, "segredo", false).unwrap();
        assert_eq!(lookup.copies(), 2);
        assert_eq!(found.text, Text::Known("segredo".to_owned()));
        assert_eq!((found.state, found.number), (Some("PART_ONLY"), None));

        // A linha apagada que deu o texto a uma mensagem não é uma cópia, e a seguinte já é.
        assert!(find(2, sent(0x84, AT)).is_some());
        assert_eq!(alone(2, None, "apagado", true), None);
        assert_eq!(lookup.copies(), 2);
        assert_eq!(alone(2, None, "apagado", true), None);
        assert_eq!(lookup.copies(), 3);

        // O que só se sabe de linhas apagadas pode não ser tudo.
        let found = find(5, sent(0x84, AT)).unwrap();
        assert_eq!((found.text, found.text_note), (Text::None, Some("PARTIAL")));
        let mut found = find(6, sent(0x84, AT)).unwrap();
        assert!(found.media.is_some() && found.number.is_none());
        assert!(found.number_recovered && found.recipients.is_some());
        assert_eq!(found.text_note, Some("PARTIAL"));
        found.recovered();
        assert_eq!(found.text_note, Some("PARTIAL"));

        // Um aviso de entrega não é uma mensagem, e uma que não se foi buscar diz-se.
        assert_eq!(find(1, sent(0x86, AT)), None);
        let found = find(9, sent(0x82, AT)).unwrap();
        assert_eq!(found.state, Some("NOT_DOWNLOADED"));
        let nothing = (None, Text::None, Some("UNKNOWN"));
        assert_eq!((found.number, found.text, found.text_note), nothing);
        // Apagado, é o que fica de uma mensagem que se descarregou.
        let mut notice = find(9, sent(0x82, AT)).unwrap();
        notice.recovered();
        assert_eq!(notice.state, Some("NOTICE_ONLY"));
    }

    #[test]
    fn a_subject_is_read_as_it_was_written() {
        assert_eq!(decoded("Ol\u{e1}".to_owned(), Some(4)), "Olá");
        assert_eq!(decoded("Ol\u{e1}".to_owned(), None), "Olá");
        assert_eq!(decoded("漢".to_owned(), Some(106)), "漢");
        assert_eq!(decoded("\0O\0l\0\u{e1}".to_owned(), Some(1015)), "Olá");
        assert_eq!(decoded("\u{ff}\u{fe}O\0".to_owned(), Some(1000)), "O");
    }

    #[test]
    fn the_text_of_an_html_part_is_kept_with_its_empty_file() {
        let columns: Columns = (0..7).map(Some).collect();
        let values = [
            Value::Int(1),
            t("text/html"),
            t("/x/m.html"),
            t("<b>olá</b>"),
        ];
        let found = parts_of(&columns, &values, false);
        assert_eq!(found[0], Part::Text(Text::Known("<b>olá</b>".to_owned())));
        assert!(matches!(&found[1], Part::File(file) if file.kind == "DOCUMENT"));
        let values = [
            Value::Int(1),
            t("image/jpeg"),
            t("/x/f"),
            Value::Null,
            Value::Null,
        ];
        let name = |cl| {
            let mut values = values.to_vec();
            values.extend([Value::Null, t(cl)]);
            parts_of(&columns, &values, false).pop()
        };
        let Some(Part::File(file)) = name("f\u{c3}\u{a9}rias.jpg") else {
            panic!("no file");
        };
        assert_eq!(file.name.as_deref(), Some("férias.jpg"));
    }

    #[test]
    fn a_table_that_is_not_understood_is_named() {
        let names = |all: &str| -> Vec<String> { all.split(' ').map(str::to_owned).collect() };
        let (sms, pdu, odd) = (
            names("address date type body"),
            names("date msg_box"),
            names("_id x"),
        );
        let table = |name, columns| Table {
            name,
            columns: Some(columns),
        };
        let found = plan(&[table("sms", &sms), table("pdu", &pdu), table("part", &odd)]);
        assert_eq!(found.unknown, [2]);
        // Sem `pdu`, são de outra aplicação.
        let found = plan(&[table("sms", &sms), table("part", &odd)]);
        assert!(found.unknown.is_empty());
    }

    #[test]
    fn a_hostile_message_with_too_many_parts_says_so() {
        let mut mms = Mms::default();
        let columns: Columns = (0..7).map(Some).collect();
        for _ in 0..=MOST {
            let values = [Value::Int(1), t("text/plain"), Value::Null, t("a")];
            mms.add_part(&columns, None, &values, false);
        }
        assert!(mms.parts_cut() && !mms.people_cut());
    }

    /// Milhares de linhas com o mesmo número não multiplicam o que uma parte grande ocupa.
    #[test]
    fn many_rows_of_one_message_do_not_multiply_its_text() {
        let mut mms = Mms::default();
        let columns: Columns = (0..7).map(Some).collect();
        let long = "a".repeat(1 << 20);
        mms.add_part(
            &columns,
            None,
            &[Value::Int(1), t("text/plain"), Value::Null, t(&long)],
            false,
        );
        let mut total = 0;
        for at in 0..200 {
            let found = mms.read(&columns, Some(1), &[Value::Int(at), Value::Int(1)], false);
            match found.unwrap().text {
                Text::Known(text) => total += text.len(),
                _ => assert!(mms.parts_cut()),
            }
        }
        assert!((60 << 20..70 << 20).contains(&total), "{total}");
    }
}
