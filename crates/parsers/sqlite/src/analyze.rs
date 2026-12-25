use crate::btree::{Cell, Cursor, local};
use crate::carve::{self, Layouts, Page};
use crate::old::{self, Image, Images};
use crate::raw::{Enc, Slot, be32, record, value};
use crate::schema::{self, Aff, Col};
use crate::view::{Bitmap, View};
use crate::{Ctx, Limits, Meta, Origin, Place, ReadAt, Sink, Summary, Value, Version, Warn, wal};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

const MAX_LABELS: usize = 500_000;
/// Texto da lista de tabelas. Os telefones não chegam a 1 MiB.
const MAX_SCHEMA: usize = 4 << 20;

pub(crate) fn emit<S: Sink>(
    m: &Meta,
    p: &[u8],
    slots: &[Slot],
    layouts: &Layouts,
    enc: Enc,
    cx: &mut Ctx<'_, S>,
) {
    let cols = m.table.and_then(|t| layouts.columns(t));
    // Uma declaração com milhares de colunas multiplica cada linha: paga-se aqui.
    let bytes: usize = slots.iter().map(|s| s.len).sum();
    let work = (cols.map_or(slots.len(), <[Col]>::len) + bytes / 16) as u64;
    let enough = if m.origin == Origin::Recovered {
        cx.recovery_step(work)
    } else {
        cx.step(work)
    };
    if !enough {
        return;
    }
    cx.sum.rows += 1;
    match cols {
        Some(cols) => cx.sink.row(
            m,
            &mut cols.iter().map(
                |c| match (c.alias, m.rowid, c.phys.and_then(|i| slots.get(i))) {
                    (true, Some(r), _) => Value::Int(r),
                    (true, None, _) | (_, _, None) => Value::Absent,
                    (_, _, Some(s)) => value(p, s, enc, c.aff == Aff::Real),
                },
            ),
        ),
        None => cx
            .sink
            .row(m, &mut slots.iter().map(|s| value(p, s, enc, false))),
    }
}

struct Entry {
    table: bool,
    name: String,
    root: u32,
    sql: String,
}

/// As tabelas e os índices.
fn read_schema<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    v: &View<'_, D, W>,
    used: &mut Bitmap,
    cx: &mut Ctx<'_, S>,
) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut c = Cursor::new(1, false, None, v, used, cx);
    let (mut cell, mut slots) = (Cell::default(), Vec::new());
    let mut room = MAX_SCHEMA;
    while c.next(v, used, cx, &mut cell) {
        if record(&cell.payload, cell.declared, &mut slots).is_none()
            || slots.len() < 5
            || cell.truncated()
        {
            cx.warn(Warn::BadRecord, cell.page, u64::from(cell.offset));
            continue;
        }
        let s = |i: usize| match slots.get(i).map(|s| value(&cell.payload, s, v.enc, false)) {
            Some(Value::Text(t)) => String::from_utf8_lossy(&t).into_owned(),
            _ => String::new(),
        };
        let kind = s(0);
        let table = kind.eq_ignore_ascii_case("table");
        if !table && !kind.eq_ignore_ascii_case("index") {
            continue;
        }
        let root = match slots.get(3).map(|s| value(&cell.payload, s, v.enc, false)) {
            Some(Value::Int(i)) => u32::try_from(i).unwrap_or(0),
            _ => 0,
        };
        let entry = Entry {
            table,
            name: s(1),
            root,
            sql: if table { s(4) } else { String::new() },
        };
        match room.checked_sub(64 + entry.name.len() + entry.sql.len()) {
            Some(left) => room = left,
            None => {
                cx.warn(Warn::SchemaTooLarge, cell.page, u64::from(cell.offset));
                break;
            }
        }
        out.push(entry);
    }
    out
}

fn is_index<D: ReadAt + ?Sized, W: ReadAt + ?Sized>(
    v: &View<'_, D, W>,
    root: u32,
    buf: &mut Vec<u8>,
) -> bool {
    v.page(root, buf).is_ok() && matches!(buf.first(), Some(2 | 10))
}

fn digest(p: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    p.hash(&mut h);
    h.finish()
}

/// As linhas de uma vista da base, com o que é preciso para as mostrar.
struct Rows<'a, D: ReadAt + ?Sized, W: ReadAt + ?Sized> {
    view: &'a View<'a, D, W>,
    layouts: &'a Layouts,
    slots: Vec<Slot>,
}

impl<D: ReadAt + ?Sized, W: ReadAt + ?Sized> Rows<'_, D, W> {
    fn out<S: Sink>(&mut self, origin: Origin, table: u32, c: &Cell, cx: &mut Ctx<'_, S>) {
        if c.rowid.is_some() {
            let (own, _) = local(c.declared, self.view.usable, false);
            let own = c.payload.get(..own).unwrap_or(&c.payload);
            cx.known.tells(c.rowid, c.declared, own);
        }
        if record(&c.payload, c.declared, &mut self.slots).is_none() {
            return cx.warn(Warn::BadRecord, c.page, u64::from(c.offset));
        }
        if self
            .layouts
            .stored(table)
            .is_some_and(|n| self.slots.len() > n)
        {
            cx.warn(Warn::ExtraValues, c.page, u64::from(c.offset));
        }
        let m = Meta {
            origin,
            table: Some(table),
            rowid: c.rowid,
            page: c.page,
            offset: c.offset,
            truncated: c.truncated(),
            version: None,
        };
        emit(&m, &c.payload, &self.slots, self.layouts, self.view.enc, cx);
    }

    fn all<S: Sink>(
        &mut self,
        origin: Origin,
        table: u32,
        c: &mut Cursor<'_>,
        used: &mut Bitmap,
        cx: &mut Ctx<'_, S>,
    ) {
        let mut cell = Cell::default();
        while c.next(self.view, used, cx, &mut cell) {
            self.out(origin, table, &cell, cx);
        }
    }
}

/// Uma tabela numa das vistas.
struct Tree {
    id: u32,
    root: u32,
    index: bool,
}

/// Uma tabela da base sozinha, antes de se saber se mudou.
struct Before {
    root: u32,
    sql: String,
    index: bool,
}

/// Lê uma base com o seu WAL, e procura apagados também no `-journal`, que nunca se aplica.
pub fn analyze<D, W, S>(
    db: &D,
    wal_src: Option<&W>,
    journal: Option<&dyn ReadAt>,
    limits: Limits,
    sink: &mut S,
) -> Summary
where
    D: ReadAt + ?Sized,
    W: ReadAt + ?Sized,
    S: Sink,
{
    let mut cx = Ctx::new(sink, limits);
    read(db, wal_src, journal, &mut cx);
    cx.enter(None);
    cx.sink.end(&cx.sum);
    cx.sum
}

fn read<D, W, S>(db: &D, wal_src: Option<&W>, journal: Option<&dyn ReadAt>, cx: &mut Ctx<'_, S>)
where
    D: ReadAt + ?Sized,
    W: ReadAt + ?Sized,
    S: Sink,
{
    let mut images = Images::default();
    let idx = wal_src.and_then(|w| wal::index(w, &mut images, cx));
    let base = View::<D, W>::open(db, None);
    let view = match (wal_src, idx.as_ref()) {
        (Some(w), Some(i)) => View::open(db, Some((w, i))),
        _ => View::open(db, None),
    };
    let Some(v) = view else {
        return cx.warn(Warn::BadHeader, 1, db.size());
    };
    cx.sum.page_size = v.ps as u32;
    cx.sum.pages = v.pages;
    if v.missing > 0 {
        cx.warn(Warn::BadHeader, 1, u64::from(v.missing));
    }
    if let Some(b) = &base {
        let after = db.size().saturating_sub(u64::from(b.pages) * b.ps as u64);
        if after > 0 {
            cx.warn(Warn::BytesAfterEnd, b.pages, after);
        }
    }
    if let (Some(i), Some(b)) = (&idx, &base) {
        replaced(b, &v, i, &mut images, cx);
    }
    if let Some(j) = journal.filter(|j| j.size() > 0) {
        old::journal(j, v.ps, v.pages, &mut images, cx);
    }
    let mut used = Bitmap::new(v.pages);
    let entries = read_schema(&v, &mut used, cx);

    // Com WAL aplicado, comparamos com a base sozinha para rotular cada linha.
    let base = base.filter(|_| idx.is_some());
    let mut base_used = Bitmap::new(base.as_ref().map_or(0, |b| b.pages));
    let mut tmp = Vec::new();
    let mut before: BTreeMap<String, Vec<Before>> = BTreeMap::new();
    match &base {
        Some(b) => {
            for e in read_schema(b, &mut base_used, cx) {
                if e.table && e.root != 0 {
                    let index = is_index(b, e.root, &mut tmp);
                    let (root, sql) = (e.root, e.sql);
                    let same_name = before.entry(e.name).or_default();
                    same_name.push(Before { root, sql, index });
                }
            }
        }
        None if idx.is_some() && db.size() > 0 => {
            cx.warn(Warn::BaseViewUnreadable, 0, db.size());
        }
        None => {}
    }

    // Todas as tabelas primeiro: uma linha recuperada pode ser de qualquer uma.
    let mut layouts = Layouts::default();
    // Cada tabela de agora, a mesma antes do WAL, e se as linhas das duas se podem comparar.
    let mut tables: Vec<(Tree, Option<(Tree, bool)>)> = Vec::new();
    for e in entries.iter().filter(|e| e.table) {
        if e.root == 0 {
            cx.warn(Warn::VirtualTableSkipped, 0, 0);
            continue;
        }
        let index = is_index(&v, e.root, &mut tmp);
        let columns = schema::columns(&e.sql, index);
        let old = before.get_mut(&e.name).and_then(Vec::pop).map(|b| {
            if b.index == index && b.sql == e.sql {
                return (b, None, true, true);
            }
            let old = schema::columns(&b.sql, b.index);
            let (mut same, mut comparable) = (false, false);
            if let (Some(old), Some(new), true) = (&old, &columns, b.index == index) {
                comparable = schema::extends(old, new);
                same = comparable && schema::extends(new, old) && old.len() == new.len();
            }
            (b, old, same, comparable)
        });
        let id = layouts.add(&e.name, false, columns, index, cx);
        let old = old.map(|(b, columns, same, comparable)| {
            let id = if same {
                id
            } else {
                layouts.add(&e.name, true, columns, b.index, cx)
            };
            let (root, index) = (b.root, b.index);
            (Tree { id, root, index }, comparable)
        });
        let root = e.root;
        tables.push((Tree { id, root, index }, old));
    }
    // As que o WAL apagou por completo.
    let mut dropped = Vec::new();
    let gone = before
        .into_iter()
        .flat_map(|(name, all)| all.into_iter().map(move |b| (name.clone(), b)));
    for (name, Before { root, sql, index }) in gone {
        let id = layouts.add(&name, true, schema::columns(&sql, index), index, cx);
        dropped.push(Tree { id, root, index });
    }

    let mut buf = Vec::new();
    let mut search = |image: &Image, cx: &mut Ctx<'_, S>| {
        let at = image.version.offset;
        buf.resize(v.ps, 0);
        let read = match image.version.place {
            Place::BaseReplaced => db.read_at(at, &mut buf).is_ok(),
            Place::Journal => journal.is_some_and(|j| j.read_at(at, &mut buf).is_ok()),
            Place::WalOld | Place::WalUncommitted => {
                wal_src.is_some_and(|w| w.read_at(at, &mut buf).is_ok())
            }
        };
        read && old_page(&v, &buf, image.page, &layouts, cx)
    };
    old::collect(&mut images, cx, &mut search);

    let mut now = Rows {
        view: &v,
        layouts: &layouts,
        slots: Vec::new(),
    };
    let mut then = base.as_ref().map(|view| Rows {
        view,
        layouts: &layouts,
        slots: Vec::new(),
    });
    let fresh = if idx.is_some() {
        Origin::WalOnly
    } else {
        Origin::Live
    };
    for (t, old) in &tables {
        cx.enter(Some(t.id));
        let carve = (!t.index).then_some((&layouts, t.id));
        let mut c = Cursor::new(t.root, t.index, carve, &v, &mut used, cx);
        match (&mut then, old) {
            (Some(then), Some((old, true))) if t.index => {
                compare_content(
                    &mut now,
                    then,
                    (t, old),
                    &mut c,
                    (&mut used, &mut base_used),
                    cx,
                );
            }
            (Some(then), Some((old, true))) => {
                compare_rowids(
                    &mut now,
                    then,
                    (t, old),
                    &mut c,
                    (&mut used, &mut base_used),
                    cx,
                );
            }
            (then, old) => {
                now.all(fresh, t.id, &mut c, &mut used, cx);
                if let (Some(then), Some((old, _))) = (then, old) {
                    superseded(then, old, &mut base_used, cx);
                }
            }
        }
    }
    if let Some(then) = &mut then {
        for t in &dropped {
            superseded(then, t, &mut base_used, cx);
        }
    }
    cx.enter(None);
    // Índices: não geram linhas, mas as páginas têm de ser contabilizadas.
    let mut cell = Cell::default();
    for e in entries.iter().filter(|e| !e.table && e.root != 0) {
        let mut c = Cursor::new(e.root, true, None, &v, &mut used, cx);
        while c.next(&v, &mut used, cx, &mut cell) {}
    }
    free_pages(&v, &layouts, &mut used, cx);
    old::tell(&images, cx, &mut search);

    // Completude: toda a página tem de estar numa árvore, em overflow, na freelist ou reservada.
    let lost = (1..=v.pages)
        .filter(|n| !used.has(*n) && !v.is_reserved(*n))
        .count();
    if lost > 0 {
        cx.warn(Warn::PagesUnaccounted, 0, lost as u64);
    }
}

/// Procura numa versão antiga de uma página. A primeira página tem a lista de tabelas, e não se procura.
fn old_page<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    v: &View<'_, D, W>,
    bytes: &[u8],
    number: u32,
    layouts: &Layouts,
    cx: &mut Ctx<'_, S>,
) -> bool {
    if number > 1 && cx.recovery_step(v.ps as u64 / 64) {
        let page = Page {
            bytes,
            number,
            usable: v.usable,
            enc: v.enc,
            own: cx.known.owner(number),
            trunk: false,
        };
        carve::old_page(&page, layouts, cx);
    }
    true
}

/// Junta a `images` as páginas da base que o WAL mudou ou cortou. Depois de um checkpoint o WAL fica, mas é
/// igual à base.
fn replaced<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    base: &View<'_, D, W>,
    v: &View<'_, D, W>,
    index: &wal::WalIndex,
    images: &mut Images,
    cx: &mut Ctx<'_, S>,
) {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut add = |page| {
        images.push(Image {
            page,
            version: Version {
                place: Place::BaseReplaced,
                offset: u64::from(page.saturating_sub(1)) * base.ps as u64,
            },
        });
    };
    for page in index
        .pages
        .range(..=base.pages.min(v.pages))
        .map(|(n, _)| *n)
    {
        if !cx.step(v.ps as u64 / 64) {
            break;
        }
        let same = base.page(page, &mut a).is_ok() && v.page(page, &mut b).is_ok() && a == b;
        if !same {
            add(page);
        }
    }
    let cut = v.pages.saturating_add(1)..=base.pages;
    cut.take(cx.limits.max_wal_frames as usize).for_each(add);
}

/// Todas as linhas de uma tabela da base que o WAL apagou ou refez.
fn superseded<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    then: &mut Rows<'_, D, W>,
    t: &Tree,
    used: &mut Bitmap,
    cx: &mut Ctx<'_, S>,
) {
    cx.enter(Some(t.id));
    let mut c = Cursor::new(t.root, t.index, None, then.view, used, cx);
    then.all(Origin::Superseded, t.id, &mut c, used, cx);
}

/// Tabelas com rowid: as duas árvores estão ordenadas, basta um merge em memória constante.
fn compare_rowids<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    now: &mut Rows<'_, D, W>,
    then: &mut Rows<'_, D, W>,
    (t, before): (&Tree, &Tree),
    c: &mut Cursor<'_>,
    (used, base_used): (&mut Bitmap, &mut Bitmap),
    cx: &mut Ctx<'_, S>,
) {
    let (v, bv) = (now.view, then.view);
    let (mut cell, mut old) = (Cell::default(), Cell::default());
    let mut bc = Cursor::new(before.root, false, None, bv, base_used, cx);
    let mut more = bc.next(bv, base_used, cx, &mut old);
    let mut last: Option<i64> = None;
    while c.next(v, used, cx, &mut cell) {
        if last.is_some() && last >= cell.rowid {
            cx.warn(Warn::RowidDisorder, cell.page, u64::from(cell.offset));
        }
        last = cell.rowid;
        while more && old.rowid < cell.rowid {
            then.out(Origin::Superseded, before.id, &old, cx);
            more = bc.next(bv, base_used, cx, &mut old);
        }
        let order = if more {
            old.rowid.cmp(&cell.rowid)
        } else {
            Ordering::Greater
        };
        let origin = match order {
            Ordering::Equal if old.payload == cell.payload => Origin::Live,
            Ordering::Equal => {
                then.out(Origin::Superseded, before.id, &old, cx);
                Origin::WalModified
            }
            _ => Origin::WalOnly,
        };
        if order == Ordering::Equal {
            more = bc.next(bv, base_used, cx, &mut old);
        }
        now.out(origin, t.id, &cell, cx);
    }
    while more {
        then.out(Origin::Superseded, before.id, &old, cx);
        more = bc.next(bv, base_used, cx, &mut old);
    }
}

/// Tabelas `WITHOUT ROWID`: a ordem depende da collation, por isso comparamos conteúdo.
fn compare_content<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    now: &mut Rows<'_, D, W>,
    then: &mut Rows<'_, D, W>,
    (t, before): (&Tree, &Tree),
    c: &mut Cursor<'_>,
    (used, base_used): (&mut Bitmap, &mut Bitmap),
    cx: &mut Ctx<'_, S>,
) {
    let (v, bv) = (now.view, then.view);
    let mut cell = Cell::default();
    let mut complete = true;
    let mut known = BTreeSet::new();
    let mut scan = Bitmap::new(bv.pages);
    let mut bc = Cursor::new(before.root, true, None, bv, &mut scan, cx);
    while bc.next(bv, &mut scan, cx, &mut cell) {
        if known.len() >= MAX_LABELS {
            complete = false;
            break;
        }
        known.insert(digest(&cell.payload));
    }
    let mut seen = BTreeSet::new();
    while c.next(v, used, cx, &mut cell) {
        let d = digest(&cell.payload);
        let origin = if known.contains(&d) {
            Origin::Live
        } else {
            Origin::WalOnly
        };
        if seen.len() < MAX_LABELS {
            seen.insert(d);
        } else {
            complete = false;
        }
        now.out(origin, t.id, &cell, cx);
    }
    // Sem ter visto tudo, uma linha viva podia sair como apagada: antes não dizer nada.
    if !complete {
        return cx.warn(Warn::WalLabelLimit, before.root, 0);
    }
    let mut bc = Cursor::new(before.root, true, None, bv, base_used, cx);
    while bc.next(bv, base_used, cx, &mut cell) {
        if !seen.contains(&digest(&cell.payload)) {
            then.out(Origin::Superseded, before.id, &cell, cx);
        }
    }
}

/// Percorre a freelist, e procura apagados em cada página.
fn free_pages<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    v: &View<'_, D, W>,
    layouts: &Layouts,
    used: &mut Bitmap,
    cx: &mut Ctx<'_, S>,
) {
    fn page<'b, D: ReadAt + ?Sized, W: ReadAt + ?Sized>(
        v: &View<'_, D, W>,
        bytes: &'b [u8],
        number: u32,
        trunk: bool,
    ) -> Page<'b> {
        Page {
            bytes,
            number,
            usable: v.usable,
            enc: v.enc,
            own: None,
            trunk,
        }
    }
    let mut trunk = v.freelist;
    let (mut tp, mut lp) = (Vec::new(), Vec::new());
    while trunk != 0 {
        if !used.mark(trunk) || v.page(trunk, &mut tp).is_err() {
            return cx.warn(Warn::FreelistBroken, trunk, 0);
        }
        let n = be32(&tp, 4).unwrap_or(0) as usize;
        let n = n.min(v.usable / 4 - 2);
        for i in 0..n {
            if !cx.step(1) {
                return;
            }
            let leaf = be32(&tp, 8 + 4 * i).unwrap_or(0);
            if !used.mark(leaf) || v.page(leaf, &mut lp).is_err() {
                cx.warn(Warn::FreelistBroken, leaf, 1);
                continue;
            }
            carve::free_page(&page(v, &lp, leaf, false), None, layouts, cx);
        }
        carve::free_page(&page(v, &tp, trunk, true), Some(n), layouts, cx);
        trunk = be32(&tp, 0).unwrap_or(0);
    }
}
