//! O texto de uma página, pela ordem em que ela o desenha (9.4). Os espaços e as linhas vêm de onde cada letra está,
//! porque um PDF pode não ter nenhum.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use super::VALUE;
use super::{
    file::Pdf,
    font::Font,
    object::{Dict, Lexer, Object, PEEKING},
};
use crate::out::{Out, Place, Stop};

/// Um pedaço de texto acaba na primeira linha depois disto.
const PIECE: usize = 16 << 10;
/// Um desenho dentro de outro, os estados por repor, e os valores antes de um operador (8.4.2 e C.2).
const MAX_DEPTH: usize = 8;
const MAX_STATES: usize = 64;
const MAX_VALUES: usize = 64;
/// O que as fontes que já se leram podem ocupar.
const MAX_FONTS: usize = 6 << 20;
/// O conteúdo da página e dos desenhos que estão abertos ao mesmo tempo.
const MAX_OPEN: usize = 12 << 20;
/// Afastadas mais do que isto, em partes do tamanho da letra, há um espaço entre duas; e a linha é outra.
const GAP: f64 = 0.18;
const LINE: f64 = 0.5;

/// Uma transformação (8.3.3).
#[derive(Clone, Copy)]
struct Matrix([f64; 6]);

impl Matrix {
    const SAME: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn then(self, next: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [m, n, o, p, q, r] = next.0;
        Self([
            a * m + b * o,
            a * n + b * p,
            c * m + d * o,
            c * n + d * p,
            e * m + f * o + q,
            e * n + f * p + r,
        ])
    }

    fn of(values: &[Object]) -> Option<Self> {
        let mut to = [0.0; 6];
        if values.len() != to.len() {
            return None;
        }
        for (to, value) in to.iter_mut().zip(values) {
            *to = value.number()?;
        }
        Some(Self(to))
    }
}

#[derive(Clone)]
struct State {
    matrix: Matrix,
    font: Rc<Font>,
    size: f64,
    letter_space: f64,
    word_space: f64,
    scale: f64,
    leading: f64,
    rise: f64,
}

/// O que se guarda de uma página para a outra.
#[derive(Default)]
pub struct Fonts {
    known: BTreeMap<u32, Rc<Font>>,
    /// Os estados com nome que não dizem a letra.
    none: BTreeSet<u32>,
    size: usize,
}

pub struct Writer<'p, 'f> {
    pub pdf: &'p mut Pdf<'f>,
    pub fonts: &'p mut Fonts,
    pub place: Place,
    text: String,
    /// Onde acabou a última letra.
    last: Option<(f64, f64)>,
    /// A última letra não se sabe qual é.
    unknown: bool,
    open: usize,
}

impl<'p, 'f> Writer<'p, 'f> {
    pub fn new(pdf: &'p mut Pdf<'f>, fonts: &'p mut Fonts, number: u32) -> Self {
        Self {
            pdf,
            fonts,
            place: Place {
                kind: "PAGE",
                part: Some(number),
                name: None,
            },
            text: String::new(),
            last: None,
            unknown: false,
            open: 0,
        }
    }

    fn state() -> State {
        State {
            matrix: Matrix::SAME,
            font: Rc::new(Font::unknown()),
            size: 0.0,
            letter_space: 0.0,
            word_space: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
        }
    }

    pub fn end(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        self.last = None;
        self.unknown = false;
        out.text(&self.place, std::mem::take(&mut self.text).as_bytes())
    }

    /// Os fluxos de uma página são um só conteúdo, cortado onde calhou (7.8.2).
    pub fn page(
        &mut self,
        contents: &Object,
        resources: &Dict,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let mut run = Run::new(resources, Self::state());
        let first = [contents.clone()];
        let whole = match contents {
            Object::Ref(_) => self.pdf.follow(contents, out)?,
            other => other.clone(),
        };
        let all = match &whole {
            Object::Array(all) => all.as_slice(),
            Object::Null => return Ok(()),
            _ => &first[..],
        };
        for one in all {
            match self.pdf.content(one, out) {
                Ok(Some((_, data))) => self.run(&data, &mut run, 0, out)?,
                Ok(None) => out.damaged = true,
                Err(Stop::Broken) => out.damaged = true,
                Err(stop) => return Err(stop),
            }
        }
        Ok(())
    }

    /// Um desenho com o seu próprio conteúdo (8.10), como o de um campo preenchido.
    pub fn form(
        &mut self,
        value: &Object,
        run: Option<(&Run, usize)>,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let depth = run.map_or(0, |(_, depth)| depth + 1);
        if depth > MAX_DEPTH {
            out.damaged = true;
            return Ok(());
        }
        // Só se descomprime o que for um desenho, e não uma imagem.
        let kind = self.pdf.follow(value, out)?;
        let kind = match kind.dict() {
            Some(dict) => self.pdf.get(dict, "Subtype", out)?,
            None => Object::Null,
        };
        if kind.name() != Some(b"Form") {
            // Não se sabe o que lá devia estar.
            out.damaged |= kind.name().is_none();
            return Ok(());
        }
        let (dict, data) = match self.pdf.content(value, out) {
            Ok(Some(found)) => found,
            Ok(None) | Err(Stop::Broken) => {
                out.damaged = true;
                return Ok(());
            }
            Err(stop) => return Err(stop),
        };
        let mut state = run.map_or_else(Self::state, |(run, _)| run.state.clone());
        let matrix = self.pdf.get(&dict, "Matrix", out)?;
        if let Some(matrix) = Matrix::of(matrix.array()) {
            state.matrix = matrix.then(state.matrix);
        }
        let own = self.pdf.get(&dict, "Resources", out)?;
        let outer = run.map(|(run, _)| run.resources.clone());
        let resources = own.dict().cloned().or(outer).unwrap_or_default();
        self.run(&data, &mut Run::new(&resources, state), depth, out)
    }

    /// Junta à página o que está fora do conteúdo dela, e diz se é o mesmo que `known`. Se for e se vai dizer de outra
    /// maneira (`twice`), não se junta.
    pub fn capture(
        &mut self,
        look: &Object,
        known: &str,
        twice: bool,
        out: &mut Out<'_>,
    ) -> Result<bool, Stop> {
        let (from, last, unknown) = (self.text.len(), self.last, self.unknown);
        self.form(look, None, out)?;
        // Se era tanto que já saiu, não se sabe.
        let shown = self.text.get(from..).unwrap_or_default();
        out.work(shown.len() + known.len())?;
        let same = shown.split_whitespace().eq(known.split_whitespace());
        if same && twice && self.text.len() > from {
            self.text.truncate(from);
            (self.last, self.unknown) = (last, unknown);
        }
        Ok(same)
    }

    fn run(
        &mut self,
        data: &[u8],
        run: &mut Run,
        depth: usize,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        if self.open + data.len() > MAX_OPEN {
            out.cut = true;
            return Ok(());
        }
        self.open += data.len();
        let result = self.operators(data, run, depth, out);
        self.open -= data.len();
        result
    }

    fn operators(
        &mut self,
        data: &[u8],
        run: &mut Run,
        depth: usize,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let mut lexer = Lexer::new(data, 0, false);
        loop {
            let value = lexer.next();
            out.work(lexer.values * VALUE)?;
            let value = match value {
                Ok(Some(value)) => value,
                Ok(None) => return Ok(()),
                Err(_) => {
                    out.damaged = true;
                    return Ok(());
                }
            };
            let Object::Word(word) = value else {
                if run.values.len() < MAX_VALUES {
                    run.values.push(value);
                }
                continue;
            };
            let values = std::mem::take(&mut run.values);
            if *word == *b"ID" {
                // O que se saltou a mais ficou por ler.
                out.damaged |= !lexer.skip_image();
                out.work(lexer.values * PEEKING)?;
            } else {
                self.operator(&word, &values, run, depth, out)?;
            }
            // A memória volta a servir.
            run.values = values;
            run.values.clear();
        }
    }

    fn operator(
        &mut self,
        word: &[u8],
        values: &[Object],
        run: &mut Run,
        depth: usize,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let number = |at: usize| values.get(at).and_then(Object::number).unwrap_or(0.0);
        let state = &mut run.state;
        match word {
            b"q" if run.saved.len() < MAX_STATES => run.saved.push(state.clone()),
            b"q" => run.lost += 1,
            // O estado que este repõe não se guardou: os outros são de outros.
            b"Q" if run.lost > 0 => (run.lost, out.damaged) = (run.lost - 1, true),
            b"Q" => {
                if let Some(saved) = run.saved.pop() {
                    *state = saved;
                }
            }
            b"cm" => {
                if let Some(matrix) = Matrix::of(values) {
                    state.matrix = matrix.then(state.matrix);
                }
            }
            b"BT" => (run.text, run.line) = (Matrix::SAME, Matrix::SAME),
            b"Tc" => state.letter_space = number(0),
            b"Tw" => state.word_space = number(0),
            b"Tz" => state.scale = number(0) / 100.0,
            b"TL" => state.leading = number(0),
            b"Ts" => state.rise = number(0),
            b"Tf" => {
                let name = values.first().and_then(Object::name).unwrap_or_default();
                let size = number(1);
                let font = self.font(name, run, out)?;
                (run.state.font, run.state.size) = (font, size);
            }
            b"gs" => {
                let name = values.first().and_then(Object::name).unwrap_or_default();
                self.look(name, run, out)?;
            }
            b"Tm" => {
                if let Some(matrix) = Matrix::of(values) {
                    (run.text, run.line) = (matrix, matrix);
                }
            }
            b"Td" => run.next_line(number(0), number(1)),
            b"TD" => {
                state.leading = -number(1);
                run.next_line(number(0), number(1));
            }
            b"T*" => run.next_line(0.0, -run.state.leading),
            b"Tj" => self.show(values.first(), run, out)?,
            b"'" => {
                run.next_line(0.0, -run.state.leading);
                self.show(values.first(), run, out)?;
            }
            b"\"" => {
                (state.word_space, state.letter_space) = (number(0), number(1));
                run.next_line(0.0, -run.state.leading);
                self.show(values.get(2), run, out)?;
            }
            b"TJ" => {
                for one in values.first().map_or(&[][..], Object::array) {
                    if let Some(back) = one.number() {
                        run.advance(-back / 1000.0 * run.state.size);
                    } else {
                        self.show(Some(one), run, out)?;
                    }
                }
            }
            b"Do" => {
                let name = values.first().and_then(Object::name).unwrap_or_default();
                let forms = match &run.forms {
                    Some(forms) => forms.clone(),
                    None => self.pdf.get(&run.resources, "XObject", out)?,
                };
                let form = forms.dict().and_then(|forms| forms.0.get(name)).cloned();
                run.forms = Some(forms);
                match form {
                    Some(form) => self.form(&form, Some((run, depth)), out)?,
                    None => out.damaged = true,
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn font(&mut self, name: &[u8], run: &mut Run, out: &mut Out<'_>) -> Result<Rc<Font>, Stop> {
        let fonts = match &run.fonts {
            Some(fonts) => fonts.clone(),
            None => self.pdf.get(&run.resources, "Font", out)?,
        };
        let value = fonts.dict().and_then(|fonts| fonts.0.get(name)).cloned();
        run.fonts = Some(fonts);
        self.load(value, out)
    }

    /// A letra também se pode escolher num estado com nome (8.4.5).
    fn look(&mut self, name: &[u8], run: &mut Run, out: &mut Out<'_>) -> Result<(), Stop> {
        let looks = match &run.looks {
            Some(looks) => looks.clone(),
            None => self.pdf.get(&run.resources, "ExtGState", out)?,
        };
        let look = looks.dict().and_then(|looks| looks.0.get(name)).cloned();
        run.looks = Some(looks);
        let number = match &look {
            Some(Object::Ref(number)) => Some(*number),
            _ => None,
        };
        // Quase nenhum a diz, e um desenho pode ter milhares.
        if number.is_some_and(|number| self.fonts.none.contains(&number)) {
            return Ok(());
        }
        let look = self.pdf.follow(&look.unwrap_or(Object::Null), out)?;
        let font = match look.dict() {
            Some(look) => self.pdf.get(look, "Font", out)?,
            None => Object::Null,
        };
        if let [font, size] = font.array() {
            let size = size.number().unwrap_or(0.0);
            (run.state.font, run.state.size) = (self.load(Some(font.clone()), out)?, size);
        } else if let Some(number) = number {
            self.fonts.none.insert(number);
        }
        Ok(())
    }

    fn load(&mut self, value: Option<Object>, out: &mut Out<'_>) -> Result<Rc<Font>, Stop> {
        let number = match value {
            Some(Object::Ref(number)) => Some(number),
            _ => None,
        };
        if let Some(font) = number.and_then(|number| self.fonts.known.get(&number)) {
            return Ok(Rc::clone(font));
        }
        let dict = self.pdf.follow(&value.unwrap_or(Object::Null), out)?;
        let font = match dict.dict().map(|dict| Font::read(self.pdf, dict, out)) {
            Some(Err(Stop::Broken)) | None => {
                out.damaged = true;
                Font::unknown()
            }
            Some(font) => font?,
        };
        let font = Rc::new(font);
        if let Some(number) = number {
            self.fonts.size += font.size();
            if self.fonts.size > MAX_FONTS {
                self.fonts.known.clear();
                self.fonts.size = font.size();
            }
            self.fonts.known.insert(number, Rc::clone(&font));
        }
        Ok(font)
    }

    fn show(
        &mut self,
        text: Option<&Object>,
        run: &mut Run,
        out: &mut Out<'_>,
    ) -> Result<(), Stop> {
        let Some(Object::Text(text)) = text else {
            return Ok(());
        };
        let font = Rc::clone(&run.state.font);
        out.work(text.len() * font.cost())?;
        let (mut rest, mut letters) = (&**text, String::new());
        loop {
            letters.clear();
            let Some(glyph) = font.next(&mut rest, &mut letters) else {
                return Ok(());
            };
            let known = !letters.is_empty();
            if !known {
                // O que não se sabe diz-se uma vez, por muitas letras que seja.
                out.damaged = true;
                letters.push(char::REPLACEMENT_CHARACTER);
            }
            self.separate(&letters, run);
            if known || !self.unknown || self.text.ends_with(char::is_whitespace) {
                self.text.push_str(&letters);
            }
            self.unknown = !known;
            let state = &run.state;
            let mut size = glyph.width / 1000.0 * state.size + state.letter_space;
            if glyph.space {
                size += state.word_space;
            }
            run.advance(size);
            self.last = Some(run.point());
            if self.text.len() >= 4 * PIECE {
                self.flush(out)?;
            }
        }
    }

    fn flush(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        let result = out.text(&self.place, self.text.as_bytes());
        self.text.clear();
        result
    }

    /// Um espaço ou uma linha nova, conforme o sítio da próxima letra.
    fn separate(&mut self, next: &str, run: &Run) {
        let Some((from_x, from_y)) = self.last else {
            return;
        };
        let (x, y) = run.point();
        let (along, across) = run.measure(x - from_x, y - from_y);
        let new = if across.abs() > LINE || along < -1.0 {
            '\n'
        } else if along > GAP {
            ' '
        } else {
            return;
        };
        let spaced = self.text.ends_with(char::is_whitespace);
        if new == '\n' && !self.text.ends_with('\n')
            || !spaced && !next.starts_with(char::is_whitespace)
        {
            self.text.push(new);
        }
    }
}

/// Um conteúdo a meio.
pub struct Run {
    resources: Dict,
    /// Os recursos que já se procuraram.
    fonts: Option<Object>,
    forms: Option<Object>,
    looks: Option<Object>,
    state: State,
    saved: Vec<State>,
    /// Quantos estados não couberam.
    lost: usize,
    text: Matrix,
    line: Matrix,
    values: Vec<Object>,
}

impl Run {
    fn new(resources: &Dict, state: State) -> Self {
        Self {
            resources: resources.clone(),
            fonts: None,
            forms: None,
            looks: None,
            state,
            saved: Vec::new(),
            lost: 0,
            text: Matrix::SAME,
            line: Matrix::SAME,
            values: Vec::new(),
        }
    }

    fn next_line(&mut self, x: f64, y: f64) {
        self.line = Matrix([1.0, 0.0, 0.0, 1.0, x, y]).then(self.line);
        self.text = self.line;
    }

    /// Avança na linha, ou para baixo se se escreve assim (9.7.4.3).
    fn advance(&mut self, size: f64) {
        let (x, y) = if self.state.font.vertical {
            (0.0, -size.abs())
        } else {
            (size * self.state.scale, 0.0)
        };
        self.text = Matrix([1.0, 0.0, 0.0, 1.0, x, y]).then(self.text);
    }

    /// Onde está a próxima letra, na página.
    fn point(&self) -> (f64, f64) {
        let [.., x, y] = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, self.state.rise])
            .then(self.text)
            .then(self.state.matrix)
            .0;
        (x, y)
    }

    /// Uma distância na página, ao longo da linha e através dela, em tamanhos da letra.
    fn measure(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, ..] = self.text.then(self.state.matrix).0;
        let ((a, b), (c, d)) = if self.state.font.vertical {
            ((-c, -d), (a, b))
        } else {
            ((a, b), (c, d))
        };
        let size = self.state.size.abs();
        let (wide, high) = (a.hypot(b) * size, c.hypot(d) * size);
        if !(wide > 0.0 && high > 0.0) {
            return (0.0, 0.0);
        }
        let length = a.hypot(b);
        let along = (x * a + y * b) / length;
        let across = (y * a - x * b) / length;
        (along / high, across / high)
    }
}
