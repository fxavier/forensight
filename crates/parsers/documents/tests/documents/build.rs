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
