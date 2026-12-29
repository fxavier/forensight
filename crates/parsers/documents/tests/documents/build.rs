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
    vec![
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
    ]
}
