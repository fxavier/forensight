//! Leitor forense de SQLite + WAL. Só lê; nunca aplica checkpoint nem repara.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod analyze;
mod btree;
mod carve;
mod raw;
mod schema;
mod view;
mod wal;
pub mod wire;

pub use analyze::analyze;

/// Acesso aleatório a bytes já autenticados.
pub trait ReadAt {
    fn size(&self) -> u64;
    /// Preenche `buf` por completo ou falha.
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadError;

impl ReadAt for [u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        let o = usize::try_from(off).map_err(|_| ReadError)?;
        let e = o.checked_add(buf.len()).ok_or(ReadError)?;
        buf.copy_from_slice(self.get(o..e).ok_or(ReadError)?);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_record: usize,
    pub max_steps: u64,
    pub max_warnings: u32,
    pub max_wal_frames: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_record: 16 << 20, max_steps: 4_000_000_000, max_warnings: 10_000, max_wal_frames: 1_000_000 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Origin {
    /// Viva e igual na base sem WAL.
    Live = b'L',
    /// Viva; só existe por causa do WAL.
    WalOnly = b'W',
    /// Viva; o WAL alterou o conteúdo.
    WalModified = b'M',
    /// Não viva: versão da base substituída ou apagada pelo WAL.
    Superseded = b'S',
    /// Não viva: recuperada de espaço livre.
    Recovered = b'R',
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Warn {
    BadHeader = 1,
    PageUnreadable,
    PageRevisited,
    BadPageType,
    BadCell,
    CellsOverlap,
    OverflowBroken,
    RecordTooLarge,
    BadRecord,
    TooDeep,
    SchemaNotInterpreted,
    VirtualTableSkipped,
    WalHeaderInvalid,
    WalUncommittedFrames,
    WalInvalidTail,
    WalTooManyFrames,
    FreelistBroken,
    PagesUnaccounted,
    BudgetExhausted,
    BaseViewUnreadable,
    RowidDisorder,
    WalLabelLimit,
}

#[derive(Debug, Clone, Copy)]
pub struct Meta<'a> {
    pub origin: Origin,
    pub table: &'a str,
    pub rowid: Option<i64>,
    pub page: u32,
    pub offset: u16,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Null,
    Int(i64),
    Real(f64),
    /// Texto em UTF-8. `lossy` indica bytes de origem inválidos.
    Text(std::borrow::Cow<'a, [u8]>),
    Blob(&'a [u8]),
    /// Coluna declarada mas não gravada no registo.
    Absent,
}

pub trait Sink {
    fn row(&mut self, meta: &Meta<'_>, values: &mut dyn Iterator<Item = Value<'_>>);
    fn warn(&mut self, kind: Warn, page: u32, detail: u64);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub page_size: u32,
    pub pages: u32,
    pub rows: u64,
    pub warnings: u32,
    pub wal_frames_applied: u32,
    pub wal_frames_ignored: u32,
}

pub(crate) struct Ctx<'s, S: Sink> {
    pub sink: &'s mut S,
    pub steps: u64,
    pub exhausted: bool,
    pub limits: Limits,
    pub sum: Summary,
}

impl<S: Sink> Ctx<'_, S> {
    pub fn step(&mut self, n: u64) -> bool {
        match self.steps.checked_sub(n) {
            Some(s) => {
                self.steps = s;
                true
            }
            None => {
                if !self.exhausted {
                    self.exhausted = true;
                    self.warn(Warn::BudgetExhausted, 0, 0);
                }
                self.steps = 0;
                false
            }
        }
    }
    pub fn warn(&mut self, kind: Warn, page: u32, detail: u64) {
        self.sum.warnings = self.sum.warnings.saturating_add(1);
        // Avisos eliminatórios de completude nunca são suprimidos pelo limite.
        if self.sum.warnings <= self.limits.max_warnings || kind == Warn::BudgetExhausted {
            self.sink.warn(kind, page, detail);
        }
    }
}
