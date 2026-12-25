//! Recuperação de registos em espaço livre. Tudo o que sai daqui é `Recovered`, nunca vivo.
use crate::raw::{Enc, Slot, be16, record, serial_len, text, varint};
use crate::schema::{Aff, Col};
use crate::{Ctx, Meta, Origin, Sink, analyze::emit};

pub struct Template {
    pub table: String,
    pub cols: Vec<Col>,
    /// Colunas por ordem física: (afinidade, alias de rowid)
    pub phys: Vec<(Aff, bool)>,
}

impl Template {
    pub fn new(table: String, cols: Vec<Col>) -> Self {
        let n = cols.iter().filter(|c| c.phys.is_some()).count();
        let phys = (0..n)
            .filter_map(|i| {
                cols.iter()
                    .find(|c| c.phys == Some(i))
                    .map(|c| (c.aff, c.alias))
            })
            .collect();
        Template { table, cols, phys }
    }
    pub fn accepts(&self, slots: &[Slot]) -> bool {
        slots.len() == self.phys.len()
            && slots
                .iter()
                .zip(&self.phys)
                .all(|(s, (a, al))| fits(s.serial, *a, *al))
    }
}

fn fits(s: u64, a: Aff, alias: bool) -> bool {
    if alias {
        return s == 0;
    }
    match a {
        _ if s == 0 => true,
        Aff::Int => matches!(s, 1..=6 | 8 | 9),
        Aff::Text => s >= 13 && s % 2 == 1,
        Aff::Real => matches!(s, 1..=9),
        Aff::Blob | Aff::Num => !matches!(s, 10 | 11),
    }
}

/// Peso mínimo, em décimos de bit, para aceitar um registo sem ponteiro que o confirme.
/// 44 bits: em 64 GiB de bytes aleatórios espera-se menos de 0,01 coincidências.
const MIN_WEIGHT: u32 = 440;

/// Quão improvável é este texto surgir de bytes aleatórios (décimos de bit). `None` se não for plausível.
fn weight(b: &[u8], enc: Enc) -> Option<u32> {
    let t = text(b, enc);
    let s = std::str::from_utf8(&t).ok()?;
    let mut w = 0u32;
    let mut script = 0u8;
    let (mut chars, mut shifted) = (0usize, 0usize);
    for c in s.chars() {
        let n = u32::from(c);
        chars += 1;
        shifted += usize::from(n & 0xff == 0 && (0x20..0x7f).contains(&(n >> 8)));
        if (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || matches!(n, 0xE000..=0xF8FF | 0xFFF0..=0xFFFF)
        {
            return None;
        }
        let class = match n {
            0..=0x24F | 0x2000..=0x206F => 0,
            0x250..=0x5FF => 1,
            0x600..=0x8FF => 2,
            0x900..=0x1FFF => 3,
            0x2E80..=0x9FFF | 0xFF00..=0xFFEF => 4,
            0xAC00..=0xD7FF => 5,
            0x1F000..=0x1FFFF => 0,
            _ => 6,
        };
        // Mistura de sistemas de escrita é a assinatura de bytes aleatórios lidos como UTF-16.
        if class != 0 && script != 0 && class != script {
            return None;
        }
        script = script.max(class);
        let bits = if enc == Enc::Utf8 {
            match c.len_utf8() {
                1 if c.is_ascii_alphanumeric() || c == ' ' => 20,
                1 => 14,
                2 => 50,
                3 => 80,
                _ => 110,
            }
        } else {
            match class {
                0 if n >= 0x10000 => 100,
                0 => 65,
                4 => 12,
                5 => 25,
                _ => 30,
            }
        };
        w = w.saturating_add(bits);
    }
    // UTF-16 lido com um byte de desvio transforma "cha" em «挀栀愀»: letras de U+2000 a U+7E00 em que o
    // segundo byte é zero. Num texto verdadeiro são raras; em maioria, denunciam o desvio.
    if enc != Enc::Utf8 && shifted > 1 && shifted * 2 > chars {
        return None;
    }
    Some(w)
}

/// Tenta ler `n` tipos em `o`, seguidos do corpo. Devolve o fim do registo.
fn attempt(
    b: &[u8],
    o: usize,
    skip: usize,
    bonus: u32,
    t: &Template,
    enc: Enc,
    out: &mut Vec<Slot>,
) -> Option<usize> {
    out.clear();
    out.extend((0..skip).map(|_| Slot {
        serial: 0,
        off: 0,
        len: 0,
    }));
    let mut p = o;
    for (a, al) in t.phys.iter().skip(skip) {
        let (s, n) = varint(b, p)?;
        if !fits(s, *a, *al) {
            return None;
        }
        out.push(Slot {
            serial: s,
            off: 0,
            len: serial_len(s)?,
        });
        p = n;
    }
    let (mut evidence, mut body) = (bonus, p);
    for s in out.iter_mut().skip(skip) {
        s.off = body;
        body = body.checked_add(s.len)?;
        let v = b.get(s.off..body)?;
        evidence += match s.serial {
            n if n >= 13 && n % 2 == 1 => 10 + weight(v, enc)?,
            n if n >= 12 => 0,
            _ => 45,
        };
    }
    // Sem peso suficiente a coincidência de tipos não prova nada: preferimos não reportar.
    (evidence >= MIN_WEIGHT).then_some(body)
}

/// Ao libertar uma célula, o SQLite escreve por cima dos seus 4 primeiros bytes: próximo bloco e tamanho.
/// Sem cabeçalho do registo, esta é a única âncora estrutural: exigimo-la.
/// Devolve o fim do bloco livre; barato, por isso corre antes de qualquer tentativa.
fn freeblock_end(b: &[u8], o: usize) -> Option<usize> {
    let at = o.checked_sub(4)?;
    let (next, size) = (usize::from(be16(b, at)?), usize::from(be16(b, at + 2)?));
    let end = at + size;
    (size > 4 && end <= b.len() && (next == 0 || next > at)).then_some(end)
}

/// O registo tem de terminar onde o bloco termina. Em blocos fundidos, o que se segue é o cabeçalho
/// antigo do bloco vizinho, que termina no mesmo sítio. O SQLite absorve até 3 bytes de fragmento.
/// Só `tamanho <= bloco` não chega: em páginas de 64 KiB qualquer texto ASCII o satisfaz.
fn closes_block(b: &[u8], e: usize, end: usize) -> bool {
    e <= end
        && (end - e <= 3
            || (e..=e + 3)
                .any(|n| be16(b, n + 2).is_some_and(|s| s >= 4 && n + usize::from(s) == end)))
}

/// Se os bytes anteriores ao cabeçalho forem um `payload` e um rowid coerentes, recupera o rowid.
fn rowid_before(b: &[u8], o: usize, size: usize) -> Option<i64> {
    (2..=12usize).find_map(|back| {
        let (p, n) = varint(b, o.checked_sub(back)?)?;
        let (r, m) = varint(b, n)?;
        (p == size as u64 && m == o).then_some(r as i64)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn region<S: Sink>(
    page: &[u8],
    start: usize,
    end: usize,
    enc: Enc,
    pgno: u32,
    ts: &[&Template],
    cx: &mut Ctx<'_, S>,
) {
    let Some(b) = page.get(..end) else { return };
    let mut slots = Vec::new();
    let mut o = start;
    'scan: while o < end {
        if !cx.step(ts.len() as u64 + 1) {
            return;
        }
        let block = freeblock_end(b, o);
        for t in ts {
            // 1) cabeçalho intacto; 2) tamanho do cabeçalho perdido; 3) também o 1.º tipo, se for alias (sempre NULL).
            let intact = varint(b, o)
                .filter(|(h, n)| {
                    *h >= (n - o + t.phys.len()) as u64 && *h <= (n - o + 9 * t.phys.len()) as u64
                })
                .and_then(|(h, n)| {
                    let e = attempt(b, n, 0, 80, t, enc, &mut slots)?;
                    let first = slots.first()?.off;
                    (first.checked_sub(o)? as u64 == h).then_some((e, Some(e - o)))
                });
            let hit = intact
                .or_else(|| {
                    let end = block?;
                    let e = attempt(b, o, 0, 0, t, enc, &mut slots)?;
                    closes_block(b, e, end).then_some((e, None))
                })
                .or_else(|| {
                    let first_alias = t.phys.len() > 2 && t.phys.first().is_some_and(|c| c.1);
                    if !first_alias {
                        return None;
                    }
                    let end = block?;
                    let e = attempt(b, o, 1, 0, t, enc, &mut slots)?;
                    closes_block(b, e, end).then_some((e, None))
                });
            if let Some((e, size)) = hit {
                let rowid = size.and_then(|s| rowid_before(b, o, s));
                let m = Meta {
                    origin: Origin::Recovered,
                    table: &t.table,
                    rowid,
                    page: pgno,
                    offset: o as u16,
                    truncated: false,
                };
                emit(&m, b, &slots, Some(&t.cols), enc, cx);
                cx.step((e - o) as u64 / 8);
                o = e.max(o + 1);
                continue 'scan;
            }
        }
        o += 1;
    }
}

/// Zonas não ocupadas por células numa folha de tabela.
#[allow(clippy::too_many_arguments)]
pub fn gaps<S: Sink>(
    page: &[u8],
    hdr: usize,
    ncell: usize,
    usable: usize,
    enc: Enc,
    pgno: u32,
    ts: &[&Template],
    cx: &mut Ctx<'_, S>,
) {
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(ncell);
    for i in 0..ncell {
        let Some(o) = be16(page, hdr + 8 + 2 * i).map(usize::from) else {
            continue;
        };
        let Some((p, n)) = varint(page, o) else {
            continue;
        };
        let Some((_, n)) = varint(page, n) else {
            continue;
        };
        let Ok(p) = usize::try_from(p) else { continue };
        let (l, has) = crate::btree::local(p, usable, false);
        spans.push((
            o,
            n.saturating_add(l).saturating_add(if has { 4 } else { 0 }),
        ));
    }
    if !cx.step(ncell as u64) {
        return;
    }
    spans.sort_unstable();
    let mut at = hdr + 8 + 2 * ncell;
    for (s, e) in spans.into_iter().chain([(usable, usable)]) {
        if s > at + 4 && page.get(at..s).is_some_and(|z| z.iter().any(|x| *x != 0)) {
            region(page, at, s, enc, pgno, ts, cx);
        }
        at = at.max(e);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn live_page<S: Sink>(
    page: &[u8],
    hdr: usize,
    ncell: usize,
    usable: usize,
    enc: Enc,
    pgno: u32,
    t: &Template,
    cx: &mut Ctx<'_, S>,
) {
    let end = hdr + 8 + 2 * ncell;
    let content =
        be16(page, hdr + 5).map_or(usable, |c| if c == 0 { 65536 } else { usize::from(c) });
    let fragmented = be16(page, hdr + 1) != Some(0) || page.get(hdr + 7) != Some(&0);
    if fragmented {
        gaps(page, hdr, ncell, usable, enc, pgno, &[t], cx);
    } else if page
        .get(end..content.min(usable))
        .is_some_and(|z| z.iter().any(|x| *x != 0))
    {
        region(page, end, content.min(usable), enc, pgno, &[t], cx);
    }
}

/// Página da freelist: primeiro as células ainda referenciadas, depois o resto.
pub fn free_page<S: Sink>(
    page: &[u8],
    trunk_leaves: Option<usize>,
    usable: usize,
    enc: Enc,
    pgno: u32,
    ts: &[&Template],
    cx: &mut Ctx<'_, S>,
) {
    if let Some(n) = trunk_leaves {
        return region(page, (8 + 4 * n).min(usable), usable, enc, pgno, ts, cx);
    }
    let ncell = be16(page, 3).map_or(0, usize::from);
    if page.first() != Some(&13) || 8 + 2 * ncell > usable {
        return region(page, 0, usable, enc, pgno, ts, cx);
    }
    let mut slots = Vec::new();
    for i in 0..ncell {
        if !cx.step(1) {
            return;
        }
        let Some(o) = be16(page, 8 + 2 * i).map(usize::from) else {
            continue;
        };
        let cell = varint(page, o).and_then(|(p, n)| {
            let (r, n) = varint(page, n)?;
            let p = usize::try_from(p).ok()?;
            let (l, has) = crate::btree::local(p, usable, false);
            Some((p, r as i64, page.get(n..n.checked_add(l)?)?, has))
        });
        let Some((p, rowid, payload, truncated)) = cell else {
            continue;
        };
        if record(payload, p, &mut slots).is_none()
            || slots.is_empty()
            || !cx.step(payload.len() as u64 / 16)
        {
            continue;
        }
        let t = ts.iter().find(|t| t.accepts(&slots));
        let m = Meta {
            origin: Origin::Recovered,
            table: t.map_or("?", |t| &t.table),
            rowid: Some(rowid),
            page: pgno,
            offset: o as u16,
            truncated,
        };
        emit(&m, payload, &slots, t.map(|t| t.cols.as_slice()), enc, cx);
    }
    gaps(page, 0, ncell, usable, enc, pgno, ts, cx);
}

#[cfg(test)]
mod tests {
    use super::weight;
    use crate::raw::Enc;

    #[test]
    fn utf16_read_one_byte_off_is_not_text() {
        let bytes: Vec<u8> = "chamada tete"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(weight(&bytes, Enc::Utf16Le).is_some());
        assert_eq!(
            weight(
                bytes.get(1..bytes.len() - 1).unwrap_or_default(),
                Enc::Utf16Le
            ),
            None
        );
        let chinese: Vec<u8> = "你好，明天见"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(weight(&chinese, Enc::Utf16Le).is_some());
    }
}
