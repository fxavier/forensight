use runner::harness::*;
use runner::{canonical, hex, sandbox::Sandbox};
use sha2::{Digest, Sha256};
use sqlite_evidence::ReadAt;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

const STEPS: u64 = 4_000_000_000;

/// Orçamento proporcional ao tamanho: um ficheiro pequeno nunca compra minutos de CPU.
fn budget(bytes: u64) -> u64 {
    20_000_000 + 200 * bytes
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("check") => check(Path::new(&a[2])),
        Some("dump") => {
            let (db, wal) = load(Path::new(&a[2]));
            native(&Bytes(db), wal.map(Bytes).as_ref().map(|w| w as &dyn ReadAt), STEPS, |e| println!("{}", canonical(&e)));
        }
        Some("fuzz") => fuzz(Path::new(&a[2]), a[3] == "sandbox", a[4].parse().unwrap(), a[5].parse().unwrap()),
        Some("seal") => {
            let f = std::fs::File::open(&a[2]).unwrap();
            let n = f.metadata().unwrap().len();
            let mut o = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&a[3]).unwrap());
            let t = Instant::now();
            let h = vault::seal(&mut { f }, n, &mut o, &KEY, &[9; 16]).unwrap();
            println!("selado {} MiB em {:.2?} sha256={}", n >> 20, t.elapsed(), hex(&h));
        }
        Some("bench") => bench(&a[2], a[3] == "sandbox"),
        _ => eprintln!("uso: runner check <fixtures> | dump <fixture>"),
    }
}

fn check(root: &Path) {
    let sb = Sandbox::new(&std::fs::read(WASM).expect("guest.wasm")).expect("sandbox");
    let (mut rows, mut bad, mut mutated) = (0, 0, 0);
    let dirs = fixtures(root);
    for dir in &dirs {
        let files = ["evidence.db", "evidence.db-wal", "evidence.db-shm"];
        let hash = || files.map(|f| std::fs::read(dir.join(f)).ok().map(|b| hex(&Sha256::digest(b))));
        let before = hash();
        let (db, wal) = load(dir);
        let mut n = Vec::new();
        native(&Bytes(db.clone()), wal.clone().map(Bytes).as_ref().map(|w| w as &dyn ReadAt), STEPS, |e| n.push(e));
        let (v, r) = sandboxed(&sb, Rc::new(sealed(&db, 1)), wal.as_ref().map(|w| Rc::new(sealed(w, 2)) as Rc<dyn ReadAt>), STEPS, Duration::from_secs(60));
        r.expect("sandbox");
        let d = compare(dir, &n);
        let same = n == v;
        rows += d.expected;
        mutated += usize::from(before != hash());
        let ok = d.missing.is_empty() && d.extra.is_empty() && same;
        bad += usize::from(!ok);
        println!("{} {:24} esperadas={:6} faltam={} a_mais={} recuperadas={} sandbox=={} avisos={:?}", if ok { "OK  " } else { "FALHA" }, dir.file_name().unwrap().to_string_lossy(), d.expected, d.missing.len(), d.extra.len(), d.recovered.len(), same, d.warnings);
        for l in d.missing.iter().take(3) {
            println!("      - {l:.200}");
        }
        for l in d.extra.iter().take(3) {
            println!("      + {l:.200}");
        }
    }
    println!("TOTAL fixtures={} linhas={rows} fixtures_com_diferencas={bad} ficheiros_alterados={mutated}", dirs.len());
    std::process::exit(i32::from(bad + mutated > 0));
}

fn fuzz(seeds: &Path, sandbox: bool, count: u64, seed: u64) {
    use runner::fuzz::{Rng, mutate};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let inputs: Vec<_> = std::fs::read_dir(seeds).unwrap().map(|e| load(&e.unwrap().path())).collect();
    let sb = sandbox.then(|| Sandbox::new(&std::fs::read(WASM).unwrap()).unwrap());
    let mut r = Rng(seed);
    let (mut fails, mut slow, mut rows, mut with_rows, mut exhausted) = (0u64, Duration::ZERO, 0u64, 0u64, 0u64);
    let start = Instant::now();
    let mut done = 0u64;
    for i in 0..count {
        done += 1;
        let (db, wal) = &inputs[r.below(inputs.len())];
        let (d, w) = mutate(db, wal.as_deref(), &mut r);
        let steps = budget((d.len() + w.as_ref().map_or(0, Vec::len)) as u64);
        let t = Instant::now();
        let mut n = 0u64;
        let mut see = |e: &runner_event::Event| match e {
            runner_event::Event::Row { .. } => n += 1,
            runner_event::Event::Warn { kind, .. } => exhausted += u64::from(*kind == sqlite_evidence::Warn::BudgetExhausted as u8),
        };
        let err = match &sb {
            None => catch_unwind(AssertUnwindSafe(|| {
                native(&Bytes(d.clone()), w.clone().map(Bytes).as_ref().map(|w| w as &dyn ReadAt), steps, |e| see(&e));
            }))
            .err()
            .map(|_| "panic".to_owned()),
            Some(s) => {
                let (ev, res) = sandboxed(s, Rc::new(Bytes(d.clone())), w.clone().map(|w| Rc::new(Bytes(w)) as Rc<dyn ReadAt>), steps, Duration::from_secs(2));
                ev.iter().for_each(&mut see);
                res.err().map(|e| format!("{e:?}"))
            }
        };
        let took = t.elapsed();
        slow = slow.max(took);
        rows += n;
        with_rows += u64::from(n > 0);
        if err.is_some() || took > Duration::from_secs(1) {
            fails += 1;
            let p = format!("/tmp/crash-{seed}-{i}");
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(format!("{p}/evidence.db"), &d).unwrap();
            if let Some(w) = &w {
                std::fs::write(format!("{p}/evidence.db-wal"), w).unwrap();
            }
            println!("FALHA {p} {took:?} {}", err.unwrap_or_default());
            if fails > 5 {
                break;
            }
        }
    }
    println!("{} execuções={done} falhas={fails} mais_lenta={slow:.2?} com_linhas={:.0}% linhas={rows} orçamento_esgotado={exhausted} total={:.0?}", if sandbox { "sandbox" } else { "nativo" }, 100.0 * with_rows as f64 / done as f64, start.elapsed());
    std::process::exit(i32::from(fails > 0));
}

use sqlite_evidence::wire as runner_event;

fn bench(path: &str, sandbox: bool) {
    let o = vault::Object::open(std::fs::File::open(path).unwrap(), &KEY, &[9; 16]).unwrap();
    let size = o.size();
    let count = Rc::new(std::cell::Cell::new((0u64, 0u64)));
    let c2 = count.clone();
    let f = move |e: runner_event::Event| {
        let (r, w) = c2.get();
        c2.set(match e { runner_event::Event::Row { .. } => (r + 1, w), _ => (r, w + 1) });
    };
    let sb = sandbox.then(|| Sandbox::new(&std::fs::read(WASM).unwrap()).unwrap());
    let t = Instant::now();
    let mem = match &sb {
        None => { native(&o, None, budget(size), f); 0 }
        Some(s) => s.run(Rc::new(o), None, budget(size), u64::MAX, Duration::from_secs(600), Box::new(move |b| runner_event::decode(b, &f))).unwrap(),
    };
    let s = t.elapsed().as_secs_f64();
    let hwm = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").to_owned();
    println!("{} {:.2}s {:.0} MiB/s linhas={} avisos={} guest={} MiB {hwm}", if sandbox { "sandbox" } else { "nativo " }, s, (size >> 20) as f64 / s, count.get().0, count.get().1, mem >> 20);
}
