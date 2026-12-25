//! O módulo WebAssembly: base na fonte 0 e, se existir, WAL na fonte 1.

#![forbid(unsafe_code)]

use parser_api::{ReadAt, Source};
use parser_sqlite::{Limits, analyze, wire::Encoder};

fn main() {
    let Some(db) = Source::open(0) else { return };
    let wal = Source::open(1);
    let mut output = Encoder::new(parser_api::emit);
    let bytes = db
        .size()
        .saturating_add(wal.as_ref().map_or(0, ReadAt::size));
    analyze(&db, wal.as_ref(), Limits::for_input(bytes), &mut output);
}
