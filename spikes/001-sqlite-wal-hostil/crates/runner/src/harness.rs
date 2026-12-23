//! Os três caminhos de execução: nativo, sandbox e sandbox sobre vault cifrado.
use crate::canonical;
use crate::sandbox::{Sandbox, Src};
use sqlite_evidence::wire::{self, Encoder, Event};
use sqlite_evidence::{Limits, ReadAt, ReadError, analyze};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use vault::Object;

pub const KEY: [u8; 32] = [0x42; 32];
pub const WASM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target-wasm/wasm32-unknown-unknown/release/guest.wasm");

pub struct Bytes(pub Vec<u8>);
impl ReadAt for Bytes {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&self, o: u64, b: &mut [u8]) -> Result<(), ReadError> {
        self.0.as_slice().read_at(o, b)
    }
}

pub fn sealed(b: &[u8], id: u8) -> Object<Vec<u8>> {
    let mut ct = Vec::new();
    vault::seal(&mut &b[..], b.len() as u64, &mut ct, &KEY, &[id; 16]).expect("seal");
    Object::open(ct, &KEY, &[id; 16]).expect("open")
}

pub fn native(db: &dyn ReadAt, wal: Option<&dyn ReadAt>, steps: u64, mut f: impl FnMut(Event)) {
    struct Dyn<'a>(&'a dyn ReadAt);
    impl ReadAt for Dyn<'_> {
        fn size(&self) -> u64 {
            self.0.size()
        }
        fn read_at(&self, o: u64, b: &mut [u8]) -> Result<(), ReadError> {
            self.0.read_at(o, b)
        }
    }
    let mut e = Encoder::new(|b: &[u8]| wire::decode(b, &mut f).expect("formato próprio"));
    analyze(&Dyn(db), wal.map(Dyn).as_ref(), Limits { max_steps: steps, ..Limits::default() }, &mut e);
    e.finish();
}

pub fn sandboxed(s: &Sandbox, db: Src, wal: Option<Src>, steps: u64, wall: Duration) -> (Vec<Event>, wasmtime::Result<usize>) {
    let ev = Rc::new(RefCell::new(Vec::new()));
    let e2 = ev.clone();
    let r = s.run(db, wal, steps, u64::MAX, wall, Box::new(move |b| wire::decode(b, |e| e2.borrow_mut().push(e))));
    (ev.take(), r)
}

#[derive(Debug, Default)]
pub struct Diff {
    pub expected: usize,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub recovered: Vec<String>,
    pub warnings: BTreeMap<String, u64>,
}

/// Compara como multiconjuntos: duplicados também contam como erro.
pub fn compare(dir: &Path, events: &[Event]) -> Diff {
    let want = std::fs::read_to_string(dir.join("expected.txt")).expect("expected.txt");
    let mut d = Diff::default();
    let mut m: BTreeMap<String, i64> = BTreeMap::new();
    for l in want.lines().filter(|l| !l.is_empty()) {
        d.expected += 1;
        *m.entry(l.to_owned()).or_default() += 1;
    }
    for e in events {
        let c = canonical(e);
        match e {
            Event::Warn { kind, detail, .. } => *d.warnings.entry(format!("w{kind}")).or_default() += (*detail).max(1),
            Event::Row { origin: b'R', .. } => d.recovered.push(c),
            _ => *m.entry(c).or_default() -= 1,
        }
    }
    for (k, n) in m {
        for _ in 0..n.unsigned_abs() {
            if n > 0 { d.missing.push(k.clone()) } else { d.extra.push(k.clone()) }
        }
    }
    d
}

pub fn load(dir: &Path) -> (Vec<u8>, Option<Vec<u8>>) {
    (std::fs::read(dir.join("evidence.db")).expect("db"), std::fs::read(dir.join("evidence.db-wal")).ok())
}

pub fn fixtures(root: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(root).expect("fixtures: corre gen.py").filter_map(|e| Some(e.ok()?.path())).filter(|p| p.join("expected.txt").exists()).collect();
    v.sort();
    v
}
