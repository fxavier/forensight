//! O módulo WebAssembly: a property list na fonte 0.

#![forbid(unsafe_code)]

use parser_api::Source;
use parser_sqlite::wire::Encoder;

fn main() {
    let Some(source) = Source::open(0) else {
        return;
    };
    let mut output = Encoder::new(parser_api::emit);
    parser_structured_text::analyze(&source, &mut output);
}
