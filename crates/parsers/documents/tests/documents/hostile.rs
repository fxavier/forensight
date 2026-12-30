//! DOC-002: bombas, entradas sobrepostas, nomes que fogem da pasta, e tudo o que não acaba.

use std::time::{Duration, Instant};

use super::{
    build::{PLAIN, pdf, sheet_of_paper, stream},
    *,
};

pub const SMALL: Limits = Limits {
    text: 10_000,
    work: 1 << 20,
    entries: 50,
};

/// Conta o que lhe pedem.
struct Counted<'a>(&'a [u8], std::cell::Cell<u64>);

impl ReadAt for Counted<'_> {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        self.1.set(self.1.get() + buf.len() as u64);
        self.0.read_at(off, buf)
    }
}

/// O ficheiro no meio de outros dois: ele diz que ficou cortado ou estragado, e os outros ficam iguais.
pub fn between(hostile: &[u8], limits: Limits) -> Doc {
    let good = zip(&word(&paragraph("bom")));
    let alone = one(&good);
    let (mut docs, _) = read([&*good, hostile, &*good], limits);
    assert_eq!((&docs[0], &docs[2]), (&alone, &alone));
    docs.remove(1)
}

/// O tamanho que conta é o que sai, e não o que o arquivo declara.
#[test]
fn a_bomb_is_cut_whatever_size_it_declares() {
    let blank = " ".repeat(8 << 20);
    let mut parts = word(&format!(
        "{}<!--{blank}-->{}{blank}",
        paragraph("antes"),
        paragraph("meio")
    ));
    let bomb = parts.last_mut().unwrap();
    bomb.size = 40;
    let bytes = zip(&parts);
    assert!(bytes.len() < 40_000);
    let doc = between(&bytes, SMALL);
    assert!(doc.damaged || doc.cut, "{doc:?}");
    // O texto antes da bomba não se perde.
    assert_eq!(doc.of("PAGE"), "antes\n");

    // Com sentido, mas sem texto: só o que se descomprime o pode parar.
    let empty = "<w:p/>".repeat(SMALL.work / 4);
    let doc = between(
        &zip(&word(&format!("{}{empty}", paragraph("antes")))),
        SMALL,
    );
    assert!(doc.cut && !doc.damaged && doc.of("PAGE") == "antes\n");

    // Texto a mais corta-se no limite, e os metadados já lá estão.
    let mut parts = word(&paragraph(&"ção ".repeat(1 << 20)));
    parts.push(entry(
        "docProps/core.xml",
        "<c><dc:creator>Rui</dc:creator></c>",
    ));
    let doc = between(&zip(&parts), SMALL);
    assert!(doc.cut && !doc.damaged);
    let length = doc.of("PAGE").len();
    assert!(
        (SMALL.text - 200..=SMALL.text).contains(&length),
        "{length}"
    );
    assert_eq!(doc.metadata, ["CREATOR=Rui"]);

    // Nem com espaços antes de tudo: ainda é o que o nome e as relações dizem, e os metadados não se perdem.
    let mut parts = word("");
    parts[3] = entry("word/document.xml", " ".repeat(4 << 20));
    parts.push(entry(
        "docProps/core.xml",
        "<c><dc:creator>Rui</dc:creator></c>",
    ));
    let doc = between(
        &zip(&parts),
        Limits {
            work: 3 << 20,
            ..SMALL
        },
    );
    assert!(doc.cut && doc.format == "DOCX", "{doc:?}");
    assert_eq!(doc.metadata, ["CREATOR=Rui"]);

    let long = "ção\n".repeat(1 << 16);
    let doc = between(long.as_bytes(), SMALL);
    assert!(doc.cut && long.starts_with(&doc.of("LINE")));
}

/// Muitas entradas nos mesmos bytes (a «bomba de zip» sem arquivos dentro de arquivos) dizem-se, e o que se
/// descomprime conta de cada vez.
#[test]
fn overlapping_entries_are_told_and_counted_each_time() {
    let mut entries = vec![entry("a", "x".repeat(50_000))];
    let honest = one(&zip(&[entries[0].clone(), entry("b", "y")]));
    assert!(honest.whole());
    for number in 0..20 {
        let mut copy = entries[0].clone();
        (copy.name, copy.at) = (format!("copia{number}").into_bytes(), Some(0));
        entries.push(copy);
    }
    let doc = between(&zip(&entries), SMALL);
    assert!(doc.overlaps && !doc.cut && doc.entries.len() == 21);

    // Um só diapositivo, mostrado milhares de vezes.
    let ids: String = (0..15_000).map(|_| r#"<p:sldId r:id="a"/>"#).collect();
    let show = package(
        "ppt/presentation.xml",
        &format!("<p:presentation><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"),
        &[("a", "slide", "slides/a.xml")],
        &[(
            "ppt/slides/a.xml",
            &format!("<p:sld><!--{}--></p:sld>", " ".repeat(50_000)),
        )],
    );
    let doc = between(&zip(&show), SMALL);
    assert!(doc.cut);
}

/// O que não dá texto nenhum também é trabalho: um texto em branco de muitas células, blocos vazios do DEFLATE, e o
/// que se lê sem servir para nada.
#[test]
fn work_that_gives_nothing_is_counted() {
    let shared = format!("<si><t>{}</t></si>", " ".repeat(50_000));
    let cells = |count| format!("<row>{}</row>", r#"<c t="s"><v>0</v></c>"#.repeat(count));
    assert!(one_with(&zip(&sheet(&shared, &cells(2))), SMALL).whole());
    assert!(between(&zip(&sheet(&shared, &cells(100))), SMALL).cut);
    for blocks in [200, 100_000] {
        let doc = between(&build::empty_blocks(build::FIXED, blocks, 30), SMALL);
        assert!(doc.cut && !doc.damaged, "{blocks}");
    }
    assert!(one_with(&build::empty_blocks(build::FIXED, 200, 2), SMALL).whole());
    assert!(between(&build::slides(&build::with_rubbish(60_000), 30), SMALL).cut);
}

/// O nome de quem comentou, ou de uma folha, sai em cada linha: conta de cada vez, e um enorme corta-se.
#[test]
fn a_name_repeated_in_every_row_is_counted() {
    let limits = Limits {
        entries: 50,
        ..Limits::default()
    };
    let doc = between(&zip(&build::commented(200_000, 100)), limits);
    assert!(doc.cut && !doc.damaged);
    assert_eq!((doc.text.len(), doc.text[0].name.len()), (101, 1024));
    // O nome de uma folha também.
    let mut parts = sheet("", "<row><c><v>1</v></c></row>");
    let book = String::from_utf8(parts[3].content.clone()).unwrap();
    parts[3] = entry("xl/workbook.xml", book.replace("Uma", &"n".repeat(5_000)));
    let doc = between(&zip(&parts), limits);
    assert_eq!((doc.cut, doc.text[0].name.len()), (true, 1024));
    // Um autor comprido em cada comentário: não cabem todos.
    let author = "ç".repeat(400);
    let comment = format!(r#"<w:comment w:author="{author}"><w:t>a</w:t></w:comment>"#);
    let doc = between(
        &zip(&package(
            "word/document.xml",
            "<w:document/>",
            &[("c", "comments", "comments.xml")],
            &[(
                "word/comments.xml",
                &format!("<c>{}</c>", comment.repeat(100)),
            )],
        )),
        SMALL,
    );
    assert!(doc.cut);
    assert_eq!(doc.text.len(), SMALL.text / (ROW + 800 + 1));
    let page = r#"<w:t>a</w:t><w:br w:type="page"/>"#.repeat(1_000);
    let doc = between(&zip(&word(&page)), SMALL);
    assert!(doc.cut && doc.text.len() == SMALL.text / (ROW + 1));
}

/// Um nome é só texto: sai como está, e nada se escreve em lado nenhum.
#[test]
fn a_name_that_leaves_the_folder_is_only_text() {
    let names = [
        "../../etc/passwd",
        "/tmp/x",
        "C:\\Windows\\x",
        "a\0b",
        "gpj.\u{202e}exe",
        "",
    ];
    let doc = between(&zip(&names.map(|name| entry(name, "x"))), SMALL);
    assert!(doc.whole());
    let found: Vec<_> = doc.entries.iter().map(|entry| &*entry.name).collect();
    assert_eq!(found, names);
    // Uma relação também não sai do ZIP: aponta para uma parte que não há.
    let mut parts = word("");
    parts[1] = entry(
        "_rels/.rels",
        build::relations(&[("a", "officeDocument", "../../../etc/passwd")]),
    );
    assert!(between(&zip(&parts), SMALL).damaged);
}

#[test]
fn too_many_entries_or_too_long_names_are_cut() {
    let many: Vec<_> = (0..200)
        .map(|number| entry(&number.to_string(), ""))
        .collect();
    let doc = between(&zip(&many), SMALL);
    assert_eq!((doc.cut, doc.entries.len()), (true, SMALL.entries));
    let long: Vec<_> = (0..40).map(|_| entry(&"n".repeat(1_000), "")).collect();
    let doc = between(&zip(&long), SMALL);
    assert_eq!((doc.cut, doc.entries.len()), (true, 9));
}

/// Sem entidades próprias, de dentro ou de fora: não se expandem, e o documento diz-se estragado.
#[test]
fn entities_are_never_expanded() {
    let laughs = r#"<!DOCTYPE d [<!ENTITY a "ha"><!ENTITY b "&a;&a;&a;"><!ENTITY f SYSTEM "file:///etc/passwd">]>"#;
    let mut parts = word("");
    let body = format!("{laughs}<w:document>{}</w:document>", paragraph("&b;&f;"));
    *parts.last_mut().unwrap() = entry("word/document.xml", body);
    let doc = between(&zip(&parts), SMALL);
    assert!(doc.damaged && doc.text.is_empty());
    // Uma que não se conhece fica escrita como está.
    let doc = one(&zip(&word(&paragraph("&b;"))));
    assert_eq!(doc.of("PAGE"), "&b;\n");
}

/// Relações em círculo, texto sem fim numa célula, elementos sem fim e etiquetas enormes.
#[test]
fn nothing_goes_round_forever() {
    // O documento diz que ele próprio é o seu cabeçalho e os seus comentários.
    let content = format!("<w:document>{}</w:document>", paragraph("eu"));
    let own = [
        ("a", "header", "document.xml"),
        ("b", "comments", "/word/document.xml"),
        ("c", "footer", "../word/./document.xml"),
    ];
    let doc = between(
        &zip(&package("word/document.xml", &content, &own, &[])),
        SMALL,
    );
    assert_eq!(doc.text.len(), 2);

    let deep = "<w:p>".repeat(100_000);
    let doc = between(
        &zip(&word(&deep)),
        Limits {
            work: 64 << 20,
            ..SMALL
        },
    );
    assert!(doc.damaged && doc.text.is_empty());

    let tag = format!("<w:p a=\"{}\"/>", "x".repeat(600_000));
    assert!(between(&zip(&word(&tag)), Limits::default()).damaged);

    // Uma célula repetida aponta muitas vezes para o mesmo texto grande.
    let shared = format!("<si><t>{}</t></si>", "s".repeat(5_000));
    let cells = format!("<row>{}</row>", r#"<c t="s"><v>0</v></c>"#.repeat(10_000));
    let doc = between(&zip(&sheet(&shared, &cells)), SMALL);
    assert!(doc.cut && doc.of("SHEET").len() <= SMALL.text);
}

/// Um conteúdo mudado depois de guardado não passa por bom.
#[test]
fn a_part_that_does_not_match_its_sum_is_damaged() {
    let mut parts = word(&paragraph("total 1000"));
    let last = parts.last_mut().unwrap();
    *last = last.clone().stored();
    let mut bytes = zip(&parts);
    assert!(one(&bytes).whole());
    let at = bytes.windows(4).position(|four| four == b"1000").unwrap();
    bytes[at] = b'9';
    assert!(one(&bytes).damaged);
    // Dois documentos principais: cada programa mostrava o seu.
    let mut parts = word(&paragraph("um"));
    parts.push(entry("word/document.xml", "<w:document/>"));
    assert!(one(&zip(&parts)).damaged);
}

/// Cortado em qualquer sítio, acaba e nunca diz que está inteiro.
#[test]
fn a_file_cut_anywhere_is_never_whole() {
    let mut body = paragraph("um texto");
    body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
    for bytes in [zip(&word(&body)), zip(&[entry("a", "x"), entry("b", "y")])] {
        assert!(one(&bytes).whole());
        for end in 5..bytes.len() {
            let doc = one(&bytes[..end]);
            assert!(doc.damaged && doc.format == "ZIP", "{end}: {doc:?}");
        }
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, end: usize) -> usize {
        (self.next() >> 8) as usize % end
    }
}

/// Muda bytes dentro das partes, antes de as comprimir, ou no ficheiro já feito. `read` confirma o que é sempre
/// verdade: os limites, as contas e a ordem do que sai.
#[test]
fn a_damaged_file_never_stops_the_others() {
    let count = std::env::var("FUZZ_DOCUMENTS").ok();
    let count = count.map_or(4_000, |count| count.parse().unwrap());
    let body = [
        &paragraph("ção &amp; 🚓"),
        r#"<w:p><w:r><w:br w:type="page"/><w:tab/></w:r></w:p>"#,
        &paragraph("dois"),
    ]
    .concat();
    let slide = "<p:sld><a:p><a:r><a:t>um</a:t></a:r></a:p></p:sld>";
    let seeds: [Vec<build::Entry>; 4] = [
        word(&body),
        sheet(
            "<si><t>um</t></si><si><t>dois</t></si>",
            r#"<row><c t="s"><v>1</v></c><c><v>3</v></c></row>"#,
        ),
        package(
            "ppt/presentation.xml",
            r#"<p:presentation><p:sldIdLst><p:sldId id="1" r:id="a"/></p:sldIdLst></p:presentation>"#,
            &[("a", "slide", "slides/a.xml")],
            &[("ppt/slides/a.xml", slide)],
        ),
        vec![entry("a.txt", "x"), entry("ç/b.zip", "PK").stored()],
    ];
    let text: Vec<u8> = "\u{feff}linha\nção 🚓\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let limits = Limits {
        text: 2_000,
        work: 200_000,
        entries: 20,
    };
    // Um PDF por comprimir, com um mapa e larguras; e um verdadeiro, com os objetos dentro de fluxos.
    let mut paper = sheet_of_paper(
        stream(
            "",
            b"BT/F 9 Tf 1 0 0 1 9 90 Tm[<00010002>-300<0003>]TJ/G 9 Tf 0 -12 Td(ola)Tj ET/X Do BI ID xEI (yEI q/S gs Q",
        ),
        "<</Type/Font/Subtype/Type0/Encoding/Identity-H/ToUnicode 8 0 R/DescendantFonts[<</W[1[500 500]3 9 700]>>]>>",
        &[
            stream("/Subtype/Form/Matrix[1 0 0 1 9 9]", b"BT/F 9 Tf<0002>Tj ET"),
            PLAIN.into(),
            stream("", b"1 begincodespacerange<0000><ffff>endcodespacerange<0001><0002><00e7>endbfrange<0003><d83dde93>endbfchar"),
            b"<</Subtype/Widget/Parent 10 0 R/AP<</N 6 0 R>>>>".to_vec(),
            b"<</T(campo)/V 17 0 R>>".to_vec(),
            b"<</Subtype/Link/Contents(nota)/A<</URI(a:b)>>/AP<</N 6 0 R>>>>".to_vec(),
            b"<</Title(um)/First 13 0 R/Next 13 0 R>>".to_vec(),
            b"<</Title(dois)>>".to_vec(),
            b"<</Font[7 0 R 9]>>".to_vec(),
            b"<</T(sig)/V<</Name(Ana)/M(D:1)>>/Kids[16 0 R]>>".to_vec(),
            b"<</Parent 15 0 R/V[(z)]>>".to_vec(),
            stream("/Filter/AHx", b"76616c6f72>"),
        ],
    );
    paper[1] =
        b"<</Type/Pages/Kids[3 0 R]/Resources<</Font<</F 5 0 R/G 7 0 R>>/XObject<</X 6 0 R>>/ExtGState<</S 14 0 R>>>>>>"
            .to_vec();
    paper[0] = b"<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[10 0 R 15 0 R]>>/Outlines<</First 12 0 R>>>>".to_vec();
    paper[2] = b"<</Type/Page/Contents 4 0 R/Annots[9 0 R 11 0 R]>>".to_vec();
    let doc = one(&pdf(&paper));
    let kinds = ["PAGE", "FIELD", "LINK", "LINK_TEXT", "OUTLINE"].map(|kind| doc.of(kind));
    assert_eq!(
        kinds,
        [
            "çè 🚓\nola\nè\u{fffd}",
            "valorAna\nD:1z",
            "a:b",
            "nota",
            "um\ndois"
        ]
    );
    let real = include_bytes!("../fixtures/qpdf-fluxos.pdf");
    let pieces: [&[u8]; 22] = [
        b"<",
        b">",
        b"</",
        b"/>",
        b"&",
        b"\"",
        b"<!--",
        b"<![CDATA[",
        b"\xff\xff\xff\xff",
        b"\0\0",
        b"PK\x01\x02",
        b"<w:t>",
        b"</w:p>",
        b"r:id",
        b"<<",
        b"[",
        b"(",
        b" 3 0 R ",
        b" 99999999999 ",
        b"stream\n",
        b"endobj",
        b" -1 ",
    ];
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let started = Instant::now();
    let (mut whole, mut partial) = (0, 0);
    for case in 0..count {
        let mut damage = |bytes: &mut Vec<u8>| {
            for _ in 0..=random.below(4) {
                if bytes.is_empty() {
                    return;
                }
                let at = random.below(bytes.len());
                match random.below(5) {
                    0 => bytes[at] = random.next() as u8,
                    1 => bytes[at] ^= 1 << random.below(8),
                    2 => bytes.truncate(at),
                    3 => {
                        let end = (at + random.below(30)).min(bytes.len());
                        bytes.drain(at..end);
                    }
                    _ => {
                        let piece = pieces[random.below(pieces.len())];
                        bytes.splice(at..at, piece.iter().copied());
                    }
                }
            }
        };
        let bytes = match case % 12 {
            9 => {
                let mut bytes = pdf(&paper);
                damage(&mut bytes);
                bytes
            }
            10 => {
                let mut bytes = real.to_vec();
                damage(&mut bytes);
                bytes
            }
            11 => {
                let mut objects = paper.clone();
                damage(&mut objects[case / 12 % paper.len()]);
                pdf(&objects)
            }
            8 => {
                let mut bytes = text.clone();
                damage(&mut bytes);
                bytes
            }
            kind if kind < 4 => {
                let mut bytes = zip(&seeds[kind]);
                damage(&mut bytes);
                bytes
            }
            kind => {
                let mut parts = seeds[kind - 4].clone();
                let index = case / 12 % parts.len();
                let mut content = parts[index].content.clone();
                damage(&mut content);
                let name = String::from_utf8(parts[index].name.clone()).unwrap();
                parts[index] = entry(&name, content);
                zip(&parts)
            }
        };
        let good = b"bom";
        let (docs, _) = read([&bytes[..], &good[..]], limits);
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[1].of("LINE"), "bom", "{case}");
        if docs[0].whole() {
            whole += 1;
        } else {
            partial += 1;
        }
    }
    println!(
        "{count} casos em {:?}: {whole} inteiros, {partial} com avisos",
        started.elapsed()
    );
    // Se quase nada passasse dos primeiros bytes, isto não experimentava nada.
    assert!(whole > count / 50 && partial > count / 4);
}

/// O pior que se fez para isto acaba depressa, e não lê muito mais do que o limite.
#[test]
fn the_worst_files_are_bounded() {
    bounded(build::worst());
}

/// O que já se contou ao ler conta outra vez de cada vez que se percorre.
#[test]
fn what_is_walked_again_is_counted_again() {
    bounded(build::again());
}

#[test]
fn what_is_walked_again_in_a_pdf_is_counted_again() {
    bounded(build::again_pdf());
}

fn bounded(files: Vec<(&'static str, Vec<u8>)>) {
    let limits = Limits::default();
    for (name, bytes) in files {
        let counted = Counted(&bytes, std::cell::Cell::new(0));
        let started = Instant::now();
        let (_, totals) = read([&counted], limits);
        let (took, asked) = (started.elapsed(), counted.1.get());
        println!(
            "{name}: {took:?}, {} de trabalho, {asked} lidos de {}",
            totals.work,
            bytes.len()
        );
        assert!(
            asked <= 2 * limits.work as u64 && took < Duration::from_secs(60),
            "{name}"
        );
    }
}

#[test]
#[ignore = "escreve em FORENSIGHT_DOCUMENTS os piores ficheiros, para medir no Wasmtime"]
fn write_the_worst_files() {
    let folder = std::path::PathBuf::from(std::env::var_os("FORENSIGHT_DOCUMENTS").unwrap());
    for (name, bytes) in [build::worst(), build::again(), build::again_pdf()].concat() {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
}

/// Uma célula enorme sai em pedaços sem partir uma letra, e a que passa do limite corta-se e diz-se.
#[test]
fn a_huge_cell_comes_in_pieces() {
    let cell = |text: &str| format!("<row><c><v>{text}</v></c></row>");
    // Um número ímpar de bytes antes: um corte cai no meio de cada letra.
    for before in ["", "a", "aa", "aaa"] {
        let text = format!("{before}{}", "🚓".repeat(200_000));
        let doc = one(&zip(&sheet("", &cell(&text))));
        assert!(doc.whole() && doc.text.len() == 4, "{}", doc.text.len());
        let all: String = doc.text.iter().map(|piece| &*piece.text).collect();
        assert!(all.trim_end() == text, "{before}");
    }
    let huge = "a".repeat(3 << 20);
    let shared = format!("<si><t>{huge}</t></si>");
    let far = r#"<row><c t="s"><v>0</v></c></row>"#;
    for (shared, cells) in [("", &*cell(&huge)), (&*shared, far)] {
        let doc = between(&zip(&sheet(shared, cells)), Limits::default());
        assert!(doc.cut && !doc.damaged);
        assert!(doc.text.iter().all(|piece| piece.text.len() <= 256 << 10));
        assert!(doc.text.iter().map(|piece| piece.text.len()).sum::<usize>() <= (1 << 20) + 1);
    }
}

/// Maneiras de escrever o mesmo, umas dentro das outras, sem fim.
#[test]
fn alternatives_inside_each_other_have_a_limit() {
    let deep = |count: usize| {
        let body = format!(
            "{}{}{}{}",
            paragraph("antes"),
            "<mc:AlternateContent>".repeat(count),
            "</mc:AlternateContent>".repeat(count),
            paragraph("depois")
        );
        between(&zip(&word(&body)), Limits::default())
    };
    let doc = deep(60);
    assert_eq!((doc.whole(), &*doc.of("PAGE")), (true, "antes\ndepois\n"));
    let doc = deep(100);
    assert_eq!((doc.damaged, &*doc.of("PAGE")), (true, "antes\n"));
}
