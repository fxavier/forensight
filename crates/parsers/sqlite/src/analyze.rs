use crate::btree::{Cell, Cursor};
use crate::carve::{self, Template};
use crate::raw::{Enc, Slot, be32, record, value};
use crate::schema::{self, Aff, Col};
use crate::view::{Bitmap, View};
use crate::{Ctx, Limits, Meta, Origin, ReadAt, Sink, Summary, Value, Warn, wal};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

const MAX_LABELS: usize = 500_000;

pub(crate) fn emit<S: Sink>(
    m: &Meta<'_>,
    p: &[u8],
    slots: &[Slot],
    cols: Option<&[Col]>,
    enc: Enc,
    cx: &mut Ctx<'_, S>,
) {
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

fn announce<S: Sink>(table: &str, cols: Option<&[Col]>, cx: &mut Ctx<'_, S>) {
    match cols {
        Some(cols) => cx
            .sink
            .table(table, Some(&mut cols.iter().map(|c| c.name.as_str()))),
        None => cx.sink.table(table, None),
    }
}

struct Entry {
    kind: String,
    name: String,
    root: u32,
    sql: String,
}

fn read_schema<D: ReadAt + ?Sized, W: ReadAt + ?Sized, S: Sink>(
    v: &View<'_, D, W>,
    used: &mut Bitmap,
    cx: &mut Ctx<'_, S>,
) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut c = Cursor::new(1, false, None, v, used, cx);
    let (mut cell, mut slots) = (Cell::default(), Vec::new());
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
        let root = match slots.get(3).map(|s| value(&cell.payload, s, v.enc, false)) {
            Some(Value::Int(i)) => u32::try_from(i).unwrap_or(0),
            _ => 0,
        };
        out.push(Entry {
            kind: s(0),
            name: s(1),
            root,
            sql: s(4),
        });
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

fn out<S: Sink>(
    o: Origin,
    table: &str,
    c: &Cell,
    cols: Option<&[Col]>,
    enc: Enc,
    slots: &mut Vec<Slot>,
    cx: &mut Ctx<'_, S>,
) {
    if record(&c.payload, c.declared, slots).is_none() {
        return cx.warn(Warn::BadRecord, c.page, u64::from(c.offset));
    }
    let m = Meta {
        origin: o,
        table,
        rowid: c.rowid,
        page: c.page,
        offset: c.offset,
        truncated: c.truncated(),
    };
    emit(&m, &c.payload, slots, cols, enc, cx);
}

pub fn analyze<D, W, S>(db: &D, wal_src: Option<&W>, limits: Limits, sink: &mut S) -> Summary
where
    D: ReadAt + ?Sized,
    W: ReadAt + ?Sized,
    S: Sink,
{
    let mut cx = Ctx {
        sink,
        steps: limits.max_steps,
        exhausted: false,
        limits,
        sum: Summary::default(),
    };
    let cx = &mut cx;
    let idx = wal_src.and_then(|w| wal::index(w, cx));
    let base = View::<D, W>::open(db, None);
    let view = match (wal_src, idx.as_ref()) {
        (Some(w), Some(i)) => View::open(db, Some((w, i))),
        _ => View::open(db, None),
    };
    let Some(v) = view else {
        cx.warn(Warn::BadHeader, 1, db.size());
        return cx.sum;
    };
    cx.sum.page_size = v.ps as u32;
    cx.sum.pages = v.pages;
    if v.missing > 0 {
        cx.warn(Warn::BadHeader, 1, u64::from(v.missing));
    }
    let mut used = Bitmap::new(v.pages);
    let entries = read_schema(&v, &mut used, cx);

    // Com WAL aplicado, comparamos com a base sozinha para rotular cada linha.
    let has_wal = idx.is_some();
    let mut base_used = Bitmap::new(base.as_ref().map_or(0, |b| b.pages));
    let mut base_roots: BTreeMap<String, (u32, String)> = BTreeMap::new();
    if has_wal {
        match &base {
            Some(b) => {
                for e in read_schema(b, &mut base_used, cx) {
                    if e.kind == "table" {
                        base_roots.insert(e.name, (e.root, e.sql));
                    }
                }
            }
            None if db.size() > 0 => cx.warn(Warn::BaseViewUnreadable, 0, db.size()),
            None => {}
        }
    }

    let (mut tmp, mut slots, mut cell, mut old) =
        (Vec::new(), Vec::new(), Cell::default(), Cell::default());
    let mut templates: Vec<Template> = Vec::new();
    let mut tables: Vec<(&Entry, bool, Option<usize>)> = Vec::new();
    for e in &entries {
        if e.kind != "table" {
            continue;
        }
        if e.root == 0 {
            cx.warn(Warn::VirtualTableSkipped, 0, 0);
            continue;
        }
        let index = is_index(&v, e.root, &mut tmp);
        let t = match schema::columns(&e.sql, index) {
            Some(c) => {
                templates.push(Template::new(e.name.clone(), c));
                Some(templates.len() - 1)
            }
            None => {
                cx.warn(Warn::SchemaNotInterpreted, e.root, 0);
                None
            }
        };
        tables.push((e, index, t));
    }

    for (e, index, t) in &tables {
        let t = t.and_then(|i| templates.get(i));
        let cols = t.map(|t| t.cols.as_slice());
        announce(&e.name, cols, cx);
        let mut c = Cursor::new(
            e.root,
            *index,
            if *index { None } else { t },
            &v,
            &mut used,
            cx,
        );
        let b = match (&base, base_roots.get(&e.name)) {
            (Some(b), Some((r, _))) if has_wal && *r != 0 => Some((b, *r)),
            _ => None,
        };
        let fresh = if has_wal {
            Origin::WalOnly
        } else {
            Origin::Live
        };
        match (b, *index) {
            (None, _) => {
                while c.next(&v, &mut used, cx, &mut cell) {
                    out(fresh, &e.name, &cell, cols, v.enc, &mut slots, cx);
                }
            }
            // rowid: as duas árvores estão ordenadas, basta um merge em memória constante.
            (Some((bv, r)), false) => {
                let mut bc = Cursor::new(r, false, None, bv, &mut base_used, cx);
                let mut more = bc.next(bv, &mut base_used, cx, &mut old);
                let mut last: Option<i64> = None;
                while c.next(&v, &mut used, cx, &mut cell) {
                    if last.is_some() && last >= cell.rowid {
                        cx.warn(Warn::RowidDisorder, cell.page, u64::from(cell.offset));
                    }
                    last = cell.rowid;
                    while more && old.rowid < cell.rowid {
                        out(
                            Origin::Superseded,
                            &e.name,
                            &old,
                            cols,
                            bv.enc,
                            &mut slots,
                            cx,
                        );
                        more = bc.next(bv, &mut base_used, cx, &mut old);
                    }
                    let o = match if more {
                        old.rowid.cmp(&cell.rowid)
                    } else {
                        Ordering::Greater
                    } {
                        Ordering::Equal if old.payload == cell.payload => Origin::Live,
                        Ordering::Equal => {
                            out(
                                Origin::Superseded,
                                &e.name,
                                &old,
                                cols,
                                bv.enc,
                                &mut slots,
                                cx,
                            );
                            Origin::WalModified
                        }
                        _ => Origin::WalOnly,
                    };
                    if o != Origin::WalOnly {
                        more = bc.next(bv, &mut base_used, cx, &mut old);
                    }
                    out(o, &e.name, &cell, cols, v.enc, &mut slots, cx);
                }
                while more {
                    out(
                        Origin::Superseded,
                        &e.name,
                        &old,
                        cols,
                        bv.enc,
                        &mut slots,
                        cx,
                    );
                    more = bc.next(bv, &mut base_used, cx, &mut old);
                }
            }
            // WITHOUT ROWID: a ordem depende da collation, por isso comparamos conteúdo.
            (Some((bv, r)), true) => {
                let mut set = BTreeSet::new();
                let mut scan = Bitmap::new(bv.pages);
                let mut bc = Cursor::new(r, true, None, bv, &mut scan, cx);
                while bc.next(bv, &mut scan, cx, &mut old) {
                    if set.len() >= MAX_LABELS {
                        cx.warn(Warn::WalLabelLimit, r, 0);
                        break;
                    }
                    set.insert(digest(&old.payload));
                }
                let mut seen = BTreeSet::new();
                while c.next(&v, &mut used, cx, &mut cell) {
                    let d = digest(&cell.payload);
                    let o = if set.contains(&d) {
                        Origin::Live
                    } else {
                        Origin::WalOnly
                    };
                    if seen.len() < MAX_LABELS {
                        seen.insert(d);
                    }
                    out(o, &e.name, &cell, cols, v.enc, &mut slots, cx);
                }
                let mut bc = Cursor::new(r, true, None, bv, &mut base_used, cx);
                while bc.next(bv, &mut base_used, cx, &mut old) {
                    if !seen.contains(&digest(&old.payload)) {
                        out(
                            Origin::Superseded,
                            &e.name,
                            &old,
                            cols,
                            bv.enc,
                            &mut slots,
                            cx,
                        );
                    }
                }
            }
        }
    }
    // Tabelas que o WAL apagou por completo.
    if let Some(b) = &base {
        for (name, (root, sql)) in &base_roots {
            if *root == 0 || tables.iter().any(|(e, ..)| e.name == *name) {
                continue;
            }
            let index = is_index(b, *root, &mut tmp);
            let cols = schema::columns(sql, index);
            announce(name, cols.as_deref(), cx);
            let mut bc = Cursor::new(*root, index, None, b, &mut base_used, cx);
            while bc.next(b, &mut base_used, cx, &mut old) {
                out(
                    Origin::Superseded,
                    name,
                    &old,
                    cols.as_deref(),
                    b.enc,
                    &mut slots,
                    cx,
                );
            }
        }
    }
    // Índices: não geram linhas, mas as páginas têm de ser contabilizadas.
    for e in entries.iter().filter(|e| e.kind == "index" && e.root != 0) {
        let mut c = Cursor::new(e.root, true, None, &v, &mut used, cx);
        while c.next(&v, &mut used, cx, &mut cell) {}
    }

    let ts: Vec<&Template> = tables
        .iter()
        .filter(|(_, i, _)| !i)
        .filter_map(|(_, _, t)| t.and_then(|i| templates.get(i)))
        .collect();
    let mut trunk = v.freelist;
    let (mut tp, mut lp) = (Vec::new(), Vec::new());
    while trunk != 0 {
        if !used.mark(trunk) || v.page(trunk, &mut tp).is_err() || !cx.step(1) {
            cx.warn(Warn::FreelistBroken, trunk, 0);
            break;
        }
        let n = be32(&tp, 4).unwrap_or(0) as usize;
        let n = n.min(v.usable / 4 - 2);
        for i in 0..n {
            let leaf = be32(&tp, 8 + 4 * i).unwrap_or(0);
            if !cx.step(1) {
                break;
            }
            if !used.mark(leaf) || v.page(leaf, &mut lp).is_err() {
                cx.warn(Warn::FreelistBroken, leaf, 1);
                continue;
            }
            carve::free_page(&lp, None, v.usable, v.enc, leaf, &ts, cx);
        }
        carve::free_page(&tp, Some(n), v.usable, v.enc, trunk, &ts, cx);
        trunk = be32(&tp, 0).unwrap_or(0);
    }

    // Completude: toda a página tem de estar numa árvore, em overflow, na freelist ou reservada.
    let lost = (1..=v.pages)
        .filter(|n| !used.has(*n) && !v.is_reserved(*n))
        .count();
    if lost > 0 {
        cx.warn(Warn::PagesUnaccounted, 0, lost as u64);
    }
    cx.sum
}
