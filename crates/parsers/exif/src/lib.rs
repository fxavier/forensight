//! Leitor de EXIF, em JPEG, HEIF (o HEIC do iPhone e o AVIF), PNG, WebP e TIFF (também o DNG).
//!
//! Lê bytes hostis, de muitas imagens de cada vez: nada aqui confia num tamanho nem numa posição, e uma
//! imagem estragada nunca impede de ler as outras. Só se lê o que o EXIF diz, tal como lá está: o que
//! isso quer dizer é com quem o recebe.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod container;
mod names;
mod tiff;

use std::borrow::Cow;

use parser_api::ReadAt;
use parser_sqlite::{Meta, Origin, Sink, Summary, Table, Value, Warn};

/// Uma linha por imagem, e uma por campo do EXIF. `image` é o número da imagem, a partir de 1. `state` é
/// `READ`, `PARTIAL`, `UNKNOWN` (não é uma imagem que se saiba ler) ou `UNREADABLE`. `block` é 1 no EXIF da
/// imagem; os outros, se houver, são de imagens que vêm dentro dela, e não se misturam com esse.
pub const IMAGES: (&str, [&str; 4]) = ("images", ["image", "format", "tags", "state"]);
pub const TAGS: (&str, [&str; 6]) = ("exif", ["image", "block", "group", "tag", "name", "value"]);

const IMAGES_TABLE: u32 = 0;
const TAGS_TABLE: u32 = 1;

/// Porque não se leu tudo de uma imagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Não se conseguiu ler o ficheiro: a culpa não é do que lá está.
    Unreadable,
    /// Está cortado, ou diz coisas impossíveis.
    Broken,
    /// Não é de nenhum dos formatos conhecidos.
    Unknown,
    /// Tem mais do que uma imagem a sério teria.
    TooMuch,
}

impl Fault {
    const fn warning(self) -> Warn {
        match self {
            Self::Unreadable => Warn::ImageUnreadable,
            Self::Broken => Warn::ImageBroken,
            Self::Unknown => Warn::ImageUnknown,
            Self::TooMuch => Warn::BudgetExhausted,
        }
    }
}

/// Escreve as linhas de uma imagem, e conta o que ela gasta.
pub(crate) struct Output<'s, S: Sink> {
    sink: &'s mut S,
    summary: Summary,
    image: u32,
    block: i64,
    tags: i64,
    /// O que já se disse desta imagem: uma vez de cada chega.
    told: Vec<Fault>,
    /// Bytes que esta imagem ainda pode ler e escrever: campos diferentes podem apontar todos para o
    /// mesmo sítio.
    budget: u64,
}

impl<S: Sink> Output<'_, S> {
    pub fn warn(&mut self, fault: Fault) {
        if self.told.contains(&fault) {
            return;
        }
        self.told.push(fault);
        self.summary.warnings += 1;
        self.sink
            .warn(fault.warning(), Some(IMAGES_TABLE), self.image, 0);
    }

    fn state(&self) -> &'static str {
        let told = |fault| self.told.contains(&fault);
        if told(Fault::Unreadable) {
            "UNREADABLE"
        } else if told(Fault::Unknown) {
            "UNKNOWN"
        } else if self.told.is_empty() {
            "READ"
        } else {
            "PARTIAL"
        }
    }

    pub fn spend(&mut self, bytes: u64) -> Result<(), Fault> {
        self.budget = self.budget.checked_sub(bytes).ok_or(Fault::TooMuch)?;
        Ok(())
    }

    pub fn tag(
        &mut self,
        group: &str,
        tag: u16,
        value: Value<'_>,
        truncated: bool,
    ) -> Result<(), Fault> {
        let size = match &value {
            Value::Text(text) => text.len(),
            Value::Blob(bytes) => bytes.len(),
            _ => 0,
        };
        self.spend((size as u64).saturating_add(64))?;
        self.tags += 1;
        let text = |text: &str| Value::Text(Cow::Owned(text.as_bytes().to_vec()));
        let name = names::name(group, tag).map_or(Value::Null, text);
        let block = Value::Int(self.block);
        let values = [block, text(group), Value::Int(tag.into()), name, value];
        self.row(TAGS_TABLE, truncated, values);
        Ok(())
    }

    fn row<const N: usize>(&mut self, table: u32, truncated: bool, values: [Value<'_>; N]) {
        self.summary.rows += 1;
        let meta = Meta {
            origin: Origin::Live,
            table: Some(table),
            rowid: i64::try_from(self.summary.rows).ok(),
            page: self.image,
            offset: 0,
            truncated,
            version: None,
        };
        let image = std::iter::once(Value::Int(self.image.into()));
        self.sink.row(&meta, &mut image.chain(values));
    }
}

/// Lê cada imagem. A que não se conseguir ler gera um aviso com o seu número.
pub fn analyze<I: ReadAt>(images: impl Iterator<Item = I>, sink: &mut impl Sink) {
    for (name, columns) in [(IMAGES.0, &IMAGES.1[..]), (TAGS.0, &TAGS.1[..])] {
        sink.table(Table {
            name,
            previous: false,
            columns: Some(&mut columns.iter().copied()),
        });
    }
    let mut output = Output {
        sink: &mut *sink,
        summary: Summary::default(),
        image: 0,
        block: 0,
        tags: 0,
        told: Vec::new(),
        budget: 0,
    };
    for image in images {
        output.image = output.image.saturating_add(1);
        output.tags = 0;
        output.block = 0;
        output.told.clear();
        output.budget = image.size().saturating_mul(2).saturating_add(16 << 10);
        let mut blocks = Vec::new();
        let found = container::find(&image, &mut blocks);
        let format = match found {
            Ok(format) => Some(format),
            Err((format, fault)) => {
                output.warn(fault);
                format
            }
        };
        // O que se encontrou antes do estrago lê-se à mesma.
        for (start, length) in blocks {
            output.block += 1;
            if let Err(fault) = tiff::read(&image, start, length, &mut output) {
                output.warn(fault);
                if fault == Fault::TooMuch {
                    break;
                }
            }
        }
        let text = |text: &'static str| Value::Text(Cow::Borrowed(text.as_bytes()));
        let format = format.map_or(Value::Null, text);
        let tags = Value::Int(output.tags);
        let state = text(output.state());
        output.row(IMAGES_TABLE, false, [format, tags, state]);
    }
    let summary = output.summary;
    sink.end(&summary);
}

/// Lê `N` bytes em `at`. Fora do ficheiro, está estragado; dentro dele, não se conseguiu ler.
pub(crate) fn bytes<const N: usize>(
    source: &(impl ReadAt + ?Sized),
    at: u64,
) -> Result<[u8; N], Fault> {
    let mut found = [0; N];
    fill(source, at, &mut found)?;
    Ok(found)
}

pub(crate) fn fill(
    source: &(impl ReadAt + ?Sized),
    at: u64,
    buffer: &mut [u8],
) -> Result<(), Fault> {
    let end = at.checked_add(buffer.len() as u64);
    if end.is_none_or(|end| end > source.size()) {
        return Err(Fault::Broken);
    }
    source.read_at(at, buffer).map_err(|_| Fault::Unreadable)
}
