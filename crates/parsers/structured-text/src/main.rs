//! O módulo WebAssembly. O lugar da única fonte diz o que ela é: uma property list, JSON, XML ou uma resposta
//! de um Android.

#![forbid(unsafe_code)]

use parser_api::Source;
use parser_sqlite::wire::Encoder;
use parser_structured_text::Format;

fn main() {
    let formats = [Format::Plist, Format::Json, Format::Xml, Format::Content];
    for (place, format) in (0..).zip(formats) {
        if let Some(source) = Source::open(place) {
            let mut output = Encoder::new(parser_api::emit);
            parser_structured_text::analyze(&source, format, &mut output);
            return;
        }
    }
}
