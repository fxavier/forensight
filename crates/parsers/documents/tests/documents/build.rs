//! ZIP e documentos feitos à mão, com tudo o que um programa verdadeiro não escreveria.

use miniz_oxide::deflate::compress_to_vec;

#[derive(Clone)]
pub struct Entry {
    pub name: Vec<u8>,
    pub content: Vec<u8>,
    pub packed: Vec<u8>,
    pub method: u16,
    pub flags: u16,
    pub crc: u32,
    /// O que declara, que pode não ser o que tem.
    pub size: u32,
    /// Onde diz que está, se não for onde o pus.
    pub at: Option<u32>,
}

pub fn entry(name: &str, content: impl Into<Vec<u8>>) -> Entry {
    let content = content.into();
    Entry {
        name: name.as_bytes().to_vec(),
        packed: compress_to_vec(&content, 6),
        method: 8,
        flags: 0x800,
        crc: crc(&content),
        size: content.len() as u32,
        at: None,
        content,
    }
}

impl Entry {
    pub fn stored(mut self) -> Self {
        self.packed = self.content.clone();
        self.method = 0;
        self
    }
}

pub fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            crc >> 1 ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

pub fn zip(entries: &[Entry]) -> Vec<u8> {
    let (mut body, mut directory) = (Vec::new(), Vec::new());
    for entry in entries {
        let start = entry.at.unwrap_or(body.len() as u32);
        let shared = [
            &20_u16.to_le_bytes()[..],
            &entry.flags.to_le_bytes(),
            &entry.method.to_le_bytes(),
            // 09:26:52 de 2026-03-14.
            &(9_u16 << 11 | 26 << 5 | 26).to_le_bytes(),
            &(46_u16 << 9 | 3 << 5 | 14).to_le_bytes(),
            &entry.crc.to_le_bytes(),
            &(entry.packed.len() as u32).to_le_bytes(),
            &entry.size.to_le_bytes(),
            &(entry.name.len() as u16).to_le_bytes(),
            &[0, 0],
        ]
        .concat();
        if entry.at.is_none() {
            body.extend([b"PK\x03\x04", &shared[..], &entry.name, &entry.packed].concat());
        }
        let place = [&[0; 10][..], &start.to_le_bytes()].concat();
        directory.extend([b"PK\x01\x02\x14\0", &shared[..], &place, &entry.name].concat());
    }
    let count = (entries.len() as u16).to_le_bytes();
    let end = [
        b"PK\x05\x06\0\0\0\0",
        &count[..],
        &count,
        &(directory.len() as u32).to_le_bytes(),
        &(body.len() as u32).to_le_bytes(),
        &[0, 0],
    ]
    .concat();
    [body, directory, end].concat()
}

pub fn relations(all: &[(&str, &str, &str)]) -> String {
    let all = all.iter().map(|(id, kind, target)| {
        format!(
            r#"<Relationship Id="{id}" Type="http://x/relationships/{kind}" Target="{target}"/>"#
        )
    });
    format!(
        "<?xml version=\"1.0\"?><Relationships>{}</Relationships>",
        all.collect::<String>()
    )
}

/// As partes de um documento com esta parte principal, e outras.
pub fn package(
    main: &str,
    content: &str,
    own: &[(&str, &str, &str)],
    more: &[(&str, &str)],
) -> Vec<Entry> {
    let (folder, name) = main.split_once('/').unwrap();
    let mut entries = vec![
        entry("[Content_Types].xml", "<Types/>"),
        entry("_rels/.rels", relations(&[("r1", "officeDocument", main)])),
        entry(&format!("{folder}/_rels/{name}.rels"), relations(own)),
        entry(main, content),
    ];
    entries.extend(more.iter().map(|(name, content)| entry(name, *content)));
    entries
}

pub fn word(body: &str) -> Vec<Entry> {
    let content =
        format!("<?xml version=\"1.0\"?><w:document><w:body>{body}</w:body></w:document>");
    package("word/document.xml", &content, &[], &[])
}

/// Um parágrafo com este texto.
pub fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

pub fn sheet(shared: &str, cells: &str) -> Vec<Entry> {
    package(
        "xl/workbook.xml",
        r#"<workbook><sheets><sheet name="Uma" sheetId="9" r:id="a"/></sheets></workbook>"#,
        &[
            ("a", "worksheet", "worksheets/s.xml"),
            ("b", "sharedStrings", "/xl/shared.xml"),
        ],
        &[
            (
                "xl/worksheets/s.xml",
                &format!("<worksheet><sheetData>{cells}</sheetData></worksheet>"),
            ),
            ("xl/shared.xml", &format!("<sst>{shared}</sst>")),
        ],
    )
}

/// Um comentário de um autor com um nome deste tamanho, e muitos sem autor.
pub fn commented(name: usize, more: usize) -> Vec<Entry> {
    let comments = format!(
        r#"<w:comments><w:comment w:author="{}"><w:t>x</w:t></w:comment>{}</w:comments>"#,
        "n".repeat(name),
        "<w:comment><w:t>a</w:t></w:comment>".repeat(more)
    );
    package(
        "word/document.xml",
        "<w:document/>",
        &[("c", "comments", "comments.xml")],
        &[("word/comments.xml", &comments)],
    )
}

/// Um bloco vazio que não é o último, em bits: guardado, com as tabelas fixas, e com as suas.
const STORED: &str = "00000000 0000000000000000 1111111111111111";
pub const FIXED: &str = "010 0000000";
/// 257 letras e uma distância: só o fim do bloco tem código. Os comprimentos vêm em 18 códigos: 118 e 138 zeros de
/// seguida (18), um 1 e um 0.
const DYNAMIC: &str = "001 00000 00000 0111 000 000 100 010 000 000 000 000 000 000 000 000 000 000 000 000 000 010 \
                       0 1111111 0 1101011 11 10 0";

/// Um PPTX com o mesmo diapositivo repetido, que traz `size` bytes destes blocos antes do fim.
pub fn empty_blocks(bits: &str, size: usize, repeat: usize) -> Vec<u8> {
    let bits: Vec<u8> = bits.bytes().filter(|bit| *bit != b' ').collect();
    // Oito vezes, para acabar no fim de um byte.
    let eight: Vec<u8> = bits
        .repeat(8)
        .chunks(8)
        .map(|byte| (0..).zip(byte).map(|(at, bit)| (bit - b'0') << at).sum())
        .collect();
    let mut slide = eight.repeat(size / eight.len());
    slide.extend(compress_to_vec(b"<p:sld/>", 6));
    slides(&slide, repeat)
}

/// Um diapositivo vazio, com lixo a seguir.
pub fn with_rubbish(size: usize) -> Vec<u8> {
    [compress_to_vec(b"<p:sld/>", 6), vec![0; size]].concat()
}

pub fn slides(packed: &[u8], repeat: usize) -> Vec<u8> {
    let ids = r#"<p:sldId r:id="a"/>"#.repeat(repeat);
    let mut parts = package(
        "ppt/presentation.xml",
        &format!("<p:presentation><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"),
        &[("a", "slide", "slides/a.xml")],
        &[("ppt/slides/a.xml", "<p:sld/>")],
    );
    if let Some(slide) = parts.last_mut() {
        slide.packed = packed.to_vec();
    }
    zip(&parts)
}

/// Também para medir no Wasmtime: `write_the_worst_files`.
pub fn worst() -> Vec<(&'static str, Vec<u8>)> {
    let much = 70 << 20;
    let cells = r#"<c t="s"><v>0</v></c>"#;
    let shared: String = "<si><t>abcdefg</t></si>".repeat((1 << 20) - 8);
    let mut all = vec![
        ("vazios.docx", zip(&word(&"<w:p/>".repeat(much / 6)))),
        (
            "atributos.docx",
            zip(&word(&"<w:br a='' b=\"\" c='' type=''/>".repeat(much / 32))),
        ),
        (
            "entidades.docx",
            zip(&word(&format!("<w:t>{}</w:t>", "&#9;".repeat(much / 4)))),
        ),
        (
            "comentario.docx",
            zip(&word(&format!("<!--{}", "-".repeat(much)))),
        ),
        (
            "etiquetas.docx",
            zip(&word(
                &format!("<w:p a='{}'/>", "x".repeat(250_000)).repeat(much / 250_000),
            )),
        ),
        (
            "celulas.xlsx",
            zip(&sheet(
                "<si><t/></si>",
                &format!("<row>{}</row>", cells.repeat(much / 21)),
            )),
        ),
        (
            "partilhado.xlsx",
            zip(&sheet(
                &shared,
                &format!("<row>{}</row>", cells.repeat(100)),
            )),
        ),
        // Tudo o que é de uma célula conta de cada vez: também o que não se vê.
        (
            "brancos.xlsx",
            zip(&sheet(
                &format!("<si><t>{}</t></si>", " ".repeat(8 << 20)),
                &format!("<row>{}</row>", cells.repeat(100_000)),
            )),
        ),
        // O nome sai em cada linha, e cada linha custa, por pouco que leve.
        ("autor.docx", zip(&commented(200_000, 20_000))),
        (
            "autores.docx",
            zip(&package(
                "word/document.xml",
                "<w:document/>",
                &[("c", "comments", "comments.xml")],
                &[(
                    "word/comments.xml",
                    &format!(
                        "<w:comments>{}</w:comments>",
                        format!(
                            r#"<w:comment w:author="{}"><w:t>a</w:t></w:comment>"#,
                            "n".repeat(1_000)
                        )
                        .repeat(20_000)
                    ),
                )],
            )),
        ),
        (
            "folha.xlsx",
            zip(&package(
                "xl/workbook.xml",
                &format!(
                    r#"<workbook><sheets><sheet name="{}" r:id="a"/></sheets></workbook>"#,
                    "n".repeat(200_000)
                ),
                &[("a", "worksheet", "s.xml")],
                &[
                    ("xl/s.xml", "<worksheet/>"),
                    (
                        "xl/_rels/s.xml.rels",
                        &relations(&[("c", "comments", "c.xml")]),
                    ),
                    (
                        "xl/c.xml",
                        &format!("<c>{}</c>", "<comment><t>a</t></comment>".repeat(20_000)),
                    ),
                ],
            )),
        ),
        (
            "quebras.docx",
            zip(&word(
                &r#"<w:t>a</w:t><w:br w:type="page"/>"#.repeat(much / 33),
            )),
        ),
        (
            "titulos.docx",
            zip(&package(
                "word/document.xml",
                "<w:document/>",
                &[],
                &[(
                    "docProps/core.xml",
                    &format!("<c>{}</c>", "<title>a</title>".repeat(much / 16)),
                )],
            )),
        ),
        ("vazios.zip", zip(&vec![entry("", ""); 60_000])),
        // Blocos do DEFLATE que não trazem nada, muitas vezes ou de seguida (RFC 1951, 3.2.4, 3.2.6 e 3.2.7).
        ("guardados.pptx", empty_blocks(STORED, 60_000, 15_000)),
        ("fixos.pptx", empty_blocks(FIXED, 60_000, 15_000)),
        ("dinamicos.pptx", empty_blocks(DYNAMIC, 60_000, 15_000)),
        ("fixos.docx", empty_blocks(FIXED, much, 1)),
        // Pouco conteúdo, e muito lixo para ler a seguir.
        ("lixo.pptx", slides(&with_rubbish(60_000), 15_000)),
        ("texto.txt", "ç\n".repeat(10 << 20).into_bytes()),
        (
            "nomes.zip",
            zip(&(0..60_000)
                .map(|number| entry(&format!("{number:0>300}"), "").stored())
                .collect::<Vec<_>>()),
        ),
    ];
    // Cada diapositivo aponta para a mesma parte, que falta e tem um nome enorme.
    let ids = r#"<p:sldId r:id="a"/>"#.repeat(19_000);
    let far = "n".repeat(250_000);
    all.push((
        "alvo.pptx",
        zip(&package(
            "ppt/presentation.xml",
            &format!("<p:presentation><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"),
            &[("a", "slide", &far)],
            &[],
        )),
    ));
    // Um texto enorme numa só peça, e que não é UTF-8: ao trocar cada byte cresce três vezes.
    let huge = "#".repeat((8 << 20) - 100);
    let shared = format!("<si><t>{huge}</t></si>");
    for (name, cells) in [
        ("celula.xlsx", format!("<row><c><v>{huge}</v></c></row>")),
        ("texto-partilhado.xlsx", format!("<row>{cells}</row>")),
    ] {
        let mut parts = sheet(&shared, &cells);
        for part in &mut parts {
            let mut content = part.content.clone();
            for byte in &mut content {
                if *byte == b'#' {
                    *byte = 0xff;
                }
            }
            *part = entry(std::str::from_utf8(&part.name).unwrap(), content);
        }
        all.push((name, zip(&parts)));
    }
    all.push((
        "escolhas.docx",
        zip(&word(&"<mc:AlternateContent>".repeat(much / 21))),
    ));
    all.extend(worst_pdf());
    all
}

/// O que se guardou uma vez e se percorre muitas: cada um destes é pequeno, e só acaba se cada volta contar.
pub fn again() -> Vec<(&'static str, Vec<u8>)> {
    // Umas dentro das outras, e no fundo só espaços: cada uma que acaba percorre-os.
    let ways = |depth: usize| {
        let open = "<mc:AlternateContent><mc:Choice>".repeat(depth);
        let close = "</mc:Choice></mc:AlternateContent>".repeat(depth);
        let one = format!("{open}<w:t>{}</w:t>{close}", " ".repeat(50_000));
        zip(&word(&one.repeat((64 << 20) / one.len())))
    };
    let names: Vec<Entry> = (0..900)
        .map(|_| Entry {
            name: vec![0xff; 65_000],
            flags: 0,
            ..entry("", "")
        })
        .collect();
    let comments = |body: &str| {
        zip(&package(
            "word/document.xml",
            "<w:document/>",
            &[("c", "comments", "comments.xml")],
            &[("word/comments.xml", body)],
        ))
    };
    let person = format!(r#"<w:comment w:author="{}">"#, "n".repeat(1_000));
    vec![
        ("escolhas-62.docx", ways(62)),
        ("escolhas-20.docx", ways(20)),
        ("nomes-sem-marca.zip", zip(&names)),
        // Uma célula que se fecha muitas vezes.
        (
            "celula-fechada.xlsx",
            zip(&sheet(
                "<si><t/></si>",
                &format!(
                    r#"<c t="s"><v>{}</v>{}"#,
                    " ".repeat(1_000_000),
                    "<x></c>".repeat(5 << 20)
                ),
            )),
        ),
        (
            "comentario-aberto.docx",
            comments(&format!("<c>{person}{}", "<w:cm/>".repeat(8 << 20))),
        ),
    ]
}

/// O mesmo, num PDF.
pub fn again_pdf() -> Vec<(&'static str, Vec<u8>)> {
    // Muitas anotações iguais, a partir da primeira destas.
    let same = |objects: &[String]| {
        let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
        all[2] = b"<</Type/Page/Annots 6 0 R>>".to_vec();
        all.push(format!("[{}]", "7 0 R ".repeat(20_000)).into_bytes());
        all.extend(objects.iter().map(|object| object.clone().into_bytes()));
        all
    };
    let field = |parents: &[String]| {
        let mut all = vec!["<</Subtype/Widget/Parent 8 0 R>>".to_owned()];
        all.extend_from_slice(parents);
        pdf(&same(&all))
    };
    let (long, blank) = ("n".repeat(1 << 20), " ".repeat(1 << 20));
    // Sem a tabela, para se procurar cada objeto.
    let lost = |objects: &[Vec<u8>]| {
        let mut file = pdf(objects);
        let table = file.windows(6).rposition(|part| part == b"\nxref\n");
        file.truncate(table.unwrap() + 1);
        file
    };
    vec![
        ("nome-de-cima.pdf", field(&[format!("<</T({long})/V(a)>>")])),
        ("valor-em-branco.pdf", field(&[format!("<</V({blank})>>")])),
        (
            "lista-de-vazios.pdf",
            field(&[format!("<</V[{}]>>", "()".repeat(90_000))]),
        ),
        (
            "valores-iguais.pdf",
            field(&[
                format!("<</V({blank})/T(a)/Parent 9 0 R>>"),
                format!("<</V({blank})>>"),
            ]),
        ),
        (
            "botao-de-cima.pdf",
            field(&[format!("<</V/{}>>", "#20".repeat(20_000))]),
        ),
        // Um objeto dentro de um fluxo que nunca acaba, pedido muitas vezes.
        ("por-acabar.pdf", {
            let mut all = same(&["(a)".to_owned()]);
            all[5] = format!("[{}]", "90 0 R ".repeat(20_000)).into_bytes();
            let inside = format!("90 0 ({}", "a".repeat(7 << 20));
            all.push(deflated("/Type/ObjStm/N 1/First 5", inside.as_bytes()));
            lost(&all)
        }),
        // O mesmo fluxo de objetos, escrito muitas vezes.
        ("fluxos-repetidos.pdf", {
            let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
            let places: String = (0..90_000).map(|at| format!("{} 0 ", at + 100)).collect();
            all.push(deflated(
                &format!("/Type/ObjStm/First {}", places.len()),
                format!("{places}null").as_bytes(),
            ));
            let before = "6 0 obj<</Type/ObjStm>>endobj\n".repeat(100_000);
            let file = lost(&all);
            [&file[..9], before.as_bytes(), &file[9..]].concat()
        }),
    ]
}

/// Um PDF com estes objetos, numerados a partir de 1. O primeiro é o catálogo.
pub fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let (mut file, mut table) = (b"%PDF-1.7\n".to_vec(), String::new());
    for (number, object) in (1..).zip(objects) {
        table += &format!("{:010} 00000 n \n", file.len());
        file.extend(format!("{number} 0 obj\n").as_bytes());
        file.extend(object);
        file.extend(b"\nendobj\n");
    }
    let (start, size) = (file.len(), objects.len() + 1);
    let end = format!(
        "xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n"
    );
    file.extend(end.as_bytes());
    file
}

/// Um fluxo com isto no dicionário, além do tamanho.
pub fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let head = format!("<<{dict}/Length {}>>stream\n", data.len());
    [head.as_bytes(), data, b"\nendstream"].concat()
}

pub fn deflated(dict: &str, data: &[u8]) -> Vec<u8> {
    stream(
        &format!("{dict}/Filter/FlateDecode"),
        &compress_to_vec(data, 6),
    )
}

/// Os objetos de um PDF com uma página: o catálogo, a lista, a página, o conteúdo, a fonte `F` e os outros.
pub fn sheet_of_paper(content: Vec<u8>, font: &str, more: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut all = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        b"<</Type/Pages/Count 1/Kids[3 0 R]/Resources<</Font<</F 5 0 R>>/XObject<</X 6 0 R/Y 7 0 R>>>>>>"
            .to_vec(),
        b"<</Type/Page/Parent 2 0 R/Contents 4 0 R>>".to_vec(),
        content,
        font.as_bytes().to_vec(),
    ];
    all.extend(more.iter().cloned());
    all
}

pub const PLAIN: &str = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>";

/// Os piores PDF.
fn worst_pdf() -> Vec<(&'static str, Vec<u8>)> {
    let much = 9 << 20;
    let page = |content: &str| {
        pdf(&sheet_of_paper(
            deflated("", content.as_bytes()),
            PLAIN,
            &[],
        ))
    };
    // O mesmo conteúdo em muitas páginas.
    let pages = |content: &str, font: &str, more: &[Vec<u8>]| {
        let mut all = sheet_of_paper(deflated("", content.as_bytes()), font, more);
        let first = all.len() + 1;
        let kids: String = (first..first + 200)
            .map(|page| format!("{page} 0 R "))
            .collect();
        all[1] = format!(
            "<</Type/Pages/Kids[{kids}]/Resources<</Font<</F 5 0 R>>/XObject<</X 6 0 R/Y 7 0 R>>>>>>"
        )
        .into_bytes();
        all.extend(vec![b"<</Type/Page/Contents 4 0 R>>".to_vec(); 200]);
        pdf(&all)
    };
    let form = |content: &str| deflated("/Subtype/Form", content.as_bytes());
    let map = |body: &str| deflated("", body.as_bytes());
    let page_with = |content: &str, more: &[Vec<u8>]| {
        pdf(&sheet_of_paper(
            deflated("", content.as_bytes()),
            PLAIN,
            more,
        ))
    };
    // A fonte está no dicionário da página, e não num objeto que se leia uma só vez.
    let inline = |font: &str, content: &str, more: &[Vec<u8>]| {
        let mut all = sheet_of_paper(deflated("", content.as_bytes()), PLAIN, more);
        all[1] =
            format!("<</Type/Pages/Kids[3 0 R]/Resources<</Font<</F {font}>>>>>>").into_bytes();
        pdf(&all)
    };
    let wide = "<</Type/Font/Subtype/Type0/Encoding/Identity-H/ToUnicode 6 0 R/DescendantFonts[<</W[0 65535 500]>>]>>";
    // Sem ser a `Identity`, o tamanho dos códigos vem do mapa.
    let other = wide.replace("Identity-H", "Outra");
    let letters: String = (0..20_000)
        .map(|code| format!("<{code:04x}><{code:04x}><0041>\n"))
        .collect();
    vec![
        (
            "letras.pdf",
            pages(
                &format!("BT/F 9 Tf({})Tj", "a".repeat(much / 2)),
                PLAIN,
                &[],
            ),
        ),
        (
            "espacos.pdf",
            pages(
                &format!("BT/F 9 Tf({})Tj", " ".repeat(much / 2)),
                PLAIN,
                &[],
            ),
        ),
        (
            "letra-a-letra.pdf",
            pages(&"(\t)Tj ".repeat(much / 7), PLAIN, &[]),
        ),
        (
            "matrizes.pdf",
            pages(&"1 0 0 1 0 0 cm ".repeat(much / 16), PLAIN, &[]),
        ),
        ("numeros.pdf", pages(&"0 ".repeat(much / 2), PLAIN, &[])),
        (
            "fontes.pdf",
            pages(&"/F 9 Tf ".repeat(much / 8), PLAIN, &[]),
        ),
        ("estados.pdf", pages(&"q Q ".repeat(much / 4), PLAIN, &[])),
        ("listas.pdf", pages(&"[]TJ ".repeat(much / 5), PLAIN, &[])),
        ("nomes.pdf", pages(&"/a ".repeat(much / 3), PLAIN, &[])),
        ("textos.pdf", pages(&"()".repeat(much / 2), PLAIN, &[])),
        (
            "fundo.pdf",
            pages(
                &format!("{}{}", "[".repeat(60), "0 ".repeat(150_000)),
                PLAIN,
                &[],
            ),
        ),
        (
            "mapa.pdf",
            pages(
                &format!("BT/F 9 Tf<{}>Tj", "4142".repeat(much / 4)),
                wide,
                &[map(&format!("{letters}endbfrange"))],
            ),
        ),
        ("mapas.pdf", page(&"BT/F 9 Tf<41>Tj ".repeat(much / 16))),
        // Fontes escritas nos recursos, que se leem de cada vez: com muitas larguras, e com muitas letras.
        (
            "larguras.pdf",
            inline(
                &format!(
                    "<</Subtype/Type0/DescendantFonts[<</W[{}]>>]>>",
                    "0 9 9 ".repeat(30_000)
                ),
                &"/F 9 Tf ".repeat(much / 8),
                &[],
            ),
        ),
        (
            "letras-compostas.pdf",
            inline(
                &format!(
                    "<</Subtype/Type1/Encoding<</Differences[0 {}]>>>>",
                    format!("/{} ", ["zcaron"; 18].join("_")).repeat(256)
                ),
                &"/F 9 Tf ".repeat(much / 8),
                &[],
            ),
        ),
        // Cada código compara-se com muitos intervalos, e quer dizer um texto enorme que não se pode ler.
        (
            "intervalos.pdf",
            pages(
                &format!("BT/F 9 Tf<{}>Tj", "42".repeat(much / 2)),
                &other,
                &[map(&format!(
                    "{}endcodespacerange<00><ff><{}e000>endbfrange",
                    "<ffffff00><ffffffff>".repeat(256),
                    "0041".repeat(30_000)
                ))],
            ),
        ),
        (
            "letras-longas.pdf",
            pages(
                &format!("BT/F 9 Tf<{}>Tj", "42".repeat(much / 2)),
                &other,
                &[map(&format!(
                    "<00><ff>endcodespacerange<00><ff><{}e000>endbfrange",
                    "0041".repeat(31)
                ))],
            ),
        ),
        (
            "valores-do-mapa.pdf",
            inline(
                "<</Subtype/Type0/ToUnicode 6 0 R>>",
                &"/F 9 Tf ".repeat(much / 8),
                &[map(&"()".repeat(much / 2))],
            ),
        ),
        // Um desenho dentro de outro, todos abertos ao mesmo tempo, com um filtro que ocupa quatro vezes o que lê.
        ("abertos.pdf", {
            let forms: Vec<Vec<u8>> = (6..18)
                .map(|number| {
                    let own = format!("/X Do {}", " ".repeat(7 << 20));
                    let below = format!(
                        "/Subtype/Form/Resources<</XObject<</X {} 0 R>>>>",
                        number + 1
                    );
                    deflated(&below, own.as_bytes())
                })
                .collect();
            page_with("/X Do", &forms)
        }),
        ("zeros.pdf", {
            let much = compress_to_vec(&vec![b'z'; 8 << 20], 6);
            page_with("/X Do", &[stream("/Subtype/Form/Filter[/Fl/A85]", &much)])
        }),
        (
            "linha-larga.pdf",
            page_with(
                "/X Do",
                &[deflated(
                    "/Subtype/Form/DecodeParms<</Predictor 15/Colors 32/BitsPerComponent 16/Columns 1048576>>",
                    b"\x02a",
                )],
            ),
        ),
        // Um desenho que se desenha a si próprio, por dois caminhos.
        (
            "desenhos.pdf",
            pages(
                "/X Do/Y Do",
                PLAIN,
                &[form("/X Do/Y Do "), form("/Y Do/X Do ")],
            ),
        ),
        // O que se interpreta ocupa muito mais do que no ficheiro: cada um destes, se se guardasse, não cabia.
        ("fins-cheios.pdf", {
            let mut file = pdf(&sheet_of_paper(stream("", b""), PLAIN, &[]));
            let mut before = file.windows(5).position(|part| part == b"xref\n");
            for section in 0..60 {
                let names: String = (0..49_000)
                    .map(|name| format!("/{:x} 0", section * 49_000 + name))
                    .collect();
                let start = file.len();
                let end = format!(
                    "xref\n0 0\ntrailer\n<</Root 1 0 R/Prev {}{names}>>\nstartxref\n{start}\n%%EOF\n",
                    before.unwrap_or_default()
                );
                file.extend(end.as_bytes());
                before = Some(start);
            }
            file
        }),
        ("recursos-das-paginas.pdf", {
            let names: String = (0..330).map(|name| format!("/{name:x} 0")).collect();
            let kids: String = (3..9_003).map(|page| format!("{page} 0 R ")).collect();
            let mut all = vec![
                b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
                format!("<</Type/Pages/Kids[{kids}]>>").into_bytes(),
            ];
            all.extend((0..9_000).map(|page| {
                format!("<</Type/Page/Resources<</Font<</p{page} 0{names}>>>>>>").into_bytes()
            }));
            pdf(&all)
        }),
        // Um estado por repor guarda a fonte dele.
        ("fontes-guardadas.pdf", kept_fonts(64)),
        ("objetos.pdf", pdf(&vec![b"<<>>".to_vec(); 300_000])),
        // Sem tabela: tem de se procurar no ficheiro todo.
        (
            "procurar.pdf",
            [&b"%PDF-1.7\n"[..], &b"1 0 obj ".repeat(much), b"startxref"].concat(),
        ),
        (
            "fins.pdf",
            [&b"%PDF-1.7\n"[..], &b"trailer(".repeat(much / 8)].concat(),
        ),
        (
            "procurar-nada.pdf",
            [&b"%PDF-1.7\n"[..], &b"obj".repeat(much)].concat(),
        ),
        // O valor de um campo num fluxo: cada byte passa a três.
        ("campo-em-fluxo.pdf", {
            let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
            all[2] = b"<</Type/Page/Annots[6 0 R]>>".to_vec();
            all.push(b"<</Subtype/Widget/T(a)/V 7 0 R>>".to_vec());
            all.push(deflated("", &vec![0x80; (8 << 20) - 100]));
            pdf(&all)
        }),
        // Uma imagem que podia acabar em qualquer sítio: de cada vez espreita-se o que vem depois.
        (
            "fins-de-imagem.pdf",
            page(&format!("BI ID x{}", "EI (".repeat((2 << 20) - 100))),
        ),
        (
            "texto-longo.pdf",
            page(&format!("BT/F 9 Tf({})Tj", "\\200".repeat((2 << 20) - 100))),
        ),
        ("notas-iguais.pdf", {
            let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
            all[2] = b"<</Type/Page/Annots 6 0 R>>".to_vec();
            all.push(format!("[{}]", "7 0 R ".repeat(20_000)).into_bytes());
            let name = [
                &b"<</Subtype/Text/Contents(a)/T("[..],
                &[0x9f; 1 << 20],
                b")>>",
            ]
            .concat();
            all.push(name);
            pdf(&all)
        }),
        ("notas.pdf", {
            let mut all = sheet_of_paper(stream("", b""), PLAIN, &[]);
            all[2] = b"<</Type/Page/Annots 6 0 R>>".to_vec();
            all.push(format!("[{}]", "7 0 R ".repeat(20_000)).into_bytes());
            all.push(
                format!("<</Subtype/Text/Contents(a)/T({})>>", "n".repeat(500_000)).into_bytes(),
            );
            pdf(&all)
        }),
    ]
}

/// Tantas fontes, que os estados por repor guardam, e depois um fluxo em hexadecimal, que ocupa muito ao abrir-se.
pub fn kept_fonts(count: usize) -> Vec<u8> {
    let numbered = |text: &str| -> String {
        (0..count)
            .map(|at| {
                text.replace("AT", &at.to_string())
                    .replace("NEXT", &(at + 9).to_string())
            })
            .collect()
    };
    let content = format!("{}/X Do", numbered("q/FAT 9 Tf "));
    let mut all = sheet_of_paper(stream("", content.as_bytes()), PLAIN, &[]);
    all[1] = b"<</Type/Pages/Kids[3 0 R]/Resources 6 0 R>>".to_vec();
    let fonts = numbered("/FAT NEXT 0 R");
    all.push(format!("<</Font<<{fonts}>>/XObject<</X 7 0 R>>>>").into_bytes());
    let hexadecimal = compress_to_vec(&vec![b'2'; (8 << 20) - (64 << 10)], 6);
    all.push(stream("/Subtype/Form/Filter[/Fl/AHx]", &hexadecimal));
    let letters = format!("{}endbfchar ", "<0><0>".repeat(23_000)).repeat(3);
    all.push(deflated("", letters.as_bytes()));
    let font = b"<</Subtype/Type0/ToUnicode 8 0 R/DescendantFonts[<<>>]>>";
    all.extend(vec![font.to_vec(); count]);
    pdf(&all)
}
