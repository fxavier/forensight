//! Property lists binárias (`bplist00`). Lê um objeto de cada vez, sem copiar nada.

const MAGIC: &[u8] = b"bplist0";
const TRAILER: usize = 32;

/// Uma lista binária. As referências entre objetos podem fazer um ciclo, ou repetir o mesmo objeto
/// muitas vezes: o limite é de quem as segue.
#[derive(Debug, Clone, Copy)]
pub struct Binary<'a> {
    data: &'a [u8],
    /// Onde começa a tabela das posições.
    table: usize,
    offset_size: usize,
    reference_size: usize,
    count: u64,
    top: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Node<'a> {
    Null,
    Bool(bool),
    Int(i128),
    Real(f64),
    /// Segundos desde 2001-01-01, em UTC.
    Date(f64),
    Data(&'a [u8]),
    Ascii(&'a [u8]),
    /// Big-endian.
    Utf16(&'a [u8]),
    /// Referência de um `NSKeyedArchiver`.
    Uid(u64),
    Array(References<'a>),
    Dict {
        keys: References<'a>,
        values: References<'a>,
    },
}

/// Referências para outros objetos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct References<'a> {
    bytes: &'a [u8],
    size: usize,
}

impl<'a> References<'a> {
    pub fn len(&self) -> usize {
        self.bytes.len() / self.size.max(1)
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = u64> + use<'a> {
        self.bytes.chunks_exact(self.size.max(1)).map(number)
    }

    pub fn get(&self, index: usize) -> Option<u64> {
        let start = index.checked_mul(self.size)?;
        let end = start.checked_add(self.size)?;
        self.bytes.get(start..end).map(number)
    }
}

/// Um inteiro sem sinal, big-endian. Só com oito bytes ou menos.
fn number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |total, byte| (total << 8) | u64::from(*byte))
}

impl<'a> Binary<'a> {
    pub fn recognises(data: &[u8]) -> bool {
        data.starts_with(MAGIC)
    }

    /// `None` se não for uma property list binária, ou se o fim dela não fizer sentido.
    pub fn open(data: &'a [u8]) -> Option<Self> {
        if !Self::recognises(data) {
            return None;
        }
        let end = data.len().checked_sub(TRAILER)?;
        let trailer = data.get(end..)?;
        let size = |at: usize| {
            let size = usize::from(*trailer.get(at)?);
            (1..=8).contains(&size).then_some(size)
        };
        let word = |at: usize| trailer.get(at..at + 8).map(number);
        let list = Self {
            data,
            table: usize::try_from(word(24)?).ok()?,
            offset_size: size(6)?,
            reference_size: size(7)?,
            count: word(8)?,
            top: word(16)?,
        };
        let table = usize::try_from(list.count)
            .ok()?
            .checked_mul(list.offset_size)?
            .checked_add(list.table)?;
        (table <= end && list.top < list.count).then_some(list)
    }

    pub fn top(&self) -> u64 {
        self.top
    }

    /// O objeto com este número. `None` se não existir ou se não se conseguir ler.
    pub fn get(&self, reference: u64) -> Option<Node<'a>> {
        if reference >= self.count {
            return None;
        }
        let at = usize::try_from(reference)
            .ok()?
            .checked_mul(self.offset_size)?
            .checked_add(self.table)?;
        let start = self.data.get(at..at.checked_add(self.offset_size)?)?;
        let start = usize::try_from(number(start)).ok()?;
        // Os objetos estão todos antes da tabela.
        let body = self.data.get(..self.table)?.get(start..)?;
        let (&marker, body) = body.split_first()?;
        let low = usize::from(marker & 0x0f);
        let fixed = |size: usize| body.get(..size);
        Some(match marker >> 4 {
            0x0 => match marker {
                0x00 => Node::Null,
                0x08 => Node::Bool(false),
                0x09 => Node::Bool(true),
                _ => return None,
            },
            0x1 => Node::Int(match low {
                // Só os de oito bytes têm sinal.
                0..=2 => i128::from(number(fixed(1 << low)?)),
                3 => i128::from(i64::from_be_bytes(fixed(8)?.try_into().ok()?)),
                4 => i128::from_be_bytes(fixed(16)?.try_into().ok()?),
                _ => return None,
            }),
            0x2 => match low {
                2 => Node::Real(f64::from(f32::from_be_bytes(fixed(4)?.try_into().ok()?))),
                3 => Node::Real(f64::from_be_bytes(fixed(8)?.try_into().ok()?)),
                _ => return None,
            },
            0x3 if low == 3 => Node::Date(f64::from_be_bytes(fixed(8)?.try_into().ok()?)),
            0x4 => {
                let (length, body) = length(low, body)?;
                Node::Data(body.get(..length)?)
            }
            0x5 => {
                let (length, body) = length(low, body)?;
                Node::Ascii(body.get(..length)?)
            }
            0x6 => {
                let (length, body) = length(low, body)?;
                Node::Utf16(body.get(..length.checked_mul(2)?)?)
            }
            0x8 if low < 8 => Node::Uid(number(fixed(low + 1)?)),
            0xa | 0xc => {
                let (length, body) = length(low, body)?;
                Node::Array(self.references(body, length)?)
            }
            0xd => {
                let (length, body) = length(low, body)?;
                let keys = self.references(body, length)?;
                let values = self.references(body.get(keys.bytes.len()..)?, length)?;
                Node::Dict { keys, values }
            }
            _ => return None,
        })
    }

    fn references(&self, body: &'a [u8], count: usize) -> Option<References<'a>> {
        Some(References {
            bytes: body.get(..count.checked_mul(self.reference_size)?)?,
            size: self.reference_size,
        })
    }

    /// O valor de uma chave de um dicionário. As chaves de que se precisa são todas em ASCII.
    pub fn value(&self, dict: Node<'a>, key: &str) -> Option<Node<'a>> {
        let Node::Dict { keys, values } = dict else {
            return None;
        };
        let index = keys
            .iter()
            .position(|found| self.get(found) == Some(Node::Ascii(key.as_bytes())))?;
        self.get(values.get(index)?)
    }
}

/// O tamanho de um objeto e o que se segue. Os grandes trazem-no num inteiro à parte.
fn length(low: usize, body: &[u8]) -> Option<(usize, &[u8])> {
    if low != 0x0f {
        return Some((low, body));
    }
    let (&marker, body) = body.split_first()?;
    let power = marker & 0x0f;
    if marker >> 4 != 1 || power > 3 {
        return None;
    }
    let (size, body) = body.split_at_checked(1 << power)?;
    Some((usize::try_from(number(size)).ok()?, body))
}
