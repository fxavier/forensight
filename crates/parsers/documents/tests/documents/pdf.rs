//! PDF feitos à mão: o que um programa verdadeiro não escreve, ou raras vezes.

use std::fmt::Write as _;

use super::{
    build::{PLAIN, deflated, pdf, sheet_of_paper, stream},
    hostile::{SMALL, between},
    *,
};

/// Uma página com este conteúdo e esta fonte.
fn with_font(content: &str, font: &str, more: &[Vec<u8>]) -> Doc {
    one(&pdf(&sheet_of_paper(
        stream("", content.as_bytes()),
        font,
        more,
    )))
}

fn page(content: &str) -> Doc {
    with_font(content, PLAIN, &[])
}

/// Um PDF pode não ter um único espaço: diz só onde está cada letra.
#[test]
fn spaces_and_lines_come_from_the_places() {
    for (content, expected) in [
        ("BT/F 10 Tf(ola)Tj(mundo)Tj ET", "olamundo"),
        // As larguras da Helvetica: «ola» ocupa 13,34.
        ("BT/F 10 Tf(ola)Tj 13.4 0 Td(s)Tj ET", "olas"),
        ("BT/F 10 Tf(ola)Tj 17 0 Td(mundo)Tj ET", "ola mundo"),
        ("BT/F 10 Tf(ola )Tj 17 0 Td(mundo)Tj ET", "ola mundo"),
        ("BT/F 10 Tf(ola)Tj 0 -12 Td(mundo)Tj ET", "ola\nmundo"),
        ("BT/F 10 Tf(ola)Tj -200 0 Td(mundo)Tj ET", "ola\nmundo"),
        ("BT/F 10 Tf[(o)-30(la)-250(mundo)]TJ ET", "ola mundo"),
        // Mais juntas do que o normal não são duas linhas.
        ("BT/F 10 Tf[(ola)90(mundo)]TJ ET", "olamundo"),
        (
            "BT/F 10 Tf 12 TL(ola)Tj T*(mundo)Tj(!)' ET",
            "ola\nmundo\n!",
        ),
        ("BT/F 10 Tf 12 TL(a)Tj 5 0(b c)\" ET", "a\nb c"),
        ("BT/F 10 Tf 0 -12 TD(a)Tj T*(b)Tj ET", "a\nb"),
        // Um expoente está na mesma linha.
        ("BT/F 10 Tf(m)Tj 4 Ts(2)Tj 0 Ts(a)Tj ET", "m2a"),
        // A escala está na matriz, e não no tamanho da letra.
        (
            "q 10 0 0 10 50 50 cm BT/F 1 Tf(ola)Tj 1.7 0 Td(mundo)Tj ET Q",
            "ola mundo",
        ),
        (
            "BT/F 1 Tf 10 0 0 10 50 50 Tm(ola)Tj 10 0 0 10 50 20 Tm(mundo)Tj ET",
            "ola\nmundo",
        ),
        // De pé: uma linha é uma linha em qualquer direção.
        (
            "BT/F 10 Tf 0 1 -1 0 9 9 Tm(ola)Tj 0 1 -1 0 9 26 Tm(mundo)Tj 0 1 -1 0 21 9 Tm(x)Tj ET",
            "ola mundo\nx",
        ),
        // Muito afastadas de propósito, letra a letra.
        ("BT/F 10 Tf 5 Tc(ola)Tj ET", "ola"),
        ("BT/F 10 Tf 10 Tw(a b)Tj 24 0 Td(c)Tj ET", "a bc"),
        ("BT/F 10 Tf 200 Tz(ola)Tj 27 0 Td(s)Tj ET", "olas"),
        // Uma imagem no meio do conteúdo não é texto.
        (
            "BT/F 10 Tf(a)Tj ET BI/W 1/H 1 ID (x)Tj \u{1} EI BT/F 10 Tf 0 -12 Td(b)Tj ET",
            "a\nb",
        ),
    ] {
        let doc = page(content);
        assert!(doc.whole(), "{content}: {doc:?}");
        assert_eq!(doc.text, [piece("PAGE", 1, "", expected)], "{content}");
    }
}

/// O texto entre parênteses e em hexadecimal (7.3.4).
#[test]
fn every_way_to_write_a_string_is_read() {
    let doc = page(
        r"BT/F 9 Tf(a\(b\)(c)\101\1012\\\
d)Tj<4 1 42 4>Tj%(nada)Tj
(\351)Tj ET",
    );
    assert_eq!(doc.of("PAGE"), "a(b)(c)AA2\\dAB@é");
}

/// Uma letra que o ficheiro não diz qual é diz-se que não se sabe. Não se inventa.
#[test]
fn a_letter_nobody_knows_is_never_guessed() {
    let show = |text: &str| format!("BT/F 9 Tf({text})Tj ET");
    let flags = "/FontDescriptor<</Flags 4>>";
    for (font, text, expected) in [
        // Os nomes das letras (Adobe Glyph List Specification, 2).
        (
            "/Type1/Encoding<</Differences[65/eacute/uni00E3/u1F693/f_i/T_h.liga 97/fi]>>",
            "ABCDEa",
            "éã🚓fiThfi",
        ),
        (
            "/Type1/Encoding<</Differences[65/g12/.notdef]>>",
            "AB-",
            "\u{fffd}-",
        ),
        (
            "/Type1/Encoding<</BaseEncoding/MacRomanEncoding/Differences[65/ccedilla]>>",
            r"A\216",
            "çé",
        ),
        ("/Type1", "a'", "a\u{2019}"),
        // Os símbolos não dizem que letras são.
        (&format!("/TrueType{flags}"), "abc", "\u{fffd}"),
        (
            &format!("/TrueType{flags}/Encoding/WinAnsiEncoding"),
            "abc",
            "abc",
        ),
        ("/Type1/BaseFont/ZapfDingbats", "abc", "\u{fffd}"),
        ("/Type1/BaseFont/Symbol", "abc", "αβχ"),
        (
            "/Type1/BaseFont/AAAAAA+Symbol/FontDescriptor<</Flags 4>>",
            "abc",
            "\u{fffd}",
        ),
        (
            "/Type3/FontMatrix[.001 0 0 .001 0 0]/Encoding<</Differences[97/a/agrave/g9]>>",
            "abc",
            "aà\u{fffd}",
        ),
        (
            "/Type0/Encoding/Identity-H/DescendantFonts[<<>>]",
            "abcd",
            "\u{fffd}",
        ),
        (
            "/Type0/Encoding/UniJIS-UCS2-H/DescendantFonts[<<>>]",
            r"\000a\000\347",
            "aç",
        ),
        (
            "/Type0/Encoding/90ms-RKSJ-H/DescendantFonts[<<>>]",
            "abcd",
            "\u{fffd}",
        ),
    ] {
        let doc = with_font(&show(text), &format!("<</Type/Font/Subtype{font}>>"), &[]);
        assert_eq!(doc.of("PAGE"), expected, "{font}");
        assert_eq!(doc.damaged, expected.contains('\u{fffd}'), "{font}");
    }
    // Sem fonte nenhuma, também não.
    let doc = page("BT/G 9 Tf(abc)Tj ET");
    assert_eq!((doc.damaged, &*doc.of("PAGE")), (true, "\u{fffd}"));
}

/// O mapa da fonte (9.10.3) vale mais do que os nomes.
#[test]
fn the_map_of_a_font_says_its_letters() {
    let font = "<</Type/Font/Subtype/Type0/Encoding/Identity-H/ToUnicode 6 0 R/DescendantFonts[<</DW 500>>]>>";
    let map = "1 begincodespacerange<0000><ffff>endcodespacerange
        2 beginbfchar<0001><00e7><0002><D83DDE93>endbfchar
        3 beginbfrange<0010><0012><0061><0020><0021>[<00660069><E000>]<0030><0031><00410042>endbfrange";
    let shown = "BT/F 9 Tf<00010002001000110012002000210030003100ff>Tj ET";
    for map in [stream("", map.as_bytes()), deflated("", map.as_bytes())] {
        let doc = with_font(shown, font, &[map]);
        // Um código de uso privado não diz que letra é; e o último não está no mapa.
        assert_eq!(doc.of("PAGE"), "ç🚓abcfi\u{fffd}ABAC\u{fffd}");
        assert!(doc.damaged);
    }
    // Só o nome do mapa que não muda nada: cada código já é a letra.
    let named = font.replace("6 0 R", "/Identity-H");
    let doc = with_font("BT/F 9 Tf<004100e7d83dde93>Tj ET", &named, &[]);
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "Aç🚓"));
    // Um byte ou dois, conforme o mapa da codificação.
    let font = "<</Type/Font/Subtype/Type0/Encoding 7 0 R/ToUnicode 6 0 R/DescendantFonts[<<>>]>>";
    let map = "beginbfchar<41><0061><8142><0062>endbfchar";
    let codes = "begincodespacerange<00><7f><8100><9fff>endcodespacerange";
    let more = [stream("", map.as_bytes()), stream("", codes.as_bytes())];
    let doc = with_font("BT/F 9 Tf<41814241>Tj ET", font, &more);
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "aba"));
    // Numa fonte simples, o que falta no mapa está na codificação.
    let font = format!("{}/ToUnicode 6 0 R>>", PLAIN.trim_end_matches(">>"));
    let doc = with_font(
        "BT/F 9 Tf(AB)Tj ET",
        &font,
        &[stream("", b"beginbfchar<41><0078>endbfchar")],
    );
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "xB"));
}

/// O LZW da norma (7.4.4.2).
fn lzw(data: &[u8], early: usize) -> Vec<u8> {
    let mut table = std::collections::HashMap::new();
    let (mut bits, mut last) = (String::new(), Vec::new());
    let mut width = 9;
    write!(bits, "{:09b}", 256).unwrap();
    let code = |table: &std::collections::HashMap<Vec<u8>, usize>, text: &[u8]| match text {
        [byte] => usize::from(*byte),
        text => table[text],
    };
    for byte in data {
        let mut next: Vec<u8> = last.clone();
        next.push(*byte);
        if next.len() == 1 || table.contains_key(&next) {
            last = next;
            continue;
        }
        write!(bits, "{:0width$b}", code(&table, &last)).unwrap();
        table.insert(next, 258 + table.len());
        last = vec![*byte];
        // Quem escreve vai uma entrada à frente de quem lê.
        let count = 257 + table.len() + early;
        width = [9, 10, 11]
            .into_iter()
            .find(|bits| count < 1 << bits)
            .unwrap_or(12);
        if table.len() == 4094 - 258 {
            write!(bits, "{:012b}", 256).unwrap();
            table.clear();
            width = 9;
        }
    }
    write!(bits, "{:0width$b}", code(&table, &last)).unwrap();
    write!(bits, "{:0width$b}", 257).unwrap();
    let bytes = bits.as_bytes().chunks(8);
    bytes
        .map(|byte| {
            (0..)
                .zip(byte)
                .map(|(at, bit)| (bit - b'0') << (7 - at))
                .sum()
        })
        .collect()
}

/// Cada filtro (7.4), sozinho e depois de outro.
#[test]
fn every_filter_of_text_is_undone() {
    let content = b"BT/F 9 Tf(ola)Tj ET";
    let hex: String = content.iter().map(|byte| format!("{byte:02x} ")).collect();
    let hex = format!("{hex}>");
    let mut runs = vec![content.len() as u8 - 1];
    runs.extend(content);
    runs.extend([255, b' ', 128]);
    let mut rows = Vec::new();
    // Cada linha com a sua previsão (PNG, 9.2), e o resultado tem de ser o mesmo.
    let (width, mut above) = (6, vec![0_u8; 6]);
    let padded = [&content[..], &b" ".repeat(40)].concat();
    for (kind, row) in (0..5).zip(padded.chunks(width)) {
        rows.push(kind);
        for at in 0..width {
            let get = |from: &[u8]| at.checked_sub(1).map_or(0, |at| from[at]);
            let (left, up, corner) = (get(row), above[at], get(&above));
            let guess = match kind {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                _ => {
                    let guess = i16::from(left) + i16::from(up) - i16::from(corner);
                    let away = |byte: u8| (guess - i16::from(byte)).abs();
                    *[left, up, corner]
                        .iter()
                        .min_by_key(|byte| away(**byte))
                        .unwrap()
                }
            };
            rows.push(row[at].wrapping_sub(guess));
        }
        above = row.to_vec();
    }
    for (name, dict, data) in [
        ("nenhum", "", content.to_vec()),
        (
            "hexadecimal",
            "/Filter/ASCIIHexDecode",
            hex.clone().into_bytes(),
        ),
        ("repetições", "/Filter[/RunLengthDecode]", runs),
        (
            "PNG",
            "/Filter/FlateDecode/DecodeParms<</Predictor 15/Columns 6>>",
            { miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6) },
        ),
        ("dois", "/Filter[/AHx/Fl]/DecodeParms[null null]", {
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(content, 6);
            let mut text = String::new();
            packed
                .iter()
                .for_each(|byte| write!(text, "{byte:02X}").unwrap());
            text.into_bytes()
        }),
        // Feito com o `base64.a85encode` do Python.
        (
            "85",
            "/Filter/ASCII85Decode",
            br#"6<#U-+?:QDAghS6@4>/j+@T6~>"#.to_vec(),
        ),
    ] {
        let doc = one(&pdf(&sheet_of_paper(stream(dict, &data), PLAIN, &[])));
        assert!(doc.whole(), "{name}: {doc:?}");
        assert_eq!(doc.of("PAGE"), "ola", "{name}");
    }
    // Grande que chegue para os códigos passarem de 9 a 12 bits, e com as duas maneiras de contar.
    let words: String = (0..6_000).map(|word| format!("{word} ")).collect();
    let long = format!("BT/F 9 Tf({words})Tj ET");
    for (early, options) in [(1, ""), (0, "/DecodeParms<</EarlyChange 0>>")] {
        let packed = lzw(long.as_bytes(), early);
        let dict = format!("/Filter/LZWDecode{options}");
        let doc = one(&pdf(&sheet_of_paper(stream(&dict, &packed), PLAIN, &[])));
        assert!(doc.whole(), "{early}");
        assert_eq!(doc.of("PAGE"), words);
    }
    // O exemplo da norma (7.4.4.2).
    assert_eq!(
        lzw(b"-----A---B", 1),
        b"\x80\x0b\x60\x50\x22\x0c\x0c\x85\x01"
    );
    // Um filtro de imagens não dá texto, e o que lá estava não se leu.
    let doc = one(&pdf(&sheet_of_paper(
        stream("/Filter/DCTDecode", content),
        PLAIN,
        &[],
    )));
    assert!(doc.damaged && doc.text.is_empty());
}

/// Uma digitalização diz-se inteira e sem texto. Uma página que não se conseguiu ler, não.
#[test]
fn only_a_document_read_whole_has_no_text() {
    let image = stream(
        "/Subtype/Image/Filter/DCTDecode/Width 1/Height 1",
        b"\xff\xd8\xff",
    );
    let doc = with_font("q 9 0 0 9 0 0 cm/X Do Q", PLAIN, &[image]);
    assert!(doc.whole() && doc.text.is_empty() && doc.parts == Some(1));
    let mut objects = sheet_of_paper(stream("", b""), PLAIN, &[]);
    objects[2] = b"<</Type/Page>>".to_vec();
    assert!(one(&pdf(&objects)).whole());
    for broken in [
        b"<</Type/Page/Contents 5 0 R>>".to_vec(),
        b"<</Type/Page/Contents[5 0 R]>>".to_vec(),
    ] {
        objects[2] = broken;
        assert!(one(&pdf(&objects)).damaged);
    }
    assert!(page("BT/F 9 Tf(").damaged);
    objects[1] = b"<</Type/Pages/Kids[]>>".to_vec();
    assert!(one(&pdf(&objects)).damaged);
}

/// As notas de quem leu, com o nome delas, e o que se escreveu num campo.
#[test]
fn notes_and_filled_fields_are_read() {
    let mut objects = sheet_of_paper(stream("", b"BT/F 9 Tf(corpo)Tj ET"), PLAIN, &[]);
    objects[2] = b"<</Type/Page/Contents 4 0 R/Annots[6 0 R 7 0 R 8 0 R]>>".to_vec();
    objects.extend([
        b"<</Subtype/Text/Contents<FEFF006E00E3006F>/T(Z\\351)>>".to_vec(),
        b"<</Subtype/Widget/Contents(ajuda)/AP<</N 9 0 R>>>>".to_vec(),
        b"<</Subtype/Highlight/Contents(sem nome\\200\\015\\012a\\015b\\012c\\015\\015\\012d)>>"
            .to_vec(),
        stream(
            "/Subtype/Form/Resources<</Font<</F 5 0 R>>>>",
            b"BT/F 9 Tf 0 -99 Td(escrito)Tj ET",
        ),
    ]);
    objects[5] = b"<</Subtype/Text/Contents<FEFF006E00E3006F>/T(Z\\351)>>".to_vec();
    let doc = one(&pdf(&objects));
    assert!(doc.whole(), "{doc:?}");
    let expected = [
        piece("PAGE", 1, "", "corpo\nescrito"),
        piece("COMMENT", 1, "Zé", "não"),
        piece("COMMENT", 1, "", "sem nome•\na\nb\nc\n\nd"),
    ];
    assert_eq!(doc.text, expected);
}

/// O que está dentro de um desenho usa os recursos dele, ou os da página.
#[test]
fn a_drawing_inside_a_page_is_read() {
    let form = stream(
        "/Subtype/Form/Matrix[2 0 0 2 0 0]",
        b"BT/F 10 Tf(ola)Tj 17 0 Td(mundo)Tj ET",
    );
    let doc = with_font("/X Do", PLAIN, &[form]);
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "ola mundo"));
}

fn replaced(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = bytes
        .windows(from.len())
        .position(|part| part == from.as_bytes());
    let at = at.unwrap_or_else(|| panic!("{from}"));
    [&bytes[..at], to.as_bytes(), &bytes[at + from.len()..]].concat()
}

/// Com as tabelas estragadas procuram-se os objetos no ficheiro, e diz-se.
#[test]
fn a_broken_table_is_rebuilt_and_told() {
    let good = pdf(&sheet_of_paper(
        stream("", b"BT/F 9 Tf(ola)Tj ET"),
        PLAIN,
        &[],
    ));
    assert!(one(&good).whole());
    let shifted = [b"lixo antes\n", &good[..]].concat();
    let doc = one(&shifted);
    assert!(doc.whole(), "os sítios contam-se do %PDF: {doc:?}");
    let table = good
        .windows(6)
        .position(|part| part == b"\nxref\n")
        .unwrap();
    for (name, bytes) in [
        (
            "sítio da tabela",
            replaced(&good, "startxref\n", "startxref\n9"),
        ),
        (
            "sítio de um objeto",
            replaced(&good, "%PDF-1.7\n", "%PDF-1.7\n%desviado\n"),
        ),
        ("sítios trocados", {
            // As linhas da tabela do conteúdo e da fonte, de 20 bytes, depois de `xref`, de `0 6` e das quatro primeiras.
            let (mut bytes, at) = (good.clone(), table + 6 + 4 + 80);
            let (first, second) = bytes[at..at + 40].split_at_mut(20);
            first.swap_with_slice(second);
            bytes
        }),
        ("sem tabela", good[..table].to_vec()),
        (
            "tamanho de um fluxo",
            replaced(&good, "/Length 19", "/Length 7"),
        ),
        (
            "tamanho enorme",
            replaced(&good, "/Length 19", "/Length 99999999999"),
        ),
        (
            "tamanho negativo",
            replaced(&good, "/Length 19", "/Length -1"),
        ),
    ] {
        let doc = between(&bytes, Limits::default());
        assert!(doc.damaged && !doc.cut, "{name}: {doc:?}");
        assert_eq!(doc.of("PAGE"), "ola", "{name}");
    }
    // Um texto que fala de PDF é um texto.
    let doc = one(b"o ficheiro comeca por %PDF-1.7");
    assert_eq!((&*doc.format, doc.whole()), ("TEXT", true));
}

/// Uma versão nova acrescenta-se ao fim: vale a última, e o que se apagou não volta.
#[test]
fn the_newest_version_of_an_object_is_the_one() {
    let old = pdf(&sheet_of_paper(
        stream("", b"BT/F 9 Tf(velho)Tj ET"),
        PLAIN,
        &[],
    ));
    let table = old.windows(5).position(|part| part == b"xref\n").unwrap();
    let at = old.len();
    let object = stream("", b"BT/F 9 Tf(novo)Tj ET");
    let mut new = [&old[..], b"4 0 obj\n", &object, b"\nendobj\n"].concat();
    let start = new.len();
    let end = format!(
        "xref\n4 1\n{at:010} 00000 n \ntrailer\n<</Root 1 0 R/Prev {table}>>\nstartxref\n{start}\n%%EOF"
    );
    new.extend(end.as_bytes());
    let doc = one(&new);
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "novo"));
    // Apagado: a página já não tem conteúdo, e o antigo não se mostra.
    let gone = replaced(
        &new,
        &format!("{at:010} 00000 n"),
        &format!("{at:010} 00001 f"),
    );
    let doc = one(&gone);
    assert!(doc.text.is_empty() && doc.parts == Some(1));
    // Uma tabela que aponta para si própria.
    let loops = replaced(&new, &format!("/Prev {table}"), &format!("/Prev {start}"));
    assert!(between(&loops, SMALL).damaged);
}

/// Nada de um cifrado se lê nem se tenta, seja qual for a palavra-passe.
#[test]
fn an_encrypted_file_is_never_opened() {
    let good = pdf(&sheet_of_paper(
        stream("", b"BT/F 9 Tf(ola)Tj ET"),
        PLAIN,
        &[],
    ));
    let locked = replaced(
        &good,
        "/Root 1 0 R",
        "/Root 1 0 R/Encrypt<</Filter/Standard/V 1>>",
    );
    // Também se as tabelas não servirem.
    for bytes in [
        locked.clone(),
        replaced(&locked, "startxref\n", "startxref\n9"),
    ] {
        let doc = between(&bytes, SMALL);
        assert_eq!((&*doc.format, &*doc.state), ("PDF", "ENCRYPTED"));
        assert!(doc.text.is_empty() && doc.metadata.is_empty() && !doc.cut);
    }
}

/// O que não acaba, ou não cabe, não tira nada aos outros.
#[test]
fn nothing_in_a_pdf_goes_round_forever() {
    let objects = |more: &[(usize, &str)]| {
        let mut all = sheet_of_paper(stream("", b"BT/F 9 Tf(ola)Tj ET"), PLAIN, &[]);
        all.resize(9, b"null".to_vec());
        for (at, object) in more {
            all[at - 1] = object.as_bytes().to_vec();
        }
        pdf(&all)
    };
    for (name, bytes) in [
        (
            "páginas em círculo",
            objects(&[(2, "<</Kids[3 0 R 2 0 R]/Resources<</Font<</F 5 0 R>>>>>>")]),
        ),
        (
            "página repetida",
            objects(&[(2, "<</Kids[3 0 R 3 0 R]/Resources<</Font<</F 5 0 R>>>>>>")]),
        ),
        (
            "referência em círculo",
            objects(&[(6, "7 0 R"), (7, "6 0 R"), (5, "6 0 R")]),
        ),
        (
            "tamanho que é o próprio",
            objects(&[(4, "<</Length 4 0 R>>stream\nx\nendstream")]),
        ),
        (
            "listas dentro de listas",
            objects(&[(5, &"[".repeat(100_000))]),
        ),
        (
            "dicionários dentro deles",
            objects(&[(5, &"<</a".repeat(100_000))]),
        ),
        (
            "filtros a mais",
            objects(&[(
                4,
                &format!(
                    "<</Length 1/Filter[{}]>>stream\nx\nendstream",
                    "/Fl ".repeat(50)
                ),
            )]),
        ),
        ("valores a mais", page_of(&"0 ".repeat(300_000))),
    ] {
        let doc = between(&bytes, Limits::default());
        assert!(doc.damaged || name == "valores a mais", "{name}: {doc:?}");
    }
    let round = |x: &str, y: &str| {
        let form = |content: &str| stream("/Subtype/Form", content.as_bytes());
        pdf(&sheet_of_paper(
            stream("", b"BT/F 9 Tf(ola)Tj ET/X Do"),
            PLAIN,
            &[form(x), form(y)],
        ))
    };
    let doc = between(&round("/X Do", ""), SMALL);
    assert!(doc.damaged && doc.of("PAGE") == "ola");
    let doc = between(&round("/X Do/Y Do", "/X Do/Y Do"), SMALL);
    assert!((doc.damaged || doc.cut) && doc.of("PAGE") == "ola");
    // O tamanho de um fluxo de objetos está dentro dele.
    let bytes = tight(&[(6, "<<>>")], "/Length 6 0 R");
    assert!(between(&bytes, Limits::default()).damaged);
    // Bytes a mais depois do fim: diz-se quantos são. Uma linha em branco não conta.
    let good = tight(&[(6, "<<>>")], "");
    assert!(one(&[&*good, b"\r\n"].concat()).metadata.is_empty());
    let doc = one(&[&*good, b"\nescondido"].concat());
    assert_eq!(
        (doc.whole(), doc.metadata),
        (true, vec!["TRAILING_BYTES=9".to_owned()])
    );
    assert!(between(&good, Limits::default()).whole());
    // Uma bomba: o texto antes dela não se perde.
    let content = format!("BT/F 9 Tf(antes)Tj ET{}", " ".repeat(20 << 20));
    let bomb = pdf(&sheet_of_paper(
        deflated("", content.as_bytes()),
        PLAIN,
        &[],
    ));
    let doc = between(&bomb, Limits::default());
    assert!(bomb.len() < 100_000 && doc.cut && doc.of("PAGE") == "antes");
    let doc = between(&bomb, SMALL);
    assert!(doc.cut || doc.damaged);
    let long = page_of(&format!("BT/F 9 Tf({})Tj ET", "a".repeat(60_000)));
    let doc = between(&long, SMALL);
    assert!(doc.cut && doc.of("PAGE").len() == SMALL.text - ROW);
}

fn page_of(content: &str) -> Vec<u8> {
    pdf(&sheet_of_paper(stream("", content.as_bytes()), PLAIN, &[]))
}

/// Cortado em qualquer sítio, acaba e nunca diz que está inteiro.
#[test]
fn a_pdf_cut_anywhere_is_never_whole() {
    let bytes = page_of("BT/F 9 Tf(ola)Tj ET");
    let start = bytes
        .windows(9)
        .position(|part| part == b"startxref")
        .unwrap();
    for end in 8..start + 10 {
        let doc = one(&bytes[..end]);
        assert!(doc.damaged && doc.format == "PDF", "{end}: {doc:?}");
    }
}

/// Um PDF com uma página e com estes objetos num fluxo deles, e com a tabela noutro (7.5.7 e 7.5.8). `extra` vai para o
/// dicionário do fluxo.
fn tight(inside: &[(u8, &str)], extra: &str) -> Vec<u8> {
    let (mut index, mut body) = (String::new(), String::new());
    for (number, object) in inside {
        write!(index, "{number} {} ", body.len()).unwrap();
        write!(body, "{object} ").unwrap();
    }
    let packed = format!(
        "/Type/ObjStm/N {}/First {}{extra}",
        inside.len(),
        index.len()
    );
    let mut objects = sheet_of_paper(stream("", b"BT/F 9 Tf(ola)Tj ET"), PLAIN, &[]);
    objects[1] =
        b"<</Type/Pages/Kids[3 0 R]/Resources<</Font<</F 5 0 R>>/X 6 0 R>>/X 6 0 R>>".to_vec();
    objects[2] = b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Annots 6 0 R>>".to_vec();
    let (mut file, mut rows) = (b"%PDF-1.7\n".to_vec(), Vec::new());
    let mut stored = |number: usize, object: &[u8], rows: &mut Vec<u8>| {
        rows.push(1);
        rows.extend((file.len() as u16).to_be_bytes());
        file.extend(format!("{number} 0 obj\n").as_bytes());
        file.extend(object);
        file.extend(b"\nendobj\n");
    };
    for (number, object) in (1..).zip(&objects) {
        stored(number, object, &mut rows);
    }
    rows.extend([2, 0, 7]);
    // Se `extra` já traz um tamanho, é esse que vale.
    let data = [index, body].concat();
    let own = if extra.contains("/Length") {
        [
            format!("<<{packed}>>stream\n").as_bytes(),
            data.as_bytes(),
            b"\nendstream",
        ]
        .concat()
    } else {
        stream(&packed, data.as_bytes())
    };
    stored(7, &own, &mut rows);
    let start = file.len();
    rows.push(1);
    rows.extend((start as u16).to_be_bytes());
    let table = stream("/Type/XRef/W[1 2 0]/Size 9/Index[1 8]/Root 1 0 R", &rows);
    file.extend(b"8 0 obj\n");
    file.extend(table);
    file.extend(format!("\nendobj\nstartxref\n{start}\n%%EOF").as_bytes());
    file
}

/// O mesmo que nos outros formatos: o que não dá texto, ou se repete, conta de cada vez que se usa.
#[test]
fn work_that_gives_nothing_in_a_pdf_is_counted() {
    let inline = |font: String, content: String, more: &[Vec<u8>]| {
        let mut all = sheet_of_paper(stream("", content.as_bytes()), PLAIN, more);
        all[1] = format!(
            "<</Type/Pages/Kids[3 0 R]/Resources<</Font<</F {font}>>/XObject<</X 6 0 R>>>>>>"
        )
        .into_bytes();
        pdf(&all)
    };
    let set = |count| "/F 9 Tf ".repeat(count);
    let names = format!("/{} ", ["a"; 60].join("_")).repeat(256);
    let named = format!("<</Subtype/Type1/Encoding<</Differences[0 {names}]>>>>");
    let widths = format!(
        "<</Subtype/Type0/DescendantFonts[<</W[{}]>>]>>",
        "0 9 9 ".repeat(2_000)
    );
    let sizes = [
        "<ffffff00><ffffffff>".repeat(250),
        "endcodespacerange<41><0041>endbfchar".into(),
    ];
    let mapped = "<</Subtype/Type0/Encoding/Outra/ToUnicode 6 0 R/DescendantFonts[<<>>]>>";
    let sized = |count: usize| {
        let content = format!("BT/F 9 Tf<{}>Tj", "41".repeat(count));
        inline(
            mapped.into(),
            content,
            &[stream("", sizes.concat().as_bytes())],
        )
    };
    let empty = |dict: &str, count| {
        let form = deflated(&format!("/Subtype/Form{dict}"), b"");
        inline(PLAIN.into(), "/X Do ".repeat(count), &[form])
    };
    let values = |count| inline(PLAIN.into(), "()".repeat(count), &[]);
    let map = |count| {
        let map = stream("", "()".repeat(count).as_bytes());
        inline(mapped.into(), set(1), &[map])
    };
    let ends = |count| [&b"%PDF-1.7\n"[..], &b"trailer ".repeat(count)].concat();
    let files: [(&str, [Vec<u8>; 2]); 8] = [
        (
            "fontes",
            [2, 70].map(|count| inline(PLAIN.into(), set(count), &[])),
        ),
        (
            "larguras",
            [2, 40].map(|count| inline(widths.clone(), set(count), &[])),
        ),
        (
            "nomes",
            [1, 8].map(|count| inline(named.clone(), set(count), &[])),
        ),
        ("intervalos", [10, 5_000].map(sized)),
        ("desenhos", [10, 900].map(|count| empty("", count))),
        ("valores", [10, 200_000].map(values)),
        ("valores do mapa", [10, 200_000].map(map)),
        ("fins", [10, 9_000].map(ends)),
    ];
    for (name, [few, many]) in files {
        assert!(!between(&few, SMALL).cut, "{name}");
        assert!(between(&many, SMALL).cut, "{name}");
    }
    // O nome de quem pôs uma nota sai em cada linha.
    let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
    all[2] = b"<</Type/Page/Annots 6 0 R>>".to_vec();
    all.push(format!("[{}]", "7 0 R ".repeat(100)).into_bytes());
    let name = "n".repeat(2_000);
    all.push(format!("<</Subtype/Text/Contents(a)/T({name})>>").into_bytes());
    let doc = between(&pdf(&all), SMALL);
    assert!(doc.cut);
    assert_eq!(doc.text.len(), SMALL.text / (ROW + 1024 + 1));
    // Um texto enorme que não é uma letra não se repete por cada uma.
    let long = format!("<41><{}>endbfchar", "0061".repeat(5_000));
    let map = stream("", format!("<00><ff>endcodespacerange{long}").as_bytes());
    let doc = between(
        &inline(mapped.into(), "BT/F 9 Tf<41>Tj".into(), &[map]),
        SMALL,
    );
    assert_eq!((doc.damaged, &*doc.of("PAGE")), (true, "\u{fffd}"));
}

/// Desenhos dentro de desenhos, e um filtro que dá quatro vezes o que recebe: guarda-se só até um limite.
#[test]
fn what_is_open_at_the_same_time_has_a_limit() {
    let own = format!("/X Do {}", " ".repeat(7 << 20));
    let below = "/Subtype/Form/Resources<</XObject<</X 7 0 R>>>>";
    let forms = [
        deflated(below, own.as_bytes()),
        deflated("/Subtype/Form", own.as_bytes()),
    ];
    let doc = one(&pdf(&sheet_of_paper(stream("", b"/X Do"), PLAIN, &forms)));
    assert!(doc.cut && !doc.damaged);
    let text = miniz_oxide::deflate::compress_to_vec(&vec![b'z'; 7 << 20], 6);
    let zeros = stream("/Subtype/Form/Filter[/Fl/A85]", &text);
    let doc = one(&pdf(&sheet_of_paper(stream("", b"/X Do"), PLAIN, &[zeros])));
    assert!(doc.cut);
}

/// Uma imagem no meio do conteúdo não leva o texto que vem depois dela (8.9.7).
#[test]
fn an_image_inside_the_content_hides_no_text() {
    let image = |data: &str| format!("BI/W 1/H 1 ID {data} 0 -12 Td(depois)Tj ET");
    for (data, whole) in [
        ("\u{1}\u{2} EI BT/F 9 Tf", true),
        // Sem o espaço antes, vale se o que vem depois forem operadores.
        ("\u{1}\u{2}EI\nBT/F 9 Tf", true),
        // Nunca acaba.
        ("\u{1}\u{2} BT/F 9 Tf", false),
    ] {
        let doc = page(&image(data));
        assert_eq!(doc.damaged, !whole, "{data:?}");
        assert_eq!(
            doc.of("PAGE"),
            if whole { "depois" } else { "" },
            "{data:?}"
        );
    }
    assert!(page("BT/F 9 Tf(a)Tj ET BI/W 1/H 1 ID \u{1}\u{2}EI").whole());
    // Podia ter acabado antes: lê-se o que há, e diz-se.
    for data in [
        "\u{1}EI \u{2}EI Q 1 0 0 1 0 0 cm BT/F 9 Tf",
        "aEI (EI\nq BT/F 9 Tf",
    ] {
        let doc = page(&image(data));
        assert_eq!(
            (doc.damaged, &*doc.of("PAGE")),
            (true, "depois"),
            "{data:?}"
        );
    }
    let marks = "/Artifact<</Type/Pagination/Subtype/Footer/BBox[0 0 595.32 841.92]/Attached[/Bottom]>>BDC BT/F 9 Tf(um)Tj ET EMC";
    let doc = page(&format!(
        "BI ID \u{1}EI {marks} BI ID \u{2} EI BT/F 9 Tf 0 -20 Td(dois)Tj ET"
    ));
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "um\ndois"));
    for next in [
        "0 -20 Td",
        "0 -20 TD",
        "1 0 0 1 0 -20 Tm",
        "T*",
        "/F 9 Tf",
        "0 Tc",
        "0 Tw",
        "100 Tz",
        "0 TL",
        "0 Ts",
        "0 Tr",
        "ET BT/F 9 Tf",
        "()Tj",
        "[]TJ",
        "()'",
        "0 0()\"",
    ] {
        let doc = page(&format!(
            "BT/F 9 Tf(um)Tj BI ID \u{1}EI {next}(dois)Tj BI ID \u{2} EI ET"
        ));
        assert!(
            doc.whole() && doc.of("PAGE").ends_with("dois"),
            "{next}: {doc:?}"
        );
    }
}

/// Uma página com estas anotações, que começam no objeto 7, e com estes objetos depois delas.
fn annotated(notes: &[&str], more: &[Vec<u8>]) -> Doc {
    let mut all = sheet_of_paper(stream("", b"BT/F 9 Tf(corpo)Tj ET"), PLAIN, &[]);
    let places: String = (0..notes.len())
        .map(|at| format!("{} 0 R ", at + 7))
        .collect();
    all[2] = b"<</Type/Page/Contents 4 0 R/Annots 6 0 R>>".to_vec();
    all.push(format!("[{places}]").into_bytes());
    all.extend(notes.iter().map(|note| note.as_bytes().to_vec()));
    all.extend(more.iter().cloned());
    one(&pdf(&all))
}

/// O que se escreveu num campo está em `/V`. Se o desenho dele falta, ou diz outra coisa, sai à parte.
#[test]
fn what_was_written_in_a_field_is_never_hidden() {
    let look = |text: &str| {
        let content = format!("BT/F 9 Tf 0 -99 Td({text})Tj ET");
        stream(
            "/Subtype/Form/Resources<</Font<</F 5 0 R>>>>",
            content.as_bytes(),
        )
    };
    let doc = annotated(
        &[
            "<</Subtype/Widget/FT/Tx/T(nome)/V<FEFF0041006E00E3>>>",
            "<</Subtype/Widget/Parent 14 0 R>>",
            "<</Subtype/Widget/T(igual)/V( 1234)/AP<</N 15 0 R>>>>",
            "<</Subtype/Widget/T(outro)/V(5678)/AP<</N 15 0 R>>>>",
            "<</Subtype/Widget/T(lista)/V[(a)(b)]>>",
            "<</Subtype/Widget/T(sim)/V/Certo/AS/Certo/AP<</N<</Certo 15 0 R>>>>>>",
            "<</Subtype/Widget/T(grupo)/Parent 17 0 R/AS/Off>>",
        ],
        &[
            b"<</T(pai)/V 16 0 R>>".to_vec(),
            look("1234"),
            stream("", b"comprido"),
            b"<</V/Certo>>".to_vec(),
        ],
    );
    assert!(doc.whole(), "{doc:?}");
    let expected = [
        piece("PAGE", 1, "", "corpo\n1234\n1234"),
        piece("FIELD", 1, "nome", "Anã"),
        piece("FIELD", 1, "pai", "comprido"),
        piece("FIELD", 1, "outro", "5678"),
        piece("FIELD", 1, "lista", "a\nb"),
        piece("FIELD", 1, "sim", "Certo"),
    ];
    assert_eq!(doc.text, expected);
    // Um campo que está dentro de si próprio.
    let doc = annotated(&["<</Subtype/Widget/Parent 7 0 R>>"], &[]);
    assert_eq!(doc.text.len(), 1);
}

/// Um documento com estes campos no formulário, a partir do objeto 7, que não estão na página.
fn form(fields: &str, objects: &[&str]) -> Doc {
    let mut all = sheet_of_paper(stream("", b"BT/F 9 Tf(corpo)Tj ET"), PLAIN, &[]);
    all[0] = format!("<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[{fields}]>>>>").into_bytes();
    all[2] = b"<</Type/Page/Contents 4 0 R/Annots[7 0 R]>>".to_vec();
    all.push(b"null".to_vec());
    all.extend(objects.iter().map(|object| object.as_bytes().to_vec()));
    one(&pdf(&all))
}

/// Um desenho que só contém o valor não o mostra; e o que está fora das páginas, ou longe, também se diz.
#[test]
fn a_value_that_no_page_shows_is_told() {
    let look = |text: &str| {
        stream(
            "/Subtype/Form/Resources<</Font<</F 5 0 R>>>>",
            format!("BT/F 9 Tf 0 -99 Td({text})Tj ET").as_bytes(),
        )
    };
    let doc = annotated(
        &[
            "<</Subtype/Widget/T(a)/V(100)/AP<</N 9 0 R>>>>",
            "<</Subtype/Widget/T(b)/V[10 0 R]>>",
        ],
        &[look("1000"), b"(longe)".to_vec()],
    );
    let expected = [
        piece("PAGE", 1, "", "corpo\n1000"),
        piece("FIELD", 1, "a", "100"),
        piece("FIELD", 1, "b", "longe"),
    ];
    assert_eq!((doc.whole(), &*doc.text), (true, &expected[..]));
    // Dez campos, cada um dentro do seguinte.
    let mut chain: Vec<String> = (8..17).map(|at| format!("<</Parent {at} 0 R>>")).collect();
    chain[0] = "<</Subtype/Widget/Parent 8 0 R>>".into();
    chain.push("<</T(alto)/V(valor)>>".into());
    let chain: Vec<&str> = chain.iter().map(String::as_str).collect();
    assert!(annotated(&chain[..1], &[b"<</V(perto)/T(a)>>".to_vec()]).whole());
    assert!(annotated(&chain, &[]).damaged);

    let doc = form(
        "7 0 R 8 0 R 11 0 R",
        &[
            "<</Subtype/Widget/T(visto)/V(um)>>",
            "<</T(pai)/Kids[9 0 R 10 0 R]>>",
            "<</Parent 8 0 R/T(filho)/V(dois)>>",
            "<</Parent 8 0 R/V(tres)>>",
            // Nenhum dos botões está escolhido, e o grupo diz que sim.
            "<</T(grupo)/V/Certo/Kids[12 0 R]>>",
            "<</Parent 11 0 R/AS/Off>>",
        ],
    );
    let field = |name: &str, text: &str| Piece {
        part: None,
        ..piece("FIELD", 0, name, text)
    };
    let expected = [
        piece("PAGE", 1, "", "corpo"),
        piece("FIELD", 1, "visto", "um"),
        field("filho", "dois"),
        field("pai", "tres"),
        field("grupo", "Certo"),
    ];
    assert_eq!((doc.whole(), &*doc.text), (true, &expected[..]));
    let doc = form("8 0 R", &["null", "<</T(a)/V(b)/Kids[8 0 R]>>"]);
    assert_eq!((doc.damaged, &*doc.of("FIELD")), (true, "b"));
}

/// Um campo e os que estão acima dele dizem o mesmo uma só vez. Se dizem coisas diferentes, dizem-se todas.
#[test]
fn a_field_and_its_parent_say_the_same_once() {
    for (above, expected) in [
        ("(um)", &["um"][..]),
        ("9 0 R", &["um"]),
        ("(dois)", &["um", "dois"]),
    ] {
        let doc = form(
            "8 0 R",
            &[
                "<</Subtype/Widget/Parent 8 0 R/V(um)>>",
                &format!("<</T(pai)/V {above}/Kids[7 0 R]>>"),
                "(um)",
            ],
        );
        let said: Vec<&str> = doc.text.iter().skip(1).map(|own| &*own.text).collect();
        assert_eq!((doc.whole(), &*said), (true, expected), "{above}");
    }
}

/// Dois fluxos do mesmo tamanho têm dicionários iguais, digam o que disserem.
#[test]
fn two_streams_of_the_same_size_do_not_hide_each_other() {
    let [value, other] =
        ["valor", "outro"].map(|text| format!("<</Length 5>>stream\n{text}\nendstream"));
    for (above, expected) in [("8 0 R", &["valor"][..]), ("9 0 R", &["valor", "outro"])] {
        let child = "<</Subtype/Widget/Parent 10 0 R/V 8 0 R>>";
        let parent = format!("<</T(pai)/V {above}/Kids[7 0 R]>>");
        let doc = form("10 0 R", &[child, &value, &other, &parent]);
        let said: Vec<&str> = doc.text.iter().skip(1).map(|own| &*own.text).collect();
        assert_eq!((doc.whole(), &*said), (true, expected), "{above}");
    }
}

/// O mesmo, quando se escolheram vários: comparam-se os textos de cada lista.
#[test]
fn a_list_of_choices_and_its_parent_say_the_same_once() {
    for (above, expected) in [
        ("[(um)(dois)]", &["um\ndois"][..]),
        ("[(um)(tres)]", &["um\ndois", "um\ntres"]),
        ("[(um)]", &["um\ndois", "um"]),
    ] {
        let parent = format!("<</V{above}/Kids[7 0 R]>>");
        let child = "<</Subtype/Widget/Parent 8 0 R/V[(um)(dois)]>>";
        let doc = form("8 0 R", &[child, &parent]);
        let said: Vec<&str> = doc.text.iter().skip(1).map(|own| &*own.text).collect();
        assert_eq!((doc.whole(), &*said), (true, expected), "{above}");
    }
}

/// De um nome enorme também só se lê o princípio.
#[test]
fn a_huge_name_is_cut_and_told() {
    for (size, cut) in [(60_000, false), (70_000, true)] {
        let field = format!("<</Subtype/Widget/T(a)/V/{}>>", "n".repeat(size));
        let doc = annotated(&[&field], &[]);
        assert_eq!((doc.cut, doc.damaged), (cut, false), "{size}");
        assert_eq!(doc.of("FIELD").len(), size.min(64 << 10));
    }
}

/// De um texto enorme lê-se o princípio, e diz-se: num fluxo, entre parênteses, em hexadecimal ou em vários.
#[test]
fn a_huge_text_is_cut_and_told() {
    let much = 1_500_000;
    let part = format!("({})", "c".repeat(800_000)).into_bytes();
    for (value, more, letters) in [
        ("8 0 R", deflated("", &vec![0x80; 5 << 20]), 1 << 20),
        (
            "8 0 R",
            format!("({})", "c".repeat(much)).into_bytes(),
            1 << 20,
        ),
        ("[8 0 R 8 0 R 8 0 R]", part, 1_600_001),
    ] {
        let note = format!("<</Subtype/Widget/T(a)/V {value}>>");
        let doc = annotated(&[&note], &[more]);
        let read = doc.of("FIELD").chars().count();
        assert!(doc.cut && !doc.damaged, "{value}: {read}");
        assert_eq!(read, letters, "{value}");
        assert_eq!(doc.text[0], piece("PAGE", 1, "", "corpo"));
    }
    for text in [
        format!("({})", "c".repeat(much)),
        format!("({})", "\\143".repeat(much)),
        format!("<{}>", "63".repeat(much)),
    ] {
        // O que vem depois lê-se na mesma.
        let doc = page(&format!("BT/F 9 Tf{text}Tj 0 -99 Td(fim)Tj ET"));
        assert!(doc.cut && !doc.damaged && doc.of("PAGE").ends_with("fim"));
        let read = doc.of("PAGE").matches('c').count();
        assert!((1 << 20..=(1 << 20) + 1).contains(&read), "{read}");
    }
}

/// Cada fim possível de uma imagem conta quando se vê, e não no fim de todos.
#[test]
fn every_possible_end_of_an_image_is_counted() {
    let content = format!("BT/F 9 Tf(antes)Tj ET BI ID x{}", "EI (".repeat(500_000));
    let paper = pdf(&sheet_of_paper(
        deflated("", content.as_bytes()),
        PLAIN,
        &[],
    ));
    let started = std::time::Instant::now();
    let (docs, totals) = read([&*paper], Limits::default());
    assert!(
        docs[0].cut && docs[0].of("PAGE") == "antes",
        "{:?}",
        docs[0]
    );
    let limit = Limits::default().work;
    assert!(totals.work < limit + (1 << 20), "{}", totals.work);
    println!("{:?}", started.elapsed());
}

/// O que uma assinatura digital diz por escrito.
#[test]
fn who_signed_is_read() {
    let doc = annotated(
        &["<</Subtype/Widget/FT/Sig/T(assinatura)/V 8 0 R>>"],
        &[b"<</Type/Sig/Contents<00>/Reason(Aprovo)/Name(Ana)/M(D:2026)>>".to_vec()],
    );
    assert!(doc.whole());
    assert_eq!(
        doc.text[1],
        piece("FIELD", 1, "assinatura", "Ana\nAprovo\nD:2026")
    );
}

/// Um carimbo só com desenho, as ligações e os marcadores também se leem.
#[test]
fn stamps_links_and_bookmarks_are_read() {
    let stamp = stream(
        "/Subtype/Form/Resources<</Font<</F 5 0 R>>>>",
        b"BT/F 9 Tf 0 -99 Td(aprovado)Tj ET",
    );
    let link = "<</Subtype/Link/A<</S/URI/URI(http://exemplo.mz)>>>>";
    let doc = annotated(
        &["<</Subtype/Stamp/AP<</N 10 0 R>>>>", link, link],
        std::slice::from_ref(&stamp),
    );
    let expected = [
        piece("PAGE", 1, "", "corpo\naprovado"),
        piece("LINK", 1, "", "http://exemplo.mz"),
    ];
    assert_eq!((doc.whole(), &*doc.text), (true, &expected[..]));
    // O que se escreveu numa ligação, com desenho igual, com outro, ou sem nenhum.
    for (look, page) in [
        ("/AP<</N 9 0 R>>", "corpo"),
        ("/AP<</N 10 0 R>>", "corpo\naprovado"),
        ("", "corpo"),
    ] {
        let link = format!("<</Subtype/Link/Contents(aprovado aqui){look}>>");
        let other = stream(
            "/Subtype/Form/Resources<</Font<</F 5 0 R>>>>",
            b"BT/F 9 Tf 0 -99 Td(aprovado aqui)Tj ET",
        );
        let doc = annotated(&[&link, "null"], &[other, stamp.clone()]);
        let expected = [
            piece("PAGE", 1, "", page),
            piece("LINK_TEXT", 1, "", "aprovado aqui"),
        ];
        assert_eq!((doc.whole(), &*doc.text), (true, &expected[..]), "{look}");
    }
    // O endereço não se repete.
    for (contents, texts) in [("a:b", &["a:b"][..]), ("isto", &["a:b", "isto"])] {
        let link = format!("<</Subtype/Link/Contents({contents})/A<</URI(a:b)>>>>");
        let doc = annotated(&[&link], &[]);
        let said: Vec<&str> = doc.text.iter().skip(1).map(|own| &*own.text).collect();
        assert_eq!((doc.whole(), &*said), (true, texts));
    }
    // O desenho lê-se sempre; se diz o mesmo que a nota, só se diz uma vez.
    for (contents, texts) in [
        ("()", vec![piece("PAGE", 1, "", "corpo\naprovado")]),
        (
            "(isto)",
            vec![
                piece("PAGE", 1, "", "corpo\naprovado"),
                piece("COMMENT", 1, "Ana", "isto"),
            ],
        ),
        (
            "(aprovado)",
            vec![
                piece("PAGE", 1, "", "corpo"),
                piece("COMMENT", 1, "Ana", "aprovado"),
            ],
        ),
    ] {
        let note = format!("<</Subtype/Stamp/T(Ana)/Contents{contents}/AP<</N 8 0 R>>>>");
        assert_eq!(
            annotated(&[&note], std::slice::from_ref(&stamp)).text,
            texts,
            "{contents}"
        );
    }
    let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
    all[0] = b"<</Type/Catalog/Pages 2 0 R/Outlines<</First 6 0 R>>>>".to_vec();
    all.extend([
        b"<</Title(um)/First 7 0 R/Next 8 0 R>>".to_vec(),
        b"<</Title(dentro)>>".to_vec(),
        b"<</Title(dois)>>".to_vec(),
    ]);
    let doc = one(&pdf(&all));
    assert_eq!(
        (doc.whole(), &*doc.of("OUTLINE")),
        (true, "um\ndentro\ndois")
    );
    all[7] = b"<</Title(dois)/Next 6 0 R>>".to_vec();
    assert!(one(&pdf(&all)).damaged);
}

/// Onde uma fonte não diz que letras tem, não se adivinha, e diz-se.
#[test]
fn a_font_that_does_not_say_its_letters_is_told() {
    let inside = "/BaseFont/AAAAAA+Letra/FontDescriptor<</Flags 32/FontFile2 9 0 R>>";
    for (font, expected) in [
        ("/Type1/Encoding/MacExpertEncoding", None),
        ("/Type1/Encoding/Qualquer", None),
        ("/Type1/Encoding<</BaseEncoding/MacExpertEncoding>>", None),
        ("/Type1/Encoding/StandardEncoding", Some("abc")),
        (&format!("/TrueType{inside}"), None),
        (
            &format!("/TrueType{}", inside.replace("/Flags 32", "")),
            None,
        ),
        (
            &format!("/TrueType{inside}/Encoding/WinAnsiEncoding"),
            Some("abc"),
        ),
        (
            "/Type1/BaseFont/ZapfDingbats/Encoding/WinAnsiEncoding",
            None,
        ),
        (
            "/Type1/BaseFont/Symbol/Encoding/WinAnsiEncoding",
            Some("αβχ"),
        ),
        (
            "/TrueType/BaseFont/AAAAAA+SymbolMT/Encoding/WinAnsiEncoding",
            None,
        ),
        (
            "/TrueType/BaseFont/Wingdings-Regular/Encoding/WinAnsiEncoding",
            None,
        ),
        (
            "/TrueType/BaseFont/SegoeUISymbol/Encoding/WinAnsiEncoding",
            Some("abc"),
        ),
    ] {
        let font = format!("<</Type/Font/Subtype{font}>>");
        let doc = with_font("BT/F 9 Tf(abc)Tj ET", &font, &[]);
        assert_eq!(doc.of("PAGE"), expected.unwrap_or("\u{fffd}"), "{font}");
        assert_eq!(doc.damaged, expected.is_none(), "{font}");
    }
    // O byte 0xAD é um hífen que se vê (anexo D).
    assert_eq!(page(r"BT/F 9 Tf(a\255b)Tj ET").of("PAGE"), "a-b");
    // Um mapa que não se consegue abrir não estraga uma codificação boa.
    let font = PLAIN.replace("<<", "<</ToUnicode 6 0 R");
    let map = stream("/Filter/Nenhum", b"x");
    let doc = with_font("BT/F 9 Tf(abc)Tj ET", &font, &[map]);
    assert_eq!((doc.damaged, &*doc.of("PAGE")), (true, "abc"));
}

/// A letra que se escolhe de outra maneira, ou que se repõe, é a que o desenho usa.
#[test]
fn the_font_is_the_one_of_the_state() {
    let show = |content: &str| {
        let mut all = sheet_of_paper(stream("", content.as_bytes()), PLAIN, &[]);
        all[1] = b"<</Type/Pages/Kids[3 0 R]/Resources<</Font<</F 5 0 R/G 6 0 R>>/ExtGState<</S 7 0 R/N<</CA 1>>>>>>>>".to_vec();
        all.push(b"<</Subtype/Type1/Encoding<</Differences[97/b/c/d]>>>>".to_vec());
        all.push(b"<</Font[6 0 R 9]>>".to_vec());
        one(&pdf(&all))
    };
    let doc = show("BT/F 9 Tf(abc)Tj/N gs(abc)Tj/S gs(abc)Tj ET");
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "abcabcbcd"));
    // Mais estados por repor do que se guardam: o que se perdeu não tira o lugar aos outros.
    let deep = |lost: usize| {
        let content = "q ".repeat(63);
        let lost = ["q ".repeat(lost), "Q ".repeat(lost)].concat();
        show(&format!(
            "BT/F 9 Tf {content}q /G 9 Tf {lost}(abc)Tj Q(abc)Tj ET"
        ))
    };
    let doc = deep(0);
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "bcdabc"));
    let doc = deep(5);
    assert_eq!((doc.damaged, &*doc.of("PAGE")), (true, "bcdabc"));
}

/// Um desenho que falta diz-se. Uma imagem não falta.
#[test]
fn a_missing_drawing_is_told() {
    let known = [stream("/Subtype/Image", b"x"), b"null".to_vec()];
    for (content, damaged) in [("/X Do", false), ("/Y Do", true), ("/Z Do", true)] {
        let doc = with_font(&format!("BT/F 9 Tf(ola)Tj ET {content}"), PLAIN, &known);
        assert_eq!(
            (doc.damaged, &*doc.of("PAGE")),
            (damaged, "ola"),
            "{content}"
        );
    }
}

/// O número de uma página é o que se cita: uma que não se lê fica no lugar.
#[test]
fn an_unreadable_page_keeps_its_place() {
    let mut all = sheet_of_paper(stream("", b"BT/F 9 Tf(ola)Tj ET"), PLAIN, &[]);
    for kids in ["6 0 R 3 0 R", "null 3 0 R", "99 0 R 3 0 R"] {
        all[1] =
            format!("<</Type/Pages/Kids[{kids}]/Resources<</Font<</F 5 0 R>>>>>>").into_bytes();
        all.truncate(5);
        all.push(b"(nada)".to_vec());
        let doc = one(&pdf(&all));
        assert_eq!((doc.damaged, doc.parts), (true, Some(2)), "{kids}");
        assert_eq!(doc.text, [piece("PAGE", 2, "", "ola")], "{kids}");
    }
}

/// O que está depois do fim conta-se do primeiro fim, por muito que seja e traga o que trouxer.
#[test]
fn what_comes_after_the_end_is_measured_from_the_end() {
    let good = page_of("BT/F 9 Tf(ola)Tj ET");
    for (rest, size) in [
        ("\nescondido\n%%EOF\n".to_owned(), 15),
        ("x".repeat(5_000), 5_000),
        ("x".repeat(200_000), 200_000),
        (" \r\n".to_owned(), 0),
        ("\n".repeat(300), 0),
        ("\0".repeat(50_000), 0),
        (format!("{}x{}", "\n".repeat(300), "\0".repeat(20_000)), 1),
    ] {
        let doc = one(&[&*good, rest.as_bytes()].concat());
        let told = (size > 0).then(|| format!("TRAILING_BYTES={size}"));
        assert_eq!(doc.metadata, Vec::from_iter(told), "{size}");
        assert_eq!(doc.of("PAGE"), "ola");
    }
}

/// Um ficheiro que só a meio se descobre cifrado, e um que diz que está e não diz como.
#[test]
fn text_already_read_is_never_said_to_be_encrypted() {
    let mut all = sheet_of_paper(stream("", b"BT/F 9 Tf(ola)Tj ET"), PLAIN, &[]);
    all[1] = b"<</Type/Pages/Kids[3 0 R 6 0 R]/Resources<</Font<</F 5 0 R>>>>>>".to_vec();
    all.push(b"<</Type/Page/Contents 7 0 R>>".to_vec());
    all.push(stream("", b"BT/F 9 Tf(mundo)Tj ET"));
    let good = pdf(&all);
    let old = b"%PDF-1.7\ntrailer\n<</Encrypt<</V 1>>>>\n";
    let mut late = replaced(&good, "%PDF-1.7\n", std::str::from_utf8(old).unwrap());
    // Todos os sítios mudaram: descobre-se logo, e nada saiu.
    assert_eq!(between(&late, SMALL).state, "ENCRYPTED");
    // Só está errado o sítio da segunda página, que se vê antes de se ler a primeira, ou só o do conteúdo dela.
    let rows = good
        .windows(6)
        .position(|part| part == b"\nxref\n")
        .unwrap()
        + 6
        + 4;
    for (object, state, text) in [(6, "ENCRYPTED", ""), (7, "READ", "ola")] {
        late = [&good[..], b"\ntrailer\n<</Encrypt<</V 1>>>>\n"].concat();
        late[rows + 20 * object + 8] ^= 1;
        let doc = one(&late);
        assert_eq!((&*doc.state, &*doc.of("PAGE")), (state, text), "{doc:?}");
        assert!(doc.damaged);
    }
    let missing = replaced(&good, "/Root 1 0 R", "/Root 1 0 R/Encrypt 99 0 R");
    let doc = one(&missing);
    assert_eq!((&*doc.state, doc.damaged), ("READ", true), "{doc:?}");
    assert_eq!(doc.of("PAGE"), "olamundo");
    // Está no ficheiro, e a tabela é que não o diz.
    let hidden = replaced(&missing, "\nxref\n", "\n99 0 obj\n<</V 1>>\nendobj\nxref\n");
    let start = hidden
        .windows(5)
        .position(|part| part == b"xref\n")
        .unwrap();
    let end = hidden
        .windows(9)
        .position(|part| part == b"startxref")
        .unwrap();
    let hidden = [
        &hidden[..end],
        format!("startxref\n{start}\n%%EOF").as_bytes(),
    ]
    .concat();
    assert_eq!(between(&hidden, SMALL).state, "ENCRYPTED");
}

/// Ao procurar os objetos sem as tabelas, vale o que se escreveu por último, também dentro de um fluxo deles.
#[test]
fn the_newest_copy_wins_without_the_tables() {
    let inner = |text: &str| format!("<</Subtype/Text/Contents({text})>>");
    let file = tight(&[(6, "[9 0 R]"), (9, &inner("novo"))], "");
    let old = format!("%PDF-1.7\n9 0 obj\n{}\nendobj\n", inner("velho"));
    // Sem a tabela, para se procurar.
    let cut = file
        .windows(9)
        .position(|part| part == b"startxref")
        .unwrap();
    let before = replaced(&file[..cut], "%PDF-1.7\n", &old);
    let doc = one(&before);
    assert_eq!((doc.damaged, &*doc.of("COMMENT")), (true, "novo"));
    let last = format!("9 0 obj\n{}\nendobj\n", inner("ultimo"));
    let doc = one(&[&file[..cut], last.as_bytes()].concat());
    assert_eq!(doc.of("COMMENT"), "ultimo");
}
