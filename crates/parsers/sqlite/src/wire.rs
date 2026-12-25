//! Formato guest -> host. O host trata cada byte como não confiável.
use crate::{Meta, Origin, Sink, Value, Warn};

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
    fn maybe_flush(&mut self) {
        if self.buf.len() >= 48 << 10 {
            self.finish();
        }
    }
}
impl<F: FnMut(&[u8])> Sink for Encoder<F> {
    fn table(&mut self, name: &str, columns: Option<&mut dyn Iterator<Item = &str>>) {
        self.buf.push(b'c');
        self.bytes(name.as_bytes());
        match columns {
            Some(columns) => {
                for column in columns {
                    self.buf.push(b't');
                    self.bytes(column.as_bytes());
                }
                self.buf.push(b'.');
            }
            None => self.buf.push(b'?'),
        }
        self.maybe_flush();
    }
    fn row(&mut self, m: &Meta<'_>, values: &mut dyn Iterator<Item = Value<'_>>) {
        self.buf.push(b'r');
        self.buf.push(m.origin as u8);
        self.buf
            .push(u8::from(m.truncated) | u8::from(m.rowid.is_some()) << 1);
        self.buf
            .extend_from_slice(&m.rowid.unwrap_or(0).to_le_bytes());
        self.buf.extend_from_slice(&m.page.to_le_bytes());
        self.buf.extend_from_slice(&m.offset.to_le_bytes());
        self.bytes(m.table.as_bytes());
        for v in values {
            match v {
                Value::Null => self.buf.push(b'n'),
                Value::Absent => self.buf.push(b'a'),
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
        self.buf.push(b'.');
        self.maybe_flush();
    }
    fn warn(&mut self, kind: Warn, page: u32, detail: u64) {
        self.buf.push(b'w');
        self.buf.push(kind as u8);
        self.buf.extend_from_slice(&page.to_le_bytes());
        self.buf.extend_from_slice(&detail.to_le_bytes());
        self.maybe_flush();
    }
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Table {
        name: String,
        columns: Option<Vec<String>>,
    },
    Row {
        origin: Origin,
        table: String,
        rowid: Option<i64>,
        page: u32,
        offset: u16,
        truncated: bool,
        values: Vec<Owned>,
    },
    Warn {
        kind: u8,
        page: u32,
        detail: u64,
    },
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
    fn text(&mut self) -> Option<String> {
        std::str::from_utf8(self.bytes()?).ok().map(str::to_owned)
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = u32::from_le_bytes(self.arr()?);
        self.take(n as usize)
    }
}

/// Descodifica um bloco completo. `Err` se o guest violar o formato.
pub fn decode(block: &[u8], mut f: impl FnMut(Event)) -> Result<(), &'static str> {
    let mut r = R(block);
    while !r.0.is_empty() {
        f(event(&mut r).ok_or("bloco malformado")?);
    }
    Ok(())
}
fn event(r: &mut R<'_>) -> Option<Event> {
    match r.u8()? {
        b'w' => Some(Event::Warn {
            kind: r.u8()?,
            page: u32::from_le_bytes(r.arr()?),
            detail: u64::from_le_bytes(r.arr()?),
        }),
        b'c' => {
            let name = r.text()?;
            let mut columns = Some(Vec::new());
            loop {
                match r.u8()? {
                    b'.' => break,
                    b'?' if columns.as_ref().is_some_and(Vec::is_empty) => {
                        columns = None;
                        break;
                    }
                    b't' => columns.as_mut()?.push(r.text()?),
                    _ => return None,
                }
            }
            Some(Event::Table { name, columns })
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
            let flags = r.u8()?;
            let rowid = i64::from_le_bytes(r.arr()?);
            let (page, offset) = (u32::from_le_bytes(r.arr()?), u16::from_le_bytes(r.arr()?));
            let table = r.text()?;
            let mut values = Vec::new();
            loop {
                values.push(match r.u8()? {
                    b'.' => break,
                    b'n' => Owned::Null,
                    b'a' => Owned::Absent,
                    b'i' => Owned::Int(i64::from_le_bytes(r.arr()?)),
                    b'f' => Owned::Real(u64::from_le_bytes(r.arr()?)),
                    b't' => Owned::Text(r.bytes()?.to_vec()),
                    b'b' => Owned::Blob(r.bytes()?.to_vec()),
                    _ => return None,
                });
            }
            Some(Event::Row {
                origin,
                table,
                rowid: (flags & 2 != 0).then_some(rowid),
                page,
                offset,
                truncated: flags & 1 != 0,
                values,
            })
        }
        _ => None,
    }
}
