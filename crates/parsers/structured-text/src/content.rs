//! A resposta de um Android a `content query`, como o worker do telefone a guarda.
//!
//! A primeira linha diz o que se perguntou; depois vem `Row: 0 coluna=valor, coluna=valor…` e, no fim,
//! quantos bytes o telefone escreveu como erro. Os valores não vêm entre aspas: uma mensagem pode imitar o
//! princípio de outra linha. O texto livre é a última coluna, e onde há uma imitação sai um aviso.

use std::borrow::Cow;

use parser_api::ReadAt;
use parser_sqlite::{Meta, Origin, Sink, Summary, Table, Value, Warn};

/// Lê-se aos pedaços: muitas mensagens não cabem na memória do módulo.
const CHUNK: usize = 1 << 20;
/// Maior linha: um texto maior do que isto não é de uma mensagem.
const MAX_ROW: usize = 16 << 20;
const MAX_HEADER: usize = 4096;
/// Avisos de cada tipo.
const MAX_WARNINGS: u64 = 100;

/// Colunas que só têm números. As outras ficam como texto, mesmo que pareçam um.
const NUMBERS: [&str; 11] = [
    "_id",
    "thread_id",
    "date",
    "date_sent",
    "type",
    "read",
    "duration",
    "contact_id",
    "msg_box",
    "m_type",
    "mid",
];

/// A janela sobre o ficheiro que ainda não se tratou.
struct Window<'a, S: ReadAt + ?Sized> {
    source: &'a S,
    /// Onde acaba a janela, no ficheiro.
    end: u64,
    bytes: Vec<u8>,
    /// Até onde já se tratou.
    start: usize,
    failed: bool,
}

impl<S: ReadAt + ?Sized> Window<'_, S> {
    fn left(&self) -> &[u8] {
        self.bytes.get(self.start..).unwrap_or_default()
    }

    /// Junta mais um pedaço. `false` se não há mais, se não se lê, ou se a linha é grande demais.
    fn grow(&mut self) -> bool {
        let left = self.source.size().saturating_sub(self.end);
        let length = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
        if length == 0 || self.left().len() > MAX_ROW {
            return false;
        }
        let mut more = vec![0; length];
        if self.source.read_at(self.end, &mut more).is_err() {
            self.failed = true;
            return false;
        }
        self.end += length as u64;
        self.bytes.drain(..self.start);
        self.start = 0;
        self.bytes.append(&mut more);
        true
    }

    /// Onde está `what`, lendo o que for preciso.
    fn find(&mut self, what: &[u8]) -> Option<usize> {
        let mut from = 0;
        loop {
            if let Some(at) = find(self.left().get(from..)?, what) {
                return Some(from + at);
            }
            from = self.left().len().saturating_sub(what.len());
            if !self.grow() {
                return None;
            }
        }
    }

    fn take(&mut self, length: usize) -> Vec<u8> {
        let left = self.left();
        let taken = left.get(..length).unwrap_or(left).to_vec();
        self.start += taken.len();
        taken
    }

    fn at_end(&self) -> bool {
        self.end == self.source.size() && !self.failed
    }
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    let first = *what.first()?;
    let mut from = 0;
    while let Some(at) = bytes.get(from..)?.iter().position(|byte| *byte == first) {
        from += at;
        if bytes.get(from..)?.starts_with(what) {
            return Some(from);
        }
        from += 1;
    }
    None
}

struct Output<'s, S: Sink> {
    sink: &'s mut S,
    summary: Summary,
    ambiguous: u64,
}

impl<S: Sink> Output<'_, S> {
    fn warn(&mut self, warning: Warn, detail: u64) {
        self.summary.warnings += 1;
        self.sink.warn(warning, Some(0), 0, detail);
    }

    fn ambiguous(&mut self, row: u64) {
        self.ambiguous += 1;
        match self.ambiguous {
            ..=MAX_WARNINGS => self.warn(Warn::ContentAmbiguous, row),
            // Para quem conta: há mais do que os que se mostram.
            most if most == MAX_WARNINGS + 1 => self.warn(Warn::WarningsSuppressed, 0),
            _ => {}
        }
    }
}

pub(crate) fn read(source: &(impl ReadAt + ?Sized), sink: &mut impl Sink) {
    let mut window = Window {
        source,
        end: 0,
        bytes: Vec::new(),
        start: 0,
        failed: false,
    };
    let header = window.find(b"\n").filter(|at| *at <= MAX_HEADER);
    let header = header.map(|at| window.take(at + 1));
    let header = header.as_deref().and_then(self::header);
    let (name, columns) = header
        .as_ref()
        .map_or(("content", None), |(name, columns)| {
            (name.as_str(), Some(columns))
        });
    let mut names = columns.into_iter().flatten().map(String::as_str);
    sink.table(Table {
        name,
        previous: false,
        columns: columns.is_some().then_some(&mut names),
    });
    let mut output = Output {
        sink,
        summary: Summary::default(),
        ambiguous: 0,
    };
    match columns {
        Some(columns) => rows(&mut window, columns, &mut output),
        None => output.warn(Warn::ContentBroken, 0),
    }
    let summary = output.summary;
    output.sink.end(&summary);
}

/// O endereço e as colunas.
fn header(line: &[u8]) -> Option<(String, Vec<String>)> {
    let line = str::from_utf8(line).ok()?.strip_suffix('\n')?;
    let (uri, columns) = line
        .strip_prefix("forensight-content 1 ")?
        .split_once(' ')?;
    let columns: Vec<_> = columns.split(':').map(str::to_owned).collect();
    let known = |name: &String| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    (uri.starts_with("content://") && columns.iter().all(known)).then(|| (uri.to_owned(), columns))
}

fn rows<S: ReadAt + ?Sized>(
    window: &mut Window<'_, S>,
    columns: &[String],
    output: &mut Output<'_, impl Sink>,
) {
    let Some(first) = columns.first() else {
        return;
    };
    while window.left().len() < 32 && window.grow() {}
    if window.left().starts_with(b"No result found.\n") {
        window.take(17);
        while window.grow() {}
        // A mesma frase conta como uma linha.
        let rows = trailer(&mut window.take(usize::MAX), output);
        if rows.is_some_and(|rows| rows > 1) {
            output.warn(Warn::ContentIncomplete, 0);
        }
        return;
    }
    if !window.left().starts_with(b"Row: 0 ") {
        output.warn(Warn::ContentBroken, 0);
        return;
    }
    // Primeiro vê-se tudo, e só depois se mostra: uma imitação só se descobre linhas mais à frente.
    let mut again = Window {
        source: window.source,
        end: window.end,
        bytes: window.left().to_vec(),
        start: 0,
        failed: false,
    };
    let doubts = doubts(&mut again, first);
    drop(again);
    let mut doubts = doubts.into_iter().peekable();
    let ended = walk(window, first, &mut |mut row, number, last| {
        if last {
            let rows = trailer(&mut row, output);
            if rows.is_some_and(|rows| rows > number + 1) {
                output.warn(Warn::ContentIncomplete, 0);
            }
        }
        while doubts.next_if(|(_, end)| *end < number).is_some() {}
        let doubtful = doubts.peek().is_some_and(|(start, _)| *start <= number);
        one(&row, number, doubtful, columns, output);
    });
    if let Err(number) = ended {
        // Daqui para a frente não se sabe nada.
        output.warn(Warn::ContentBroken, number);
    }
}

/// Dá cada linha a `visit`, com o número dela e se é a última. `Err` com o número da primeira que não se lê
/// ou que é grande demais.
fn walk<S: ReadAt + ?Sized>(
    window: &mut Window<'_, S>,
    first: &str,
    visit: &mut dyn FnMut(Vec<u8>, u64, bool),
) -> Result<(), u64> {
    let mut number = 0;
    loop {
        let next = window.find(format!("\nRow: {} {first}=", number + 1).as_bytes());
        let Some(at) = next else {
            if !window.at_end() {
                return Err(number);
            }
            visit(window.take(usize::MAX), number, true);
            return Ok(());
        };
        let row = window.take(at);
        window.take(1);
        visit(row, number, false);
        number += 1;
    }
}

/// As linhas que podem ser falsas, ou ter ficado sem o fim: da primeira à última de cada grupo, por ordem.
///
/// Quem escreve uma mensagem pode pôr lá as linhas que quiser. As verdadeiras com os mesmos números ficam
/// então dentro da última falsa, e o número delas diz onde as falsas começaram. Se forem as últimas de todas,
/// não há verdadeiras depois, mas o telefone contou menos linhas.
fn doubts<S: ReadAt + ?Sized>(window: &mut Window<'_, S>, first: &str) -> Vec<(u64, u64)> {
    let mut found: Vec<(u64, u64)> = Vec::new();
    // Um número que não se conseguiu ler também não estraga nada: o fim já se avisa.
    let _ = walk(window, first, &mut |row, number, last| {
        let mut start = imitated(&row, first);
        if last
            && let Some((_, _, rows)) = counts(&row)
            && rows <= number
        {
            start = Some(start.map_or(rows, |start| start.min(rows)));
        }
        // A anterior às falsas é a que as trazia.
        let Some(mut start) = start.map(|start| start.min(number).saturating_sub(1)) else {
            return;
        };
        while let Some((earlier, _)) = found.pop_if(|(_, end)| *end >= start) {
            start = start.min(earlier);
        }
        found.push((start, number));
    });
    found
}

/// Tira as duas últimas linhas: os bytes de erros e as linhas que o telefone contou, que devolve. Sem elas, a
/// resposta foi cortada, e é toda do último valor.
fn trailer(text: &mut Vec<u8>, output: &mut Output<'_, impl Sink>) -> Option<u64> {
    let Some((length, errors, rows)) = counts(text) else {
        output.warn(Warn::ContentIncomplete, 0);
        return None;
    };
    if errors != 0 {
        output.warn(Warn::ContentIncomplete, errors);
    }
    text.truncate(length);
    Some(rows)
}

/// Onde acaba o texto, os bytes de erros e as linhas que o telefone contou.
fn counts(text: &[u8]) -> Option<(usize, u64, u64)> {
    let (text, rows) = last_number(text.strip_suffix(b"\n")?)?;
    let (text, errors) = last_number(text)?;
    Some((text.len(), errors, rows))
}

/// O número da última linha, e o que está antes dela.
fn last_number(text: &[u8]) -> Option<(&[u8], u64)> {
    let at = text.iter().rposition(|byte| *byte == b'\n');
    let line = text.get(at.map_or(0, |at| at + 1)..)?;
    let number = str::from_utf8(line.trim_ascii()).ok()?.parse().ok()?;
    Some((text.get(..at.unwrap_or_default())?, number))
}

/// O menor número do que, dentro desta linha, parece o princípio de outra.
fn imitated(row: &[u8], first: &str) -> Option<u64> {
    let mut rest = row;
    let mut least = None;
    while let Some(at) = find(rest, b"\nRow: ") {
        rest = rest.get(at + 6..).unwrap_or_default();
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let (digits, after) = rest.split_at_checked(digits).unwrap_or_default();
        let starts = after
            .strip_prefix(b" ")
            .and_then(|after| after.strip_prefix(first.as_bytes()))
            .is_some_and(|after| after.starts_with(b"="));
        if starts && !digits.is_empty() {
            let number = str::from_utf8(digits)
                .ok()
                .and_then(|text| text.parse().ok());
            let number = number.unwrap_or(u64::MAX);
            least = Some(least.map_or(number, |least: u64| least.min(number)));
        }
    }
    least
}

/// Uma linha. `doubtful` se pode ser falsa, ou ter um bocado de outra.
fn one(
    row: &[u8],
    number: u64,
    doubtful: bool,
    columns: &[String],
    output: &mut Output<'_, impl Sink>,
) {
    let start = format!("Row: {number} ");
    let mut rest = row.strip_prefix(start.as_bytes()).unwrap_or(row);
    let mut values = Vec::with_capacity(columns.len());
    let mut understood = !doubtful;
    for (place, column) in columns.iter().enumerate() {
        let Some(value) = rest.strip_prefix(format!("{column}=").as_bytes()) else {
            // O resto desta linha não se percebe, mas não se inventa.
            understood = false;
            values.push(Value::Absent);
            continue;
        };
        let value = if let Some(next) = columns.get(place + 1) {
            let separator = format!(", {next}=");
            let Some(at) = find(value, separator.as_bytes()) else {
                understood = false;
                values.push(text(value));
                rest = &[];
                continue;
            };
            rest = value.get(at + 2..).unwrap_or_default();
            // Num texto livre pode estar escrito o que parece ser a coluna seguinte.
            understood &=
                NUMBERS.contains(&column.as_str()) || find(rest, separator.as_bytes()).is_none();
            value.get(..at).unwrap_or_default()
        } else {
            value
        };
        let is_number = NUMBERS.contains(&column.as_str());
        let parsed = str::from_utf8(value)
            .ok()
            .and_then(|text| text.parse().ok());
        values.push(match parsed {
            _ if value == b"NULL" => Value::Null,
            Some(number) if is_number => Value::Int(number),
            _ => {
                understood &= !is_number;
                text(value)
            }
        });
    }
    if !understood {
        output.ambiguous(number);
    }
    let rowid = match (columns.first().map(String::as_str), values.first()) {
        (Some("_id"), Some(Value::Int(id))) => Some(*id),
        _ => None,
    };
    let meta = Meta {
        origin: Origin::Live,
        table: Some(0),
        rowid,
        page: 0,
        offset: 0,
        // Não se garante que esteja inteira.
        truncated: !understood,
        version: None,
    };
    output.summary.rows += 1;
    output.sink.row(&meta, &mut values.into_iter());
}

fn text(value: &[u8]) -> Value<'_> {
    Value::Text(Cow::Borrowed(value))
}
