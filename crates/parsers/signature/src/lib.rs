//! Diz o que cada ficheiro é, pelos bytes. O nome não entra aqui.
//!
//! Lê bytes hostis, de muitos ficheiros de cada vez: nada aqui confia num tamanho nem numa posição, e um
//! ficheiro estragado nunca impede de ler os outros.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::borrow::Cow;

use parser_api::ReadAt;
use parser_sqlite::{Meta, Origin, Sink, Summary, Table, Value, Warn};

/// O que se lê de cada ficheiro, no máximo: o princípio e o fim.
pub const HEAD: u64 = 64 << 10;
pub const TAIL: u64 = 128 << 10;

/// Uma linha por ficheiro. `file` conta a partir de 1, e é também a página de um aviso.
pub const FILES: (&str, [&str; 6]) = (
    "files",
    ["file", "format", "encryption", "proof", "entropy", "state"],
);

/// Identifica cada ficheiro. O que não se conseguir ler gera um aviso com o seu número.
pub fn analyze<I: ReadAt>(files: impl Iterator<Item = I>, sink: &mut impl Sink) {
    sink.table(Table {
        name: FILES.0,
        previous: false,
        columns: Some(&mut FILES.1.iter().copied()),
    });
    let mut summary = Summary::default();
    for (number, file) in (1_u32..).zip(files) {
        let text = |text: &'static str| Value::Text(Cow::Borrowed(text.as_bytes()));
        let mut byte = [0];
        let (format, state) = if file.size() == 0 {
            (text("EMPTY"), "READ")
        } else if file.read_at(0, &mut byte).is_err() {
            summary.warnings += 1;
            sink.warn(Warn::FileUnreadable, Some(0), number, 0);
            (Value::Null, "UNREADABLE")
        } else {
            (text("UNKNOWN"), "READ")
        };
        summary.rows += 1;
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(number.into()),
            page: number,
            offset: 0,
            truncated: false,
            version: None,
        };
        let values = [
            Value::Int(number.into()),
            format,
            text("NOT_SEEN"),
            Value::Null,
            Value::Null,
            text(state),
        ];
        sink.row(&meta, &mut values.into_iter());
    }
    sink.end(&summary);
}
