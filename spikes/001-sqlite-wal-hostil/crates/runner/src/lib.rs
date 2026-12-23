#![forbid(unsafe_code)]
pub mod sandbox;
use sha2::{Digest, Sha256};
use sqlite_evidence::wire::{Event, Owned};

pub fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    b.iter().fold(String::with_capacity(b.len() * 2), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

/// Forma canónica comparável com a verdade gerada pelo SQLite oficial.
pub fn canonical(e: &Event) -> String {
    let long = |t: char, b: &[u8]| if b.len() > 64 { format!("{t}#{}", hex(&Sha256::digest(b))) } else { format!("{t}:{}", hex(b)) };
    match e {
        Event::Warn { kind, page, detail } => format!("!|{kind}|{page}|{detail}"),
        Event::Row { origin, table, rowid, truncated, values, .. } => {
            let mut s = format!("{}{}|{table}|{}", *origin as char, if *truncated { "~" } else { "" }, rowid.map_or(String::new(), |r| r.to_string()));
            for v in values {
                s.push('|');
                s += &match v {
                    Owned::Null => "n".into(),
                    Owned::Absent => "a".into(),
                    Owned::Int(i) => format!("i:{i}"),
                    Owned::Real(r) => format!("r:{r:016x}"),
                    Owned::Text(b) => long('t', b),
                    Owned::Blob(b) => long('b', b),
                };
            }
            s
        }
    }
}
pub mod fuzz;
pub mod harness;
