//! O texto de cada tipo de documento, o que se diz dos que não se leem todos, e os feitos para enganar.
//! Mais tempo: `FUZZ_DOCUMENTS=1000000 cargo test --release -p parser-documents`.

#![forbid(unsafe_code)]

mod build;
mod hostile;
mod versus;

use build::{entry, package, paragraph, sheet, word, zip};
use parser_api::{ReadAt, ReadError};
use parser_documents::{Limits, Totals, analyze_with};
use parser_sqlite::wire::{Decoder, Encoder, Event, Owned};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Piece {
    pub kind: String,
    pub part: Option<i64>,
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub guessed: bool,
    pub size: i64,
    pub packed: i64,
    pub modified: String,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    pub format: String,
    pub state: String,
    pub cut: bool,
    pub damaged: bool,
    pub overlaps: bool,
    pub parts: Option<i64>,
    pub text: Vec<Piece>,
    pub metadata: Vec<String>,
    pub entries: Vec<Listed>,
}

impl Doc {
    fn whole(&self) -> bool {
        self.state == "READ" && !self.cut && !self.damaged && !self.overlaps
    }

    /// Tudo o que é deste género.
    fn of(&self, kind: &str) -> String {
        let pieces = self.text.iter().filter(|piece| piece.kind == kind);
        pieces.map(|piece| &*piece.text).collect()
    }
}

fn text(value: &Owned) -> String {
    match value {
        Owned::Text(text) => String::from_utf8(text.clone()).unwrap(),
        Owned::Null => String::new(),
        value => panic!("{value:?}"),
    }
}

fn int(value: &Owned) -> Option<i64> {
    match value {
        Owned::Int(value) => Some(*value),
        Owned::Null => None,
        value => panic!("{value:?}"),
    }
}

/// O que sai, já passado pelo formato em que chega à aplicação, e com o que é sempre verdade já visto.
fn read<I: ReadAt>(files: impl IntoIterator<Item = I>, limits: Limits) -> (Vec<Doc>, Totals) {
    let mut blocks = Vec::new();
    let mut encoder = Encoder::new(|block: &[u8]| blocks.push(block.to_vec()));
    let totals = analyze_with(files.into_iter(), &mut encoder, limits);
    let mut decoder = Decoder::default();
    let (mut docs, mut doc, mut warnings) = (Vec::new(), Doc::default(), Vec::new());
    let mut spent = 0;
    for block in blocks {
        let decoded = decoder.decode(&block, |tables, event| match event {
            Event::Row { table, values, .. } => {
                // Tudo o que é de um ficheiro vem antes da linha dele, e nunca no meio de outro.
                assert_eq!(values[0], Owned::Int(docs.len() as i64 + 1));
                match (&*tables[table.unwrap()].name, &values[1..]) {
                    ("text", [kind, part, name, value]) => {
                        let piece = Piece {
                            kind: text(kind),
                            part: int(part),
                            name: text(name),
                            text: text(value),
                        };
                        assert!(!piece.text.trim().is_empty());
                        assert!(piece.part.is_none_or(|part| part > 0));
                        spent += piece.text.len();
                        doc.text.push(piece);
                    }
                    ("metadata", [name, value]) => {
                        spent += text(value).len();
                        doc.metadata.push(format!("{}={}", text(name), text(value)));
                    }
                    ("entries", [name, guessed, size, packed, modified, encrypted]) => {
                        spent += text(name).len();
                        doc.entries.push(Listed {
                            name: text(name),
                            guessed: int(guessed) == Some(1),
                            size: int(size).unwrap(),
                            packed: int(packed).unwrap(),
                            modified: text(modified),
                            encrypted: int(encrypted) == Some(1),
                        });
                    }
                    (
                        "documents",
                        [
                            format,
                            state,
                            cut,
                            damaged,
                            overlaps,
                            letters,
                            parts,
                            entries,
                        ],
                    ) => {
                        let flag = |value| match int(value) {
                            Some(value @ (0 | 1)) => value == 1,
                            other => panic!("{other:?}"),
                        };
                        doc.format = text(format);
                        doc.state = text(state);
                        doc.cut = flag(cut);
                        doc.damaged = flag(damaged);
                        doc.overlaps = flag(overlaps);
                        doc.parts = int(parts);
                        let counted: usize =
                            doc.text.iter().map(|one| one.text.chars().count()).sum();
                        assert_eq!(int(letters), Some(counted as i64));
                        assert_eq!(int(entries), Some(doc.entries.len() as i64));
                        assert_eq!(doc.format.is_empty(), doc.state == "UNREADABLE");
                        assert!(spent <= limits.text);
                        spent = 0;
                        docs.push(std::mem::take(&mut doc));
                    }
                    other => panic!("{other:?}"),
                }
            }
            Event::Warn { kind, page, .. } => warnings.push((page as usize, kind.code())),
            Event::Table | Event::End(_) => {}
        });
        decoded.unwrap();
    }
    assert!(decoder.ended());
    assert!(totals.work <= limits.work);
    for (number, doc) in (1..).zip(&docs) {
        for (code, expected) in [
            ("FILE_UNREADABLE", doc.state == "UNREADABLE"),
            ("DOCUMENT_CUT", doc.cut),
            ("DOCUMENT_DAMAGED", doc.damaged || doc.overlaps),
        ] {
            assert_eq!(
                warnings.contains(&(number, code)),
                expected,
                "{number} {code}"
            );
        }
    }
    (docs, totals)
}

fn one(data: &[u8]) -> Doc {
    one_with(data, Limits::default())
}

fn one_with(data: &[u8], limits: Limits) -> Doc {
    let (mut docs, _) = read([data], limits);
    assert_eq!(docs.len(), 1);
    docs.remove(0)
}

fn piece(kind: &str, part: impl Into<Option<i64>>, name: &str, text: &str) -> Piece {
    Piece {
        kind: kind.to_owned(),
        part: part.into(),
        name: name.to_owned(),
        text: text.to_owned(),
    }
}

/// Só as marcas de página dizem onde ela muda. Sem nenhuma, não se inventa que é a primeira.
#[test]
fn the_pages_of_a_word_document_are_the_ones_it_marks() {
    let without = one(&zip(&word(&paragraph("só isto"))));
    assert!(without.whole());
    assert_eq!(
        (without.parts, &*without.text),
        (None, &[piece("PAGE", None, "", "só isto\n")][..])
    );

    let asked = r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#;
    let seen = "<w:p><w:r><w:lastRenderedPageBreak/><w:t>três</w:t></w:r></w:p>";
    // O Word põe a que viu logo a seguir à que lhe pediram: é a mesma.
    let both = "<w:p><w:r><w:lastRenderedPageBreak/><w:t>dois</w:t></w:r></w:p>";
    let body = [
        &paragraph("um"),
        asked,
        both,
        seen,
        &paragraph("ainda três"),
    ]
    .concat();
    let doc = one(&zip(&word(&body)));
    assert_eq!(doc.parts, Some(3));
    let expected = [
        piece("PAGE", 1, "", "um\n"),
        piece("PAGE", 2, "", "dois\n"),
        piece("PAGE", 3, "", "três\nainda três\n"),
    ];
    assert_eq!(doc.text, expected);
}

/// O que se apagou com o registo de alterações, ou se moveu dali, não se mistura com o que lá está.
#[test]
fn deleted_text_comes_apart() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">fica </w:t></w:r><w:del w:author="Rui"><w:r><w:delText>saiu</w:delText></w:r></w:del>
        <w:ins><w:r><w:t>entrou</w:t></w:r></w:ins></w:p>
        <w:moveFrom><w:p><w:r><w:t>era aqui</w:t></w:r></w:p></w:moveFrom><w:p><w:r><w:t>fim</w:t></w:r></w:p>"#;
    let doc = one(&zip(&word(body)));
    assert!(doc.whole());
    assert_eq!(doc.of("PAGE"), "fica entrou\nfim\n");
    assert_eq!(doc.of("DELETED"), "saiu\nera aqui\n");
}

/// Uma caixa de texto vem escrita duas vezes, e uma tabulação só é texto dentro de um `r`.
#[test]
fn text_is_said_once_and_layout_is_not_text() {
    let choice = paragraph("caixa");
    let body = format!(
        r#"<w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>a</w:t><w:tab/><w:t>b &lt;c&gt; &#233; &amp;amp;</w:t></w:r>
        <w:r><mc:AlternateContent><mc:Choice><w:txbxContent>{choice}</w:txbxContent></mc:Choice><mc:Fallback>{choice}</mc:Fallback></mc:AlternateContent></w:r>
        <w:r><w:instrText>HYPERLINK</w:instrText></w:r></w:p>"#
    );
    let doc = one(&zip(&word(&body)));
    assert!(doc.whole());
    assert_eq!(doc.of("PAGE"), "a\tb <c> é &amp;\ncaixa\n");
}

#[test]
fn every_kind_of_cell_is_told_as_the_file_keeps_it() {
    let shared =
        "<si><t>um</t></si><si><r><t>do</t></r><r><t>is</t></r><rPh><t>som</t></rPh></si><si/>";
    let cells = r#"<row r="1"><c t="s"><v>1</v></c><c><v>0.10000000000000001</v></c><c t="b"><v>1</v></c><c t="e"><v>#N/A</v></c></row>
        <row r="2"><c r="B2" t="inlineStr"><is><t>dentro</t></is></c><c/><c t="str"><f>"x"</f><v>feito</v></c></row>
        <row r="3"><c t="s"><v>2</v></c></row><row r="4"><c t="s"><v>0</v></c></row>"#;
    let doc = one(&zip(&sheet(shared, cells)));
    assert!(doc.whole(), "{doc:?}");
    let text = "dois\t0.10000000000000001\tTRUE\t#N/A\ndentro\tfeito\num\n";
    assert_eq!(
        (doc.parts, doc.text),
        (Some(1), vec![piece("SHEET", 1, "Uma", text)])
    );

    // Uma célula que aponta para um texto que não há: diz-se, e as outras ficam.
    let doc = one(&zip(&sheet(
        shared,
        r#"<row><c t="s"><v>7</v></c><c><v>1</v></c></row>"#,
    )));
    assert_eq!((doc.damaged, &*doc.of("SHEET")), (true, "1\n"));
}

/// Uma parte que não se percebe, ou que falta, não esconde as outras.
#[test]
fn a_broken_part_hides_no_other() {
    let slide = |text: &str| format!("<p:sld><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>");
    let show = |second: Option<&str>| {
        let (one, three) = (slide("um"), slide("três"));
        let mut parts = vec![("ppt/slides/s1.xml", &*one), ("ppt/slides/s3.xml", &*three)];
        parts.extend(second.map(|second| ("ppt/slides/s2.xml", second)));
        zip(&package(
            "ppt/presentation.xml",
            r#"<p:presentation><p:sldId id="1" r:id="c"/><p:sldId id="2" r:id="b"/><p:sldId id="3" r:id="a"/></p:presentation>"#,
            &[
                ("a", "slide", "slides/s1.xml"),
                ("b", "slide", "slides/s2.xml"),
                ("c", "slide", "slides/s3.xml"),
            ],
            &parts,
        ))
    };
    let whole = one(&show(Some(&slide("dois"))));
    assert!(whole.whole());
    let told = |doc: &Doc| {
        let pieces = doc.text.iter();
        pieces
            .map(|one| (one.part.unwrap(), one.text.trim().to_owned()))
            .collect::<Vec<_>>()
    };
    let [one_, two, three] = ["três", "dois", "um"].map(str::to_owned);
    assert_eq!(
        told(&whole),
        [(1, one_.clone()), (2, two), (3, three.clone())]
    );
    let half = r#"<p:sld><a:p><a:r><a:t>meio</a:t></a:r></a:p><a:p"#;
    let doc = one(&show(Some(half)));
    assert!(doc.damaged && doc.parts == Some(3));
    // O que se leu antes de se deixar de perceber também conta.
    assert_eq!(
        told(&doc),
        [
            (1, one_.clone()),
            (2, "meio".to_owned()),
            (3, three.clone())
        ]
    );
    let doc = one(&show(None));
    assert!(doc.damaged);
    assert_eq!(told(&doc), [(1, one_), (3, three)]);
}

#[test]
fn plain_text_comes_in_pieces_that_say_their_line() {
    assert_eq!(one(b"ol\xc3\xa1").text, [piece("LINE", 1, "", "olá")]);
    // Com a marca e sem ela, e nas duas ordens.
    let letters: Vec<u16> = "\u{feff}olá 🚓".encode_utf16().collect();
    let little: Vec<u8> = letters.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let big: Vec<u8> = letters.iter().flat_map(|unit| unit.to_be_bytes()).collect();
    for bytes in [&little, &big, "\u{feff}olá 🚓".as_bytes()] {
        let doc = one(bytes);
        assert!(doc.whole());
        assert_eq!(doc.text, [piece("LINE", 1, "", "olá 🚓")]);
    }
    // Um texto grande, em linhas, e outro numa linha só, sem partir nenhuma letra.
    let lines: String = (1..=20_000)
        .map(|line| format!("linha {line} ção 🚓\n"))
        .collect();
    let wide: Vec<u8> = "\u{feff}"
        .encode_utf16()
        .chain(lines.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    for bytes in [lines.as_bytes(), &wide] {
        let doc = one(bytes);
        assert!(doc.whole() && doc.text.len() > 20);
        assert_eq!(doc.of("LINE"), lines);
        for piece in &doc.text {
            assert!(
                piece
                    .text
                    .starts_with(&format!("linha {} ", piece.part.unwrap()))
            );
        }
    }
    for odd in 0..4 {
        let long = ["a".repeat(odd), "ç🚓".repeat(30_000)].concat();
        let doc = one(long.as_bytes());
        assert!(doc.whole());
        assert_eq!(doc.of("LINE"), long);
    }
    // O que não é da codificação troca-se, e diz-se.
    let doc = one(b"ol\xe1 mundo");
    assert_eq!((doc.damaged, &*doc.of("LINE")), (true, "ol\u{fffd} mundo"));
    assert!(one(&little[..little.len() - 1]).damaged);
    let doc = one(b"\xff\xfeo\0l\0a");
    assert_eq!((doc.damaged, &*doc.of("LINE")), (true, "ol"));
}

/// Zero letras é não haver texto. Não é o mesmo que não se ter lido.
#[test]
fn a_document_without_text_says_so() {
    let doc = one(&zip(&word(
        "<w:p><w:r><w:drawing/><w:t> </w:t></w:r></w:p>",
    )));
    assert!(doc.whole() && doc.text.is_empty());
    let doc = one(b" \r\n\t\n");
    assert!(doc.whole() && doc.text.is_empty());
}

/// O corte de um metadado enorme é dito, e não é estrago por cair a meio de uma letra.
#[test]
fn a_huge_title_is_cut_and_not_damaged() {
    let mut parts = word("<w:p><w:r><w:t>corpo</w:t></w:r></w:p>");
    let title = format!("a{}", "ç".repeat(4096));
    parts.push(entry(
        "docProps/core.xml",
        format!("<cp:coreProperties><dc:title>{title}</dc:title></cp:coreProperties>"),
    ));
    let doc = one(&zip(&parts));
    assert!(doc.cut && !doc.damaged);
    assert_eq!(doc.metadata, [format!("TITLE=a{}", "ç".repeat(2047))]);
}

/// Um arquivo dentro de outro lista-se, e não se abre; um ZIP que não é um documento só se lista.
#[test]
fn an_archive_is_listed_and_never_opened() {
    let inner = zip(&[entry("segredo.txt", "não se abre")]);
    let doc = one(&zip(&[
        entry("a.txt", "texto"),
        entry("dentro.zip", inner.clone()).stored(),
    ]));
    assert!(doc.whole() && doc.text.is_empty());
    let names: Vec<_> = doc.entries.iter().map(|entry| &*entry.name).collect();
    assert_eq!(names, ["a.txt", "dentro.zip"]);
    let expected = Listed {
        name: "dentro.zip".to_owned(),
        guessed: false,
        size: inner.len() as i64,
        packed: inner.len() as i64,
        modified: "2026-03-14 09:26:52".to_owned(),
        encrypted: false,
    };
    assert_eq!(doc.entries[1], expected);
    // Sem nada, e com alguma coisa antes.
    let empty = one(&zip(&[]));
    assert!(empty.whole() && empty.entries.is_empty() && empty.format == "ZIP");
}

#[test]
fn a_name_without_an_encoding_is_guessed_and_says_so() {
    let named = |name: &[u8], flags| {
        let mut entry = entry("x", "");
        (entry.name, entry.flags) = (name.to_vec(), flags);
        let doc = one(&zip(&[entry]));
        (doc.entries[0].name.clone(), doc.entries[0].guessed)
    };
    assert_eq!(named("ção".as_bytes(), 0x800), ("ção".to_owned(), false));
    assert_eq!(named("ção".as_bytes(), 0), ("ção".to_owned(), true));
    // CP437, como manda a norma.
    assert_eq!(named(b"\x87\x84o\xff", 0), ("çäo\u{a0}".to_owned(), true));
    assert_eq!(named(b"abc", 0), ("abc".to_owned(), false));
}

/// Um documento com palavra-passe diz-se cifrado. De um ZIP cifrado ainda se veem os nomes.
#[test]
fn what_needs_a_password_is_encrypted_and_not_damaged() {
    let mut parts = word(&paragraph("x"));
    for part in &mut parts {
        part.flags |= 1;
    }
    let doc = one(&zip(&parts));
    assert_eq!(
        (&*doc.format, &*doc.state, doc.damaged),
        ("DOCX", "ENCRYPTED", false)
    );
    let mut secret = entry("a.txt", "x");
    secret.flags |= 1;
    let doc = one(&zip(&[secret.clone(), entry("b.txt", "y")]));
    assert!(doc.whole());
    let encrypted: Vec<_> = doc.entries.iter().map(|entry| entry.encrypted).collect();
    assert_eq!(encrypted, [true, false]);
    // Com o diretório também cifrado, nem os nomes.
    let mut bytes = zip(&[secret]);
    let at = bytes
        .windows(4)
        .position(|four| four == b"PK\x01\x02")
        .unwrap();
    bytes[at..at + 4].copy_from_slice(b"\x9a\x11\x7e\x03");
    let doc = one(&bytes);
    assert_eq!(
        (&*doc.state, doc.damaged, doc.entries.len()),
        ("ENCRYPTED", false, 0)
    );
}

/// O que o cofre não dá não se diz lido, e não pára os outros.
#[test]
fn an_unreadable_file_stops_no_other() {
    struct Broken<'a>(&'a [u8], u64);
    impl ReadAt for Broken<'_> {
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
            if off < self.1 {
                return Err(ReadError);
            }
            self.0.read_at(off, buf)
        }
    }
    let good = zip(&word(&paragraph("bom")));
    // O princípio não se lê, mas o diretório, no fim, sim.
    let files = [
        Broken(&good, 0),
        Broken(&good, 1),
        Broken(b"texto", 1),
        Broken(&good, 0),
    ];
    let (docs, _) = read(files, Limits::default());
    let states: Vec<_> = docs.iter().map(|doc| &*doc.state).collect();
    assert_eq!(states, ["READ", "UNREADABLE", "UNREADABLE", "READ"]);
    assert_eq!(
        (docs[0].of("PAGE"), &docs[3]),
        ("bom\n".to_owned(), &docs[0])
    );
}
