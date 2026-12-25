//! O texto de um `NSAttributedString` gravado pelo `NSArchiver`, como no `attributedBody` do iPhone.

/// Só o texto, que é o primeiro valor. `None` se não for este formato ou se estiver cortado.
pub(crate) fn attributed_text(bytes: &[u8]) -> Option<String> {
    const CLASS: &[u8] = b"\x08NSString";
    let rest = bytes.strip_prefix(b"\x04\x0bstreamtyped")?;
    let at = rest.windows(CLASS.len()).position(|part| part == CLASS)?;
    // Versão da classe, referência à classe de cima, e um valor do tipo «+»: bytes com tamanho.
    let ([1, _, 0x84, 1, b'+'], rest) = rest.get(at + CLASS.len()..)?.split_first_chunk::<5>()?
    else {
        return None;
    };
    let (&size, rest) = rest.split_first()?;
    let (size, rest) = match size {
        0x81 => {
            let (size, rest) = rest.split_first_chunk()?;
            (u32::from(u16::from_le_bytes(*size)), rest)
        }
        0x82 => {
            let (size, rest) = rest.split_first_chunk()?;
            (u32::from_le_bytes(*size), rest)
        }
        ..=0x7f => (u32::from(size), rest),
        _ => return None,
    };
    let text = rest.get(..usize::try_from(size).ok()?)?;
    std::str::from_utf8(text).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O que o `NSArchiver` de um macOS 15 escreve antes do tamanho do texto.
    const PLAIN: &[u8] =
        b"\x04\x0bstreamtyped\x81\xe8\x03\x84\x01@\x84\x84\x84\x12NSAttributedString\
        \x00\x84\x84\x08NSObject\x00\x85\x92\x84\x84\x84\x08NSString\x01\x94\x84\x01+";
    const MUTABLE: &[u8] = b"\x04\x0bstreamtyped\x81\xe8\x03\x84\x01@\x84\x84\x84\x19\
        NSMutableAttributedString\x00\x84\x84\x12NSAttributedString\x00\x84\x84\x08NSObject\x00\x85\
        \x92\x84\x84\x84\x0fNSMutableString\x01\x84\x84\x08NSString\x01\x95\x84\x01+";
    const AFTER: &[u8] = b"\x86\x84\x02iI\x01\x11\x92\x84\x84\x84\x0cNSDictionary\x00";

    #[test]
    fn the_text_comes_out_whole_at_every_size() {
        let long = "a".repeat(300);
        let huge = "ã".repeat(40_000);
        for (size, text) in [
            (&b"\x14"[..], "Olá, amanhã às 9h"),
            (b"\x81\x2c\x01", &long),
            (b"\x82\x80\x38\x01\x00", &huge),
            (b"\x00", ""),
        ] {
            for start in [PLAIN, MUTABLE] {
                let bytes = [start, size, text.as_bytes(), AFTER].concat();
                assert_eq!(attributed_text(&bytes).as_deref(), Some(text));
            }
        }
    }

    #[test]
    fn a_damaged_one_is_never_read_as_empty() {
        let whole = [PLAIN, b"\x05", b"texto"].concat();
        assert_eq!(attributed_text(&whole).as_deref(), Some("texto"));
        for end in 0..whole.len() {
            assert_eq!(attributed_text(&whole[..end]), None, "{end}");
        }
        for (size, text) in [
            (&b"\x02"[..], &b"\xff\xff"[..]),
            (b"\x82\xff\xff\xff\xff", b"x"),
            (b"\x90", b"x"),
        ] {
            assert_eq!(attributed_text(&[PLAIN, size, text].concat()), None);
        }
        assert_eq!(attributed_text(b"bplist00"), None);
    }
}
