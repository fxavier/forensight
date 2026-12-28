//! O módulo WebAssembly: um ficheiro em cada fonte, a partir da 0, sem lugares vazios.

#![forbid(unsafe_code)]

use parser_api::Source;
use parser_sqlite::wire::Encoder;

fn main() {
    let files = (0..).map_while(Source::open);
    parser_signature::analyze(files, &mut Encoder::new(parser_api::emit));
}
