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

/// Um campo dentro de outro.
const MAX_FIELDS: usize = 8;
/// Um pedaço com os títulos dos marcadores acaba no primeiro depois disto.
const TITLES: usize = 16 << 10;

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
    if pdf.encrypted(out)? {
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
    // Os recursos estão quase sempre no mesmo sítio para muitas páginas.
    let mut shared = (None, Dict::default());
    for (number, page) in (1..).zip(pages) {
        let Some((page, holder)) = page else {
            out.damaged = true;
            continue;
        };
        if shared.0 != Some(holder) {
            let node = pdf.follow(&Object::Ref(holder), out)?;
            let resources = pdf.get(node.dict().unwrap_or(&shared.1), "Resources", out)?;
            shared = (Some(holder), resources.dict().cloned().unwrap_or_default());
        }
        let mut writer = Writer::new(&mut pdf, &mut fonts, number);
        let result = draw(&mut writer, page, &shared.1, out);
        // Também o que se leu antes de se chegar a um limite.
        let written = writer.end(out);
        let drawn = result.and_then(|drawn| written.map(|()| drawn))?;
        notes(&mut pdf, page, number, &drawn, out)?;
    }
    outline(&mut pdf, out)
}

/// O número de cada página, por ordem, e o do nó que tem os recursos dela (7.7.3). Os recursos não se guardam: em
/// milhares de páginas, não cabiam na memória. Uma que não se percebe guarda o lugar, porque o número das outras é o
/// que se cita.
fn pages(pdf: &mut Pdf<'_>, out: &mut Out<'_>) -> Result<Vec<Option<(u32, u32)>>, Stop> {
    let mut found = Vec::new();
    let root = pdf.ending("Root");
    let root = pdf.follow(&root, out)?;
    let top = root.dict().map_or(&Object::Null, |root| root.get("Pages"));
    let number = |node: &Object| match node {
        Object::Ref(number) => Some(*number),
        _ => None,
    };
    let Some(top) = number(top) else {
        return Ok(found);
    };
    let mut waiting = vec![(Some(top), top)];
    let mut seen = BTreeSet::new();
    while let Some((node, above)) = waiting.pop() {
        if found.len() > MAX_PAGES {
            break;
        }
        // Um ramo que se tem a si próprio não acabava.
        let Some(node) = node.filter(|node| seen.insert(*node)) else {
            found.push(None);
            continue;
        };
        let value = pdf.follow(&Object::Ref(node), out)?;
        let Some(value) = value.dict() else {
            found.push(None);
            continue;
        };
        let holder = match value.get("Resources") {
            Object::Null => above,
            _ => node,
        };
        match pdf.get(value, "Kids", out)? {
            Object::Array(kids) => {
                out.work(kids.len())?;
                if waiting.len() + kids.len() > 10 * MAX_PAGES {
                    return Err(Stop::Full);
                }
                waiting.extend(kids.iter().rev().map(|kid| (number(kid), holder)));
            }
            _ => found.push(Some((node, holder))),
        }
    }
    Ok(found)
}

/// Desenha a página. Dá os campos em que o desenho já mostra o que se escreveu neles, pelo lugar na lista.
fn draw(
    writer: &mut Writer<'_, '_>,
    page: u32,
    resources: &Dict,
    out: &mut Out<'_>,
) -> Result<BTreeSet<usize>, Stop> {
    let mut drawn = BTreeSet::new();
    let Object::Dict(dict) = writer.pdf.follow(&Object::Ref(page), out)? else {
        return Ok(drawn);
    };
    writer.page(dict.get("Contents"), resources, out)?;
    let mut parents = Vec::new();
    // O que se escreveu num campo, e o que diz um carimbo, está no desenho deles (12.5.5).
    for (at, note) in annotations(writer.pdf, &dict, out)?.iter().enumerate() {
        let Object::Dict(note) = writer.pdf.follow(note, out)? else {
            continue;
        };
        let field = note.get("Subtype").name() == Some(b"Widget");
        if !field && note.get("Contents") != &Object::Null {
            continue;
        }
        let looks = writer.pdf.get(&note, "AP", out)?;
        let Some(look) = looks.dict().map(|looks| looks.get("N")) else {
            continue;
        };
        // Um botão tem um desenho para cada estado, e nenhum é texto.
        let states = writer.pdf.follow(look, out)?;
        if states
            .dict()
            .is_some_and(|own| own.get("Subtype") == &Object::Null)
        {
            continue;
        }
        let shown = writer.capture(look, out)?;
        if field && let Some((_, value)) = written(writer.pdf, &note, &mut parents, out)? {
            let squeeze = |text: &str| text.split_whitespace().collect::<String>();
            out.work(value.len() + shown.len())?;
            if squeeze(&shown).contains(&squeeze(&value)) {
                drawn.insert(at);
            }
        }
    }
    Ok(drawn)
}

/// Só os sítios delas: todas ao mesmo tempo podiam não caber na memória.
fn annotations(pdf: &mut Pdf<'_>, page: &Dict, out: &mut Out<'_>) -> Result<Vec<Object>, Stop> {
    let all = pdf.get(page, "Annots", out)?;
    let all = all.array();
    out.cut |= all.len() > MAX_PAGES;
    Ok(all.iter().take(MAX_PAGES).cloned().collect())
}

/// O nome de um campo e o que se escreveu nele, que podem estar num campo acima (12.7.3). `parents` são os últimos
/// que se viram: muitos campos têm o mesmo.
fn written(
    pdf: &mut Pdf<'_>,
    field: &Dict,
    parents: &mut Vec<(u32, Dict)>,
    out: &mut Out<'_>,
) -> Result<Option<(Option<String>, String)>, Stop> {
    let (mut name, mut value) = (Object::Null, Object::Null);
    let mut own = field.clone();
    for level in 0..MAX_FIELDS {
        if name == Object::Null {
            name = pdf.get(&own, "T", out)?;
        }
        if value == Object::Null {
            value = own.get("V").clone();
        }
        let above = own.get("Parent").clone();
        let (Object::Ref(above), false) = (above, name != Object::Null && value != Object::Null)
        else {
            break;
        };
        own = match parents.get(level) {
            Some((number, dict)) if *number == above => dict.clone(),
            _ => {
                let dict = pdf.follow(&Object::Ref(above), out)?;
                let dict = dict.dict().cloned().unwrap_or_default();
                parents.truncate(level);
                parents.push((above, dict.clone()));
                dict
            }
        };
    }
    // Um texto comprido pode estar num fluxo.
    let text = match pdf.content(&value, out) {
        Ok(Some((_, data))) => words(&data),
        Ok(None) => match pdf.follow(&value, out)? {
            Object::Text(text) => words(&text),
            // Numa lista podem escolher-se vários.
            Object::Array(all) => {
                let chosen = all.iter().filter_map(|one| match one {
                    Object::Text(text) => Some(words(text)),
                    _ => None,
                });
                chosen.collect::<Vec<_>>().join("\n")
            }
            // Um botão: só o que está escolhido, e não os outros do mesmo grupo.
            Object::Name(state)
                if *state != *b"Off" && field.get("AS").name().is_none_or(|own| *own == *state) =>
            {
                String::from_utf8_lossy(&state).into_owned()
            }
            _ => return Ok(None),
        },
        Err(Stop::Broken) => {
            out.damaged = true;
            return Ok(None);
        }
        Err(stop) => return Err(stop),
    };
    let name = match name {
        Object::Text(name) => Some(words(&name)).filter(|name| !name.is_empty()),
        _ => None,
    };
    Ok(Some((name, text)))
}

/// O que está na página e não no desenho dela: as notas que alguém pôs, com o nome que está nelas (12.5.6), os campos
/// preenchidos que não estão em `drawn`, e para onde vão as ligações (12.6.4.7).
fn notes(
    pdf: &mut Pdf<'_>,
    page: u32,
    number: u32,
    drawn: &BTreeSet<usize>,
    out: &mut Out<'_>,
) -> Result<(), Stop> {
    let Object::Dict(page) = pdf.follow(&Object::Ref(page), out)? else {
        return Ok(());
    };
    let (mut parents, mut last) = (Vec::new(), None);
    for (at, note) in annotations(pdf, &page, out)?.iter().enumerate() {
        let Object::Dict(note) = pdf.follow(note, out)? else {
            continue;
        };
        if let Object::Dict(action) = pdf.get(&note, "A", out)?
            && let Object::Text(address) = pdf.get(&action, "URI", out)?
            // Uma ligação em duas linhas são duas, para o mesmo sítio.
            && last.as_ref() != Some(&address)
        {
            piece("LINK", Some(number), None, &words(&address), out)?;
            last = Some(address);
        }
        let (kind, name, text) = match note.get("Subtype").name() {
            Some(b"Widget") if drawn.contains(&at) => continue,
            Some(b"Widget") => match written(pdf, &note, &mut parents, out)? {
                Some((name, text)) => ("FIELD", name, text),
                None => continue,
            },
            // O que ela é.
            Some(b"Link") => continue,
            _ => {
                let Object::Text(text) = pdf.get(&note, "Contents", out)? else {
                    continue;
                };
                let name = match pdf.get(&note, "T", out)? {
                    Object::Text(name) => Some(words(&name)).filter(|name| !name.is_empty()),
                    _ => None,
                };
                ("COMMENT", name, words(&text))
            }
        };
        piece(kind, Some(number), name, &text, out)?;
    }
    Ok(())
}

fn piece(
    kind: &'static str,
    part: Option<u32>,
    name: Option<String>,
    text: &str,
    out: &mut Out<'_>,
) -> Result<(), Stop> {
    let name = name.map(|name| out.name(name));
    out.text(&Place { kind, part, name }, text.as_bytes())
}

/// Os marcadores (12.3.3), que o programa mostra ao lado das páginas: os títulos, um por linha.
fn outline(pdf: &mut Pdf<'_>, out: &mut Out<'_>) -> Result<(), Stop> {
    let root = pdf.ending("Root");
    let Object::Dict(root) = pdf.follow(&root, out)? else {
        return Ok(());
    };
    let Object::Dict(top) = pdf.get(&root, "Outlines", out)? else {
        return Ok(());
    };
    let (mut waiting, mut seen) = (vec![top.get("First").clone()], BTreeSet::new());
    let mut titles = String::new();
    while let Some(next) = waiting.pop() {
        let Object::Ref(number) = next else { continue };
        if !seen.insert(number) {
            out.damaged = true;
            continue;
        }
        let Object::Dict(own) = pdf.follow(&next, out)? else {
            out.damaged = true;
            continue;
        };
        if let Object::Text(title) = pdf.get(&own, "Title", out)? {
            titles.push_str(words(&title).trim());
            titles.push('\n');
        }
        if titles.len() > TITLES {
            piece("OUTLINE", None, None, &std::mem::take(&mut titles), out)?;
        }
        waiting.extend([own.get("Next").clone(), own.get("First").clone()]);
    }
    piece("OUTLINE", None, None, titles.trim_end(), out)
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
