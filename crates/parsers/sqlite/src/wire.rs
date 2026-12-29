//! Formato guest -> host. O host trata cada byte como não confiável.
use crate::{MAX_COLUMNS, Meta, Origin, Place, Sink, Summary, Table, Value, Version, Warn};

/// Serializa para um buffer e descarrega-o em blocos.
pub struct Encoder<F: FnMut(&[u8])> {
    buf: Vec<u8>,
    flush: F,
}
impl<F: FnMut(&[u8])> Encoder<F> {
    pub fn new(flush: F) -> Self {
        Encoder {
            buf: Vec::with_capacity(1 << 16),
            flush,
        }
    }
    /// Entrega o que já se escreveu, sem esperar que o bloco encha.
    pub fn finish(&mut self) {
        if !self.buf.is_empty() {
            (self.flush)(&self.buf);
            self.buf.clear();
        }
    }
    fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
        self.buf.extend_from_slice(b);
    }
    fn absent(&mut self, run: &mut u16) {
        if *run > 0 {
            self.buf.push(b'a');
            self.buf.extend_from_slice(&run.to_le_bytes());
            *run = 0;
        }
    }
    fn maybe_flush(&mut self) {
        if self.buf.len() >= 48 << 10 {
            self.finish();
        }
    }
}
impl<F: FnMut(&[u8])> Sink for Encoder<F> {
    fn table(&mut self, table: Table<'_>) {
        self.buf.push(b'c');
        self.buf
            .push(u8::from(table.previous) | u8::from(table.columns.is_some()) << 1);
        self.bytes(table.name.as_bytes());
        for column in table.columns.into_iter().flatten() {
            self.buf.push(b't');
            self.bytes(column.as_bytes());
        }
        self.buf.push(b'.');
        self.maybe_flush();
    }
    fn row(&mut self, m: &Meta, values: &mut dyn Iterator<Item = Value<'_>>) {
        self.buf.push(b'r');
        self.buf.push(m.origin as u8);
        self.buf.push(
            u8::from(m.truncated)
                | u8::from(m.rowid.is_some()) << 1
                | u8::from(m.version.is_some()) << 2,
        );
        self.buf
            .extend_from_slice(&m.rowid.unwrap_or(0).to_le_bytes());
        self.buf.extend_from_slice(&m.page.to_le_bytes());
        self.buf.extend_from_slice(&m.offset.to_le_bytes());
        self.buf
            .extend_from_slice(&m.table.unwrap_or(NO_TABLE).to_le_bytes());
        if let Some(version) = m.version {
            self.buf.push(version.place as u8);
            self.buf.extend_from_slice(&version.offset.to_le_bytes());
        }
        // Milhares de colunas por gravar em cada linha não podem multiplicar a saída.
        let mut absent = 0u16;
        for v in values {
            if v == Value::Absent {
                absent = absent.saturating_add(1);
                continue;
            }
            self.absent(&mut absent);
            match v {
                Value::Null => self.buf.push(b'n'),
                Value::Absent => {}
                Value::Int(i) => {
                    self.buf.push(b'i');
                    self.buf.extend_from_slice(&i.to_le_bytes());
                }
                Value::Real(r) => {
                    self.buf.push(b'f');
                    self.buf.extend_from_slice(&r.to_bits().to_le_bytes());
                }
                Value::Text(t) => {
                    self.buf.push(b't');
                    self.bytes(&t);
                }
                Value::Blob(b) => {
                    self.buf.push(b'b');
                    self.bytes(b);
                }
            }
        }
        self.absent(&mut absent);
        self.buf.push(b'.');
        self.maybe_flush();
    }
    fn warn(&mut self, kind: Warn, table: Option<u32>, page: u32, detail: u64) {
        self.buf.push(b'w');
        self.buf.push(kind as u8);
        self.buf
            .extend_from_slice(&table.unwrap_or(NO_TABLE).to_le_bytes());
        self.buf.extend_from_slice(&page.to_le_bytes());
        self.buf.extend_from_slice(&detail.to_le_bytes());
        self.maybe_flush();
    }
    fn end(&mut self, s: &Summary) {
        self.buf.push(b'e');
        for n in [
            s.page_size,
            s.pages,
            s.wal_frames_applied,
            s.wal_frames_ignored,
        ] {
            self.buf.extend_from_slice(&n.to_le_bytes());
        }
        for n in [s.rows, s.warnings, s.suppressed] {
            self.buf.extend_from_slice(&n.to_le_bytes());
        }
        self.finish();
    }
}

/// O número que diz «nenhuma tabela».
const NO_TABLE: u32 = u32::MAX;

#[derive(Debug, PartialEq, Clone)]
pub struct Layout {
    pub name: String,
    pub previous: bool,
    pub columns: Option<Vec<String>>,
}

#[derive(Debug, PartialEq)]
pub enum Event<'a> {
    /// A tabela é a última de `Decoder::tables`.
    Table,
    Row {
        origin: Origin,
        /// Posição em `Decoder::tables`.
        table: Option<usize>,
        rowid: Option<i64>,
        page: u32,
        offset: u16,
        truncated: bool,
        version: Option<Version>,
        values: Vec<Owned>,
        /// Os mesmos valores, como vieram: guardam-se assim e leem-se com [`values`].
        content: &'a [u8],
    },
    Warn {
        kind: Warn,
        table: Option<usize>,
        page: u32,
        detail: u64,
    },
    End(Summary),
}
#[derive(Debug, PartialEq, Clone)]
pub enum Owned {
    Null,
    Absent,
    Int(i64),
    Real(u64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

struct R<'a>(&'a [u8]);
impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn arr<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        self.arr::<1>().map(|[b]| b)
    }
    fn u32(&mut self) -> Option<u32> {
        self.arr().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.arr().map(u64::from_le_bytes)
    }
    fn text(&mut self) -> Option<String> {
        std::str::from_utf8(self.bytes()?).ok().map(str::to_owned)
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()?;
        self.take(n as usize)
    }
    /// Os valores de uma linha, até ao ponto que os acaba.
    fn values(&mut self) -> Option<Vec<Owned>> {
        let mut values = Vec::new();
        loop {
            if values.len() > MAX_COLUMNS {
                return None;
            }
            values.push(match self.u8()? {
                b'.' => return Some(values),
                b'n' => Owned::Null,
                b'a' => {
                    let n = usize::from(u16::from_le_bytes(self.arr()?));
                    if values.len() + n > MAX_COLUMNS {
                        return None;
                    }
                    values.extend(std::iter::repeat_n(Owned::Absent, n));
                    continue;
                }
                b'i' => Owned::Int(i64::from_le_bytes(self.arr()?)),
                b'f' => Owned::Real(self.u64()?),
                b't' => Owned::Text(self.bytes()?.to_vec()),
                b'b' => Owned::Blob(self.bytes()?.to_vec()),
                _ => return None,
            });
        }
    }
}

/// Os valores de uma linha guardada. `None` se não for o `content` de um [`Event::Row`].
pub fn values(content: &[u8]) -> Option<Vec<Owned>> {
    let mut r = R(content);
    r.values().filter(|_| r.0.is_empty())
}

/// Lê a saída do parser, bloco a bloco e pela ordem. Não confia nela.
#[derive(Default)]
pub struct Decoder {
    pub tables: Vec<Layout>,
    /// Memória gasta com as tabelas.
    spent: usize,
    rows: u64,
    state: State,
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Reading,
    Ended,
    Failed,
}

/// O parser não aceita mais do que 4 MiB de declarações, de agora e de antes do WAL.
const MAX_TABLES: usize = 48 << 20;

impl Decoder {
    /// Só é verdade quando o parser chegou ao fim.
    pub fn ended(&self) -> bool {
        self.state == State::Ended
    }

    /// Descodifica um bloco completo. `Err` se o guest violar o formato: o que já saiu continua dito, mas
    /// não se continua.
    pub fn decode(
        &mut self,
        block: &[u8],
        mut f: impl FnMut(&[Layout], Event<'_>),
    ) -> Result<(), &'static str> {
        let mut r = R(block);
        while !r.0.is_empty() {
            let event = match self.event(&mut r) {
                Some(event) => event,
                None => {
                    self.state = State::Failed;
                    return Err("bloco malformado");
                }
            };
            f(&self.tables, event);
        }
        Ok(())
    }

    /// `None` quando as tabelas já ocupam memória a mais.
    fn spend(&mut self, text: usize) -> Option<()> {
        self.spent += 64 + text;
        (self.spent <= MAX_TABLES).then_some(())
    }

    fn known(&self, id: u32) -> Option<Option<usize>> {
        match id {
            NO_TABLE => Some(None),
            id => Some(id as usize)
                .filter(|i| *i < self.tables.len())
                .map(Some),
        }
    }

    fn event<'a>(&mut self, r: &mut R<'a>) -> Option<Event<'a>> {
        if self.state != State::Reading {
            return None;
        }
        match r.u8()? {
            // Todas as tabelas vêm antes das linhas.
            b'c' if self.rows == 0 => {
                let flags = r.u8()?;
                let name = r.text()?;
                self.spend(name.len())?;
                let mut columns = Vec::new();
                loop {
                    match r.u8()? {
                        b'.' => break,
                        b't' if columns.len() < MAX_COLUMNS => {
                            let column = r.text()?;
                            self.spend(column.len())?;
                            columns.push(column);
                        }
                        _ => return None,
                    }
                }
                let columns = match flags {
                    0 | 1 if columns.is_empty() => None,
                    2 | 3 => Some(columns),
                    _ => return None,
                };
                self.tables.push(Layout {
                    name,
                    previous: flags & 1 != 0,
                    columns,
                });
                Some(Event::Table)
            }
            b'w' => Some(Event::Warn {
                kind: Warn::from_number(r.u8()?)?,
                table: self.known(r.u32()?)?,
                page: r.u32()?,
                detail: r.u64()?,
            }),
            b'e' => {
                let summary = Summary {
                    page_size: r.u32()?,
                    pages: r.u32()?,
                    wal_frames_applied: r.u32()?,
                    wal_frames_ignored: r.u32()?,
                    rows: r.u64()?,
                    warnings: r.u64()?,
                    suppressed: r.u64()?,
                };
                // Linhas perdidas pelo caminho não podem passar por uma análise completa.
                if summary.rows != self.rows {
                    return None;
                }
                self.state = State::Ended;
                Some(Event::End(summary))
            }
            b'r' => {
                let byte = r.u8()?;
                let known = [
                    Origin::Live,
                    Origin::WalOnly,
                    Origin::WalModified,
                    Origin::Superseded,
                    Origin::Recovered,
                ];
                let origin = known.into_iter().find(|o| *o as u8 == byte)?;
                let flags = r.u8().filter(|f| *f < 8)?;
                let rowid = i64::from_le_bytes(r.arr()?);
                let (page, offset) = (r.u32()?, u16::from_le_bytes(r.arr()?));
                let table = self.known(r.u32()?)?;
                let version = if flags & 4 != 0 {
                    let byte = r.u8()?;
                    let known = [
                        Place::BaseReplaced,
                        Place::WalOld,
                        Place::WalUncommitted,
                        Place::Journal,
                    ];
                    let place = known.into_iter().find(|place| *place as u8 == byte)?;
                    let offset = r.u64()?;
                    Some(Version { place, offset })
                } else {
                    None
                };
                // Só uma recuperada pode vir de uma versão antiga.
                if version.is_some() && origin != Origin::Recovered {
                    return None;
                }
                let layout = table.and_then(|t| self.tables.get(t));
                // Uma linha viva tem sempre a sua tabela, e nunca a forma antiga dela.
                let live = matches!(origin, Origin::Live | Origin::WalOnly | Origin::WalModified);
                if live && layout.is_none_or(|t| t.previous) {
                    return None;
                }
                let columns = layout.and_then(|t| t.columns.as_ref()).map(Vec::len);
                let before = r.0;
                let values = r.values()?;
                let content = before.get(..before.len() - r.0.len())?;
                if columns.is_some_and(|n| n != values.len()) {
                    return None;
                }
                self.rows += 1;
                Some(Event::Row {
                    origin,
                    table,
                    rowid: (flags & 2 != 0).then_some(rowid),
                    page,
                    offset,
                    truncated: flags & 1 != 0,
                    version,
                    values,
                    content,
                })
            }
            _ => None,
        }
    }
}
