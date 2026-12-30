//! O que está dentro de um ZIP: um documento do Office (ECMA-376), ou só uma lista de ficheiros.

use std::collections::{BTreeMap, BTreeSet};

use parser_api::ReadAt;

use crate::{
    out::{Out, Place, Stop, TRAILING},
    xml::{Token, Xml},
    zip::{self, Directory, Entry, Spans},
};

/// Um pedaço de texto acaba no primeiro parágrafo, ou na primeira linha de uma folha, depois disto.
const PIECE: usize = 16 << 10;
/// O nome de uma parte de um documento. Outro maior não é de nenhuma que se procure.
const MAX_NAME: usize = 512;
/// As relações, as folhas e os diapositivos de que se toma nota, e os bytes do que se guarda deles.
const MAX_LIST: usize = 20_000;
const MAX_LIST_BYTES: usize = 4 << 20;
/// O texto que as células partilham. O dobro do que pode sair.
const MAX_SHARED: usize = 8 << 20;
const MAX_STRINGS: usize = 1 << 20;
/// O texto de uma célula. O Excel não aceita mais de 32 767 letras.
const MAX_CELL: usize = 1 << 20;
/// Maneiras de escrever o mesmo, umas dentro das outras.
const MAX_WAYS: usize = 64;

/// O nome que os programas costumam dar à parte principal.
const USUAL: [(&str, &str); 3] = [
    ("DOCX", "word/document.xml"),
    ("XLSX", "xl/workbook.xml"),
    ("PPTX", "ppt/presentation.xml"),
];

type Parts = BTreeMap<String, Entry>;

/// O que não se percebe de uma parte fica dito, e não impede as outras.
fn tolerate(out: &mut Out<'_>, result: Result<(), Stop>) -> Result<(), Stop> {
    if result == Err(Stop::Broken) {
        out.damaged = true;
        return Ok(());
    }
    result
}

/// Para o que se pode saber de outra maneira. Num documento cifrado, os nomes das partes ainda se veem.
fn or_nothing<T: Default>(result: Result<T, Stop>) -> Result<T, Stop> {
    match result {
        Err(Stop::Unreadable) => result,
        result => Ok(result.unwrap_or_default()),
    }
}

pub(crate) fn read(
    file: &dyn ReadAt,
    out: &mut Out<'_>,
) -> (Option<&'static str>, Result<(), Stop>) {
    let zip = Some("ZIP");
    let directory = match Directory::find(file, out) {
        Ok(directory) => directory,
        Err(stop) => return (zip, Err(stop)),
    };
    let (mut parts, mut spans) = (Parts::new(), Spans::default());
    let (mut seen, mut bytes) = (0, 0);
    let indexed = directory.each(file, out, |out, entry| {
        seen += 1;
        if seen > MAX_LIST {
            return Err(Stop::Full);
        }
        spans.add(entry);
        // Percebê-lo custa mais do que lê-lo, e um tão grande não é o de nenhuma parte.
        if entry.raw_name.len() > MAX_NAME {
            return Ok(());
        }
        let (name, _) = entry.name();
        bytes += name.len();
        // No OOXML (ECMA-376, parte 2) as maiúsculas não contam.
        let known = name.len() <= MAX_NAME && bytes <= MAX_LIST_BYTES;
        if known
            && parts
                .insert(name.to_ascii_lowercase(), entry.clone())
                .is_some()
        {
            // Dois com o mesmo nome: cada programa escolhe o seu.
            out.damaged = true;
        }
        Ok(())
    });
    out.overlaps = spans.overlap();
    let stopped = match indexed {
        Err(Stop::Unreadable) => return (zip, indexed),
        // Um diretório cifrado (7.3) não começa por uma entrada.
        Err(Stop::Broken) if seen == 0 && zip::starts_encrypted(file) => {
            return (zip, Err(Stop::Encrypted));
        }
        other => other,
    };
    let document = Document { file, parts };
    let mut unread = false;
    let found = document.find(&mut unread, out);
    // Quem acrescenta alguma coisa ao fim de um ZIP não o estraga, e pode querer escondê-la.
    if directory.after > 0
        && let Err(stop) = out.metadata(TRAILING, directory.after.to_string().as_bytes())
    {
        return (zip, Err(stop));
    }
    match found {
        Ok(Some((format, main, relations))) => {
            let result = document.read(format, &main, &relations, out);
            (Some(format), result.and(stopped))
        }
        Ok(None) => {
            // Num arquivo qualquer, dois nomes iguais veem-se na lista. Já um que diz ter um documento, e em que ele
            // não se lê, não é um qualquer.
            out.damaged = unread;
            let listed = directory.each(file, out, |out, entry| out.entry(entry));
            (zip, listed.and(stopped))
        }
        Err(stop) => (zip, Err(stop)),
    }
}

struct Document<'f> {
    file: &'f dyn ReadAt,
    parts: Parts,
}

struct Relation {
    id: String,
    /// O fim do tipo, que é igual nas duas versões da norma.
    kind: String,
    target: String,
}

/// O formato, a parte principal e as relações do pacote.
type Found = (&'static str, String, Vec<Relation>);

/// O texto de uma parte com parágrafos.
#[derive(Clone, Copy, PartialEq)]
enum Flow {
    /// O corpo de um DOCX, com quebras de página.
    Pages,
    Plain,
    /// Comentários antigos de um PPTX, em que o texto é um elemento só.
    Slides,
}

impl<'f> Document<'f> {
    /// O que o pacote é, ou `None` se não é um documento que se conheça.
    ///
    /// A parte principal é a que as relações dizem (ECMA-376, parte 1, 11.3.10, 12.3.23 e 13.3.6), e o primeiro
    /// elemento dela diz o que é. Se não se consegue ler, que é o que `unread` diz, vale o nome que os programas
    /// costumam dar-lhe.
    fn find(&self, unread: &mut bool, out: &mut Out<'_>) -> Result<Option<Found>, Stop> {
        if !["[content_types].xml", "_rels/.rels"]
            .iter()
            .all(|name| self.parts.contains_key(*name))
        {
            return Ok(None);
        }
        let relations = or_nothing(self.relations("", out))?;
        let main = relations.iter().find(|one| one.kind == "officeDocument");
        let main = main.map(|one| one.target.clone());
        if let Some(main) = &main {
            let root = self.root(main, out);
            *unread = root == Err(Stop::Broken);
            if let Some(format) = or_nothing(root)? {
                return Ok(Some((format, main.clone(), relations)));
            }
        }
        let known = |(_, name): &(&str, &str)| self.parts.contains_key(*name);
        let mut usual = USUAL.into_iter().filter(known);
        let (Some((format, name)), None) = (usual.next(), usual.next()) else {
            return Ok(None);
        };
        Ok(Some((
            format,
            main.unwrap_or_else(|| name.to_owned()),
            relations,
        )))
    }

    fn root(&self, part: &str, out: &mut Out<'_>) -> Result<Option<&'static str>, Stop> {
        let mut xml = self.open(part, out)?;
        // Antes do primeiro elemento só há espaços. Se são muitos, não se gasta com eles o que é do texto.
        for _ in 0..16 {
            if let Some(Token::Open(tag)) = xml.next(out)? {
                return Ok(match tag.name {
                    b"document" => Some("DOCX"),
                    b"workbook" => Some("XLSX"),
                    b"presentation" => Some("PPTX"),
                    _ => None,
                });
            }
        }
        Err(Stop::Broken)
    }

    fn read(
        &self,
        format: &str,
        main: &str,
        relations: &[Relation],
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        // Lê-se um documento só. Se há outro no mesmo ficheiro, diz-se qual é.
        for (_, other) in USUAL {
            if other != main && self.parts.contains_key(other) {
                out.metadata("OTHER_DOCUMENT", other.as_bytes())?;
            }
        }
        // Primeiro os metadados: não se perdem por o texto ser demais.
        for (kinds, usual, known) in [
            (["core-properties"; 2], "docprops/core.xml", CORE),
            // O segundo é o da versão estrita da norma.
            (
                ["extended-properties", "extendedProperties"],
                "docprops/app.xml",
                APPLICATION,
            ),
        ] {
            let mut found = relations.iter().filter(|one| kinds.contains(&&*one.kind));
            let part = found.next().map_or(usual, |one| &one.target);
            if self.parts.contains_key(part) {
                let result = self.metadata(part, known, out);
                tolerate(out, result)?;
            }
        }
        match format {
            "DOCX" => self.word(main, out),
            "XLSX" => self.sheets(main, out),
            _ => self.slides(main, out),
        }
    }

    fn open(&self, part: &str, out: &mut Out<'_>) -> Result<Xml<'f>, Stop> {
        let entry = self.parts.get(part).ok_or(Stop::Broken)?;
        Xml::open(self.file, entry, out)
    }

    fn metadata(
        &self,
        part: &str,
        known: &[(&str, &'static str)],
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let mut xml = self.open(part, out)?;
        let mut current: Option<(&'static str, Vec<u8>)> = None;
        loop {
            let depth = xml.depth;
            match xml.next(out)? {
                Some(Token::Open(tag)) if depth == 1 => {
                    let found = known.iter().find(|(name, _)| name.as_bytes() == tag.name);
                    current = found.map(|(_, name)| (*name, Vec::new()));
                }
                Some(Token::Text(text)) => {
                    if let Some((_, value)) = &mut current
                        && value.len() < PIECE
                    {
                        value.extend_from_slice(&text);
                    }
                }
                Some(Token::Close(_)) => {
                    if let Some((name, value)) = current.take_if(|_| depth == 2) {
                        out.metadata(name, &value)?;
                    }
                }
                Some(Token::Open(_)) => {}
                None => return Ok(()),
            }
        }
    }

    /// As relações de uma parte (ECMA-376, parte 2, 6.5), ou as do documento, sem nome. Se não as há, a lista vem
    /// vazia; se estão estragadas, com as que se perceberam.
    fn relations(&self, part: &str, out: &mut Out<'_>) -> Result<Vec<Relation>, Stop> {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let slash = if folder.is_empty() { "" } else { "/" };
        let mut found = Vec::new();
        let name = format!("{folder}{slash}_rels/{name}.rels");
        if self.parts.contains_key(&name) {
            let result = self.relations_in(&name, folder, &mut found, out);
            tolerate(out, result)?;
        }
        Ok(found)
    }

    fn relations_in(
        &self,
        name: &str,
        folder: &str,
        found: &mut Vec<Relation>,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let mut xml = self.open(name, out)?;
        let mut bytes = 0;
        while let Some(token) = xml.next(out)? {
            let Token::Open(tag) = token else { continue };
            // Para fora do documento: um endereço, ou outro ficheiro.
            if tag.name != b"Relationship" || tag.text(b"TargetMode").as_deref() == Some("External")
            {
                continue;
            }
            let all = [&b"Id"[..], b"Type", b"Target"].map(|name| tag.text(name));
            let [Some(id), Some(kind), Some(target)] = all else {
                continue;
            };
            let kind = kind.rsplit('/').next().unwrap_or_default().to_owned();
            let target = resolve(folder, &target);
            if target.len() > MAX_NAME {
                // Nenhuma parte tem este nome, e procurá-la de cada vez que se aponta para ela custava muito.
                out.damaged = true;
                continue;
            }
            bytes += id.len() + kind.len() + target.len();
            if found.len() >= MAX_LIST || bytes > MAX_LIST_BYTES {
                return Err(Stop::Full);
            }
            found.push(Relation { id, kind, target });
        }
        Ok(())
    }

    fn word(&self, main: &str, out: &mut Out<'_>) -> Result<(), Stop> {
        let place = |kind| Place {
            kind,
            ..Place::default()
        };
        let result = self.flow(main, &place("PAGE"), Flow::Pages, out);
        tolerate(out, result)?;
        let mut seen = BTreeSet::new();
        for relation in self.relations(main, out)? {
            let kind = match &*relation.kind {
                "header" => "HEADER",
                "footer" => "FOOTER",
                "footnotes" | "endnotes" => "NOTE",
                "comments" => "COMMENT",
                _ => continue,
            };
            if seen.insert(relation.target.clone()) {
                let result = self.flow(&relation.target, &place(kind), Flow::Plain, out);
                tolerate(out, result)?;
            }
        }
        Ok(())
    }

    fn slides(&self, main: &str, out: &mut Out<'_>) -> Result<(), Stop> {
        let mut ids = Vec::new();
        let listed = self.list(main, [b"sldIdLst", b"sldId"], out, |tag| {
            ids.push(tag.relation()?);
            ids.last().map(String::len)
        });
        tolerate(out, listed)?;
        let relations = by_id(self.relations(main, out)?);
        out.parts = u32::try_from(ids.len()).ok();
        for (number, id) in (1..).zip(ids) {
            let Some(slide) = relations.get(&id) else {
                out.damaged = true;
                continue;
            };
            let place = |kind| Place {
                kind,
                part: Some(number),
                name: None,
            };
            let result = self.flow(slide, &place("SLIDE"), Flow::Plain, out);
            tolerate(out, result)?;
            for relation in self.relations(slide, out)? {
                let (kind, flow) = match &*relation.kind {
                    "notesSlide" => ("SLIDE_NOTES", Flow::Plain),
                    "comments" => ("COMMENT", Flow::Slides),
                    _ => continue,
                };
                let result = self.flow(&relation.target, &place(kind), flow, out);
                tolerate(out, result)?;
            }
        }
        Ok(())
    }

    /// Dá a `take` cada elemento da lista, que está logo dentro do primeiro: as secções de um PPTX têm outra, com os
    /// mesmos nomes, mais abaixo. Ela diz quantos bytes guardou dele, ou `None` se lhe falta alguma
    /// coisa.
    fn list(
        &self,
        part: &str,
        [list, name]: [&[u8]; 2],
        out: &mut Out<'_>,
        mut take: impl FnMut(&crate::xml::Tag<'_>) -> Option<usize>,
    ) -> Result<(), Stop> {
        let mut xml = self.open(part, out)?;
        let (mut count, mut bytes, mut inside) = (0, 0, false);
        loop {
            let depth = xml.depth;
            let Some(token) = xml.next(out)? else {
                return Ok(());
            };
            let Token::Open(tag) = token else { continue };
            if depth == 1 {
                inside = tag.name == list;
            } else if inside && tag.name == name {
                count += 1;
                bytes += take(&tag).ok_or(Stop::Broken)?;
                if count >= MAX_LIST || bytes > MAX_LIST_BYTES {
                    return Err(Stop::Full);
                }
            }
        }
    }

    /// Os parágrafos de uma parte de um DOCX ou de um PPTX. O que foi apagado com o registo de alterações sai à
    /// parte.
    fn flow(&self, part: &str, place: &Place, flow: Flow, out: &mut Out<'_>) -> Result<(), Stop> {
        let mut xml = self.open(part, out)?;
        let mut writer = Writer::new(place.clone(), flow == Flow::Pages);
        let result = paragraphs(&mut xml, flow, &mut writer, out);
        // Também o que se leu antes de se deixar de perceber.
        let written = writer.end(out);
        result.and(written)
    }

    fn sheets(&self, main: &str, out: &mut Out<'_>) -> Result<(), Stop> {
        let mut sheets = Vec::new();
        let listed = self.list(main, [b"sheets", b"sheet"], out, |tag| {
            let (name, id) = tag.text(b"name").zip(tag.relation())?;
            let bytes = name.len() + id.len();
            sheets.push((name, id));
            Some(bytes)
        });
        tolerate(out, listed)?;
        let relations = self.relations(main, out)?;
        let mut shared = Shared::default();
        let strings = relations.iter().find(|one| one.kind == "sharedStrings");
        if let Some(strings) = strings {
            let result = self.shared(&strings.target, &mut shared, out);
            tolerate(out, result)?;
        }
        let relations = by_id(relations);
        out.parts = u32::try_from(sheets.len()).ok();
        for (number, (name, id)) in (1..).zip(sheets) {
            let Some(sheet) = relations.get(&id) else {
                out.damaged = true;
                continue;
            };
            let name = out.name(name);
            let place = |kind| Place {
                kind,
                part: Some(number),
                name: Some(name.clone()),
            };
            let result = self.cells(sheet, &shared, place("SHEET"), out);
            tolerate(out, result)?;
            for relation in self.relations(sheet, out)? {
                if relation.kind == "comments" {
                    let result = self.flow(&relation.target, &place("COMMENT"), Flow::Plain, out);
                    tolerate(out, result)?;
                }
            }
        }
        Ok(())
    }

    fn shared(&self, part: &str, shared: &mut Shared, out: &mut Out<'_>) -> Result<(), Stop> {
        let mut xml = self.open(part, out)?;
        let (mut inside, mut sound) = (false, 0);
        while let Some(token) = xml.next(out)? {
            match token {
                Token::Open(tag) => match tag.name {
                    b"t" => inside = sound == 0,
                    b"rPh" => sound += 1,
                    _ => {}
                },
                Token::Text(text) if inside && shared.text.len() + text.len() <= MAX_SHARED => {
                    shared.text.extend_from_slice(&text);
                }
                Token::Text(_) if inside => shared.cut = true,
                Token::Text(_) => {}
                Token::Close(name) => match name {
                    b"t" => inside = false,
                    b"rPh" => sound -= 1,
                    b"si" => shared.ends.push(shared.text.len()),
                    _ => {}
                },
            }
            if shared.cut || shared.ends.len() >= MAX_STRINGS {
                // As outras células ainda se leem.
                shared.cut = true;
                out.cut = true;
                return Ok(());
            }
        }
        Ok(())
    }

    /// As células de uma folha: uma linha de texto por linha, com tabulações entre as que têm alguma coisa. O que
    /// está numa célula é o que o ficheiro guarda: uma data é um número.
    fn cells(
        &self,
        part: &str,
        shared: &Shared,
        place: Place,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let mut xml = self.open(part, out)?;
        let mut text = Vec::new();
        let result = cells_in(&mut xml, shared, &place, &mut text, out);
        let written = out.text(&place, &text);
        result.and(written)
    }
}

fn cells_in(
    xml: &mut Xml<'_>,
    shared: &Shared,
    place: &Place,
    text: &mut Vec<u8>,
    out: &mut Out<'_>,
) -> Result<(), Stop> {
    let (mut kind, mut value) = (Vec::new(), Vec::new());
    let (mut inside, mut sound, mut first) = (false, 0, true);
    while let Some(token) = xml.next(out)? {
        match token {
            Token::Open(tag) => match tag.name {
                b"c" => {
                    kind = tag.attribute(b"t").unwrap_or_default();
                    value.clear();
                }
                b"v" | b"t" => inside = sound == 0,
                b"rPh" => sound += 1,
                _ => {}
            },
            Token::Text(more) if inside => value.extend_from_slice(&more),
            Token::Text(_) => {}
            Token::Close(name) => match name {
                b"v" | b"t" => inside = false,
                b"rPh" => sound -= 1,
                b"c" => {
                    // Um `</c>` pode vir muitas vezes para o mesmo valor.
                    out.work(value.len())?;
                    let shown = match &*kind {
                        b"s" => shared.get(&value, out),
                        b"b" if value == b"1" => b"TRUE",
                        b"b" if value == b"0" => b"FALSE",
                        _ => &value,
                    };
                    // Muitas células podem apontar para o mesmo texto.
                    out.work(shown.len())?;
                    if shown.len() > MAX_CELL {
                        out.cut = true;
                    }
                    let shown = shown.get(..MAX_CELL).unwrap_or(shown);
                    if !shown.is_empty() {
                        if !first {
                            text.push(b'\t');
                        }
                        first = false;
                        text.extend_from_slice(shown);
                        value.clear();
                    }
                }
                b"row" => {
                    if !first {
                        text.push(b'\n');
                    }
                    first = true;
                }
                _ => {}
            },
        }
        // Uma célula pode ser enorme, e uma linha também.
        if text.len() >= PIECE && first || text.len() >= 4 * PIECE {
            out.text(place, text)?;
            text.clear();
        }
        if value.len() > MAX_CELL {
            return Err(Stop::Full);
        }
    }
    Ok(())
}

/// O texto que as células de todas as folhas apontam pelo número.
#[derive(Default)]
struct Shared {
    text: Vec<u8>,
    ends: Vec<usize>,
    cut: bool,
}

impl Shared {
    fn get(&self, index: &[u8], out: &mut Out<'_>) -> &[u8] {
        let index = std::str::from_utf8(index).ok();
        let index = index.and_then(|index| index.trim().parse::<usize>().ok());
        let found = index.and_then(|index| {
            let start = match index.checked_sub(1) {
                Some(before) => *self.ends.get(before)?,
                None => 0,
            };
            self.text.get(start..*self.ends.get(index)?)
        });
        out.damaged |= found.is_none() && !self.cut;
        found.unwrap_or_default()
    }
}

/// O texto de uma parte à medida que se lê, com a página em que se vai.
struct Writer {
    place: Place,
    /// O nome da parte, para o que não é de um comentário com autor.
    name: Option<String>,
    live: Vec<u8>,
    deleted: Vec<u8>,
    /// A primeira página, à espera da primeira quebra: sem nenhuma, não se sabe em que página está o texto.
    held: Option<Vec<(&'static str, Vec<u8>)>>,
    held_bytes: usize,
    page: u32,
    broken: bool,
    flushes: usize,
}

impl Writer {
    fn new(place: Place, paged: bool) -> Self {
        Self {
            name: place.name.clone(),
            place,
            live: Vec::new(),
            deleted: Vec::new(),
            held: paged.then(Vec::new),
            held_bytes: 0,
            page: 1,
            broken: false,
            flushes: 0,
        }
    }

    const fn mark(&self) -> Mark {
        (self.flushes, self.live.len(), self.deleted.len())
    }

    /// O texto entre dois sítios, e o apagado, se ainda não saíram.
    fn between(&self, from: Mark, to: Mark) -> [&[u8]; 2] {
        let live = self.live.get(from.1..to.1);
        let deleted = self.deleted.get(from.2..to.2);
        [live.unwrap_or_default(), deleted.unwrap_or_default()]
    }

    /// O que se segue é desta pessoa. Sem nome, não é de quem comentou antes.
    fn author(&mut self, name: Option<String>, out: &mut Out<'_>) -> Result<(), Stop> {
        self.flush(out)?;
        let name = name.map(|name| out.name(name));
        self.place.name = name.or_else(|| self.name.clone());
        Ok(())
    }

    fn flush(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        self.flushes += 1;
        // Já há texto depois da quebra: a próxima é outra.
        self.broken &= self.live.trim_ascii().is_empty();
        for (kind, text) in [
            (self.place.kind, &mut self.live),
            ("DELETED", &mut self.deleted),
        ] {
            if text.is_empty() {
                continue;
            }
            let text = std::mem::take(text);
            match &mut self.held {
                Some(held) if !text.trim_ascii().is_empty() => {
                    self.held_bytes += text.len();
                    held.push((kind, text));
                }
                Some(_) => {}
                None => {
                    let place = Place {
                        kind,
                        ..self.place.clone()
                    };
                    out.text(&place, &text)?;
                }
            }
        }
        // Mais do que isto já não vai caber: diz-se sem a página.
        if self.held_bytes > MAX_LIST_BYTES {
            self.release(out)?;
        }
        Ok(())
    }

    fn release(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        for (kind, text) in self.held.take().unwrap_or_default() {
            let place = Place {
                kind,
                ..self.place.clone()
            };
            out.text(&place, &text)?;
        }
        Ok(())
    }

    /// Uma quebra de página. O Word escreve duas seguidas, a que a pessoa pôs e a que ele viu.
    fn turn(&mut self, seen: bool, out: &mut Out<'_>) -> Result<(), Stop> {
        let blank = self.live.trim_ascii().is_empty();
        if seen && self.broken && blank {
            self.broken = false;
            return Ok(());
        }
        self.flush(out)?;
        if self.held.is_some() {
            self.place.part = Some(1);
            self.release(out)?;
        }
        self.broken = !seen;
        self.page = self.page.saturating_add(1);
        self.place.part = self.place.part.map(|_| self.page);
        out.parts = self.place.part;
        Ok(())
    }

    fn end(mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        self.flush(out)?;
        self.release(out)
    }
}

/// Até onde vai o texto que ainda não saiu: quantas vezes já saiu algum, o que lá está e o apagado.
type Mark = (usize, usize, usize);

/// As maneiras de escrever o mesmo. O programa que abre o documento escolhe uma pelas extensões que conhece, e nada
/// obriga as outras a dizer o mesmo: uma que diga outra coisa não se esconde.
#[derive(Default)]
struct Ways {
    /// Onde começou a que se está a ler.
    from: Mark,
    /// Onde está a última que ficou.
    kept: Option<(Mark, Mark)>,
}

impl Ways {
    /// Acabou uma maneira. Se diz o mesmo do que a última que ficou, tira-se.
    fn end(&mut self, writer: &mut Writer, out: &mut Out<'_>) -> Result<(), Stop> {
        let (from, to) = (self.from, writer.mark());
        let blank = |text: &[u8]| text.trim_ascii().is_empty();
        let [live, deleted] = writer.between(from, to);
        // Com umas dentro das outras, o mesmo texto percorre-se em cada uma.
        out.work(live.len() + deleted.len())?;
        if from.0 == to.0 && blank(live) && blank(deleted) {
            return Ok(());
        }
        let mut same = false;
        // Se algum texto já saiu, estes sítios são de outro.
        if let Some((start, end)) = self.kept.filter(|(start, _)| start.0 == to.0) {
            let kept = writer.between(start, end);
            out.work(kept.iter().map(|text| text.len()).sum())?;
            let mut all = kept.into_iter().zip([live, deleted]);
            same = all.all(|(one, other)| words(one).eq(words(other)));
        }
        if same {
            writer.live.truncate(from.1);
            writer.deleted.truncate(from.2);
        } else {
            self.kept = Some((from, to));
        }
        Ok(())
    }
}

fn words(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let words = text.split(u8::is_ascii_whitespace);
    words.filter(|word| !word.is_empty())
}

fn paragraphs(
    xml: &mut Xml<'_>,
    flow: Flow,
    writer: &mut Writer,
    out: &mut Out<'_>,
) -> Result<(), Stop> {
    #[derive(PartialEq)]
    enum Into {
        Nothing,
        Live,
        Deleted,
    }
    let mut into = Into::Nothing;
    // Dentro de um `r`, uma tabulação é texto; fora, é uma medida.
    let mut runs = 0_usize;
    // Onde começou o que foi apagado ou movido daqui.
    let mut removed: Option<usize> = None;
    // O mesmo escrito de várias maneiras (ECMA-376, parte 3, 7.6).
    let mut choices: Vec<Ways> = Vec::new();
    loop {
        let depth = xml.depth;
        let Some(token) = xml.next(out)? else {
            return Ok(());
        };
        let gone = removed.is_some();
        let text = if gone {
            &mut writer.deleted
        } else {
            &mut writer.live
        };
        match token {
            Token::Open(tag) => match tag.name {
                // Cada uma ocupa memória, e nenhum programa as põe assim.
                b"AlternateContent" if choices.len() >= MAX_WAYS => return Err(Stop::Broken),
                b"AlternateContent" => choices.push(Ways::default()),
                b"Choice" | b"Fallback" => {
                    if let Some(ways) = choices.last_mut() {
                        ways.from = writer.mark();
                    }
                }
                b"del" | b"moveFrom" if !gone => removed = Some(depth),
                b"t" if gone => into = Into::Deleted,
                b"t" => into = Into::Live,
                b"text" if flow == Flow::Slides => into = Into::Live,
                b"delText" => into = Into::Deleted,
                b"r" => runs += 1,
                b"tab" if runs > 0 => text.push(b'\t'),
                b"noBreakHyphen" => text.push(b'-'),
                b"softHyphen" => text.extend("\u{ad}".bytes()),
                // Um desenho de uma fonte de símbolos, que não diz que letra é.
                b"sym" => text.extend("\u{fffd}".bytes()),
                b"br"
                    if !gone
                        && flow == Flow::Pages
                        && tag.attribute(b"type").as_deref() == Some(b"page") =>
                {
                    writer.turn(false, out)?;
                }
                b"br" | b"cr" => text.push(b'\n'),
                b"lastRenderedPageBreak" if flow == Flow::Pages => writer.turn(true, out)?,
                // Uma caixa de texto está a meio do parágrafo a que se prende.
                b"txbxContent" if !text.is_empty() => text.push(b'\n'),
                b"comment" => writer.author(tag.text(b"author"), out)?,
                _ => {}
            },
            Token::Text(more) => match into {
                Into::Nothing => {}
                Into::Live => writer.live.extend_from_slice(&more),
                Into::Deleted => writer.deleted.extend_from_slice(&more),
            },
            Token::Close(name) => match name {
                b"t" | b"delText" | b"text" => into = Into::Nothing,
                b"r" => runs = runs.saturating_sub(1),
                b"p" => {
                    for text in [&mut writer.live, &mut writer.deleted] {
                        // Um parágrafo vazio não faz uma linha em branco.
                        if text.last().is_some_and(|last| *last != b'\n') {
                            text.push(b'\n');
                        }
                    }
                    // Entre duas maneiras não se corta, para se poderem comparar.
                    if choices.is_empty() && writer.live.len().max(writer.deleted.len()) >= PIECE {
                        writer.flush(out)?;
                    }
                }
                // Cada comentário tem o seu autor.
                b"comment" => writer.author(None, out)?,
                b"cm" => writer.flush(out)?,
                b"AlternateContent" => {
                    choices.pop();
                }
                b"Choice" | b"Fallback" => {
                    if let Some(ways) = choices.last_mut() {
                        ways.end(writer, out)?;
                    }
                }
                b"del" | b"moveFrom" if removed == Some(depth - 1) => removed = None,
                _ => {}
            },
        }
        if writer.live.len().max(writer.deleted.len()) >= 4 * PIECE {
            writer.flush(out)?;
        }
    }
}

fn by_id(relations: Vec<Relation>) -> BTreeMap<String, String> {
    let all = relations.into_iter();
    all.map(|one| (one.id, one.target)).collect()
}

/// O nome da parte para onde uma relação aponta. Só serve para a procurar entre as que o ZIP tem.
fn resolve(folder: &str, target: &str) -> String {
    let mut path: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => folder.split('/').collect(),
    };
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            step => path.push(step),
        }
    }
    path.retain(|step| !step.is_empty());
    path.join("/").to_ascii_lowercase()
}

/// O elemento de `docProps/core.xml` (ECMA-376, parte 2, 8) e o nome que se lhe dá.
const CORE: &[(&str, &str)] = &[
    ("title", "TITLE"),
    ("subject", "SUBJECT"),
    ("creator", "CREATOR"),
    ("keywords", "KEYWORDS"),
    ("description", "DESCRIPTION"),
    ("category", "CATEGORY"),
    ("lastModifiedBy", "LAST_MODIFIED_BY"),
    ("revision", "REVISION"),
    ("created", "CREATED"),
    ("modified", "MODIFIED"),
    ("lastPrinted", "LAST_PRINTED"),
];

/// O mesmo para `docProps/app.xml` (ECMA-376, parte 1, 22.2).
const APPLICATION: &[(&str, &str)] = &[
    ("Application", "APPLICATION"),
    ("AppVersion", "APPLICATION_VERSION"),
    ("Company", "COMPANY"),
    ("Manager", "MANAGER"),
    ("Template", "TEMPLATE"),
    ("Pages", "PAGES"),
    ("TotalTime", "EDITING_MINUTES"),
];
