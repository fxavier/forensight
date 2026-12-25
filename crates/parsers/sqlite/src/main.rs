//! O módulo WebAssembly: a base na fonte 0 e, se existirem, o WAL na fonte 1 e o `-journal` na 2.

#![forbid(unsafe_code)]

use parser_api::{ReadAt, Source};
use parser_sqlite::{Limits, analyze, wire::Encoder};

fn main() {
    let Some(db) = Source::open(0) else { return };
    let wal = Source::open(1);
    let journal = Source::open(2);
    let mut output = Encoder::new(parser_api::emit);
    let bytes = db
        .size()
        .saturating_add(wal.as_ref().map_or(0, ReadAt::size))
        .saturating_add(journal.as_ref().map_or(0, ReadAt::size));
    let journal = journal.as_ref().map(|journal| journal as &dyn ReadAt);
    let limits = Limits::for_input(bytes);
    analyze(&db, wal.as_ref(), journal, limits, &mut output);
}
