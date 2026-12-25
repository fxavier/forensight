//! Percurso ordenado de b-trees sem recursão, com deteção de ciclos.
use crate::carve::{self, Layouts, Page};
use crate::raw::{be16, be32, varint};
use crate::view::{Bitmap, View};
use crate::{Ctx, ReadAt, Sink, Warn};

const MAX_DEPTH: usize = 24;

#[derive(Default)]
struct Level {
    pgno: u32,
    page: Vec<u8>,
    hdr: usize,
    ty: u8,
    ncell: usize,
    pos: usize,
    /// Células válidas não se sobrepõem: a soma dos tamanhos locais é limitada pela página.
    room: usize,
}

#[derive(Default)]
pub struct Cell {
    pub rowid: Option<i64>,
    pub payload: Vec<u8>,
    pub declared: usize,
    pub page: u32,
    pub offset: u16,
}
impl Cell {
    pub fn truncated(&self) -> bool {
        self.payload.len() < self.declared
    }
}

pub struct Cursor<'t> {
    pub index: bool,
    levels: Vec<Level>,
    spare: Vec<Level>,
    ovfl: Vec<u8>,
    /// Procurar também apagados, e a tabela a que a árvore pertence.
    carve: Option<(&'t Layouts, u32)>,
}

/// Bytes guardados na própria página e se existe cadeia de overflow.
pub fn local(p: usize, usable: usize, index: bool) -> (usize, bool) {
    let x = if index {
        (usable - 12) * 64 / 255 - 23
    } else {
        usable - 35
    };
    if p <= x {
        return (p, false);
    }
    let m = (usable - 12) * 32 / 255 - 23;
    let k = m + (p - m) % (usable - 4);
    (if k <= x { k } else { m }, true)
}

impl<'t> Cursor<'t> {
    pub fn new<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
        root: u32,
        index: bool,
        carve: Option<(&'t Layouts, u32)>,
        v: &View<'_, D, W>,
        used: &mut Bitmap,
        cx: &mut Ctx<'_, S>,
    ) -> Self {
        let mut c = Cursor {
            index,
            levels: Vec::new(),
            spare: Vec::new(),
            ovfl: Vec::new(),
            carve,
        };
        c.push(root, v, used, cx);
        c
    }

    fn push<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
        &mut self,
        pgno: u32,
        v: &View<'_, D, W>,
        used: &mut Bitmap,
        cx: &mut Ctx<'_, S>,
    ) {
        if self.levels.len() >= MAX_DEPTH {
            return cx.warn(Warn::TooDeep, pgno, 0);
        }
        if pgno == 0 || pgno > v.pages {
            return cx.warn(Warn::PageUnreadable, pgno, u64::from(v.pages));
        }
        if !used.mark(pgno) {
            return cx.warn(Warn::PageRevisited, pgno, 0);
        }
        let mut l = self.spare.pop().unwrap_or_default();
        if v.page(pgno, &mut l.page).is_err() {
            return cx.warn(Warn::PageUnreadable, pgno, u64::from(v.pages));
        }
        l.pgno = pgno;
        l.hdr = if pgno == 1 { 100 } else { 0 };
        l.ty = l.page.get(l.hdr).copied().unwrap_or(0);
        let ok = if self.index {
            matches!(l.ty, 2 | 10)
        } else {
            matches!(l.ty, 5 | 13)
        };
        if !ok {
            return cx.warn(Warn::BadPageType, pgno, u64::from(l.ty));
        }
        l.ncell = usize::from(be16(&l.page, l.hdr + 3).unwrap_or(0));
        l.pos = 0;
        l.room = v.usable;
        let max = (v.usable - l.hdr - 8) / 2;
        if l.ncell > max {
            cx.warn(Warn::BadCell, pgno, l.ncell as u64);
            l.ncell = max;
        }
        if let Some((layouts, own)) = self.carve {
            let page = Page {
                bytes: &l.page,
                number: pgno,
                usable: v.usable,
                enc: v.enc,
                own: Some(own),
                trunk: false,
            };
            carve::live_page(&page, l.hdr, l.ncell, layouts, cx);
        }
        self.levels.push(l);
    }

    /// Avança para a célula seguinte. `false` quando a árvore termina.
    pub fn next<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
        &mut self,
        v: &View<'_, D, W>,
        used: &mut Bitmap,
        cx: &mut Ctx<'_, S>,
        out: &mut Cell,
    ) -> bool {
        loop {
            if !cx.step(1) {
                return false;
            }
            let Some(l) = self.levels.last_mut() else {
                return false;
            };
            let leaf = l.ty >= 10;
            let ptrs = l.hdr + if leaf { 8 } else { 12 };
            let cell = |l: &Level, i: usize| {
                be16(&l.page, ptrs + 2 * i)
                    .map(usize::from)
                    .filter(|p| *p >= ptrs + 2 * l.ncell && *p < v.usable)
            };
            let pos = l.pos;
            l.pos += 1;
            // Folha: célula i. Interior de tabela: filho i. Interior de índice: filho, célula, filho...
            let (child, item) = match (leaf, self.index) {
                (true, _) if pos < l.ncell => (None, Some(pos)),
                (false, false) if pos <= l.ncell => (Some(pos), None),
                (false, true) if pos <= 2 * l.ncell => {
                    if pos % 2 == 0 {
                        (Some(pos / 2), None)
                    } else {
                        (None, Some(pos / 2))
                    }
                }
                _ => {
                    if let Some(l) = self.levels.pop() {
                        self.spare.push(l);
                    }
                    continue;
                }
            };
            if let Some(i) = child {
                let pg = if i == l.ncell {
                    be32(&l.page, l.hdr + 8)
                } else {
                    cell(l, i).and_then(|o| be32(&l.page, o))
                };
                match pg {
                    Some(pg) => self.push(pg, v, used, cx),
                    None => cx.warn(Warn::BadCell, l.pgno, i as u64),
                }
                continue;
            }
            let Some(i) = item else { continue };
            let Some(o) = cell(l, i) else {
                cx.warn(Warn::BadCell, l.pgno, i as u64);
                continue;
            };
            out.page = l.pgno;
            out.offset = o as u16;
            let start = if leaf { o } else { o + 4 };
            let page = l.page.get(..v.usable).unwrap_or(&[]);
            let r = read_cell(page, start, self.index, v, used, cx, &mut self.ovfl, out);
            match r {
                Ok(n) => match l.room.checked_sub(n) {
                    Some(r) => {
                        l.room = r;
                        return true;
                    }
                    None => {
                        cx.warn(Warn::CellsOverlap, l.pgno, i as u64);
                        l.pos = usize::MAX / 2;
                    }
                },
                Err(w) => cx.warn(w, l.pgno, i as u64),
            }
        }
    }
}

/// Lê uma célula com payload; devolve os bytes locais ocupados.
#[allow(clippy::too_many_arguments)]
pub fn read_cell<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    page: &[u8],
    start: usize,
    index: bool,
    v: &View<'_, D, W>,
    used: &mut Bitmap,
    cx: &mut Ctx<'_, S>,
    scratch: &mut Vec<u8>,
    out: &mut Cell,
) -> Result<usize, Warn> {
    let (p, mut o) = varint(page, start).ok_or(Warn::BadCell)?;
    out.rowid = None;
    if !index {
        let (r, n) = varint(page, o).ok_or(Warn::BadCell)?;
        out.rowid = Some(r as i64);
        o = n;
    }
    let p = usize::try_from(p).map_err(|_| Warn::BadCell)?;
    if p > cx.limits.max_record {
        return Err(Warn::RecordTooLarge);
    }
    let (loc, has) = local(p, v.usable, index);
    let end = o.checked_add(loc).ok_or(Warn::BadCell)?;
    out.payload.clear();
    out.payload
        .extend_from_slice(page.get(o..end).ok_or(Warn::BadCell)?);
    out.declared = p;
    cx.step(loc as u64 / 64);
    if has {
        let mut next = be32(page, end).ok_or(Warn::BadCell)?;
        while out.payload.len() < p {
            // Cada página de overflow só serve um registo: impede amplificação quadrática.
            if next == 0
                || next > v.pages
                || !used.mark(next)
                || v.page(next, scratch).is_err()
                || !cx.step(8)
            {
                cx.warn(Warn::OverflowBroken, next, out.payload.len() as u64);
                break;
            }
            let n = (p - out.payload.len()).min(v.usable - 4);
            out.payload
                .extend_from_slice(scratch.get(4..4 + n).ok_or(Warn::BadCell)?);
            next = be32(scratch, 0).unwrap_or(0);
        }
    }
    Ok(end - start + if has { 4 } else { 0 })
}
