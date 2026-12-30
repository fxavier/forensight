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
use object::{Dict, MAX_TEXT, Object};
use page::{Fonts, Writer};

/// As páginas que se leem. O nome delas é um número.
const MAX_PAGES: usize = 20_000;
/// O princípio e o fim em que se procura o que diz que é um PDF, como na identificação.
const NEAR: usize = 1024;

/// O que uma assinatura digital diz por escrito: quem assinou, porquê, onde e quando. Não se verifica.
const SIGNATURE: [&str; 5] = ["Name", "Reason", "Location", "ContactInfo", "M"];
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
                let value = words(&value, out)?;
                out.metadata(name, value.as_bytes())?;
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
    let mut said = BTreeSet::new();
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
        notes(&mut pdf, page, number, &drawn, &mut said, out)?;
    }
    fields(&mut pdf, &mut said, out)?;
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
        let known = if field {
            written(writer.pdf, None, &note, &mut parents, out)?.map(|own| own.text)
        } else {
            match writer.pdf.get(&note, "Contents", out)? {
                Object::Text(text) => Some(words(&text, out)?),
                _ => None,
            }
        };
        // Uma nota diz-se à parte, com o nome de quem a pôs.
        if writer.capture(look, known.as_deref().unwrap_or_default(), !field, out)? && field {
            drawn.insert(at);
        }
    }
    Ok(drawn)
}

/// Só os sítios delas: todas ao mesmo tempo podiam não caber na memória.
fn annotations(pdf: &mut Pdf<'_>, page: &Dict, out: &mut Out<'_>) -> Result<Vec<Object>, Stop> {
    let all = pdf.get(page, "Annots", out)?;
    let all = all.array();
    out.work(all.len())?;
    out.cut |= all.len() > MAX_PAGES;
    Ok(all.iter().take(MAX_PAGES).cloned().collect())
}

/// O que se escreveu num campo.
struct Written {
    name: Option<String>,
    text: String,
    /// O objeto que o tem, se se sabe.
    holder: Option<u32>,
    /// Os campos acima que dizem o mesmo.
    above: Vec<u32>,
}

/// O nome de um campo e o que se escreveu nele, que podem estar num campo acima (12.7.3). `number` é o do próprio, e
/// `parents` são os últimos que se viram: muitos campos têm o mesmo.
fn written(
    pdf: &mut Pdf<'_>,
    number: Option<u32>,
    field: &Dict,
    parents: &mut Vec<(u32, Dict)>,
    out: &mut Out<'_>,
) -> Result<Option<Written>, Stop> {
    let (mut name, mut value) = (Object::Null, Object::Null);
    let (mut own, mut here, mut holder) = (field.clone(), number, None);
    let mut agreed = Vec::new();
    for level in 0..=MAX_FIELDS {
        if level == MAX_FIELDS {
            // Mais acima pode estar o que falta.
            out.damaged |= name == Object::Null || value == Object::Null;
            break;
        }
        if name == Object::Null {
            name = pdf.get(&own, "T", out)?;
        }
        if value == Object::Null {
            (value, holder) = (own.get("V").clone(), here);
        } else if let Some(here) = here
            && same(pdf, &value, own.get("V"), out)?
        {
            agreed.push(here);
        }
        let Object::Ref(above) = own.get("Parent").clone() else {
            break;
        };
        here = Some(above);
        own = match parents.get(level) {
            Some((number, dict)) if *number == above => dict.clone(),
            _ => {
                let dict = pdf.follow(&Object::Ref(above), out)?;
                out.damaged |= dict.dict().is_none();
                let dict = dict.dict().cloned().unwrap_or_default();
                parents.truncate(level);
                parents.push((above, dict.clone()));
                dict
            }
        };
    }
    // Um texto comprido pode estar num fluxo.
    let text = match pdf.content(&value, out) {
        Ok(Some((_, data))) => words(&data, out)?,
        Ok(None) => match pdf.follow(&value, out)? {
            Object::Null => return Ok(None),
            Object::Text(text) => words(&text, out)?,
            // Numa lista podem escolher-se vários.
            Object::Array(all) => texts(pdf, all.iter(), out)?,
            // De uma assinatura (12.8.1), o que lá está escrito por quem assinou.
            Object::Dict(own) => {
                let said = SIGNATURE.iter().map(|key| own.get(key));
                texts(pdf, said.filter(|one| **one != Object::Null), out)?
            }
            Object::Name(state) => {
                out.work(state.len())?;
                // Um botão: só o que está escolhido, e não os outros do mesmo grupo.
                let other = field.get("AS").name().is_some_and(|own| *own != *state);
                if *state == *b"Off" || other && field.get("V") == &Object::Null {
                    return Ok(None);
                }
                String::from_utf8_lossy(&state).into_owned()
            }
            _ => {
                out.damaged = true;
                return Ok(None);
            }
        },
        Err(Stop::Broken) => {
            out.damaged = true;
            return Ok(None);
        }
        Err(stop) => return Err(stop),
    };
    let name = match name {
        Object::Text(name) => Some(words(&name, out)?).filter(|name| !name.is_empty()),
        _ => None,
    };
    Ok(Some(Written {
        name,
        text,
        holder,
        above: agreed,
    }))
}

/// Dois valores que são o mesmo, ou dois textos iguais. `false` se falta o segundo.
fn same(pdf: &mut Pdf<'_>, one: &Object, other: &Object, out: &mut Out<'_>) -> Result<bool, Stop> {
    match (one, other) {
        (_, Object::Null) => Ok(false),
        (Object::Ref(one), Object::Ref(other)) if one == other => Ok(true),
        _ => match (unstreamed(pdf, one, out)?, unstreamed(pdf, other, out)?) {
            (Some(one), Some(other)) => alike(&one, &other, out),
            _ => Ok(false),
        },
    }
}

/// O valor, ou nada se é um fluxo: o dicionário dele não chega para saber o que diz.
fn unstreamed(
    pdf: &mut Pdf<'_>,
    value: &Object,
    out: &mut Out<'_>,
) -> Result<Option<Object>, Stop> {
    let Object::Ref(number) = value else {
        return Ok(Some(value.clone()));
    };
    let (value, stream) = pdf.object(*number, out)?;
    if stream.is_some() {
        return Ok(None);
    }
    pdf.follow(&value, out).map(Some)
}

/// Compara, e conta o que compara: os mesmos valores podem comparar-se por muitos campos.
fn alike(one: &Object, other: &Object, out: &mut Out<'_>) -> Result<bool, Stop> {
    out.work(VALUE)?;
    match (one, other) {
        (Object::Text(one), Object::Text(other)) | (Object::Name(one), Object::Name(other)) => {
            out.work(one.len().min(other.len()))?;
            Ok(one == other)
        }
        (Object::Array(one), Object::Array(other)) if one.len() == other.len() => {
            for (one, other) in one.iter().zip(&**other) {
                if !alike(one, other, out)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Object::Dict(one), Object::Dict(other)) if one.0.len() == other.0.len() => {
            for ((key, one), (name, other)) in one.0.iter().zip(&*other.0) {
                out.work(key.len())?;
                if key != name || !alike(one, other, out)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Object::Array(_) | Object::Dict(_), _) => Ok(false),
        _ => Ok(one == other),
    }
}

/// Vários textos, um por linha.
fn texts<'o>(
    pdf: &mut Pdf<'_>,
    all: impl Iterator<Item = &'o Object>,
    out: &mut Out<'_>,
) -> Result<String, Stop> {
    let mut to = String::new();
    for one in all {
        // Também um vazio: pode haver milhares na mesma lista, e muitos campos com ela.
        out.work(VALUE)?;
        if let Object::Text(text) = pdf.follow(one, out)? {
            if to.len() > MAX_TEXT {
                out.cut = true;
                break;
            }
            to.push_str(&words(&text, out)?);
            to.push('\n');
        } else {
            out.damaged = true;
        }
    }
    to.truncate(to.trim_end().len());
    Ok(to)
}

/// Os campos preenchidos que não estão em página nenhuma (12.7.2). `said` são os que já se disseram.
fn fields(pdf: &mut Pdf<'_>, said: &mut BTreeSet<u32>, out: &mut Out<'_>) -> Result<(), Stop> {
    let root = pdf.ending("Root");
    let Object::Dict(root) = pdf.follow(&root, out)? else {
        return Ok(());
    };
    let Object::Dict(form) = pdf.get(&root, "AcroForm", out)? else {
        return Ok(());
    };
    let (mut waiting, mut seen, mut parents) = (Vec::new(), BTreeSet::new(), Vec::new());
    let mut own = pdf.get(&form, "Fields", out)?;
    loop {
        let below = own.array();
        out.work(below.len())?;
        if waiting.len() + below.len() > 10 * MAX_PAGES {
            return Err(Stop::Full);
        }
        waiting.extend(below.iter().rev().cloned());
        let Some(next) = waiting.pop() else {
            return Ok(());
        };
        let number = match next {
            Object::Ref(number) => Some(number),
            _ => None,
        };
        own = Object::Null;
        // Um que se tem a si próprio não acabava.
        if number.is_some_and(|number| !seen.insert(number)) {
            out.damaged = true;
            continue;
        }
        let Object::Dict(field) = pdf.follow(&next, out)? else {
            out.damaged = true;
            continue;
        };
        if field.get("V") != &Object::Null
            && number.is_none_or(|number| !said.contains(&number))
            && let Some(found) = written(pdf, number, &field, &mut parents, out)?
        {
            piece("FIELD", None, found.name, &found.text, out)?;
        }
        own = pdf.get(&field, "Kids", out)?;
    }
}

/// O que está na página e não no desenho dela: as notas que alguém pôs, com o nome que está nelas (12.5.6), os campos
/// preenchidos que não estão em `drawn`, e para onde vão as ligações (12.6.4.7).
fn notes(
    pdf: &mut Pdf<'_>,
    page: u32,
    number: u32,
    drawn: &BTreeSet<usize>,
    said: &mut BTreeSet<u32>,
    out: &mut Out<'_>,
) -> Result<(), Stop> {
    let Object::Dict(page) = pdf.follow(&Object::Ref(page), out)? else {
        return Ok(());
    };
    let (mut parents, mut last) = (Vec::new(), Object::Null);
    for (at, place) in annotations(pdf, &page, out)?.iter().enumerate() {
        let own = match place {
            Object::Ref(number) => Some(*number),
            _ => None,
        };
        let Object::Dict(note) = pdf.follow(place, out)? else {
            continue;
        };
        let link = note.get("Subtype").name() == Some(b"Link");
        let mut address = Object::Null;
        if let Object::Dict(action) = pdf.get(&note, "A", out)? {
            address = pdf.get(&action, "URI", out)?;
        }
        // Uma ligação em duas linhas são duas, para o mesmo sítio.
        if let Object::Text(text) = &address
            && !alike(&last, &address, out)?
        {
            let text = words(text, out)?;
            piece("LINK", Some(number), None, &text, out)?;
            last = address.clone();
        }
        let (kind, name, text) = match note.get("Subtype").name() {
            Some(b"Widget") => {
                let Some(found) = written(pdf, own, &note, &mut parents, out)? else {
                    continue;
                };
                said.extend(found.holder.into_iter().chain(found.above));
                if drawn.contains(&at) {
                    continue;
                }
                ("FIELD", found.name, found.text)
            }
            _ => {
                let contents = pdf.get(&note, "Contents", out)?;
                let Object::Text(text) = &contents else {
                    continue;
                };
                // Muitos programas repetem aqui o endereço.
                if link && alike(&contents, &address, out)? {
                    continue;
                }
                let name = match pdf.get(&note, "T", out)? {
                    Object::Text(name) => Some(words(&name, out)?).filter(|name| !name.is_empty()),
                    _ => None,
                };
                // O que uma ligação diz de si escreve-o quem fez o documento: não é um comentário.
                let kind = if link { "LINK_TEXT" } else { "COMMENT" };
                (kind, name, words(text, out)?)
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
            titles.push_str(words(&title, out)?.trim());
            titles.push('\n');
        }
        if titles.len() > TITLES {
            piece("OUTLINE", None, None, &std::mem::take(&mut titles), out)?;
        }
        waiting.extend([own.get("Next").clone(), own.get("First").clone()]);
    }
    piece("OUTLINE", None, None, titles.trim_end(), out)
}

/// Um texto fora das páginas (7.9.2.2): UTF-16 ou UTF-8 com a marca, ou o PDFDocEncoding. Pode vir de um fluxo de
/// vários MiB, e cresce ao passar a UTF-8: do que é enorme lê-se o princípio.
fn words(text: &[u8], out: &mut Out<'_>) -> Result<String, Stop> {
    out.cut |= text.len() > MAX_TEXT;
    let text = text.get(..MAX_TEXT).unwrap_or(text);
    // O mesmo texto pode ser o de milhares de campos.
    out.work(text.len())?;
    let mut to = String::with_capacity(text.len());
    let mut back = false;
    // Uma só cópia: um fim de linha tanto é `\r\n` como só um dos dois.
    let mut write = |letter: char| {
        if letter != '\n' || !back {
            to.push(if letter == '\r' { '\n' } else { letter });
        }
        back = letter == '\r';
    };
    match text {
        [0xfe, 0xff, rest @ ..] => {
            let units = rest.as_chunks::<2>().0.iter();
            let letters = char::decode_utf16(units.map(|two| u16::from_be_bytes(*two)));
            letters.for_each(|letter| write(letter.unwrap_or(char::REPLACEMENT_CHARACTER)));
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => {
            for part in rest.utf8_chunks() {
                part.valid().chars().for_each(&mut write);
                if !part.invalid().is_empty() {
                    write(char::REPLACEMENT_CHARACTER);
                }
            }
        }
        text => text.iter().for_each(|byte| write(simple(*byte))),
    }
    Ok(to)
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
