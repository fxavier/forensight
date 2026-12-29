//! Texto em páginas: partir linhas, mudar de página e escolher o tipo de letra de cada carácter.
//!
//! ponytail: uma letra de cada vez, da esquerda para a direita, e só com o latim, o grego, o cirílico e os emojis. Do que
//! não se sabe desenhar, como o árabe ou o chinês, mostra-se o código. Se aparecerem muitos casos com outras escritas,
//! junta-se o tipo de letra delas e o harfrust.

use krilla::{
    Document, SerializeSettings,
    color::rgb,
    geom::{PathBuilder, Point, Rect},
    metadata::Metadata,
    page::PageSettings,
    paint::Fill,
    surface::Surface,
    text::{Font, GlyphId, KrillaGlyph},
};
use skrifa::{
    FontRef, MetadataProvider as _,
    charmap::Charmap,
    instance::{LocationRef, Size},
    metrics::GlyphMetrics,
};

use crate::NotRendered;

const FONTS: [&[u8]; 3] = [
    include_bytes!("../fonts/NotoSans-Regular.ttf"),
    include_bytes!("../fonts/NotoSans-Bold.ttf"),
    include_bytes!("../fonts/NotoEmoji.ttf"),
];
const REGULAR: usize = 0;
const BOLD: usize = 1;
const EMOJI: usize = 2;

/// A4, em pontos.
const PAGE: (f32, f32) = (595.0, 842.0);
const MARGIN: f32 = 50.0;
const BOTTOM: f32 = PAGE.1 - 62.0;
/// Caracteres de um texto. Do que não cabe, diz-se que está no ficheiro de referência.
const LONGEST: usize = 20_000;
const INDENT: f32 = 12.0;
/// Quanto a continuação de um valor fica mais para dentro do que o nome dele. É o que separa o que o programa diz de
/// um texto do telefone que o imite.
const HANG: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Title,
    Heading,
    Strong,
    Body,
    Small,
}

impl Style {
    const fn size(self) -> f32 {
        match self {
            Self::Title => 18.0,
            Self::Heading => 13.0,
            Self::Strong | Self::Body => 9.5,
            Self::Small => 8.0,
        }
    }

    const fn face(self) -> usize {
        match self {
            Self::Title | Self::Heading | Self::Strong => BOLD,
            Self::Body | Self::Small => REGULAR,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Black,
    Grey,
    Red,
}

impl Color {
    fn fill(self) -> Fill {
        let color = match self {
            Self::Black => rgb::Color::new(0, 0, 0),
            Self::Grey => rgb::Color::new(90, 90, 90),
            Self::Red => rgb::Color::new(160, 20, 20),
        };
        Fill {
            paint: color.into(),
            ..Fill::default()
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Letter {
    char: char,
    face: usize,
    glyph: u32,
    /// Com o tamanho 1.
    width: f32,
}

enum Item {
    Text {
        x: f32,
        y: f32,
        size: f32,
        color: Color,
        letters: Vec<Letter>,
    },
    Bar {
        x: f32,
        top: f32,
        bottom: f32,
        color: Color,
    },
}

struct Face {
    font: Font,
    map: Charmap<'static>,
    metrics: GlyphMetrics<'static>,
}

pub struct Layout {
    faces: Vec<Face>,
    pages: Vec<Vec<Item>>,
    y: f32,
    indent: f32,
    footer: String,
    /// Uma barra ao lado de tudo o que se escreve, até a mudarem.
    bar: Option<Color>,
}

impl Layout {
    pub fn new() -> Result<Self, NotRendered> {
        let faces = FONTS.map(|data| {
            let font = FontRef::new(data).ok()?;
            Some(Face {
                font: Font::new(data.into(), 0)?,
                map: font.charmap(),
                metrics: font.glyph_metrics(Size::new(1.0), LocationRef::default()),
            })
        });
        let faces: Option<_> = faces.into_iter().collect();
        Ok(Self {
            faces: faces.ok_or(NotRendered)?,
            pages: vec![Vec::new()],
            y: MARGIN,
            indent: 0.0,
            footer: String::new(),
            bar: None,
        })
    }

    pub fn footer(&mut self, text: String) {
        self.footer = text;
    }

    pub fn space(&mut self, height: f32) {
        self.y += height;
    }

    /// Muda de página se não couber isto, para um título não ficar sozinho no fim de uma.
    pub fn keep(&mut self, height: f32) {
        if self.y + height > BOTTOM {
            self.pages.push(Vec::new());
            self.y = MARGIN;
        }
    }

    /// O que se escrever a seguir fica mais para dentro, com uma barra ao lado.
    pub fn enter(&mut self, bar: Option<Color>) {
        self.indent = INDENT;
        self.bar = bar;
    }

    pub fn leave(&mut self) {
        self.indent = 0.0;
        self.bar = None;
    }

    /// O que o próprio programa diz. O que vem de fora vai em [`Self::labelled`] ou [`Self::written`].
    pub fn text(&mut self, style: Style, color: Color, text: &str) {
        let letters = self.letters(style.face(), text);
        self.put(style, color, &letters, 0.0);
    }

    /// Um nome a negro, que é do programa, e o que ele tem, que pode vir de fora: nunca a negro, e sempre mais para
    /// dentro. Uma mudança de linha mostra o seu código.
    pub fn labelled(&mut self, style: Style, color: Color, label: &str, text: &str) {
        self.value(style, color, label, text, false);
    }

    /// O mesmo para um texto que uma pessoa escreveu, com as suas mudanças de linha.
    pub fn written(&mut self, style: Style, color: Color, label: &str, text: &str) {
        self.value(style, color, label, text, true);
    }

    fn value(&mut self, style: Style, color: Color, label: &str, text: &str, breaks: bool) {
        let (text, rest) = match text.char_indices().nth(LONGEST) {
            Some((end, _)) => (text.get(..end).unwrap_or_default(), true),
            None => (text, false),
        };
        let mut letters = self.letters(BOLD, label);
        letters.extend(self.letters(BOLD, " "));
        let value = self.letters(REGULAR, text);
        for letter in value {
            if letter.char == '\n' && !breaks {
                letters.extend(self.code(REGULAR, letter.char));
            } else {
                letters.push(letter);
            }
        }
        self.put(style, color, &letters, HANG);
        if rest {
            let rest = "O resto do texto de cima está no ficheiro de referência.";
            self.text(Style::Small, Color::Red, rest);
        }
    }

    fn put(&mut self, style: Style, color: Color, letters: &[Letter], hang: f32) {
        let size = style.size();
        let height = size * 1.4;
        let start = MARGIN + self.indent;
        let width = (PAGE.0 - MARGIN - start) / size;
        let lines = lines(letters, width, width - hang / size);
        for (index, line) in lines.into_iter().enumerate() {
            let x = if index == 0 { start } else { start + hang };
            self.keep(height);
            let top = self.y;
            self.y += height;
            let bar = self.bar.map(|color| Item::Bar {
                x: MARGIN + 3.0,
                top,
                bottom: self.y,
                color,
            });
            let item = Item::Text {
                x,
                y: top + size * 1.1,
                size,
                color,
                letters: line.to_vec(),
            };
            if let Some(page) = self.pages.last_mut() {
                page.extend(bar);
                page.push(item);
            }
        }
    }

    fn letter(&self, face: usize, char: char) -> Option<Letter> {
        [face, EMOJI].into_iter().find_map(|index| {
            let face = self.faces.get(index)?;
            let glyph = face.map.map(char)?;
            Some(Letter {
                char,
                face: index,
                glyph: glyph.to_u32(),
                width: face.metrics.advance_width(glyph)?,
            })
        })
    }

    /// Cada carácter como se desenha. O que não se vê, ou não se sabe desenhar, mostra o seu código: podia estar lá
    /// para enganar quem lê.
    fn letters(&self, face: usize, text: &str) -> Vec<Letter> {
        let mut letters: Vec<Letter> = Vec::new();
        let mut chars = text.chars().peekable();
        while let Some(char) = chars.next() {
            let after_emoji = letters.last().is_some_and(|last| last.face == EMOJI);
            let char = match char {
                // Só dizem a cor de um emoji, ou juntam vários num.
                '\u{fe0e}' | '\u{fe0f}' | '\u{200d}' if after_emoji => continue,
                '\r' if chars.peek() == Some(&'\n') => continue,
                '\n' => {
                    letters.push(Letter {
                        char,
                        face,
                        glyph: 0,
                        width: 0.0,
                    });
                    continue;
                }
                '\t' | '\u{a0}' | '\u{202f}' => ' ',
                other => other,
            };
            match self.letter(face, char).filter(|_| !is_hidden(char)) {
                Some(letter) => letters.push(letter),
                None => letters.extend(self.code(face, char)),
            }
        }
        letters
    }

    fn code(&self, face: usize, char: char) -> Vec<Letter> {
        let code = format!("[U+{:04X}]", u32::from(char));
        let code = code.chars().filter_map(|char| self.letter(face, char));
        code.collect()
    }

    /// As linhas que começam no sítio das do programa. Só estas podem parecer dele.
    #[cfg(test)]
    pub fn first_lines(&self) -> Vec<String> {
        let items = self.pages.iter().flatten();
        let lines = items.filter_map(|item| match item {
            Item::Text { x, letters, .. } if *x <= MARGIN + INDENT => {
                Some(letters.iter().map(|letter| letter.char).collect())
            }
            _ => None,
        });
        lines.collect()
    }

    /// O que está a negro, linha a linha.
    #[cfg(test)]
    pub fn bold(&self) -> Vec<String> {
        let items = self.pages.iter().flatten();
        let lines = items.filter_map(|item| match item {
            Item::Text { letters, .. } => {
                let bold = letters.iter().filter(|letter| letter.face == BOLD);
                Some(bold.map(|letter| letter.char).collect())
            }
            Item::Bar { .. } => None,
        });
        lines.collect()
    }

    /// O que está escrito, com um espaço entre linhas.
    #[cfg(test)]
    pub fn plain(&self) -> String {
        let mut all = String::new();
        for item in self.pages.iter().flatten() {
            if let Item::Text { letters, .. } = item {
                all.extend(letters.iter().map(|letter| letter.char));
                if !all.ends_with(' ') {
                    all.push(' ');
                }
            }
        }
        all
    }

    pub fn finish(self, title: &str, description: &str) -> Result<Vec<u8>, NotRendered> {
        let mut document = Document::new_with(SerializeSettings::default());
        document.set_metadata(
            Metadata::new()
                .title(title.to_owned())
                .description(description.to_owned())
                .language("pt".to_owned())
                .creator("ForenSight".to_owned()),
        );
        let total = self.pages.len();
        let settings = PageSettings::from_wh(PAGE.0, PAGE.1).ok_or(NotRendered)?;
        for (index, items) in self.pages.iter().enumerate() {
            let mut page = document.start_page_with(settings.clone());
            let mut surface = page.surface();
            for item in items {
                self.draw(&mut surface, item);
            }
            let size = 7.0;
            let number = format!("Página {} de {total}", index + 1);
            for (y, text) in [(PAGE.1 - 42.0, &self.footer), (PAGE.1 - 30.0, &number)] {
                let letters = self.letters(REGULAR, text);
                // O nome do ficheiro e o hash cabem numa linha.
                let line = lines(&letters, (PAGE.0 - 2.0 * MARGIN) / size, 1.0);
                let item = Item::Text {
                    x: MARGIN,
                    y,
                    size,
                    color: Color::Grey,
                    letters: line.first().map(|line| line.to_vec()).unwrap_or_default(),
                };
                self.draw(&mut surface, &item);
            }
            surface.finish();
            page.finish();
        }
        document.finish().map_err(|_| NotRendered)
    }

    fn draw(&self, surface: &mut Surface<'_>, item: &Item) {
        match item {
            Item::Bar {
                x,
                top,
                bottom,
                color,
            } => {
                let mut path = PathBuilder::new();
                if let Some(rect) = Rect::from_ltrb(*x, *top, x + 2.0, *bottom) {
                    path.push_rect(rect);
                }
                if let Some(path) = path.finish() {
                    surface.set_fill(Some(color.fill()));
                    surface.draw_path(&path);
                }
            }
            Item::Text {
                x,
                y,
                size,
                color,
                letters,
            } => {
                surface.set_fill(Some(color.fill()));
                let mut x = *x;
                for run in letters.chunk_by(|one, next| one.face == next.face) {
                    let mut text = String::new();
                    let mut glyphs = Vec::with_capacity(run.len());
                    let start = x;
                    for letter in run {
                        let from = text.len();
                        text.push(letter.char);
                        let id = GlyphId::new(letter.glyph);
                        let range = from..text.len();
                        glyphs.push(KrillaGlyph::new(
                            id,
                            letter.width,
                            0.0,
                            0.0,
                            0.0,
                            range,
                            None,
                        ));
                        x += letter.width * size;
                    }
                    let face = run.first().and_then(|letter| self.faces.get(letter.face));
                    if let Some(face) = face {
                        let start = Point::from_xy(start, *y);
                        surface.draw_glyphs(start, &glyphs, face.font.clone(), &text, *size, false);
                    }
                }
            }
        }
    }
}

/// Não se veem, ou mudam a ordem do que está à volta.
#[must_use]
pub fn is_hidden(char: char) -> bool {
    char.is_control()
        || matches!(char,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// Parte em linhas, a primeira até `width` e as outras até `later_width`, de preferência num espaço. Um texto vazio é uma linha vazia.
fn lines(letters: &[Letter], width: f32, later_width: f32) -> Vec<&[Letter]> {
    let mut found = Vec::new();
    for paragraph in letters.split(|letter| letter.char == '\n') {
        let mut rest = paragraph;
        loop {
            let width = if found.is_empty() { width } else { later_width };
            let mut used = 0.0;
            let mut space = None;
            let mut end = rest.len();
            for (index, letter) in rest.iter().enumerate() {
                used += letter.width;
                // Um acento à parte tem largura zero, e nunca fica separado da sua letra.
                if used > width && index > 0 && letter.char != ' ' && letter.width > 0.0 {
                    end = space.map_or(index, |space: usize| space + 1);
                    break;
                }
                if letter.char == ' ' {
                    space = Some(index);
                }
            }
            let (line, later) = rest.split_at_checked(end).unwrap_or((rest, &[]));
            found.push(line);
            if later.is_empty() {
                break;
            }
            rest = later;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        let layout = Layout::new().unwrap();
        let letters = layout.letters(REGULAR, text);
        letters.iter().map(|letter| letter.char).collect()
    }

    /// PDF-002: o que não se vê, ou não se sabe desenhar, nunca desaparece em silêncio.
    #[test]
    fn what_cannot_be_drawn_shows_its_code() {
        assert_eq!(shown("Olá, amanhã 👍 às 10ª"), "Olá, amanhã 👍 às 10ª");
        assert_eq!(shown("❤\u{fe0f}"), "❤");
        assert_eq!(shown("a\u{202e}b"), "a[U+202E]b");
        assert_eq!(shown("a\u{200b}b\u{0}"), "a[U+200B]b[U+0000]");
        assert_eq!(shown("a\u{200d}b"), "a[U+200D]b");
        assert_eq!(shown("a\r\nb\rc"), "a\nb[U+000D]c");
        assert_eq!(shown("中"), "[U+4E2D]");
        assert_eq!(shown("سلام").matches("[U+").count(), 4);
    }

    #[test]
    fn a_line_is_never_wider_than_the_page_and_loses_nothing() {
        let layout = Layout::new().unwrap();
        for text in [
            "Uma frase comum, com palavras de vários tamanhos, que não cabe numa linha só.",
            &"x".repeat(500),
            "a\n\nb",
            "",
        ] {
            let letters = layout.letters(REGULAR, text);
            let lines = lines(&letters, 10.0, 10.0);
            for line in &lines {
                let ink: f32 = line
                    .iter()
                    .rev()
                    .skip_while(|letter| letter.char == ' ')
                    .map(|letter| letter.width)
                    .sum();
                assert!(ink <= 10.0, "{text}");
            }
            let all: String = lines.concat().iter().map(|letter| letter.char).collect();
            assert_eq!(all, text.replace('\n', ""));
        }
    }
}
