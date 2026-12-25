//! O módulo WebAssembly: uma imagem em cada fonte, a partir da 0, sem lugares vazios.

#![forbid(unsafe_code)]

use parser_api::Source;
use parser_sqlite::wire::Encoder;

fn main() {
    let images = (0..).map_while(Source::open);
    parser_exif::analyze(images, &mut Encoder::new(parser_api::emit));
}
