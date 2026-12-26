//! O módulo WebAssembly: uma imagem na fonte 0, e um só bloco de saída.

#![forbid(unsafe_code)]

use parser_api::Source;

fn main() {
    if let Some(source) = Source::open(0) {
        parser_api::emit(&parser_image::preview(&source));
    }
}
