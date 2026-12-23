//! C6: guests deliberadamente maliciosos. Depois de cada ataque o host tem de continuar a analisar.
use runner::harness::*;
use runner::sandbox::Sandbox;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

const FS: &str = r#"(import "fs" "size" (func $size (param i32) (result i64))) (import "fs" "read_at" (func $read (param i32 i64 i32 i32) (result i32))) (import "fs" "emit" (func $emit (param i32 i32)))"#;

fn attack(body: &str) -> Result<usize, String> {
    let wat = format!(r#"(module {FS} (memory (export "memory") 2) (func (export "run") (param i64) {body}))"#);
    let s = Sandbox::new(wat.as_bytes()).map_err(|e| format!("{e:?}"))?;
    let (_, r) = sandboxed(&s, Rc::new(Bytes(vec![0; 4096])), None, 1, Duration::from_millis(300));
    r.map_err(|e| format!("{e:?}"))
}
fn host_still_works() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/out/wal-4096");
    let (db, wal) = load(&dir);
    let s = Sandbox::new(&std::fs::read(WASM).unwrap()).unwrap();
    let (ev, r) = sandboxed(&s, Rc::new(sealed(&db, 1)), wal.map(|w| Rc::new(sealed(&w, 2)) as _), 4_000_000_000, Duration::from_secs(60));
    r.unwrap();
    let d = compare(&dir, &ev);
    assert!(d.expected > 1000 && d.missing.is_empty() && d.extra.is_empty());
}
fn contained(name: &str, body: &str, reason: &str) {
    let t = Instant::now();
    let e = attack(body).expect_err(name);
    assert!(e.contains(reason), "{name}: motivo inesperado: {e}");
    assert!(t.elapsed() < Duration::from_secs(5));
    host_still_works();
}

#[test]
fn infinite_loop() {
    contained("ciclo", "(loop $l (br $l))", "interrupt");
}
#[test]
fn unbounded_memory() {
    contained("memória", "(loop $l (drop (memory.grow (i32.const 64))) (br $l))", "memory");
}
#[test]
fn out_of_bounds_access() {
    contained("load", "(drop (i32.load (i32.const 0x7ffffff0)))", "out of bounds");
    contained("read_at", "(drop (call $read (i32.const 0) (i64.const 0) (i32.const 0x1fff0) (i32.const 4096)))", "fora da memória");
    contained("emit", "(call $emit (i32.const -16) (i32.const 64))", "fora da memória");
}
#[test]
fn malformed_output_is_rejected() {
    contained("emit lixo", "(i32.store (i32.const 0) (i32.const 0xffffffff)) (call $emit (i32.const 0) (i32.const 4))", "malformado");
}
/// Ficheiros e sockets só existem se o host os ligar. Um guest que os peça nem sequer é instanciado.
#[test]
fn no_filesystem_and_no_network() {
    for (what, sig) in [("path_open", "(param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)"), ("sock_accept", "(param i32 i32 i32) (result i32)")] {
        let wat = format!(r#"(module (import "wasi_snapshot_preview1" "{what}" (func {sig})) (memory (export "memory") 1) (func (export "run") (param i64)))"#);
        let e = Sandbox::new(wat.as_bytes()).err().map(|e| format!("{e:?}")).expect(what);
        assert!(e.contains("unknown import"), "{e}");
    }
    host_still_works();
}
