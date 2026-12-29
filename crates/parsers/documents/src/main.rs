//! O módulo WebAssembly: um ficheiro em cada fonte, a partir da 0, sem lugares vazios.

#![forbid(unsafe_code)]

use parser_api::Source;
use parser_sqlite::wire::Encoder;

#[global_allocator]
static MEMORY: parser_api::Counted = parser_api::Counted;

fn main() {
    let files = (0..).map_while(Source::open);
    parser_documents::analyze(files, &mut Encoder::new(parser_api::emit));
}
