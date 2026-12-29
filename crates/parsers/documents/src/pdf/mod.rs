//! O texto de um PDF (ISO 32000-1), página a página, e o que ele diz de si.
//!
//! Lê só o que é preciso para o texto: as imagens nunca se descomprimem. Um ficheiro cifrado não se abre, nem com a
//! palavra-passe vazia.

mod file;
mod filter;
mod font;
mod object;
mod page;

use std::collections::BTreeSet;

use parser_api::ReadAt;

use crate::out::{Out, Place, Stop, TRAILING};
use file::Pdf;
use object::{Dict, Object};
use page::{Fonts, Writer};

/// As páginas que se leem. O nome delas é um número.
const MAX_PAGES: usize = 20_000;
/// O princípio e o fim em que se procura o que diz que é um PDF, como na identificação.
const NEAR: usize = 1024;

/// O que custa um valor, além dos bytes dele: pode não ter quase nenhuns.
const VALUE: usize = 4;

/// O nome no dicionário de informação (14.3.3), e o que se lhe dá.
const INFORMATION: [(&str, &str); 8] = [
    ("Title", "TITLE"),
    ("Subject", "SUBJECT"),
    ("Author", "CREATOR"),
    ("Keywords", "KEYWORDS"),
    ("CreationDate", "CREATED"),
    ("ModDate", "MODIFIED"),
    ("Creator", "APPLICATION"),
    ("Producer", "PRODUCER"),
];

/// Onde começa o PDF, se é um (7.5.2). Muitos programas aceitam lixo antes dele.
pub fn find(file: &dyn ReadAt) -> Result<Option<u64>, Stop> {
    let read = |at: u64| {
        let size = usize::try_from(file.size() - at).unwrap_or(NEAR).min(NEAR);
        let mut data = vec![0; size];
        file.read_at(at, &mut data).map_err(|_| Stop::Unreadable)?;
        Ok(data)
    };
    let head = read(0)?;
    let at = head.windows(8).position(|part| {
        matches!(part, [b'%', b'P', b'D', b'F', b'-', major, b'.', minor]
            if major.is_ascii_digit() && minor.is_ascii_digit())
    });
    let Some(at) = at else { return Ok(None) };
    if at > 0 {
        // Um texto que fala de PDF não é um.
        let tail = read(file.size().saturating_sub(NEAR as u64))?;
        if !tail.windows(9).any(|part| part == b"startxref") {
            return Ok(None);
        }
    }
    Ok(Some(at as u64))
}

pub fn read(file: &dyn ReadAt, start: u64, out: &mut Out<'_>) -> Result<(), Stop> {
    let mut pdf = Pdf::open(file, start, out)?;
    if pdf.encrypted() {
        return Err(Stop::Encrypted);
    }
    if pdf.after > 0 {
        out.metadata(TRAILING, pdf.after.to_string().as_bytes())?;
    }
    let information = pdf.ending("Info");
    if let Object::Dict(information) = pdf.follow(&information, out)? {
        for (key, name) in INFORMATION {
            if let Object::Text(value) = pdf.get(&information, key, out)? {
                out.metadata(name, words(&value).as_bytes())?;
            }
        }
    }
    let mut pages = pages(&mut pdf, out)?;
    if pages.is_empty() {
        // Um documento tem sempre uma página: a lista delas é que não se percebeu.
        out.damaged = true;
    }
    if pages.len() > MAX_PAGES {
        pages.truncate(MAX_PAGES);
        out.cut = true;
    }
    out.parts = u32::try_from(pages.len()).ok();
    let mut fonts = Fonts::default();
    for (number, (page, resources)) in (1..).zip(pages) {
        let mut writer = Writer::new(&mut pdf, &mut fonts, number);
        let result = draw(&mut writer, page, &resources, out);
        // Também o que se leu antes de se chegar a um limite.
        let written = writer.end(out);
        result.and(written)?;
        notes(&mut pdf, page, number, out)?;
    }
    Ok(())
}

/// O número de cada página, por ordem, e os recursos que ela tem ou herda (7.7.3).
fn pages(pdf: &mut Pdf<'_>, out: &mut Out<'_>) -> Result<Vec<(u32, Object)>, Stop> {
    let mut found = Vec::new();
    let root = pdf.ending("Root");
    let root = pdf.follow(&root, out)?;
    let top = root.dict().map_or(&Object::Null, |root| root.get("Pages"));
    let mut waiting = vec![(top.clone(), Object::Null)];
    let mut seen = BTreeSet::new();
    while let Some((value, above)) = waiting.pop() {
        let Object::Ref(number) = value else {
            out.damaged = true;
            continue;
        };
        // Um ramo que se tem a si próprio não acabava.
        if !seen.insert(number) {
            out.damaged = true;
            continue;
        }
        let node = pdf.follow(&value, out)?;
        let Some(node) = node.dict() else {
            out.damaged = true;
            continue;
        };
        let resources = match node.get("Resources") {
            Object::Null => above,
            own => own.clone(),
        };
        match pdf.get(node, "Kids", out)? {
            Object::Array(kids) => {
                out.work(kids.len())?;
                if waiting.len() + kids.len() > 10 * MAX_PAGES {
                    return Err(Stop::Full);
                }
                waiting.extend(
                    kids.iter()
                        .rev()
                        .map(|kid| (kid.clone(), resources.clone())),
                );
            }
            _ => found.push((number, resources)),
        }
        if found.len() > MAX_PAGES {
            break;
        }
    }
    Ok(found)
}

fn draw(
    writer: &mut Writer<'_, '_>,
    page: u32,
    resources: &Object,
    out: &mut Out<'_>,
) -> Result<(), Stop> {
    let Object::Dict(dict) = writer.pdf.follow(&Object::Ref(page), out)? else {
        return Ok(());
    };
    let resources = writer.pdf.follow(resources, out)?;
    let resources = resources.dict().cloned().unwrap_or_default();
    writer.page(dict.get("Contents"), &resources, out)?;
    // O que se escreveu num campo está no desenho dele (12.5.5).
    for note in annotations(writer.pdf, &dict, out)? {
        if let Object::Dict(note) = writer.pdf.follow(&note, out)?
            && note.get("Subtype").name() == Some(b"Widget")
            && let Object::Dict(looks) = writer.pdf.get(&note, "AP", out)?
        {
            writer.form(looks.get("N"), None, out)?;
        }
    }
    Ok(())
}

/// Só os sítios delas: todas ao mesmo tempo podiam não caber na memória.
fn annotations(pdf: &mut Pdf<'_>, page: &Dict, out: &mut Out<'_>) -> Result<Vec<Object>, Stop> {
    let all = pdf.get(page, "Annots", out)?;
    let all = all.array();
    out.cut |= all.len() > MAX_PAGES;
    Ok(all.iter().take(MAX_PAGES).cloned().collect())
}

/// As notas que alguém pôs na página, com o nome que está nelas (12.5.6).
fn notes(pdf: &mut Pdf<'_>, page: u32, number: u32, out: &mut Out<'_>) -> Result<(), Stop> {
    let Object::Dict(page) = pdf.follow(&Object::Ref(page), out)? else {
        return Ok(());
    };
    for note in annotations(pdf, &page, out)? {
        let Object::Dict(note) = pdf.follow(&note, out)? else {
            continue;
        };
        // Num campo, é a ajuda que o programa mostra; numa ligação, o que ela é.
        if matches!(note.get("Subtype").name(), Some(b"Widget" | b"Link")) {
            continue;
        }
        let Object::Text(text) = pdf.get(&note, "Contents", out)? else {
            continue;
        };
        let name = match pdf.get(&note, "T", out)? {
            Object::Text(name) => Some(words(&name)).filter(|name| !name.is_empty()),
            _ => None,
        };
        let place = Place {
            kind: "COMMENT",
            part: Some(number),
            name: name.map(|name| out.name(name)),
        };
        out.text(&place, words(&text).as_bytes())?;
    }
    Ok(())
}

/// Um texto fora das páginas (7.9.2.2): UTF-16 ou UTF-8 com a marca, ou o PDFDocEncoding.
fn words(text: &[u8]) -> String {
    let text = match text {
        [0xfe, 0xff, rest @ ..] => {
            let units = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|two| u16::from_be_bytes(*two));
            let letters = char::decode_utf16(units);
            letters
                .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        text => text.iter().map(|byte| simple(*byte)).collect(),
    };
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// O PDFDocEncoding (D.3), que é o Latin-1 menos estes.
fn simple(byte: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{fffd}', '€',
    ];
    let found = match byte {
        0x18..0x20 => LOW.get(usize::from(byte - 0x18)),
        0x80..0xa1 => HIGH.get(usize::from(byte - 0x80)),
        _ => return byte.into(),
    };
    found.copied().unwrap_or(char::REPLACEMENT_CHARACTER)
}
