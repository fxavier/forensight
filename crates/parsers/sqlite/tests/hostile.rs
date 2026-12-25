//! Quem é investigado controla estas bases. Uma entrada estragada nunca pode parar o parser, nem fazê-lo
//! trabalhar sem limite. Mais tempo: `FUZZ_SQLITE=1000000 cargo test --release -p parser-sqlite --test hostile`.

#![forbid(unsafe_code)]

mod common;

use common::{Fixture, Rng, Shape, build};
use parser_sqlite::wire::{Decoder, Encoder};
use parser_sqlite::{Limits, ReadAt, analyze};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

const NASTY: [u32; 14] = [
    0,
    1,
    2,
    4,
    5,
    10,
    13,
    0x7f,
    0x80,
    0xff,
    0x7fff,
    0xffff,
    0x7fff_ffff,
    0xffff_ffff,
];

/// Mudanças que conhecem o formato: cabeçalhos, ponteiros de células e referências a outras páginas.
fn damage(b: &mut Vec<u8>, rng: &mut Rng, page_size: usize, head: usize) {
    let stride = page_size + head;
    for _ in 0..=rng.below(8) {
        if b.is_empty() {
            return;
        }
        let page = rng.below(b.len() / stride + 1) * stride + if head > 0 { head + 32 } else { 0 };
        let at = match rng.below(5) {
            0 => rng.below(b.len()),
            1 => page + rng.below(12),
            2 => page + 8 + rng.below(64),
            3 => page + page_size - 1 - rng.below(200),
            _ => rng.below(100),
        }
        .min(b.len() - 1);
        let put =
            |b: &mut [u8], bytes: &[u8]| b[at..].iter_mut().zip(bytes).for_each(|(d, s)| *d = *s);
        match rng.below(9) {
            0 => b[at] ^= 1 << rng.below(8),
            1 => b[at] = rng.next() as u8,
            2..=4 => {
                let v = NASTY[rng.below(NASTY.len())]
                    .wrapping_add(rng.below(3) as u32)
                    .to_be_bytes();
                put(b, &v[4 - [1, 2, 4][rng.below(3)]..]);
            }
            5 => put(b, &vec![0xff; 1 + rng.below(12)]),
            6 => {
                let from = rng.below(b.len());
                let copy = b[from..(from + rng.below(page_size)).min(b.len())].to_vec();
                put(b, &copy);
            }
            // Uma página que existe: faz ciclos e partilhas.
            7 => {
                let other = 1 + rng.below(b.len() / stride + 1) as u32;
                put(b, &other.to_be_bytes());
            }
            _ if rng.below(8) == 0 => b.truncate(at),
            _ => b[at] = b[at].wrapping_add(1),
        }
    }
}

/// Volta a assinar o WAL, para que o estrago passe os checksums e chegue ao parser.
fn sign(wal: &mut [u8], page_size: usize) {
    if wal.len() < 32 {
        return;
    }
    let big = wal[3] & 1 == 1;
    let word = |b: &[u8]| {
        let b: [u8; 4] = b.try_into().unwrap();
        if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        }
    };
    let sum = |data: &[u8], mut s: (u32, u32)| {
        for pair in data.chunks(8) {
            s.0 = s.0.wrapping_add(word(&pair[..4])).wrapping_add(s.1);
            s.1 = s.1.wrapping_add(word(&pair[4..])).wrapping_add(s.0);
        }
        s
    };
    let put = |to: &mut [u8], s: (u32, u32)| {
        to[..4].copy_from_slice(&s.0.to_be_bytes());
        to[4..8].copy_from_slice(&s.1.to_be_bytes());
    };
    let mut s = sum(&wal[..24], (0, 0));
    put(&mut wal[24..32], s);
    let salt = wal[16..24].to_vec();
    for frame in wal[32..]
        .chunks_mut(page_size + 24)
        .filter(|f| f.len() == page_size + 24)
    {
        frame[8..16].copy_from_slice(&salt);
        s = sum(&frame[24..], sum(&frame[..8], s));
        put(&mut frame[16..24], s);
    }
}

/// O tamanho de página, a base e um companheiro: o WAL, ou o `-journal`, que começa por outros bytes.
fn seeds() -> Vec<(usize, Vec<u8>, Option<Vec<u8>>)> {
    let folder = tempfile::tempdir().unwrap();
    let mut out = Vec::new();
    for page_size in [512, 1024] {
        for encoding in ["UTF-8", "UTF-16le"] {
            let mut rng = Rng(page_size as u64);
            let path = folder.path().join(format!("{page_size}{encoding}"));
            let shape = Shape {
                page_size,
                encoding,
                auto_vacuum: page_size / 1024,
                rows: 8,
                big: 3,
                wal: false,
            };
            let db = build(&path, &shape, &mut rng);
            db.execute_batch("delete from sms where _id%3=0; drop table big;")
                .unwrap();
            drop(db);
            out.push((page_size, Fixture::take("livres", &path)));

            let path = folder.path().join(format!("{page_size}{encoding}j"));
            let db = build(&path, &shape, &mut rng);
            db.execute_batch("pragma journal_mode=persist; delete from sms where _id%3=0;")
                .unwrap();
            drop(db);
            let mut journal = path.as_os_str().to_owned();
            journal.push("-journal");
            let mut fixture = Fixture::take("journal", &path);
            fixture.wal = std::fs::read(journal).ok();
            assert!(fixture.wal.is_some());
            out.push((page_size, fixture));

            let path = folder.path().join(format!("{page_size}{encoding}w"));
            let db = build(
                &path,
                &Shape {
                    rows: 6,
                    wal: true,
                    ..shape
                },
                &mut rng,
            );
            db.query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))
                .unwrap();
            db.execute_batch("update sms set body='x' where _id%2=0; delete from kv where k2<3;")
                .unwrap();
            out.push((page_size, Fixture::take("wal", &path)));
        }
    }
    out.into_iter().map(|(p, f)| (p, f.db, f.wal)).collect()
}

/// Um trabalho limitado: `max_steps` conta passos, e a saída não pode crescer sem relação com a entrada.
fn run(db: &[u8], wal: Option<&[u8]>) -> u64 {
    let mut events = 0;
    let mut decoder = Decoder::default();
    let mut encoder = Encoder::new(|block: &[u8]| {
        decoder
            .decode(block, |_, _| events += 1)
            .expect("o formato é nosso")
    });
    // Um cabeçalho de WAL começa sempre por 0x37.
    let (wal, journal) = match wal {
        Some(wal) if wal.first() != Some(&0x37) => (None, Some(wal)),
        wal => (wal, None),
    };
    let journal = journal.as_ref().map(|journal| journal as &dyn ReadAt);
    analyze(
        db,
        wal,
        journal,
        Limits {
            max_steps: 5_000_000,
            max_recovery_steps: 5_000_000,
            ..Limits::for_input(0)
        },
        &mut encoder,
    );
    drop(encoder);
    assert!(decoder.ended());
    events
}

#[test]
fn damaged_databases_never_stop_the_parser() {
    let count: u64 = std::env::var("FUZZ_SQLITE").map_or(20_000, |n| n.parse().unwrap());
    let seeds = seeds();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4)) as u64;
    let results: Vec<(u64, u64, Duration)> = std::thread::scope(|scope| {
        let work = (0..threads).map(|thread| {
            let seeds = &seeds;
            scope.spawn(move || {
                let (mut useful, mut events, mut slowest) = (0, 0, Duration::ZERO);
                for i in (thread..count).step_by(threads as usize) {
                    // Cada caso repete-se só com o seu número.
                    let mut rng = Rng(i);
                    let (page_size, db, wal) = &seeds[rng.below(seeds.len())];
                    let (mut db, mut wal) = (db.clone(), wal.clone());
                    match &mut wal {
                        Some(wal) if rng.below(2) == 0 => {
                            damage(wal, &mut rng, *page_size, 24);
                            if rng.below(4) != 0 {
                                sign(wal, *page_size);
                            }
                        }
                        _ => damage(&mut db, &mut rng, *page_size, 0),
                    }
                    let start = Instant::now();
                    let n = catch_unwind(AssertUnwindSafe(|| run(&db, wal.as_deref())))
                        .unwrap_or_else(|_| panic!("o caso {i} parou o parser"));
                    slowest = slowest.max(start.elapsed());
                    events += n;
                    useful += u64::from(n > 20);
                }
                (useful, events, slowest)
            })
        });
        work.collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect()
    });
    let useful: u64 = results.iter().map(|r| r.0).sum();
    let slowest = results.iter().map(|r| r.2).max().unwrap();
    println!("{count} casos, {useful} com linhas lidas, o mais lento {slowest:?}");
    // Se quase todos fossem recusados à entrada, o teste não provava nada.
    assert!(
        useful * 2 > count,
        "só {useful} de {count} chegaram às linhas"
    );
    assert!(
        slowest < Duration::from_secs(5),
        "um caso demorou {slowest:?}"
    );
}

/// A saída vem de um processo que lê bases hostis: o host também não confia nela.
#[test]
fn damaged_output_is_refused_without_stopping_the_host() {
    let (_, db, wal) = seeds().pop().unwrap();
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(|block: &[u8]| blocks.push(block.to_vec()));
    analyze(
        &db[..],
        wal.as_deref(),
        None,
        Limits::for_input(0),
        &mut encoder,
    );
    drop(encoder);
    let block = &blocks[0];
    let read = |block: &[u8]| Decoder::default().decode(block, |_, _| ());
    assert!(read(block).is_ok());
    assert!(read(&block[..block.len() - 1]).is_err());
    let mut refused = 0;
    for i in 0..20_000 {
        let mut rng = Rng(i);
        let mut bad = block.clone();
        for _ in 0..=rng.below(4) {
            let at = rng.below(bad.len());
            bad[at] = rng.next() as u8;
        }
        refused += u32::from(read(&bad).is_err());
    }
    // A maioria das mudanças cai dentro de um texto, e aí a saída continua bem formada.
    assert!(refused > 1_000, "{refused}");
}

/// O que a saída não pode dizer, mesmo bem formada.
#[test]
fn an_impossible_output_is_refused() {
    let table = |previous: u8, name: &str| {
        let mut b = vec![b'c', previous];
        b.extend_from_slice(&u32::try_from(name.len()).unwrap().to_le_bytes());
        b.extend_from_slice(name.as_bytes());
        b.push(b'.');
        b
    };
    let row = |origin: u8, table: u32, values: &[u8]| {
        let mut b = vec![b'r', origin, 0];
        b.extend_from_slice(&[0; 14]);
        b.extend_from_slice(&table.to_le_bytes());
        b.extend_from_slice(values);
        b.push(b'.');
        b
    };
    let end = |rows: u64| {
        let mut b = vec![b'e'];
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&rows.to_le_bytes());
        b.extend_from_slice(&[0; 16]);
        b
    };
    let read = |parts: &[Vec<u8>]| {
        let mut decoder = Decoder::default();
        let ok = decoder.decode(&parts.concat(), |_, _| ()).is_ok();
        // Depois de uma recusa, nada mais se aceita.
        assert_eq!(ok, decoder.decode(&[], |_, _| ()).is_ok() && ok);
        assert!(ok || decoder.decode(&end(0), |_, _| ()).is_err());
        assert!(!ok || decoder.ended());
        ok
    };
    let now = || table(0, "t");
    assert!(read(&[now(), row(b'L', 0, b"n"), end(1)]));
    assert!(
        !read(&[now(), row(b'L', 0, b"n"), end(99)]),
        "faltam linhas"
    );
    assert!(
        !read(&[now(), row(b'L', 0, b"n"), now(), end(1)]),
        "tabela tarde"
    );
    assert!(
        !read(&[table(1, "t"), row(b'L', 0, b"n"), end(1)]),
        "viva na forma antiga"
    );
    assert!(read(&[table(1, "t"), row(b'S', 0, b"n"), end(1)]));
    assert!(
        !read(&[now(), row(b'L', 1, b"n"), end(1)]),
        "tabela por anunciar"
    );
    assert!(!read(&[now(), end(0), end(0)]), "depois do fim");
    assert!(
        !read(&[now(), row(b'L', 0, &[b'n'; 40_000]), end(1)]),
        "colunas a mais"
    );
    assert!(!read(&[now().repeat(1_000_000), end(0)]), "tabelas a mais");
}
