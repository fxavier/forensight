//! C1, C2, C3: igualdade com o SQLite oficial, nativo e na sandbox sobre o vault cifrado.
use runner::harness::*;
use runner::sandbox::Sandbox;
use sqlite_evidence::ReadAt;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

#[test]
fn matches_official_sqlite_everywhere() {
    let sb = Sandbox::new(&std::fs::read(WASM).unwrap()).unwrap();
    let dirs = fixtures(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/out"));
    assert!(dirs.len() >= 49);
    for dir in dirs {
        let (db, wal) = load(&dir);
        let mut n = Vec::new();
        native(&Bytes(db.clone()), wal.clone().map(Bytes).as_ref().map(|w| w as &dyn ReadAt), 4_000_000_000, |e| n.push(e));
        let (v, r) = sandboxed(&sb, Rc::new(sealed(&db, 1)), wal.as_ref().map(|w| Rc::new(sealed(w, 2)) as Rc<dyn ReadAt>), 4_000_000_000, Duration::from_secs(120));
        r.unwrap();
        let d = compare(&dir, &n);
        assert!(d.missing.is_empty() && d.extra.is_empty(), "{}: {d:?}", dir.display());
        assert!(n == v, "{}: nativo e sandbox divergem", dir.display());
        assert!(load(&dir) == (db, wal), "evidência alterada");
    }
}
