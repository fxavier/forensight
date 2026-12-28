//! ZIP, e o que se faz com ele: documentos, livros e aplicações. As secções são as do APPNOTE da PKWARE.

use crate::{
    Found, Proof,
    file::{File, Miss, array, find, has, le16, le32},
};

const LOCAL: &[u8] = b"PK\x03\x04";
const ENTRY: &[u8] = b"PK\x01\x02";
const END: &[u8] = b"PK\x05\x06";
/// Está cifrado (4.4.4, bit 0), e o diretório também (bit 13).
const ENCRYPTED: u16 = 1;
const MASKED: u16 = 1 << 13;

pub(crate) fn read(file: &File) -> Result<Option<Found>, Miss> {
    let head = file.head();
    // 4.3.7 e 4.3.16. Um ZIP sem nada é só o fim.
    let local = head.starts_with(LOCAL) && file.size() >= 30 && le16(head, 26) != Some(0);
    if !local && !(head.starts_with(END) && file.size() >= 22) {
        return Ok(None);
    }
    let odf = local && says_odf(head);
    let mut found = Found::of(if odf { "ODF" } else { "ZIP" });
    let mut names = Names::default();
    let walked = directory(file, &mut names);
    if names.encrypted {
        found.proof = Some(Proof::ZipEntry);
    }
    // Um dos dois mente, e não se sabe qual.
    found.partial = names.disagree && !names.encrypted;
    match walked {
        Ok(moved) => {
            names.decide(&mut found);
            if found.format == "ODF" && found.proof.is_none() {
                found.prove(manifest(file, &names, moved))?;
            }
        }
        Err(Miss::Unseen) => {
            found.partial = true;
            // Sem o diretório, ainda se vê se o primeiro ficheiro está cifrado.
            let flags = le16(head, 6).filter(|flags| local && flags & ENCRYPTED != 0);
            if let (None, Some(flags)) = (found.proof, flags) {
                found.proof = Some(if flags & MASKED == 0 {
                    Proof::ZipEntry
                } else {
                    Proof::ZipDirectory
                });
            }
        }
        Err(miss) => return Err(miss),
    }
    Ok(Some(found))
}

/// OpenDocument 1.4, parte 2, 3.3: o primeiro ficheiro é o `mimetype`, sem compressão nem campos extra.
fn says_odf(head: &[u8]) -> bool {
    let first = has(head, 8, &[0, 0]) && has(head, 26, &[8, 0, 0, 0]);
    first && has(head, 30, b"mimetypeapplication/vnd.oasis.opendocument.")
}

/// O que o diretório tem, dos nomes que dizem o que o ficheiro é.
#[derive(Default)]
struct Names {
    encrypted: bool,
    /// O diretório e o princípio de um ficheiro não dizem o mesmo da cifra.
    disagree: bool,
    types: bool,
    relations: bool,
    word: bool,
    sheet: bool,
    slides: bool,
    mimetype: bool,
    /// Se está sem compressão.
    content: Option<bool>,
    android: bool,
    /// Uma biblioteca de Android, que não é uma aplicação.
    library: bool,
    manifest: Option<Stored>,
}

/// Onde está um ficheiro, e quanto ocupa. `None` se estiver comprimido.
type Stored = Option<(u32, u32)>;

impl Names {
    fn add(&mut self, name: &[u8], stored: Stored) {
        // No Android os nomes são exatos; no OOXML (ECMA-376, parte 2) as maiúsculas não contam.
        match name {
            b"AndroidManifest.xml" => self.android = true,
            b"classes.jar" => self.library = true,
            b"mimetype" => self.mimetype = true,
            b"content.xml" => self.content = Some(stored.is_some()),
            b"META-INF/manifest.xml" => self.manifest = Some(stored),
            _ => {
                let is = |known: &[u8]| name.eq_ignore_ascii_case(known);
                self.types |= is(b"[Content_Types].xml");
                self.relations |= is(b"_rels/.rels");
                self.word |= is(b"word/document.xml");
                self.sheet |= is(b"xl/workbook.xml");
                self.slides |= is(b"ppt/presentation.xml");
            }
        }
    }

    fn decide(&self, found: &mut Found) {
        if found.format == "ODF" {
            return;
        }
        let office = match (self.word, self.sheet, self.slides) {
            (true, false, false) => Some("DOCX"),
            (false, true, false) => Some("XLSX"),
            (false, false, true) => Some("PPTX"),
            _ => None,
        };
        if self.android && !self.library {
            found.format = "APK";
        } else if self.types {
            match office.filter(|_| self.relations) {
                Some(office) => found.format = office,
                // É um pacote do mesmo género, mas não se sabe de quê.
                None => found.partial = true,
            }
        } else if self.mimetype && self.content.is_some() && self.manifest.is_some() {
            found.format = "ODF";
        }
    }
}

/// Lê o diretório central (4.3.12 a 4.3.16). Diz quanto é que os sítios que ele dá estão desviados, por haver
/// alguma coisa antes do ZIP. Se não estiver todo no que se lê, não se adivinha onde começa.
fn directory(file: &File, names: &mut Names) -> Result<u64, Miss> {
    let (start, data) = file.end()?;
    let last = data.len().checked_sub(22).ok_or(Miss::Unseen)?;
    // O comentário vai até ao fim do ficheiro, e tem menos de 64 KiB.
    let at = (last.saturating_sub(0xffff)..=last)
        .rev()
        .find(|at| has(data, *at, END) && le16(data, at + 20).map(usize::from) == Some(last - at))
        .ok_or(Miss::Unseen)?;
    let field = |place| le32(data, at + place).ok_or(Miss::Unseen);
    let (mut size, mut offset) = (u64::from(field(12)?), u64::from(field(16)?));
    let mut end = start + at as u64;
    let locator = at
        .checked_sub(20)
        .filter(|at| has(data, *at, b"PK\x06\x07"));
    if let Some(locator) = locator {
        // Zip64 (4.3.14 e 4.3.15).
        end = array(data, locator + 8)
            .map(u64::from_le_bytes)
            .ok_or(Miss::Unseen)?;
        let record: [u8; 56] = file.array(end)?;
        let number = |at| array(&record, at).map(u64::from_le_bytes);
        if !record.starts_with(b"PK\x06\x06") {
            return Err(Miss::Unseen);
        }
        (size, offset) = number(40).zip(number(48)).ok_or(Miss::Unseen)?;
    }
    let begin = end.checked_sub(size).ok_or(Miss::Unseen)?;
    let moved = begin.checked_sub(offset).ok_or(Miss::Unseen)?;
    let mut rest = file.get(begin, size)?;
    // Um diretório cifrado (7.3) não começa por uma entrada, e fica por ver.
    while !rest.is_empty() {
        let lengths = [28, 30, 32].map(|at| le16(rest, at).map(usize::from));
        let [Some(name), Some(extra), Some(comment)] = lengths else {
            return Err(Miss::Unseen);
        };
        if !rest.starts_with(ENTRY) {
            return Err(Miss::Unseen);
        }
        // O método 99 sem este bit não é uma cifra (4.4.5).
        let encrypted = le16(rest, 8).is_some_and(|flags| flags & ENCRYPTED != 0);
        // Há aplicações de Android com o bit posto só aqui, para enganar quem as abre: o Android não o vê. Se
        // o princípio do ficheiro estiver à vista, tem de dizer o mesmo.
        let local = le32(rest, 42).and_then(|at| file.array::<8>(moved + u64::from(at)).ok());
        let same = local.is_none_or(|local| {
            let flags = le16(&local, 6).unwrap_or(0);
            local.starts_with(LOCAL) && (flags & ENCRYPTED != 0) == encrypted
        });
        names.encrypted |= encrypted && same;
        names.disagree |= !same;
        let stored = (le16(rest, 10) == Some(0))
            .then(|| le32(rest, 42).zip(le32(rest, 20)))
            .flatten();
        let name = rest.get(46..46 + name).ok_or(Miss::Unseen)?;
        names.add(name, stored);
        rest = rest
            .get(46 + name.len() + extra + comment..)
            .ok_or(Miss::Unseen)?;
    }
    Ok(moved)
}

/// OpenDocument 1.4, parte 2, 3.4.1 e 4.4: a cifra de cada ficheiro vem no manifesto, que nunca se cifra. Está
/// quase sempre comprimido. Mas um ficheiro cifrado fica sempre como «STORED»: se o `content.xml` estiver
/// comprimido, não está cifrado. De outro modo não se sabe.
fn manifest(file: &File, names: &Names, moved: u64) -> Result<Option<Proof>, Miss> {
    let Some(Some((at, size))) = names.manifest else {
        let clear = names.manifest.is_some() && names.content == Some(false);
        return clear.then_some(None).ok_or(Miss::Unseen);
    };
    let at = moved + u64::from(at);
    let local: [u8; 30] = file.array(at)?;
    let lengths = le16(&local, 26).zip(le16(&local, 28));
    let (name, extra) = lengths
        .filter(|_| local.starts_with(LOCAL))
        .ok_or(Miss::Unseen)?;
    let content = file.get(at + 30 + u64::from(name) + u64::from(extra), size.into())?;
    Ok(says_encrypted(content).then_some(Proof::OdfManifest))
}

/// Se há mesmo um elemento `manifest:encryption-data`: num comentário ou num texto não conta.
fn says_encrypted(xml: &[u8]) -> bool {
    const NAME: &[u8] = b"<manifest:encryption-data";
    let mut at = 0;
    while let Some(tag) = find(xml, at, b"<") {
        let skip = [(&b"<!--"[..], &b"-->"[..]), (b"<![CDATA[", b"]]>")];
        if let Some((start, end)) = skip.iter().find(|(start, _)| has(xml, tag, start)) {
            let Some(end) = find(xml, tag + start.len(), end) else {
                return false;
            };
            at = end;
            continue;
        }
        let after = xml.get(tag + NAME.len());
        if has(xml, tag, NAME) && after.is_some_and(|byte| b" \t\r\n/>".contains(byte)) {
            return true;
        }
        at = tag + 1;
    }
    false
}
