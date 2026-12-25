//! Leituras primitivas com limites verificados.
use crate::Value;
use std::borrow::Cow;

pub fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        b.get(o..o.checked_add(2)?)?.try_into().ok()?,
    ))
}
pub fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        b.get(o..o.checked_add(4)?)?.try_into().ok()?,
    ))
}
pub fn varint(b: &[u8], o: usize) -> Option<(u64, usize)> {
    let mut v = 0u64;
    let mut p = o;
    for _ in 0..8 {
        let x = *b.get(p)?;
        p = p.checked_add(1)?;
        v = (v << 7) | u64::from(x & 0x7f);
        if x < 0x80 {
            return Some((v, p));
        }
    }
    let x = *b.get(p)?;
    Some(((v << 8) | u64::from(x), p.checked_add(1)?))
}

#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub serial: u64,
    pub off: usize,
    pub len: usize,
}

pub fn serial_len(s: u64) -> Option<usize> {
    Some(match s {
        0 | 8 | 9 => 0,
        1..=4 => s as usize,
        5 => 6,
        6 | 7 => 8,
        10 | 11 => return None,
        _ => usize::try_from((s - 12) / 2).ok()?,
    })
}

/// Descodifica o cabeçalho de um registo. Falha se o corpo não couber em `declared`, ou se tiver mais
/// colunas do que uma tabela pode ter.
pub fn record(p: &[u8], declared: usize, out: &mut Vec<Slot>) -> Option<()> {
    out.clear();
    let (h, mut o) = varint(p, 0)?;
    let h = usize::try_from(h).ok()?;
    if h > declared || h < o {
        return None;
    }
    let mut body = h;
    while o < h {
        let (s, n) = varint(p, o)?;
        if n > h || out.len() >= crate::MAX_COLUMNS {
            return None;
        }
        o = n;
        let len = serial_len(s)?;
        let end = body.checked_add(len)?;
        if end > declared {
            return None;
        }
        out.push(Slot {
            serial: s,
            off: body,
            len,
        });
        body = end;
    }
    Some(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enc {
    Utf8,
    Utf16Le,
    Utf16Be,
}

pub fn text(b: &[u8], enc: Enc) -> Cow<'_, [u8]> {
    if enc == Enc::Utf8 {
        return Cow::Borrowed(b);
    }
    let units = b.as_chunks::<2>().0.iter().map(|pair| match enc {
        Enc::Utf16Le => u16::from_le_bytes(*pair),
        _ => u16::from_be_bytes(*pair),
    });
    Cow::Owned(
        char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>()
            .into_bytes(),
    )
}

/// `real`: a coluna tem afinidade REAL e o inteiro gravado é uma otimização de espaço.
pub fn value<'a>(p: &'a [u8], s: &Slot, enc: Enc, real: bool) -> Value<'a> {
    let Some(b) = s.off.checked_add(s.len).and_then(|e| p.get(s.off..e)) else {
        return Value::Absent;
    };
    let int = |b: &[u8]| {
        let neg = b.first().is_some_and(|x| x & 0x80 != 0);
        b.iter()
            .fold(if neg { -1i64 } else { 0 }, |a, x| (a << 8) | i64::from(*x))
    };
    let num = |i: i64| {
        if real {
            Value::Real(i as f64)
        } else {
            Value::Int(i)
        }
    };
    match s.serial {
        0 => Value::Null,
        1..=6 => num(int(b)),
        7 => Value::Real(f64::from_bits(int(b) as u64)),
        8 => num(0),
        9 => num(1),
        n if n % 2 == 0 => Value::Blob(b),
        _ => Value::Text(text(b, enc)),
    }
}
