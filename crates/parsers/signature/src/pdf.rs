//! Se um PDF está cifrado. As secções são as da ISO 32000-1.
//!
//! Só conta a chave `/Encrypt` do último «trailer» (7.5.5) ou do dicionário do fluxo de referências
//! (7.5.8), que nunca se cifra (7.6.1). A palavra solta aparece em textos, comentários e anexos.

use crate::{
    Found, Proof,
    file::{File, Miss, find, has},
    magic,
};

/// Quanto pode haver antes do cabeçalho e depois do fim: os leitores toleram-no, a norma não.
const SLACK: usize = 1024;

/// O PDF começa em `base`.
pub(crate) fn read(file: &File, base: u64, found: &mut Found) -> Result<(), Miss> {
    found.prove(encrypted(file, base))
}

/// Um PDF com alguma coisa antes. Um texto também pode falar de `%PDF-1.4`: só é um se também acabar como um.
pub(crate) fn late(file: &File) -> Result<Option<Found>, Miss> {
    let head = file.head();
    let start = head.get(..head.len().min(SLACK)).unwrap_or_default();
    let Some(base) = find(start, 0, b"%PDF-") else {
        return Ok(None);
    };
    let version = head.get(base..).and_then(|data| magic::pdf(data, 0));
    if version != Some(true) || last_section(file)?.is_none() {
        return Ok(None);
    }
    let mut found = Found::of("PDF");
    read(file, base as u64, &mut found)?;
    Ok(Some(found))
}

fn encrypted(file: &File, base: u64) -> Result<Option<Proof>, Miss> {
    let (end, start, offset) = last_section(file)?.ok_or(Miss::Unseen)?;
    let at = base.saturating_add(offset);
    // O sítio pode não se ver, se a tabela for grande. O seu «trailer» está sempre logo antes do fim.
    let (keys, sure) = match file.from(at) {
        Ok(section) => match section_keys(section) {
            // É mesmo este, ainda que esteja estragado: não se vai procurar outro.
            Some(keys) => (keys, true),
            None => (trailer_before(end, start), false),
        },
        Err(Miss::Unseen) => (trailer_before(end, start), true),
        Err(miss) => return Err(miss),
    };
    match keys {
        Some(keys) if keys.encrypt => Ok(Some(Proof::PdfTrailer)),
        // Num ficheiro linearizado (anexo F), o do fim não é o que tem as chaves todas.
        Some(_) if sure => Ok(None),
        _ => Err(Miss::Unseen),
    }
}

/// O fim do ficheiro, onde nele está o último `startxref`, e o número que ele dá.
type Section<'a> = (&'a [u8], usize, u64);

/// A última linha é `%%EOF`, e antes dela vem o `startxref` com o seu número (7.5.5).
fn last_section<'a>(file: &'a File) -> Result<Option<Section<'a>>, Miss> {
    let (_, end) = file.end()?;
    // Um ficheiro recuperado vem muitas vezes com zeros a mais.
    let length = end
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |at| at + 1);
    let end = end.get(..length).unwrap_or_default();
    let from = length.saturating_sub(SLACK);
    let mut last = None;
    let mut at = from;
    while let Some(found) = find(end, at, b"startxref") {
        last = Some(found);
        at = found + 1;
    }
    Ok(last.and_then(|start| {
        let mut words = Words(end.get(start + b"startxref".len()..)?);
        let Word::Number(offset) = words.next()? else {
            return None;
        };
        words.space(false);
        words
            .0
            .starts_with(b"%%EOF")
            .then_some((end, start, offset))
    }))
}

struct Keys {
    encrypt: bool,
    /// `/Type /XRef`.
    references: bool,
}

/// As chaves da secção que começa aqui, se for uma: `Some(None)` se não se conseguirem ler.
fn section_keys(section: &[u8]) -> Option<Option<Keys>> {
    if let Some(mut words) = table(section) {
        return Some(keys(&mut words));
    }
    let keys = keys(&mut stream(section)?);
    Some(keys.filter(|keys| keys.references))
}

/// Uma tabela de referências (7.5.4): só números, `n` e `f`, até ao `trailer`. Devolve o que vem depois dele.
fn table(section: &[u8]) -> Option<Words<'_>> {
    let rest = section.trim_ascii_start().strip_prefix(b"xref")?;
    let table = |byte: &u8| byte.is_ascii_digit() || b" \t\r\nnf".contains(byte);
    let end = rest.iter().position(|byte| !table(byte))?;
    rest.get(end..)?.strip_prefix(b"trailer").map(Words)
}

/// Um fluxo de referências (7.5.8.2): `12 0 obj << /Type /XRef … >>`. Devolve o que vem depois de `obj`.
fn stream(section: &[u8]) -> Option<Words<'_>> {
    let mut words = Words(section);
    let (Word::Number(_), Word::Number(_)) = (words.next()?, words.next()?) else {
        return None;
    };
    let Word::Other(b"obj") = words.next()? else {
        return None;
    };
    Some(words)
}

/// O «trailer» que acaba mesmo antes do último `startxref`, e que vem depois de uma tabela.
fn trailer_before(end: &[u8], start: usize) -> Option<Keys> {
    let before = end.get(..start)?;
    let word = b"trailer";
    let at = before
        .windows(word.len())
        .rposition(|found| found == word)?;
    let table = before.get(..at)?.trim_ascii_end().last()?;
    if !table.is_ascii_digit() && !b"nf".contains(table) {
        return None;
    }
    let mut words = Words(before.get(at + word.len()..)?);
    let keys = keys(&mut words)?;
    words.space(true);
    words.0.is_empty().then_some(keys)
}

/// As chaves de um dicionário (7.3.7), sem entrar nos que ele tem dentro.
fn keys(words: &mut Words) -> Option<Keys> {
    let mut keys = Keys {
        encrypt: false,
        references: false,
    };
    let Word::Open = words.next()? else {
        return None;
    };
    loop {
        let key = match words.next()? {
            Word::Name(key) => key,
            Word::Close => return Some(keys),
            _ => return None,
        };
        let value = words.next()?;
        // Uma referência a outro objeto: `7 0 R`.
        let mut after = Words(words.0);
        let reference = matches!(value, Word::Number(_))
            && matches!(after.next(), Some(Word::Number(_)))
            && matches!(after.next(), Some(Word::Other(b"R")));
        if reference {
            words.0 = after.0;
        }
        match key {
            // `null` é o mesmo que não estar lá.
            name if is_name(name, b"Encrypt") => {
                keys.encrypt |= reference || matches!(value, Word::Open)
            }
            name if is_name(name, b"Type") => {
                keys.references |= matches!(value, Word::Name(name) if is_name(name, b"XRef"));
            }
            _ => {}
        }
        let mut depth = usize::from(matches!(value, Word::Open | Word::OpenList));
        while depth > 0 {
            match words.next()? {
                Word::Open | Word::OpenList => depth += 1,
                Word::Close | Word::CloseList => depth -= 1,
                _ => {}
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Word<'a> {
    Open,
    Close,
    OpenList,
    CloseList,
    /// Tal como está escrito: ver [`is_name`].
    Name(&'a [u8]),
    Number(u64),
    Text,
    Other(&'a [u8]),
}

/// As palavras de um PDF (7.2 e 7.3), a partir de onde se está.
struct Words<'a>(&'a [u8]);

impl<'a> Words<'a> {
    fn space(&mut self, comments: bool) {
        loop {
            let blank = |byte: &u8| !b"\0\t\n\x0c\r ".contains(byte);
            let start = self.0.iter().position(blank).unwrap_or(self.0.len());
            self.0 = self.0.get(start..).unwrap_or_default();
            if !comments || !self.0.starts_with(b"%") {
                return;
            }
            let end = self.0.iter().position(|byte| b"\r\n".contains(byte));
            self.0 = end.and_then(|end| self.0.get(end..)).unwrap_or_default();
        }
    }

    fn next(&mut self) -> Option<Word<'a>> {
        self.space(true);
        let data = self.0;
        let (word, length) = match data.first()? {
            b'<' if has(data, 1, b"<") => (Word::Open, 2),
            b'>' if has(data, 1, b">") => (Word::Close, 2),
            b'[' => (Word::OpenList, 1),
            b']' => (Word::CloseList, 1),
            b'<' => (Word::Text, find(data, 1, b">")? + 1),
            b'(' => (Word::Text, text(data)?),
            b'/' => {
                let name = regular(data.get(1..)?);
                (Word::Name(name), 1 + name.len())
            }
            _ => {
                let word = regular(data);
                let number = std::str::from_utf8(word).ok();
                match number.and_then(|number| number.parse().ok()) {
                    Some(number) => (Word::Number(number), word.len()),
                    // Um separador que aqui não faz sentido conta como uma palavra.
                    None => (Word::Other(word), word.len().max(1)),
                }
            }
        };
        self.0 = data.get(length..)?;
        Some(word)
    }
}

/// Os carateres até ao próximo espaço ou separador (7.2.2).
fn regular(data: &[u8]) -> &[u8] {
    let end = data
        .iter()
        .position(|byte| b"\0\t\n\x0c\r ()<>[]{}/%".contains(byte));
    data.get(..end.unwrap_or(data.len())).unwrap_or_default()
}

/// Se é este nome, depois de trocar cada `#xx` pelo que quer dizer (7.3.5).
fn is_name(written: &[u8], name: &[u8]) -> bool {
    let mut rest = written;
    for letter in name {
        let (first, after) = match rest {
            [b'#', high, low, after @ ..] => {
                let digit = |byte: u8| char::from(byte).to_digit(16);
                let code = digit(*high)
                    .zip(digit(*low))
                    .map(|(high, low)| high << 4 | low);
                (code, after)
            }
            [first, after @ ..] => (Some(u32::from(*first)), after),
            [] => return false,
        };
        if first != Some(u32::from(*letter)) {
            return false;
        }
        rest = after;
    }
    rest.is_empty()
}

/// O tamanho de um texto entre parênteses, que podem estar uns dentro dos outros (7.3.4.2).
fn text(data: &[u8]) -> Option<usize> {
    let mut depth = 0_usize;
    let mut bytes = data.iter().enumerate();
    while let Some((at, byte)) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}
