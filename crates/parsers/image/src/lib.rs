//! Converte uma imagem em pontos de cor, para que ninguém abra o ficheiro original fora daqui (ADR-025).
//!
//! Os ficheiros são hostis. O que sai é tão simples que quem o recebe o confirma pelo tamanho: não leva
//! nenhum pedaço do ficheiro, nem metadados.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod likeness;

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use image::{
    DynamicImage, ImageDecoder, ImageError, ImageReader, Limits, Rgb, RgbImage,
    metadata::Orientation,
};
use parser_api::ReadAt;

pub use likeness::{FLAT, likeness};

/// O lado maior do que sai. Uma imagem mais pequena sai como é.
pub const SIDE: u32 = 1600;
/// Bytes de memória para uma imagem: umas centenas de milhões de pontos não cabem, e di-lo.
const MEMORY: u64 = 400 << 20;

/// Porque não há imagem. É o único byte da saída.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    /// Não é de nenhum dos formatos que se sabe ler.
    Unknown = 1,
    /// É de um deles, mas está estragada.
    Damaged = 2,
    TooLarge = 3,
}

/// A imagem direita e reduzida: a largura e a altura do original, as do que sai, em `u32` little-endian, e
/// três bytes por ponto. Ou um só byte, um [`Refusal`].
pub fn preview(source: &impl ReadAt) -> Vec<u8> {
    match convert(source) {
        Ok(((width, height), image)) => {
            let sizes = [width, height, image.width(), image.height()];
            let mut block: Vec<u8> = sizes.into_iter().flat_map(u32::to_le_bytes).collect();
            block.extend_from_slice(&image);
            block
        }
        Err(refusal) => vec![refusal as u8],
    }
}

fn convert(source: &impl ReadAt) -> Result<((u32, u32), RgbImage), Refusal> {
    let input = BufReader::with_capacity(1 << 16, Input { source, at: 0 });
    // Quem diz o formato é o conteúdo, e não o nome.
    let mut reader = ImageReader::new(input)
        .with_guessed_format()
        .map_err(|_| Refusal::Damaged)?;
    if reader.format().is_none() {
        return Err(Refusal::Unknown);
    }
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(refusal)?;
    // O leitor não conta o que se reserva para os pontos.
    if decoder.total_bytes() > MEMORY {
        return Err(Refusal::TooLarge);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(refusal)?;
    let size = (image.width(), image.height());
    if size.0.max(size.1) > SIDE {
        image = image.thumbnail(SIDE, SIDE);
    }
    image.apply_orientation(orientation);
    let turned = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let size = if turned { (size.1, size.0) } else { size };
    Ok((size, opaque(image)))
}

/// Sobre branco: um autocolante transparente não pode desaparecer no fundo.
fn opaque(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let image = image.into_rgba8();
    let mut flat = RgbImage::new(image.width(), image.height());
    for (to, from) in flat.pixels_mut().zip(image.pixels()) {
        let [red, green, blue, alpha] = from.0.map(u32::from);
        // Cabe sempre num byte: é uma média de dois.
        *to = Rgb([red, green, blue]
            .map(|color| u8::try_from((color * alpha + 255 * (255 - alpha)) / 255).unwrap_or(255)));
    }
    flat
}

fn refusal(error: ImageError) -> Refusal {
    match error {
        ImageError::Limits(_) => Refusal::TooLarge,
        ImageError::Unsupported(_) => Refusal::Unknown,
        _ => Refusal::Damaged,
    }
}

struct Input<'a, S> {
    source: &'a S,
    at: u64,
}

impl<S: ReadAt> Read for Input<'_, S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.source.size().saturating_sub(self.at);
        let length = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let part = buffer.get_mut(..length).unwrap_or_default();
        self.source
            .read_at(self.at, part)
            .map_err(|_| io::Error::other("not read"))?;
        self.at = self.at.saturating_add(length as u64);
        Ok(length)
    }
}

impl<S: ReadAt> Seek for Input<'_, S> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.source.size().checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
