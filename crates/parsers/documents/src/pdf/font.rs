//! O que cada byte de um texto quer dizer (9.6 a 9.10): que letra é, e quanto ocupa.
//!
//! Uma letra que o ficheiro não diz qual é fica por dizer. Nunca se adivinha.

use std::{collections::BTreeMap, rc::Rc};

use super::VALUE;
use super::{
    file::Pdf,
    object::{Dict, Lexer, Object},
};
use crate::out::{Out, Stop};

/// O que um mapa pode ter. Uma fonte tem no máximo 65 536 letras.
const MAX_ENTRIES: usize = 70_000;
/// O texto de uma só letra, em UTF-16. Outro maior não é o de uma ligadura.
const MAX_LETTER: usize = 64;
/// Ler uma fonte custa, por pouco que ela diga: faz-se uma tabela com as letras.
const READING: usize = 16 << 10;
/// Um nome maior do que isto não é o de uma fonte.
const MAX_NAME: usize = 128;
/// Pôr uma letra no seu lugar custa mais do que ler o byte dela.
const GLYPH: usize = 4;
/// Os códigos têm um só byte.
const CODES: usize = 256;

/// Valores para intervalos de códigos, por ordem.
struct Ranges<T>(Vec<(u32, u32, T)>);

impl<T> Default for Ranges<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Ranges<T> {
    fn add(&mut self, low: u32, high: u32, value: T) -> Result<(), Stop> {
        if self.0.len() >= MAX_ENTRIES {
            return Err(Stop::Full);
        }
        if low <= high {
            self.0.push((low, high, value));
        }
        Ok(())
    }

    fn sort(&mut self) {
        self.0.sort_by_key(|(low, ..)| *low);
    }

    /// O valor, e a distância ao princípio do intervalo.
    fn get(&self, code: u32) -> Option<(&T, u32)> {
        let after = self.0.partition_point(|(low, ..)| *low <= code);
        let (low, high, value) = self.0.get(after.checked_sub(1)?)?;
        (code <= *high).then_some((value, code - low))
    }
}

/// Um mapa (9.7.5 e 9.10.3).
#[derive(Default)]
struct Map {
    /// Quantos bytes tem cada código: o tamanho, e o primeiro e o último dos que são assim.
    spaces: Vec<(usize, u32, u32)>,
    letters: Ranges<Rc<str>>,
    glyphs: Ranges<u32>,
}

fn code(bytes: &[u8]) -> u32 {
    let last = bytes
        .get(bytes.len().saturating_sub(4)..)
        .unwrap_or_default();
    last.iter()
        .fold(0, |code, byte| code << 8 | u32::from(*byte))
}

fn short(name: &[u8]) -> &[u8] {
    name.get(..MAX_NAME).unwrap_or(name)
}

fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|two| u16::from_be_bytes(*two));
    let letters = char::decode_utf16(units);
    letters
        .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

impl Map {
    fn read(data: &[u8], out: &mut Out<'_>) -> Result<Self, Stop> {
        let (mut map, mut lexer) = (Self::default(), Lexer::new(data, 0, false));
        let mut values: Vec<Object> = Vec::new();
        let text = |value: &Object| match value {
            Object::Text(text) => Some(Rc::clone(text)),
            _ => None,
        };
        // Um mapa estragado a meio ainda serve para as outras letras.
        while let Some(value) = lexer.next().unwrap_or_else(|_| {
            out.damaged = true;
            None
        }) {
            out.work(lexer.values * VALUE)?;
            let Object::Word(word) = &value else {
                if values.len() < MAX_ENTRIES {
                    values.push(value);
                }
                continue;
            };
            match &**word {
                b"endcodespacerange" => {
                    for two in values.as_chunks::<2>().0 {
                        if let [Object::Text(low), Object::Text(high)] = two
                            && (1..=4).contains(&low.len())
                            && map.spaces.len() < 256
                        {
                            map.spaces.push((low.len(), code(low), code(high)));
                        }
                    }
                }
                b"endbfchar" => {
                    for two in values.as_chunks::<2>().0 {
                        if let [Object::Text(from), Object::Text(to)] = two {
                            map.letter_at(code(from), code(from), to)?;
                        }
                    }
                }
                b"endbfrange" => {
                    for three in values.as_chunks::<3>().0 {
                        let [Object::Text(low), Object::Text(high), to] = three else {
                            continue;
                        };
                        let (low, high) = (code(low), code(high));
                        if let Some(to) = text(to) {
                            map.letter_at(low, high, &to)?;
                        }
                        for (at, to) in (low..=high).zip(to.array()) {
                            if let Some(to) = text(to) {
                                map.letter_at(at, at, &to)?;
                            }
                        }
                    }
                }
                b"endcidrange" => {
                    for three in values.as_chunks::<3>().0 {
                        if let [Object::Text(low), Object::Text(high), to] = three
                            && let Some(to) = to.whole()
                        {
                            map.glyphs.add(code(low), code(high), to)?;
                        }
                    }
                }
                b"endcidchar" => {
                    for two in values.as_chunks::<2>().0 {
                        if let [Object::Text(from), to] = two
                            && let Some(to) = to.whole()
                        {
                            map.glyphs.add(code(from), code(from), to)?;
                        }
                    }
                }
                _ => {}
            }
            values.clear();
        }
        out.work(data.len())?;
        map.letters.sort();
        map.glyphs.sort();
        Ok(map)
    }

    fn letter_at(&mut self, low: u32, high: u32, to: &[u8]) -> Result<(), Stop> {
        // Sem ela, fica por saber.
        if to.len() > MAX_LETTER {
            return Ok(());
        }
        self.letters.add(low, high, utf16(to).into())
    }

    /// A letra, ou as letras, deste código. Num intervalo, a última avança com ele.
    fn letter(&self, code: u32) -> Option<String> {
        let (letters, more) = self.letters.get(code)?;
        let mut letters = letters.to_string();
        if more > 0 {
            let last = u32::from(letters.pop()?);
            letters.push(char::from_u32(last.checked_add(more)?)?);
        }
        readable(&letters)
    }
}

/// As letras que se podem ler, ou `None`: um carácter de controlo ou de uso privado não diz que letra é. As que são
/// duas ou três numa só passam a ser as que são, para se encontrarem.
fn readable(letters: &str) -> Option<String> {
    let mut to = String::with_capacity(letters.len());
    for letter in letters.chars() {
        match letter {
            '\t' | '\n' | '\r' => to.push(' '),
            '\0'..'\u{20}' | '\u{7f}'..'\u{a0}' | '\u{fff0}'..='\u{ffff}' => return None,
            '\u{e000}'..='\u{f8ff}' | '\u{f0000}'.. => return None,
            '\u{fb00}' => to.push_str("ff"),
            '\u{fb01}' => to.push_str("fi"),
            '\u{fb02}' => to.push_str("fl"),
            '\u{fb03}' => to.push_str("ffi"),
            '\u{fb04}' => to.push_str("ffl"),
            letter => to.push(letter),
        }
    }
    (!to.is_empty()).then_some(to)
}

enum Codes {
    /// Um byte, com as letras de cada um. Vazio se não se sabe.
    Simple(Vec<String>),
    /// Dois bytes, ou os que o mapa disser.
    Wide {
        spaces: Vec<(usize, u32, u32)>,
        letters: Map,
        /// Os códigos já são UTF-16 (9.7.5.2, `UniGB-UTF16-H` e os parecidos).
        unicode: bool,
        glyphs: Option<Ranges<u32>>,
    },
}

pub struct Font {
    codes: Codes,
    widths: Ranges<f64>,
    usual: f64,
    pub vertical: bool,
}

/// O que se sabe de uma letra.
pub struct Glyph {
    /// Em milésimos do tamanho.
    pub width: f64,
    pub space: bool,
}

impl Font {
    /// A fonte de quem não a diz: nenhuma letra se conhece.
    pub fn unknown() -> Self {
        Self {
            codes: Codes::Simple(Vec::new()),
            widths: Ranges::default(),
            usual: 500.0,
            vertical: false,
        }
    }

    /// Mais ou menos o que ocupa na memória.
    pub fn size(&self) -> usize {
        let letters = match &self.codes {
            Codes::Simple(_) => CODES,
            Codes::Wide {
                letters, glyphs, ..
            } => letters.letters.0.len() + glyphs.as_ref().map_or(0, |glyphs| glyphs.0.len()),
        };
        1024 + 64 * (letters + self.widths.0.len())
    }

    /// O que custa procurar uma letra: um código compara-se com cada intervalo de tamanhos.
    pub fn cost(&self) -> usize {
        match &self.codes {
            Codes::Simple(_) => GLYPH,
            Codes::Wide { spaces, .. } => GLYPH + spaces.len(),
        }
    }

    pub fn read(pdf: &mut Pdf<'_>, dict: &Dict, out: &mut Out<'_>) -> Result<Self, Stop> {
        out.work(READING)?;
        let letters = match pdf.content(dict.get("ToUnicode"), out) {
            Ok(Some((_, data))) => Map::read(&data, out)?,
            Ok(None) => Map::default(),
            // A codificação ainda pode dizer que letras são.
            Err(Stop::Broken) => {
                out.damaged = true;
                Map::default()
            }
            Err(stop) => return Err(stop),
        };
        let kind = pdf.get(dict, "Subtype", out)?;
        if kind.name() == Some(b"Type0") {
            Self::composite(pdf, dict, letters, out)
        } else {
            Self::simple(pdf, dict, &letters, kind.name() == Some(b"Type3"), out)
        }
    }

    fn composite(
        pdf: &mut Pdf<'_>,
        dict: &Dict,
        letters: Map,
        out: &mut Out<'_>,
    ) -> Result<Self, Stop> {
        let encoding = dict.get("Encoding");
        let (mut spaces, mut glyphs, mut unicode, mut vertical) = (Vec::new(), None, false, false);
        if let Some((own, data)) = pdf.content(encoding, out)? {
            let map = Map::read(&data, out)?;
            vertical = own.get("WMode") == &Object::Int(1);
            (spaces, glyphs) = (map.spaces, Some(map.glyphs));
        } else if let Some(name) = pdf.follow(encoding, out)?.name() {
            let name = short(name);
            let wide = name
                .windows(5)
                .any(|part| part == b"UTF16" || part == b"UCS2-");
            unicode = name.starts_with(b"Uni") && wide;
            vertical = name.ends_with(b"-V");
            if !unicode && !name.starts_with(b"Identity") {
                spaces.clone_from(&letters.spaces);
            }
        }
        // Em vez de um mapa, alguns programas escrevem este nome: os códigos já são as letras.
        let named = pdf.get(dict, "ToUnicode", out)?;
        unicode |= named
            .name()
            .is_some_and(|name| name.starts_with(b"Identity"));
        let below = pdf.get(dict, "DescendantFonts", out)?;
        let below = match below.array().first() {
            Some(first) => pdf.follow(first, out)?,
            None => Object::Null,
        };
        let below = below.dict().cloned().unwrap_or_default();
        let usual = pdf.get(&below, "DW", out)?.number().unwrap_or(1000.0);
        let mut widths = Ranges::default();
        let all = pdf.get(&below, "W", out)?;
        // 9.7.4.3: `c [w w w]`, ou `do até w`.
        out.work(all.array().len())?;
        let mut all = all.array().iter();
        while let (Some(low), Some(second)) = (all.next(), all.next()) {
            let Some(low) = low.whole::<u32>() else { break };
            match pdf.follow(second, out)? {
                Object::Array(each) => {
                    for (at, width) in (low..).zip(each.iter()) {
                        widths.add(at, at, width.number().unwrap_or(usual))?;
                    }
                    out.work(each.len())?;
                }
                high => {
                    let Some((high, width)) = high.whole().zip(all.next()) else {
                        break;
                    };
                    widths.add(low, high, width.number().unwrap_or(usual))?;
                }
            }
        }
        widths.sort();
        let codes = Codes::Wide {
            spaces,
            letters,
            unicode,
            glyphs,
        };
        Ok(Self {
            codes,
            widths,
            usual,
            vertical,
        })
    }

    fn simple(
        pdf: &mut Pdf<'_>,
        dict: &Dict,
        map: &Map,
        drawn: bool,
        out: &mut Out<'_>,
    ) -> Result<Self, Stop> {
        let descriptor = pdf.get(dict, "FontDescriptor", out)?;
        let descriptor = descriptor.dict().cloned();
        let name = pdf.get(dict, "BaseFont", out)?;
        let name = short(name.name().unwrap_or_default());
        let has = |word: &[u8]| name.windows(word.len()).any(|part| part == word);
        // 9.6.6.1 e 9.8.2: numa fonte de símbolos, o byte não diz que letra é, diga ela o que disser.
        let own = name.split(|byte| *byte == b'+').next_back();
        let own = own.unwrap_or_default();
        let signs = has(b"Dingbats")
            || [&b"Symbol"[..], b"Wingdings", b"Webdings"]
                .iter()
                .any(|sign| own.starts_with(sign));
        let flags = descriptor
            .as_ref()
            .and_then(|own| own.get("Flags").whole::<i64>());
        // Uma que vem no ficheiro tem a sua própria codificação, que está dentro dela e não se lê.
        let inside = descriptor.as_ref().is_some_and(|own| {
            ["FontFile", "FontFile2", "FontFile3"]
                .iter()
                .any(|key| own.get(key) != &Object::Null)
        });
        let hidden =
            drawn || inside || flags.is_some_and(|flags| flags & 4 != 0 && flags & 32 == 0);
        let encoding = pdf.get(dict, "Encoding", out)?;
        let (base, changes) = match &encoding {
            Object::Dict(own) => (
                pdf.get(own, "BaseEncoding", out)?,
                pdf.get(own, "Differences", out)?,
            ),
            other => (other.clone(), Object::Null),
        };
        let base: Option<fn(u8) -> Option<char>> = match base.name() {
            // A que todos os leitores têm (D.6). Uma que venha no ficheiro pode ter outras letras.
            _ if name == b"Symbol" && !inside => Some(symbol),
            _ if signs => None,
            Some(b"WinAnsiEncoding") => Some(windows),
            Some(b"MacRomanEncoding") => Some(mac),
            Some(b"StandardEncoding") => Some(standard),
            // Outra, como a MacExpertEncoding, não se conhece.
            Some(_) => None,
            None if hidden => None,
            None => Some(standard),
        };
        let mut names: Vec<Option<&[u8]>> = vec![None; CODES];
        let mut at = 0_usize;
        out.work(changes.array().len())?;
        for change in changes.array() {
            match change {
                Object::Name(name) => {
                    if let Some(place) = names.get_mut(at) {
                        *place = Some(&**name);
                    }
                    at = at.saturating_add(1);
                }
                other => at = other.whole().unwrap_or(usize::MAX),
            }
        }
        // Um nome pode ser de muitas letras, e cada uma tem de se procurar.
        out.work(
            names
                .iter()
                .flatten()
                .map(|name| 8 * short(name).len())
                .sum(),
        )?;
        let known = names.iter().any(Option::is_some).then(known_names);
        let known = known.unwrap_or_default();
        let letters = (0..=u8::MAX).zip(&names).map(|(code, name)| {
            let own = || match name {
                Some(name) => glyph(name, &known),
                None => base.and_then(|base| base(code)).map(String::from),
            };
            let found = map.letter(code.into());
            found.or_else(|| readable(&own()?)).unwrap_or_default()
        });
        let letters: Vec<String> = letters.collect();

        let first = pdf.get(dict, "FirstChar", out)?.whole::<u32>().unwrap_or(0);
        let all = pdf.get(dict, "Widths", out)?;
        // Um Type 3 diz as larguras na sua própria medida (9.6.5).
        let matrix = pdf.get(dict, "FontMatrix", out)?;
        let scale = matrix.array().first().and_then(Object::number);
        let scale = scale
            .filter(|_| drawn)
            .map_or(1.0, |scale| scale.abs() * 1000.0);
        let mut widths = Ranges::default();
        for (at, width) in (first..).zip(all.array().iter().take(CODES)) {
            if let Some(width) = pdf.follow(width, out)?.number() {
                widths.add(at, at, width * scale)?;
            }
        }
        let missing = descriptor.and_then(|own| own.get("MissingWidth").number());
        let mut usual = missing.unwrap_or(0.0);
        if all.array().is_empty() {
            // As fontes que todos os leitores têm (9.6.2.2) não dizem as larguras.
            let known: Option<&[u16; 224]> = if has(b"Courier") {
                None
            } else if has(b"Times") {
                Some(&TIMES)
            } else {
                Some(&HELVETICA)
            };
            usual = 600.0;
            for (code, letters) in (0..).zip(&letters) {
                let place = letters.chars().next().and_then(|letter| {
                    (32..=u8::MAX).position(|byte| windows(byte) == Some(letter))
                });
                if let Some(width) = place.zip(known).and_then(|(at, known)| known.get(at)) {
                    widths.add(code, code, (*width).into())?;
                }
            }
        }
        widths.sort();
        let codes = Codes::Simple(letters);
        Ok(Self {
            codes,
            widths,
            usual,
            vertical: false,
        })
    }

    /// O próximo código do texto. Junta a letra a `to`, ou nada se não se sabe qual é.
    pub fn next(&self, text: &mut &[u8], to: &mut String) -> Option<Glyph> {
        let first = *text.first()?;
        let (length, code) = match &self.codes {
            Codes::Simple(letters) => {
                to.push_str(letters.get(usize::from(first)).map_or("", String::as_str));
                (1, u32::from(first))
            }
            Codes::Wide {
                spaces,
                letters,
                unicode,
                ..
            } => {
                let two = text.get(..2).unwrap_or(text);
                let found = spaces.iter().find_map(|(length, low, high)| {
                    let own = code(text.get(..*length)?);
                    (*low <= own && own <= *high).then_some((*length, own))
                });
                let (mut length, own) = found.unwrap_or((two.len(), code(two)));
                if let Some(letter) = letters.letter(own) {
                    to.push_str(&letter);
                } else if *unicode {
                    // Uma letra pode ocupar quatro bytes.
                    if (0xd800..0xdc00).contains(&own) && text.len() >= 4 {
                        length = 4;
                    }
                    let own = utf16(text.get(..length).unwrap_or_default());
                    to.push_str(&readable(&own).unwrap_or_default());
                }
                (length, own)
            }
        };
        *text = text.get(length..).unwrap_or_default();
        let glyph = match &self.codes {
            Codes::Wide {
                glyphs: Some(glyphs),
                ..
            } => glyphs
                .get(code)
                .map_or(0, |(glyph, more)| glyph.saturating_add(more)),
            _ => code,
        };
        Some(Glyph {
            width: self
                .widths
                .get(glyph)
                .map_or(self.usual, |(width, _)| *width),
            // 9.3.3: só um byte que seja 32.
            space: length == 1 && code == 32,
        })
    }
}

fn windows(byte: u8) -> Option<char> {
    match byte {
        ..32 | 127 => None,
        // D.2: é outro hífen, e não o que só se vê no fim de uma linha.
        173 => Some('-'),
        128..160 => WINDOWS.chars().nth((byte - 128).into()),
        _ => Some(byte.into()),
    }
}

fn mac(byte: u8) -> Option<char> {
    match byte {
        128.. => MAC.chars().nth((byte - 128).into()),
        _ => windows(byte),
    }
}

fn standard(byte: u8) -> Option<char> {
    match byte {
        b'\'' => Some('\u{2019}'),
        b'`' => Some('\u{2018}'),
        ..128 => windows(byte),
        128..0xa1 => None,
        _ => STANDARD
            .chars()
            .nth((byte - 0xa1).into())
            .filter(|letter| *letter != '\0'),
    }
}

fn symbol(byte: u8) -> Option<char> {
    let letter = SYMBOL.chars().nth(byte.checked_sub(32)?.into());
    letter.filter(|letter| *letter != '\0')
}

/// O nome de uma letra (Adobe Glyph List Specification, 2): `eacute`, `uni00E9`, `u1F600`, `f_i` ou `a.sc`.
fn glyph(name: &[u8], known: &BTreeMap<&str, u32>) -> Option<String> {
    let name = std::str::from_utf8(name.get(..=MAX_NAME).map_or(name, |_| b"")).ok()?;
    let name = name.split('.').next()?;
    let letter = |name: &str| {
        let mut letters = name.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            return letter.is_ascii().then(|| letter.to_string());
        }
        let point = |digits: &str| {
            let upper = digits
                .bytes()
                .all(|digit| matches!(digit, b'0'..=b'9' | b'A'..=b'F'));
            let code = upper.then(|| u32::from_str_radix(digits, 16).ok())??;
            char::from_u32(code)
        };
        if let Some(code) = known.get(name) {
            return char::from_u32(*code).map(String::from);
        }
        if let Some(digits) = name.strip_prefix("uni")
            && digits.len() >= 4
            && digits.len() % 4 == 0
        {
            let each = digits.as_bytes().chunks(4);
            return each
                .map(|four| point(std::str::from_utf8(four).ok()?))
                .collect();
        }
        let digits = name.strip_prefix('u')?;
        (4..=6)
            .contains(&digits.len())
            .then(|| point(digits))?
            .map(String::from)
    };
    // Cada pedaço é uma letra. Se não se sabe uma, não se diz nenhuma.
    name.split('_').map(letter).collect()
}

fn known_names() -> BTreeMap<&'static str, u32> {
    let mut words = NAMES.split_ascii_whitespace();
    let mut all = BTreeMap::new();
    while let Some((name, code)) = words.next().zip(words.next()) {
        all.insert(name, u32::from_str_radix(code, 16).unwrap_or_default());
    }
    all
}

/// Os nomes das letras latinas e gregas e dos sinais (ISO 32000-1, anexo D, e Adobe Glyph List), por ordem.
const NAMES: &str = "\
    AE c6 Aacute c1 Abreve 102 Acircumflex c2 Adieresis c4 Agrave c0 Alpha 391 Amacron 100 Aogonek 104 Aring c5 \
    Atilde c3 Beta 392 Cacute 106 Ccaron 10c Ccedilla c7 Ccircumflex 108 Cdotaccent 10a Chi 3a7 Dcaron 10e \
    Dcroat 110 Delta 2206 Eacute c9 Ebreve 114 Ecaron 11a Ecircumflex ca Edieresis cb Edotaccent 116 Egrave c8 \
    Emacron 112 Eng 14a Eogonek 118 Epsilon 395 Eta 397 Eth d0 Euro 20ac Gamma 393 Gbreve 11e Gcircumflex 11c \
    Gdotaccent 120 Hbar 126 Hcircumflex 124 IJ 132 Iacute cd Ibreve 12c Icircumflex ce Idieresis cf \
    Idotaccent 130 Igrave cc Imacron 12a Iogonek 12e Iota 399 Iotadieresis 3aa Itilde 128 Jcircumflex 134 \
    Kappa 39a Lacute 139 Lambda 39b Lcaron 13d Ldot 13f Lslash 141 Mu 39c Nacute 143 Ncaron 147 Ntilde d1 Nu 39d \
    OE 152 Oacute d3 Obreve 14e Ocircumflex d4 Odieresis d6 Ograve d2 Ohungarumlaut 150 Omacron 14c Omicron 39f \
    Oslash d8 Otilde d5 Phi 3a6 Pi 3a0 Psi 3a8 Racute 154 Rcaron 158 Rho 3a1 Sacute 15a Scaron 160 Scedilla 15e \
    Scircumflex 15c Sigma 3a3 Tau 3a4 Tbar 166 Tcaron 164 Theta 398 Thorn de Uacute da Ubreve 16c Ucircumflex db \
    Udieresis dc Ugrave d9 Uhungarumlaut 170 Umacron 16a Uogonek 172 Upsilon 3a5 Upsilondieresis 3ab Uring 16e \
    Utilde 168 Wcircumflex 174 Xi 39e Yacute dd Ycircumflex 176 Ydieresis 178 Zacute 179 Zcaron 17d \
    Zdotaccent 17b Zeta 396 aacute e1 abreve 103 acircumflex e2 acute b4 adieresis e4 ae e6 agrave e0 alpha 3b1 \
    alphatonos 3ac amacron 101 ampersand 26 aogonek 105 approxequal 2248 aring e5 asciicircum 5e asciitilde 7e \
    asterisk 2a at 40 atilde e3 backslash 5c bar 7c beta 3b2 braceleft 7b braceright 7d bracketleft 5b \
    bracketright 5d breve 2d8 brokenbar a6 bullet 2022 cacute 107 caron 2c7 ccaron 10d ccedilla e7 \
    ccircumflex 109 cdotaccent 10b cedilla b8 cent a2 chi 3c7 circumflex 2c6 colon 3a comma 2c copyright a9 \
    currency a4 dagger 2020 daggerdbl 2021 dcaron 10f dcroat 111 degree b0 delta 3b4 dieresis a8 divide f7 \
    dollar 24 dotaccent 2d9 dotlessi 131 eacute e9 ebreve 115 ecaron 11b ecircumflex ea edieresis eb \
    edotaccent 117 egrave e8 eight 38 ellipsis 2026 emacron 113 emdash 2014 endash 2013 eng 14b eogonek 119 \
    epsilon 3b5 epsilontonos 3ad equal 3d eta 3b7 etatonos 3ae eth f0 exclam 21 exclamdown a1 ff fb00 ffi fb03 \
    ffl fb04 fi fb01 five 35 fl fb02 florin 192 four 34 fraction 2044 franc 20a3 gamma 3b3 gbreve 11f \
    gcircumflex 11d gdotaccent 121 germandbls df grave 60 greater 3e greaterequal 2265 guillemotleft ab \
    guillemotright bb guilsinglleft 2039 guilsinglright 203a hbar 127 hcircumflex 125 hungarumlaut 2dd hyphen 2d \
    iacute ed ibreve 12d icircumflex ee idieresis ef igrave ec ij 133 imacron 12b infinity 221e integral 222b \
    iogonek 12f iota 3b9 iotatonos 3af itilde 129 jcircumflex 135 kappa 3ba kgreenlandic 138 lacute 13a \
    lambda 3bb lcaron 13e ldot 140 less 3c lessequal 2264 lira 20a4 logicalnot ac longs 17f lozenge 25ca \
    lslash 142 macron af minus 2212 mu b5 multiply d7 nacute 144 napostrophe 149 ncaron 148 nine 39 \
    notequal 2260 ntilde f1 nu 3bd numbersign 23 oacute f3 obreve 14f ocircumflex f4 odieresis f6 oe 153 \
    ogonek 2db ograve f2 ohungarumlaut 151 omacron 14d omega 3c9 omicron 3bf one 31 onehalf bd onequarter bc \
    ordfeminine aa ordmasculine ba oslash f8 otilde f5 paragraph b6 parenleft 28 parenright 29 partialdiff 2202 \
    percent 25 period 2e periodcentered b7 perthousand 2030 phi 3c6 pi 3c0 plus 2b plusminus b1 product 220f \
    psi 3c8 question 3f questiondown bf quotedbl 22 quotedblbase 201e quotedblleft 201c quotedblright 201d \
    quoteleft 2018 quoteright 2019 quotesinglbase 201a quotesingle 27 racute 155 radical 221a rcaron 159 \
    registered ae rho 3c1 ring 2da sacute 15b scaron 161 scedilla 15f scircumflex 15d section a7 semicolon 3b \
    seven 37 sigma 3c3 sigma1 3c2 six 36 slash 2f space 20 sterling a3 summation 2211 tau 3c4 tbar 167 \
    tcaron 165 theta 3b8 thorn fe three 33 threequarters be tilde 2dc trademark 2122 two 32 uacute fa ubreve 16d \
    ucircumflex fb udieresis fc ugrave f9 uhungarumlaut 171 umacron 16b underscore 5f uogonek 173 upsilon 3c5 \
    upsilondieresistonos 3b0 uring 16f utilde 169 wcircumflex 175 xi 3be yacute fd ycircumflex 177 ydieresis ff \
    yen a5 zacute 17a zcaron 17e zdotaccent 17c zero 30 zeta 3b6";
/// Os bytes 0x80 a 0xff do MacRomanEncoding.
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
/// Os bytes 0x80 a 0x9f do WinAnsiEncoding; os outros são os do Latin-1.
const WINDOWS: &str = "€•‚ƒ„…†‡ˆ‰Š‹Œ•Ž••‘’“”•–—˜™š›œ•žŸ";
/// Os bytes a partir de 0xa1 do StandardEncoding. Um NUL é nenhuma letra.
const STANDARD: &str = "¡¢£⁄¥ƒ§¤'“«‹›\0\0\0–†‡·\0¶•‚„”»…‰\0¿\0`´ˆ˜¯˘˙¨\0˚¸\0˝˛ˇ—\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0Æ\0ª\0\0\0\0ŁØŒº\0\0\0\0\0æ\0\0\0ı\0\0łøœß";
/// Os bytes a partir de 32 da fonte Symbol (D.6). Um NUL é um desenho, e não uma letra.
const SYMBOL: &str = " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_\0αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…\0\0↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊〈®©™∑\0\0\0\0\0\0\0\0\0\0\0〉∫⌠\0⌡\0\0\0\0\0\0\0\0\0\0";
/// As larguras da Helvetica (AFM da Adobe), dos bytes 32 a 255 do WinAnsiEncoding.
const HELVETICA: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
    350, 556, 350, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 350, 611, 350, 350,
    222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 350, 500, 667, 278, 333, 556,
    556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 584, 333, 333, 333, 556,
    537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667,
    667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722,
    722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278,
    278, 556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];
/// As larguras da Times-Roman (AFM da Adobe), dos bytes 32 a 255 do WinAnsiEncoding.
const TIMES: [u16; 224] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
    350, 500, 350, 333, 500, 444, 1000, 500, 500, 333, 1000, 556, 333, 889, 350, 611, 350, 350,
    333, 333, 444, 444, 350, 500, 1000, 333, 980, 389, 333, 722, 350, 444, 722, 250, 333, 500, 500,
    500, 500, 200, 500, 333, 760, 276, 500, 564, 333, 760, 333, 400, 564, 300, 300, 333, 500, 453,
    250, 333, 300, 310, 500, 750, 750, 750, 444, 722, 722, 722, 722, 722, 722, 889, 667, 611, 611,
    611, 611, 333, 333, 333, 333, 722, 722, 722, 722, 722, 722, 722, 564, 722, 722, 722, 722, 722,
    722, 556, 500, 444, 444, 444, 444, 444, 444, 667, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    500, 500, 500, 500, 500, 500, 500, 564, 500, 500, 500, 500, 500, 500, 500, 500,
];
