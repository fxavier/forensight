//! Os objetos de um PDF e a leitura deles. As secções são as da ISO 32000-1.

use std::{collections::BTreeMap, rc::Rc};

use crate::out::{Out, Stop};

/// Uma lista dentro de outra, e quantos valores se leem de uma só vez: mais não cabia na memória.
const MAX_DEPTH: usize = 64;
const MAX_VALUES: usize = 100_000;
/// O que se guarda de um texto, e de um nome. Os programas não passam de 32 767 e de 127 bytes (C.2).
pub const MAX_TEXT: usize = 1 << 20;
const MAX_NAME: usize = 64 << 10;

/// Copiar um objeto não copia o que ele tem.
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    Null,
    Bool,
    Int(i64),
    Real(f64),
    Name(Rc<[u8]>),
    Text(Rc<[u8]>),
    Array(Rc<Vec<Object>>),
    Dict(Dict),
    Ref(u32),
    /// O que não é um valor: um operador, ou uma palavra como `endobj`.
    Word(Rc<[u8]>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dict(pub Rc<BTreeMap<Rc<[u8]>, Object>>);

impl Dict {
    pub fn get(&self, key: &str) -> &Object {
        self.0.get(key.as_bytes()).unwrap_or(&Object::Null)
    }
}

impl Object {
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Int(value) => Some(*value as f64),
            Self::Real(value) => Some(*value),
            _ => None,
        }
    }

    pub fn whole<T: TryFrom<i64>>(&self) -> Option<T> {
        match self {
            Self::Int(value) => T::try_from(*value).ok(),
            _ => None,
        }
    }

    pub fn name(&self) -> Option<&[u8]> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn array(&self) -> &[Self] {
        match self {
            Self::Array(all) => all,
            _ => &[],
        }
    }

    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    pub fn is(&self, word: &str) -> bool {
        matches!(self, Self::Word(found) if **found == *word.as_bytes())
    }
}

pub struct Lexer<'a> {
    data: &'a [u8],
    pub at: usize,
    /// Chegou-se ao fim do que há: o último valor pode não estar inteiro.
    pub ended: bool,
    /// Num conteúdo de página não há referências (7.8.2).
    references: bool,
    /// Quantos tinha o último valor, com os que estão dentro dele.
    pub values: usize,
    /// Quantos valores se leram ao todo.
    pub kept: usize,
    /// Um texto ou um nome era grande de mais, e só se guardou o princípio.
    pub long: bool,
}

pub const fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

const fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

/// Bytes escritos em hexadecimal, com espaços pelo meio (7.3.4.3). Um que falte no fim é zero.
pub fn from_hex(text: &[u8]) -> Vec<u8> {
    let mut digits = text.iter().filter_map(|byte| hex(*byte));
    // De uma vez: a crescer, um texto grande ocupava várias vezes o que é.
    let mut to = Vec::with_capacity(text.len().div_ceil(2));
    while let Some(high) = digits.next() {
        to.push(high << 4 | digits.next().unwrap_or(0));
    }
    to
}

impl<'a> Lexer<'a> {
    pub const fn new(data: &'a [u8], at: usize, references: bool) -> Self {
        Self {
            data,
            at,
            ended: false,
            references,
            values: 0,
            kept: 0,
            long: false,
        }
    }

    fn peek(&mut self) -> Option<u8> {
        let byte = self.data.get(self.at).copied();
        self.ended |= byte.is_none();
        byte
    }

    /// Avança enquanto `good`, e dá o que passou.
    fn take(&mut self, good: impl Fn(u8) -> bool) -> &'a [u8] {
        let rest = self.data.get(self.at..).unwrap_or_default();
        let end = rest.iter().position(|byte| !good(*byte));
        self.ended |= end.is_none();
        let (taken, _) = rest.split_at(end.unwrap_or(rest.len()));
        self.at += taken.len();
        taken
    }

    pub fn skip_space(&mut self) {
        loop {
            self.take(is_space);
            if self.peek() != Some(b'%') {
                return;
            }
            self.take(|byte| !matches!(byte, 10 | 13));
        }
    }

    /// O próximo valor, ou `None` no fim.
    pub fn next(&mut self) -> Result<Option<Object>, Stop> {
        self.values = 0;
        self.object(0)
    }

    fn object(&mut self, depth: usize) -> Result<Option<Object>, Stop> {
        self.values += 1;
        self.kept += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return Err(Stop::Broken);
        }
        self.skip_space();
        let Some(first) = self.peek() else {
            return Ok(None);
        };
        self.at += 1;
        Ok(Some(match first {
            b'/' => Object::Name(self.name()),
            b'(' => Object::Text(self.string()?.into()),
            b'[' => {
                let mut all = Vec::new();
                loop {
                    match self.object(depth + 1)?.ok_or(Stop::Broken)? {
                        end if end.is("]") => break,
                        // O que não é um valor não tem lugar aqui.
                        Object::Word(_) => {}
                        value => all.push(value),
                    }
                }
                Object::Array(all.into())
            }
            b'<' if self.peek() == Some(b'<') => {
                self.at += 1;
                let mut all = BTreeMap::new();
                loop {
                    match self.object(depth + 1)?.ok_or(Stop::Broken)? {
                        end if end.is(">>") => break,
                        Object::Name(key) => {
                            let value = self.object(depth + 1)?.ok_or(Stop::Broken)?;
                            if value.is(">>") {
                                break;
                            }
                            all.insert(key, value);
                        }
                        _ => return Err(Stop::Broken),
                    }
                }
                Object::Dict(Dict(all.into()))
            }
            b'<' => {
                let text = self.take(|byte| byte != b'>');
                self.at += 1;
                self.long |= text.len() > 2 * MAX_TEXT;
                Object::Text(from_hex(text.get(..2 * MAX_TEXT).unwrap_or(text)).into())
            }
            b'>' if self.peek() == Some(b'>') => {
                self.at += 1;
                Object::Word(Rc::from(&b">>"[..]))
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                self.at -= 1;
                self.number()
            }
            other if is_delimiter(other) => Object::Word(Rc::from([other])),
            _ => {
                self.at -= 1;
                match self.take(|byte| !is_space(byte) && !is_delimiter(byte)) {
                    b"null" => Object::Null,
                    b"true" | b"false" => Object::Bool,
                    word => Object::Word(word.get(..MAX_NAME).unwrap_or(word).into()),
                }
            }
        }))
    }

    /// Um número (7.3.3), ou uma referência, `12 0 R` (7.3.10). O que não faz sentido é zero, como nos outros
    /// programas.
    fn number(&mut self) -> Object {
        let text = self.take(|byte| matches!(byte, b'+' | b'-' | b'.' | b'0'..=b'9'));
        let (mut whole, mut part, mut scale) = (0_i64, 0.0, 0.0);
        for byte in text {
            match byte {
                b'.' if scale == 0.0 => scale = 1.0,
                b'0'..=b'9' if scale == 0.0 => {
                    let digit = i64::from(byte - b'0');
                    whole = whole.saturating_mul(10).saturating_add(digit);
                }
                b'0'..=b'9' => {
                    scale /= 10.0;
                    part += f64::from(byte - b'0') * scale;
                }
                _ => {}
            }
        }
        let negative = text.first() == Some(&b'-');
        let sign = if negative { -1 } else { 1 };
        if scale != 0.0 {
            return Object::Real((whole as f64 + part) * f64::from(sign));
        }
        if self.references
            && let Ok(number) = u32::try_from(whole)
        {
            let (at, ended) = (self.at, self.ended);
            self.skip_space();
            let generation = self.take(|byte| byte.is_ascii_digit());
            self.skip_space();
            if !generation.is_empty() && self.take(|byte| byte.is_ascii_alphabetic()) == b"R" {
                return Object::Ref(number);
            }
            // Se o que há acabou ao espreitar, pode ser uma referência a meio.
            self.at = at;
            self.ended |= ended;
        }
        Object::Int(whole.saturating_mul(i64::from(sign)))
    }

    /// Depois da barra (7.3.5).
    fn name(&mut self) -> Rc<[u8]> {
        let raw = self.take(|byte| !is_space(byte) && !is_delimiter(byte));
        self.long |= raw.len() > MAX_NAME;
        let raw = raw.get(..MAX_NAME).unwrap_or(raw);
        if !raw.contains(&b'#') {
            return raw.into();
        }
        let (mut name, mut at) = (Vec::with_capacity(raw.len()), 0);
        while let Some(byte) = raw.get(at) {
            let code = raw.get(at + 1..at + 3).filter(|_| *byte == b'#');
            if let Some([high, low]) = code
                && let Some((high, low)) = hex(*high).zip(hex(*low))
            {
                name.push(high << 4 | low);
                at += 3;
            } else {
                name.push(*byte);
                at += 1;
            }
        }
        name.into()
    }

    /// Depois do parêntese (7.3.4.2).
    fn string(&mut self) -> Result<Vec<u8>, Stop> {
        let (mut text, mut depth) = (Vec::new(), 0_usize);
        loop {
            // O que passa do que se guarda lê-se na mesma, para se saber onde acaba.
            self.long |= text.len() > MAX_TEXT;
            text.truncate(MAX_TEXT);
            let more = self.take(|byte| !matches!(byte, b'(' | b')' | b'\\'));
            self.long |= more.len() > MAX_TEXT;
            text.extend_from_slice(more.get(..MAX_TEXT).unwrap_or(more));
            let byte = self.peek().ok_or(Stop::Broken)?;
            self.at += 1;
            match byte {
                b'(' => depth += 1,
                b')' if depth == 0 => return Ok(text),
                b')' => depth -= 1,
                _ => {
                    let next = self.peek().ok_or(Stop::Broken)?;
                    self.at += 1;
                    match next {
                        b'n' => text.push(b'\n'),
                        b'r' => text.push(b'\r'),
                        b't' => text.push(b'\t'),
                        b'b' => text.push(8),
                        b'f' => text.push(12),
                        b'\n' => {}
                        b'\r' => {
                            if self.peek() == Some(b'\n') {
                                self.at += 1;
                            }
                        }
                        b'0'..=b'7' => {
                            let mut code = u16::from(next - b'0');
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(digit @ b'0'..=b'7') => {
                                        code = code << 3 | u16::from(digit - b'0');
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            text.push(code as u8);
                        }
                        other => text.push(other),
                    }
                    continue;
                }
            }
            text.push(byte);
        }
    }

    /// Depois de `ID`: salta uma imagem que está no meio do conteúdo (8.9.7). O tamanho dela não vem escrito. Dá
    /// `false` se ela não acaba, ou se podia ter acabado antes.
    pub fn skip_image(&mut self, out: &mut Out<'_>) -> Result<bool, Stop> {
        let rest = self.data.get(self.at..).unwrap_or_default();
        let mut skipped = false;
        for at in 0..rest.len() {
            let after = rest.get(at + 2..).unwrap_or_default();
            if !rest.get(at..).is_some_and(|rest| rest.starts_with(b"EI"))
                || !after.first().is_none_or(|byte| is_space(*byte))
            {
                continue;
            }
            let before = at.checked_sub(1).and_then(|at| rest.get(at));
            // Cada vez que se espreita: podem ser milhões na mesma imagem.
            out.work(PEEKING)?;
            // Muitos não põem o espaço antes. Então só é o fim se o que vem depois forem operadores.
            if before.is_none_or(|byte| is_space(*byte)) || operators(after) {
                self.at += at + 2;
                return Ok(!skipped);
            }
            skipped = true;
        }
        self.at += rest.len();
        Ok(false)
    }
}

/// O que se espreita depois do fim de uma imagem: um dicionário de marcas pode ser comprido.
const PEEKING: usize = 512;

/// O que aqui começa é um operador com os seus valores, ou é o fim (anexo A).
fn operators(data: &[u8]) -> bool {
    const KNOWN: &str = "B B* BDC BI BMC BT BX CS DP Do EMC EX F G J K M MP Q RG S SC SCN W W* b b* c cm cs d d0 d1 f f* \
        g gs h i j k l m n q re rg ri s sc scn sh v w y \
        ET T* TD TJ TL Tc Td Tf Tj Tm Tr Ts Tw Tz ' \"";
    let mut lexer = Lexer::new(data.get(..PEEKING).unwrap_or(data), 0, false);
    for _ in 0..8 {
        match lexer.next() {
            Ok(None) => return true,
            Ok(Some(Object::Word(word))) => {
                let word = std::str::from_utf8(&word).unwrap_or_default();
                return KNOWN.split_ascii_whitespace().any(|known| known == word);
            }
            Ok(Some(_)) => {}
            Err(_) => return false,
        }
    }
    false
}

impl Lexer<'_> {
    /// O fim de linha a seguir a `stream`: quantos bytes são.
    pub fn end_of_line(&self) -> usize {
        match self.data.get(self.at..).unwrap_or_default() {
            [b'\r', b'\n', ..] => 2,
            [b'\r' | b'\n', ..] => 1,
            _ => 0,
        }
    }
}
