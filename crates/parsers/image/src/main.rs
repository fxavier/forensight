//! O módulo WebAssembly: uma imagem na fonte 0, para a ver, ou na fonte 1, para a comparar com outras; e um só bloco de
//! saída.

#![forbid(unsafe_code)]

use parser_api::Source;

fn main() {
    if let Some(source) = Source::open(0) {
        parser_api::emit(&parser_image::preview(&source));
    } else if let Some(source) = Source::open(1) {
        parser_api::emit(&parser_image::likeness(&source));
    }
}
