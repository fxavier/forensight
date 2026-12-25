//! Recuperação de registos em espaço livre. Tudo o que sai daqui é `Recovered`, nunca vivo.
use crate::raw::{Enc, Slot, be16, record, serial_len, text, varint};
use crate::schema::{Aff, Col};
use crate::{Ctx, Meta, Origin, Sink, Table, Warn, analyze::emit};

/// Colunas de todas as tabelas juntas. Mais do que isto não vem de uma aplicação, e gastava a memória.
const MAX_ALL_COLUMNS: usize = 200_000;

/// Quantas colunas se conferem de uma vez contra todas as tabelas.
const PREFIX: usize = 16;
/// Tipos de valor de um registo: nulo, inteiro, real, binário e texto. O exemplo de cada um serve a `fits`.
const CLASSES: [u64; 5] = [0, 1, 7, 12, 13];

fn class(serial: u64) -> Option<usize> {
    match serial {
        0 => Some(0),
        1..=6 | 8 | 9 => Some(1),
        7 => Some(2),
        10 | 11 => None,
        n if n % 2 == 0 => Some(3),
        _ => Some(4),
    }
}

/// As colunas gravadas, pela ordem em que estão no registo.
struct Shape {
    table: u32,
    stored: Vec<(Aff, bool)>,
    /// As linhas mais antigas podem ter só estas: o resto pode ter sido acrescentado depois.
    least: usize,
}

impl Shape {
    fn accepts(&self, slots: &[Slot], work: &mut u64) -> bool {
        (self.least..=self.stored.len()).contains(&slots.len())
            && slots.iter().zip(&self.stored).all(|(s, (aff, alias))| {
                *work += 1;
                fits(s.serial, *aff, *alias)
            })
    }
}

impl Shape {
    /// Um valor numa coluna que aceita tudo não prova que se leu no sítio certo: um texto verdadeiro lido a
    /// partir do meio também lá cabe. Só chega com outros dois nas colunas de um só tipo.
    fn convinces(&self, slots: &[Slot]) -> bool {
        let values = slots.iter().zip(&self.stored);
        let count = |loose: bool| {
            let of = |(s, (aff, _)): &(&Slot, &(Aff, bool))| {
                s.serial != 0 && matches!(aff, Aff::Blob | Aff::Num) == loose
            };
            values.clone().filter(of).count()
        };
        count(true) == 0 || count(false) >= 2
    }
}

/// A que tabela pertence um registo.
#[derive(Clone, Copy)]
enum Owner {
    One(u32),
    /// Serve em mais do que uma: não se escolhe.
    Many,
}

impl Owner {
    fn table(self) -> Option<u32> {
        match self {
            Owner::One(table) => Some(table),
            Owner::Many => None,
        }
    }
}

/// Memória de trabalho da procura.
#[derive(Default)]
struct Scan {
    slots: Vec<Slot>,
    /// Um bit por cada `Shape` que ainda serve.
    left: Vec<u64>,
    /// Onde acaba o cabeçalho com cada número de colunas possível, em `beheaded`.
    ends: Vec<(usize, usize)>,
    work: u64,
}

/// As tabelas anunciadas, pelo seu número.
#[derive(Default)]
pub struct Layouts {
    columns: Vec<Option<Vec<Col>>>,
    shapes: Vec<Shape>,
    /// Para cada uma das primeiras colunas e cada tipo de valor, um bit por `Shape` que o aceita ali.
    /// Quase todos os bytes de um texto param aqui, ao fim de poucas colunas.
    prefix: [[Vec<u64>; CLASSES.len()]; PREFIX],
    total: usize,
}

impl Layouts {
    /// Anuncia a tabela e dá-lhe o número seguinte. Nas `WITHOUT ROWID` não se procuram apagados.
    pub fn add<S: Sink>(
        &mut self,
        name: &str,
        previous: bool,
        mut columns: Option<Vec<Col>>,
        index: bool,
        cx: &mut Ctx<'_, S>,
    ) -> u32 {
        let table = self.columns.len() as u32;
        let count = columns.as_ref().map_or(0, Vec::len);
        let too_many = self.total + count > MAX_ALL_COLUMNS;
        if too_many {
            columns = None;
        } else {
            self.total += count;
        }
        match &columns {
            Some(columns) => cx.sink.table(Table {
                name,
                previous,
                columns: Some(&mut columns.iter().map(|c| c.name.as_str())),
            }),
            None => cx.sink.table(Table {
                name,
                previous,
                columns: None,
            }),
        }
        if columns.is_none() {
            cx.enter(Some(table));
            let kind = if too_many {
                Warn::SchemaTooLarge
            } else {
                Warn::SchemaNotInterpreted
            };
            cx.warn(kind, 0, count as u64);
            cx.enter(None);
        }
        if let (Some(columns), false) = (&mut columns, index) {
            // Estas tabelas do próprio SQLite não declaram tipos, mas sabe-se o que guardam. Sem isto,
            // qualquer registo com duas ou três colunas podia ser delas.
            let known: &[Aff] = match name {
                "sqlite_sequence" => &[Aff::Text, Aff::Int],
                "sqlite_stat1" => &[Aff::Text; 3],
                _ => &[],
            };
            columns
                .iter_mut()
                .zip(known)
                .for_each(|(c, aff)| c.aff = *aff);
            let mut stored: Vec<_> = columns
                .iter()
                .filter_map(|c| Some((c.phys?, (c.aff, c.alias), c.addable)))
                .collect();
            stored.sort_by_key(|c| c.0);
            // Às tabelas do próprio SQLite não se acrescentam colunas.
            let fixed = !known.is_empty();
            let least = stored
                .iter()
                .rposition(|c| fixed || !c.2)
                .map_or(1, |i| i + 1);
            let stored: Vec<_> = stored.into_iter().map(|c| c.1).collect();
            let (word, bit) = (self.shapes.len() / 64, 1u64 << (self.shapes.len() % 64));
            for (i, by_class) in self.prefix.iter_mut().enumerate() {
                for (bits, example) in by_class.iter_mut().zip(CLASSES) {
                    bits.resize(word + 1, 0);
                    let accepted = stored.get(i).is_some_and(|(a, al)| fits(example, *a, *al));
                    if let (true, Some(w)) = (accepted, bits.last_mut()) {
                        *w |= bit;
                    }
                }
            }
            self.shapes.push(Shape {
                table,
                stored,
                least,
            });
        }
        self.columns.push(columns);
        table
    }

    /// Quantos valores tem, no máximo, um registo desta tabela.
    pub fn stored(&self, table: u32) -> Option<usize> {
        let columns = self.columns(table)?;
        Some(columns.iter().filter(|c| c.phys.is_some()).count())
    }

    pub fn columns(&self, table: u32) -> Option<&[Col]> {
        self.columns.get(table as usize)?.as_deref()
    }

    /// Junta o valor da coluna `i` ao que já se sabe. `false` se nenhuma tabela servir.
    fn narrow(&self, i: usize, serial: u64, scan: &mut Scan) -> bool {
        let Some(by_class) = self.prefix.get(i) else {
            return true;
        };
        let Some(bits) = class(serial).and_then(|c| by_class.get(c)) else {
            return false;
        };
        scan.work += bits.len() as u64;
        if i == 0 {
            scan.left.clear();
            scan.left.extend_from_slice(bits);
        } else {
            scan.left.iter_mut().zip(bits).for_each(|(l, b)| *l &= b);
        }
        scan.left.iter().any(|w| *w != 0)
    }

    fn left<'a>(&'a self, left: &'a [u64]) -> impl Iterator<Item = &'a Shape> {
        left.iter().enumerate().flat_map(move |(i, word)| {
            let mut word = *word;
            let bits = std::iter::from_fn(move || {
                let bit = word.trailing_zeros() as usize;
                word &= word.checked_sub(1)?;
                Some(bit)
            });
            bits.filter_map(move |b| self.shapes.get(i * 64 + b))
        })
    }

    /// As tabelas onde cabe um registo que já passou por `narrow`.
    fn owner(&self, scan: &mut Scan) -> Option<Owner> {
        let Scan {
            slots, left, work, ..
        } = scan;
        *work += left.len() as u64;
        let mut tables = self.left(left).filter(|s| s.accepts(slots, work));
        let first = tables.next()?.table;
        Some(tables.next().map_or(Owner::One(first), |_| Owner::Many))
    }

    /// O mesmo, para um registo lido de outra maneira.
    fn owner_of(&self, scan: &mut Scan) -> Option<Owner> {
        for i in 0..scan.slots.len().min(PREFIX) {
            let serial = scan.slots.get(i)?.serial;
            if !self.narrow(i, serial, scan) {
                return None;
            }
        }
        self.owner(scan)
    }
}

/// Uma página onde se procuram apagados.
pub struct Page<'a> {
    pub bytes: &'a [u8],
    pub number: u32,
    pub usable: usize,
    pub enc: Enc,
    /// A tabela a que a página pertence hoje. Pode guardar restos de outra.
    pub own: Option<u32>,
    /// Um tronco da freelist: o princípio da página foi apagado, e não se sabe o que ela era.
    pub trunk: bool,
}

impl Page<'_> {
    /// Uma entrada de um índice pode ter a forma de uma linha. Se a página pode ter sido de um índice, não
    /// se diz que é de uma tabela.
    fn may_be_index(&self, o: usize, size: Option<usize>, rowid: Option<i64>) -> bool {
        // Antes do cabeçalho, uma linha tem o tamanho e o rowid; uma entrada de índice, só o tamanho.
        let entry = size.is_some_and(|size| {
            (1..=4).any(|back| {
                let before = o.checked_sub(back).and_then(|p| varint(self.bytes, p));
                before == Some((size as u64, o))
            })
        });
        rowid.is_none()
            && (entry
                || self.trunk
                || self.own.is_none() && matches!(self.bytes.first(), Some(2 | 10)))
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
    let (mut chars, mut shifted, mut odd) = (0usize, 0usize, 0usize);
    for c in s.chars() {
        let n = u32::from(c);
        chars += 1;
        odd += usize::from((0x180..0x370).contains(&n));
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
    // Os ponteiros das células (0x0212, 0x02E9...) lidos como UTF-16 dão letras do alfabeto fonético.
    if odd * 2 > chars {
        return None;
    }
    Some(w)
}

fn slot(serial: u64) -> Option<Slot> {
    Some(Slot {
        serial,
        off: 0,
        len: serial_len(serial)?,
    })
}

/// Coloca os valores a partir de `at`, e devolve o fim do registo se houver razões para crer nele.
fn body(
    b: &[u8],
    at: usize,
    bonus: u32,
    enc: Enc,
    slots: &mut [Slot],
    work: &mut u64,
) -> Option<usize> {
    let mut end = at;
    for s in slots.iter_mut() {
        s.off = end;
        end = end.checked_add(s.len).filter(|e| *e <= b.len())?;
    }
    *work += slots.len() as u64;
    let mut evidence = bonus;
    for s in slots.iter() {
        evidence = evidence.saturating_add(match s.serial {
            n if n >= 13 && n % 2 == 1 => {
                *work += s.len as u64 / 4;
                10 + weight(b.get(s.off..s.off + s.len)?, enc)?
            }
            // Um nulo é um zero, e zeros há em todo o lado: não prova nada.
            0 | 12.. => 0,
            _ => 45,
        });
    }
    // Sem peso suficiente a coincidência de tipos não prova nada: preferimos não reportar.
    (evidence >= MIN_WEIGHT).then_some(end)
}

/// Um registo com o cabeçalho inteiro em `o`. O cabeçalho lê-se uma só vez, haja quantas tabelas houver.
fn intact(
    b: &[u8],
    o: usize,
    usable: usize,
    layouts: &Layouts,
    enc: Enc,
    scan: &mut Scan,
) -> Option<(usize, Owner)> {
    let (h, mut p) = varint(b, o)?;
    let end = o.checked_add(usize::try_from(h).ok()?)?;
    let mut room = b.len().checked_sub(end)?;
    scan.slots.clear();
    let mut widest = PREFIX;
    while p < end {
        let i = scan.slots.len();
        if i == PREFIX {
            let Scan { left, work, .. } = scan;
            *work += left.len() as u64;
            let left = layouts.left(left).inspect(|_| *work += 1);
            widest = left.map(|s| s.stored.len()).max().unwrap_or(0);
        }
        if i >= widest {
            return None;
        }
        let (serial, n) = varint(b, p)?;
        scan.work += 1;
        let slot = slot(serial)?;
        room = room.checked_sub(slot.len)?;
        if !layouts.narrow(i, serial, scan) {
            return None;
        }
        scan.slots.push(slot);
        p = n;
    }
    if p != end || scan.slots.is_empty() {
        return None;
    }
    let owner = layouts.owner(scan)?;
    let size: usize = scan.slots.iter().map(|s| s.len).sum();
    let last = end + size;
    // O tamanho e o rowid, se ainda lá estão; senão, o bloco livre onde a linha ficou, que começa 4 a 12
    // bytes antes (é o que eles ocupavam) e acaba com ela.
    let anchored = rowid_before(b, o, last - o).is_some()
        || (4..=12).any(|back| {
            let block = o.checked_sub(back - 4);
            block
                .and_then(|at| freeblock_end(b, at, usable))
                .is_some_and(|block| closes_block(b, last, block))
        });
    if !anchored {
        let Scan {
            slots, left, work, ..
        } = scan;
        let count = slots.len();
        *work += 9;
        // Sem nada disso, só se acredita com todas as colunas, e com valores que não caibam em qualquer uma.
        let convinces = |s: &Shape| {
            s.stored.len() == count && s.accepts(slots, work) && {
                *work += count as u64;
                s.convinces(slots)
            }
        };
        if !layouts.left(left).any(convinces) {
            return None;
        }
    }
    let end = body(b, end, 80, enc, &mut scan.slots, &mut scan.work)?;
    Some((end, owner))
}

/// Um registo que perdeu o tamanho do cabeçalho e, se `skip`, também o primeiro tipo. Sem esse tamanho não
/// se sabe quantas colunas tinha: a única prova é acabar onde acaba o bloco livre.
fn beheaded(
    b: &[u8],
    o: usize,
    block: usize,
    skip: bool,
    shape: &Shape,
    enc: Enc,
    scan: &mut Scan,
) -> Option<usize> {
    scan.slots.clear();
    scan.ends.clear();
    scan.work += 4;
    if skip {
        scan.slots.push(slot(0)?);
    }
    let mut p = o;
    for (aff, alias) in shape.stored.iter().skip(usize::from(skip)) {
        let Some((serial, n)) = varint(b, p) else {
            break;
        };
        scan.work += 1;
        let Some(slot) = slot(serial).filter(|_| fits(serial, *aff, *alias)) else {
            break;
        };
        scan.slots.push(slot);
        p = n;
        if scan.slots.len() >= shape.least {
            scan.ends.push((scan.slots.len(), p));
        }
    }
    let mut total: usize = scan.slots.iter().map(|s| s.len).sum();
    let mut found = None;
    while let Some((count, header)) = scan.ends.pop() {
        while scan.slots.len() > count {
            total -= scan.slots.pop().map_or(0, |s| s.len);
        }
        scan.work += 1;
        if closes_block(b, header.saturating_add(total), block) {
            found = body(b, header, 0, enc, &mut scan.slots, &mut scan.work);
            if found.is_some() {
                break;
            }
        }
    }
    found
}

/// Ao libertar uma célula, o SQLite escreve por cima dos seus 4 primeiros bytes: próximo bloco e tamanho.
/// Sem cabeçalho do registo, esta é a única âncora estrutural: exigimo-la.
/// Devolve o fim do bloco livre; barato, por isso corre antes de qualquer tentativa.
fn freeblock_end(b: &[u8], o: usize, usable: usize) -> Option<usize> {
    let at = o.checked_sub(4)?;
    let (next, size) = (usize::from(be16(b, at)?), usize::from(be16(b, at + 2)?));
    let end = at + size;
    // Um «próximo» abaixo de 0x80 é quase sempre uma letra em UTF-16: ali só há ponteiros de células.
    let next_fits = next == 0 || (next > at.max(0x7f) && next + 4 <= usable);
    (size > 4 && end <= b.len() && next_fits).then_some(end)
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
        // Um rowid igual ao tamanho confunde-se com uma entrada de índice, que só tem o tamanho.
        (p == size as u64 && m == o && r != p).then_some(r as i64)
    })
}

/// Procura em `start..end`.
fn region<S: Sink>(
    page: &Page<'_>,
    start: usize,
    end: usize,
    layouts: &Layouts,
    cx: &mut Ctx<'_, S>,
) {
    let Some(b) = page.bytes.get(..end) else {
        return;
    };
    let enc = page.enc;
    let mut scan = Scan::default();
    let mut other = Scan::default();
    let mut o = start;
    while o < end {
        scan.work = 4;
        let mut hit =
            intact(b, o, page.usable, layouts, enc, &mut scan).map(|(e, t)| (e, Some(e - o), t));
        if let (None, Some(block)) = (hit, freeblock_end(b, o, page.usable)) {
            // Numa página viva, só se cortam cabeçalhos da tabela dela: procurar também os das outras
            // inventava linhas. Os restos de outra tabela vêm de páginas libertadas, com o cabeçalho inteiro.
            let shapes = layouts.shapes.iter();
            for shape in shapes.filter(|s| page.own.is_none_or(|own| own == s.table)) {
                // O primeiro tipo também se perde, mas se for o alias do rowid é sempre nulo.
                let alias = shape.stored.len() > 2 && shape.stored.first().is_some_and(|c| c.1);
                let found = [false, true]
                    .into_iter()
                    .filter(|skip| !skip || alias)
                    .find_map(|skip| beheaded(b, o, block, skip, shape, enc, &mut other));
                scan.work += 1 + std::mem::take(&mut other.work);
                match (&mut hit, found) {
                    (None, Some(e)) => {
                        let owner = layouts.owner_of(&mut other).unwrap_or(Owner::Many);
                        std::mem::swap(&mut scan.slots, &mut other.slots);
                        hit = Some((e, None, owner));
                    }
                    // Também serve noutra tabela, talvez lido de outra maneira.
                    (Some(hit), Some(_)) => hit.2 = Owner::Many,
                    _ => {}
                }
            }
        }
        if !cx.recovery_step(scan.work) {
            return;
        }
        let Some((e, size, owner)) = hit else {
            o += 1;
            continue;
        };
        let rowid = size.and_then(|s| rowid_before(b, o, s));
        let next = e.max(o + 1);
        let bytes = b.get(o..e).unwrap_or_default();
        if !cx.known.tells(rowid, bytes.len(), bytes) {
            o = next;
            continue;
        }
        let m = Meta {
            origin: Origin::Recovered,
            table: owner.table().filter(|_| !page.may_be_index(o, size, rowid)),
            rowid,
            page: page.number,
            offset: o as u16,
            truncated: false,
            version: cx.known.version(),
        };
        emit(&m, b, &scan.slots, layouts, enc, cx);
        o = next;
    }
}

/// Zonas não ocupadas por células numa folha de tabela.
fn gaps<S: Sink>(
    page: &Page<'_>,
    hdr: usize,
    ncell: usize,
    layouts: &Layouts,
    cx: &mut Ctx<'_, S>,
) {
    if !cx.recovery_step(ncell as u64) {
        return;
    }
    let (b, usable) = (page.bytes, page.usable);
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(ncell);
    for i in 0..ncell {
        let Some(o) = be16(b, hdr + 8 + 2 * i).map(usize::from) else {
            continue;
        };
        let Some((p, n)) = varint(b, o) else {
            continue;
        };
        let Some((_, n)) = varint(b, n) else {
            continue;
        };
        let Ok(p) = usize::try_from(p) else { continue };
        let (l, has) = crate::btree::local(p, usable, false);
        spans.push((
            o,
            n.saturating_add(l).saturating_add(if has { 4 } else { 0 }),
        ));
    }
    spans.sort_unstable();
    let mut at = hdr + 8 + 2 * ncell;
    for (s, e) in spans.into_iter().chain([(usable, usable)]) {
        if s > at + 4 && b.get(at..s).is_some_and(|z| z.iter().any(|x| *x != 0)) {
            region(page, at, s, layouts, cx);
        }
        at = at.max(e);
    }
}

/// Página de uma tabela viva. Uma folha que encheu passa a página interior, e guarda no meio as linhas que
/// tinha.
pub fn live_page<S: Sink>(
    page: &Page<'_>,
    hdr: usize,
    ncell: usize,
    layouts: &Layouts,
    cx: &mut Ctx<'_, S>,
) {
    if let Some(own) = page.own {
        cx.known.owned(page.number, own);
    }
    let b = page.bytes;
    let leaf = b.get(hdr) == Some(&13);
    let end = hdr + if leaf { 8 } else { 12 } + 2 * ncell;
    let content = be16(b, hdr + 5)
        .map_or(page.usable, |c| if c == 0 { 65536 } else { usize::from(c) })
        .min(page.usable);
    let fragmented = be16(b, hdr + 1) != Some(0) || b.get(hdr + 7) != Some(&0);
    if leaf && fragmented {
        gaps(page, hdr, ncell, layouts, cx);
    } else if b
        .get(end..content)
        .is_some_and(|z| z.iter().any(|x| *x != 0))
    {
        region(page, end, content, layouts, cx);
    }
}

/// Uma página como já foi. Só as de tabelas: numa de um índice, cada entrada parecia uma linha.
pub fn old_page<S: Sink>(page: &Page<'_>, layouts: &Layouts, cx: &mut Ctx<'_, S>) {
    match page.bytes.first() {
        Some(13) => free_page(page, None, layouts, cx),
        Some(5) => {
            let most = (page.usable - 12) / 2;
            let ncell = be16(page.bytes, 3).map_or(0, usize::from).min(most);
            live_page(page, 0, ncell, layouts, cx);
        }
        _ => {}
    }
}

/// Página da freelist: primeiro as células ainda referenciadas, depois o resto.
pub fn free_page<S: Sink>(
    page: &Page<'_>,
    trunk_leaves: Option<usize>,
    layouts: &Layouts,
    cx: &mut Ctx<'_, S>,
) {
    let (b, usable) = (page.bytes, page.usable);
    if let Some(n) = trunk_leaves {
        return region(page, (8 + 4 * n).min(usable), usable, layouts, cx);
    }
    let ncell = be16(b, 3).map_or(0, usize::from);
    if b.first() != Some(&13) || 8 + 2 * ncell > usable {
        return region(page, 0, usable, layouts, cx);
    }
    let mut scan = Scan::default();
    // Células válidas não se sobrepõem. Sem isto, mil ponteiros para o mesmo registo davam mil linhas.
    let mut room = usable;
    for i in 0..ncell {
        let Some(o) = be16(b, 8 + 2 * i).map(usize::from) else {
            continue;
        };
        let cell = varint(b, o).and_then(|(p, n)| {
            let (r, n) = varint(b, n)?;
            let p = usize::try_from(p).ok()?;
            let (l, has) = crate::btree::local(p, usable, false);
            let payload = b.get(n..n.checked_add(l)?)?;
            Some((p, r as i64, payload, has, n - o + l))
        });
        if !cx.recovery_step(1) {
            return;
        }
        let Some((p, rowid, payload, truncated, size)) = cell else {
            continue;
        };
        let Some(left) = room.checked_sub(size) else {
            cx.warn(Warn::CellsOverlap, page.number, i as u64);
            break;
        };
        room = left;
        if !cx.known.tells(Some(rowid), p, payload) {
            continue;
        }
        let read = record(payload, p, &mut scan.slots).is_some();
        // Muitos ponteiros podem apontar para o mesmo cabeçalho enorme.
        if !cx.recovery_step(scan.slots.len() as u64) {
            return;
        }
        if !read || scan.slots.is_empty() {
            continue;
        }
        scan.work = 0;
        // Não se usa a tabela que tem a página hoje: esta versão pode ser de quando era de outra.
        let owner = layouts.owner_of(&mut scan);
        if !cx.recovery_step(scan.work) {
            return;
        }
        let m = Meta {
            origin: Origin::Recovered,
            table: owner.and_then(Owner::table),
            rowid: Some(rowid),
            page: page.number,
            offset: o as u16,
            truncated,
            version: cx.known.version(),
        };
        emit(&m, payload, &scan.slots, layouts, page.enc, cx);
    }
    gaps(page, 0, ncell, layouts, cx);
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
