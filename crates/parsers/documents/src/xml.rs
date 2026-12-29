//! XML lido aos bocados, sem o ter todo na memória: uma folha de cálculo pode ter dezenas de MiB. Os atributos e as
//! entidades são os do leitor de texto estruturado, que precisa do ficheiro inteiro e do caminho de cada elemento,
//! e por isso não serve aqui.

use std::borrow::Cow;

use parser_api::ReadAt;
use parser_structured_text::{attributes, unescape};

use crate::{
    out::{Out, Stop},
    zip::{Content, Entry},
};

/// Uma etiqueta maior do que isto não é de nenhum documento.
const MAX_TAG: usize = 256 << 10;
/// O texto entre duas etiquetas entrega-se em partes deste tamanho, mais ou menos.
const MAX_TEXT: usize = 64 << 10;

pub(crate) enum Token<'a> {
    /// Uma etiqueta que abre. Se também fecha, segue-se um `Close`.
    Open(Tag<'a>),
    /// O nome, sem o prefixo.
    Close(&'a [u8]),
    Text(Cow<'a, [u8]>),
}

pub(crate) struct Tag<'a> {
    /// Sem o prefixo: cada programa escolhe o seu.
    pub name: &'a [u8],
    inside: &'a [u8],
}

impl Tag<'_> {
    /// O valor de um atributo, com o nome sem prefixo.
    pub fn attribute(&self, name: &[u8]) -> Option<Vec<u8>> {
        let mut all = attributes(self.inside);
        all.find(|(own, _)| local(own) == name)
            .map(|(_, value)| value.into_owned())
    }

    /// O identificador de uma relação, que tem sempre prefixo: um diapositivo também tem um `id` só dele.
    pub fn relation(&self) -> Option<String> {
        let mut all = attributes(self.inside);
        let found = all.find(|(own, _)| own.contains(&b':') && local(own) == b"id");
        found.map(|(_, value)| String::from_utf8_lossy(&value).into_owned())
    }

    pub fn text(&self, name: &[u8]) -> Option<String> {
        let value = self.attribute(name)?;
        Some(String::from_utf8_lossy(&value).into_owned())
    }
}

fn local(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b':').next().unwrap_or(name)
}

pub(crate) struct Xml<'f> {
    content: Content<'f>,
    buffer: Vec<u8>,
    at: usize,
    ended: bool,
    /// Quantos elementos estão abertos.
    pub depth: usize,
    /// O que se abriu também se fechou, e falta dizê-lo: onde está o nome.
    closing: Option<(usize, usize)>,
}

/// O que está em `at`.
enum Found {
    /// Uma etiqueta, sem os sinais, e se é das que fecham logo.
    Open(usize, usize, bool),
    Close(usize, usize),
    Text(usize, usize),
    /// Texto que não se interpreta.
    Data(usize, usize),
}

impl<'f> Xml<'f> {
    pub fn open(file: &'f dyn ReadAt, entry: &Entry, out: &mut Out<'_>) -> Result<Self, Stop> {
        let mut xml = Self {
            content: Content::open(file, entry, out)?,
            buffer: Vec::new(),
            at: 0,
            ended: false,
            depth: 0,
            closing: None,
        };
        while xml.buffer.len() < 3 && xml.more(out)? {}
        if xml.buffer.starts_with(b"\xef\xbb\xbf") {
            xml.at = 3;
        }
        Ok(xml)
    }

    /// `false` se já não há mais nada.
    fn more(&mut self, out: &mut Out<'_>) -> Result<bool, Stop> {
        if self.ended {
            return Ok(false);
        }
        self.buffer.drain(..self.at);
        self.at = 0;
        self.ended = !self.content.next(&mut self.buffer, out)?;
        Ok(!self.ended)
    }

    /// Onde está `what` a partir de `from`, lendo mais se for preciso. As posições são a contar de `at`.
    fn find(&mut self, what: &[u8], from: usize, out: &mut Out<'_>) -> Result<usize, Stop> {
        let mut seen = from;
        loop {
            let rest = self.buffer.get(self.at + seen..).unwrap_or_default();
            if let Some(found) = rest.windows(what.len()).position(|part| part == what) {
                return Ok(seen + found);
            }
            seen += (rest.len() + 1).saturating_sub(what.len());
            if seen > MAX_TAG || !self.more(out)? {
                return Err(Stop::Broken);
            }
        }
    }

    /// O fim de uma etiqueta: um `>` pode estar dentro de aspas.
    fn end_of_tag(&mut self, out: &mut Out<'_>) -> Result<usize, Stop> {
        let (mut seen, mut quote) = (1, None);
        loop {
            let rest = self.buffer.get(self.at + seen..).unwrap_or_default();
            for (index, byte) in rest.iter().enumerate() {
                match quote {
                    Some(open) if open == *byte => quote = None,
                    Some(_) => {}
                    None if *byte == b'>' => return Ok(seen + index),
                    None if matches!(byte, b'"' | b'\'') => quote = Some(*byte),
                    None if *byte == b'<' => return Err(Stop::Broken),
                    None => {}
                }
            }
            seen += rest.len();
            if seen > MAX_TAG || !self.more(out)? {
                return Err(Stop::Broken);
            }
        }
    }

    fn starts(&mut self, with: &[u8], out: &mut Out<'_>) -> Result<bool, Stop> {
        while self.buffer.len() - self.at < with.len() && self.more(out)? {}
        Ok(self
            .buffer
            .get(self.at..)
            .is_some_and(|rest| rest.starts_with(with)))
    }

    /// Avança até à próxima coisa que interessa. `None` no fim.
    fn seek(&mut self, out: &mut Out<'_>) -> Result<Option<Found>, Stop> {
        loop {
            while self.at == self.buffer.len() {
                if !self.more(out)? {
                    return Ok(None);
                }
            }
            if self.buffer.get(self.at) != Some(&b'<') {
                return self.run_of_text(out).map(Some);
            }
            if self.starts(b"<!--", out)? {
                self.at += self.find(b"-->", 4, out)? + 3;
            } else if self.starts(b"<?", out)? {
                self.at += self.find(b"?>", 2, out)? + 2;
            } else if self.starts(b"<![CDATA[", out)? {
                let end = self.find(b"]]>", 9, out)?;
                let start = self.at + 9;
                self.at += end + 3;
                return Ok(Some(Found::Data(start, self.at - 3)));
            } else if self.starts(b"<!", out)? {
                // ECMA-376, parte 2: um documento não tem declarações próprias. Com elas, o que se lesse a seguir
                // podia não ser o que o ficheiro diz, ou não acabar.
                return Err(Stop::Broken);
            } else {
                let end = self.end_of_tag(out)?;
                let (mut start, mut last) = (self.at + 1, self.at + end);
                self.at = last + 1;
                if self.buffer.get(start) == Some(&b'/') {
                    start += 1;
                    return Ok(Some(Found::Close(start, last)));
                }
                let closed = last > start && self.buffer.get(last - 1) == Some(&b'/');
                last -= usize::from(closed);
                return Ok(Some(Found::Open(start, last, closed)));
            }
        }
    }

    /// Texto até à próxima etiqueta. Se for muito, só uma parte, sem cortar uma entidade nem uma letra.
    fn run_of_text(&mut self, out: &mut Out<'_>) -> Result<Found, Stop> {
        let mut seen = 0;
        let mut length = loop {
            let rest = self.buffer.get(self.at + seen..).unwrap_or_default();
            if let Some(end) = rest.iter().position(|byte| *byte == b'<') {
                break seen + end;
            }
            seen += rest.len();
            if seen >= MAX_TEXT || !self.more(out)? {
                break seen;
            }
        };
        let text = self.buffer.get(self.at..self.at + length);
        let text = text.unwrap_or_default();
        if length >= MAX_TEXT && self.at + length == self.buffer.len() {
            let tail = text.iter().rev().take(12);
            if let Some(back) = tail.clone().position(|byte| *byte == b'&') {
                length -= back + 1;
            } else {
                // RFC 3629, 3: depois do primeiro byte de uma letra, os outros começam por 10.
                let rest = tail.take(3).take_while(|byte| *byte & 0xc0 == 0x80);
                let first = rest.count() + 1;
                let starts = text.get(length - first).is_some_and(|byte| *byte >= 0xc0);
                length -= if starts { first } else { 0 };
            }
        }
        let start = self.at;
        self.at += length;
        Ok(Found::Text(start, self.at))
    }

    /// `None` no fim, com tudo fechado.
    pub fn next(&mut self, out: &mut Out<'_>) -> Result<Option<Token<'_>>, Stop> {
        if let Some((start, end)) = self.closing.take() {
            self.depth -= 1;
            return Ok(Some(Token::Close(self.part(start, end))));
        }
        let Some(found) = self.seek(out)? else {
            return if self.depth == 0 {
                Ok(None)
            } else {
                Err(Stop::Broken)
            };
        };
        Ok(Some(match found {
            Found::Close(start, end) => {
                self.depth = self.depth.checked_sub(1).ok_or(Stop::Broken)?;
                Token::Close(local(self.part(start, end).trim_ascii_end()))
            }
            Found::Text(start, end) => {
                // Fora de tudo não há texto: ou não é XML, ou não está em UTF-8.
                if self.depth == 0 && !self.part(start, end).trim_ascii().is_empty() {
                    return Err(Stop::Broken);
                }
                let mut text = Cow::Borrowed(&[][..]);
                // Uma entidade que não se conhece fica escrita como está.
                let _ = unescape(self.part(start, end), &mut text, false);
                Token::Text(text)
            }
            Found::Data(start, end) => Token::Text(Cow::Borrowed(self.part(start, end))),
            Found::Open(start, end, closed) => {
                self.depth += 1;
                let inside = self.part(start, end);
                let name = inside.iter().position(u8::is_ascii_whitespace);
                let name = name.unwrap_or(inside.len());
                let prefix = name - local(inside.get(..name).unwrap_or_default()).len();
                if name == 0 {
                    return Err(Stop::Broken);
                }
                if closed {
                    self.closing = Some((start + prefix, start + name));
                }
                let inside = self.part(start, end);
                Token::Open(Tag {
                    name: inside.get(prefix..name).unwrap_or_default(),
                    inside: inside.get(name..).unwrap_or_default(),
                })
            }
        }))
    }

    fn part(&self, start: usize, end: usize) -> &[u8] {
        self.buffer.get(start..end).unwrap_or_default()
    }
}
