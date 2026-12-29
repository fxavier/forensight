//! Um resumo da imagem, para a comparar com outras: o dHash de 64 bits.
//!
//! A imagem direita divide-se em 9 colunas por 8 linhas, e cada bit diz se uma célula é mais clara do que a da sua
//! direita. Se a mesma imagem passar a dar outro resumo, muda também o nome dele, em `domain_processing::likeness`:
//! só se comparam os que têm o mesmo nome. Entre duas imagens contam-se os bits diferentes. É a ideia de Neal Krawetz,
//! «Kind of Like That» (2013).

use std::io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom};

use image::RgbImage;
use parser_api::ReadAt;

use crate::{Input, Refusal, convert};

/// Em vez do resumo: a imagem quase não muda de uma célula para a outra, ou muda sempre para o mesmo lado, e parecia-se
/// com todas as que também são assim.
pub const FLAT: u8 = 4;

const COLUMNS: usize = 9;
const ROWS: usize = 8;
/// Duas células vizinhas são diferentes a partir de 2 níveis de cinzento, em milésimos. Com menos, contava-se o ruído da
/// câmara e da compressão. Isto e os dois mínimos foram medidos em `docs/12-NATIVE-ANALYSIS.md`, secção 4.
const STEP: u64 = 2_000;
/// Vizinhas diferentes, das 64: os bits das iguais são todos zero, e com poucas diferentes o resumo é quase só isso.
const STEPS: usize = 20;
/// E destas, tantas a clarear e tantas a escurecer: uma parede com luz de um lado só faz uma delas.
const EACH_WAY: usize = 4;

/// Os 8 bytes do resumo, ou um só: um [`Refusal`] ou [`FLAT`].
pub fn likeness(source: &impl ReadAt) -> Vec<u8> {
    if !is_whole(source) {
        return vec![Refusal::Damaged as u8];
    }
    match convert(source) {
        Ok((_, image)) => match hash(&grid(&image)) {
            Some(hash) => hash.to_be_bytes().to_vec(),
            None => vec![FLAT],
        },
        Err(refusal) => vec![refusal as u8],
    }
}

/// O brilho médio de cada célula, em milésimos de nível.
type Grid = [[u64; COLUMNS]; ROWS];

fn grid(image: &RgbImage) -> Grid {
    // Uma imagem com menos pontos do que células repete-os.
    let part = |at: usize, of: usize, side: u32| {
        let start = at as u32 * side / of as u32;
        start..((at as u32 + 1) * side / of as u32).max(start + 1)
    };
    let mut grid = Grid::default();
    for (row, cells) in grid.iter_mut().enumerate() {
        for (column, cell) in cells.iter_mut().enumerate() {
            let (mut sum, mut count) = (0_u64, 0_u64);
            for y in part(row, ROWS, image.height()) {
                for x in part(column, COLUMNS, image.width()) {
                    let Some(pixel) = image.get_pixel_checked(x, y) else {
                        continue;
                    };
                    let [red, green, blue] = pixel.0.map(u64::from);
                    sum += 299 * red + 587 * green + 114 * blue;
                    count += 1;
                }
            }
            *cell = sum / count.max(1);
        }
    }
    grid
}

/// `None` se a imagem é lisa.
fn hash(grid: &Grid) -> Option<u64> {
    let steps = || {
        let rows = grid.iter();
        rows.flat_map(|row| row.iter().zip(row.iter().skip(1)))
    };
    let darker = steps().filter(|(left, right)| **left >= **right + STEP);
    let lighter = steps().filter(|(left, right)| **right >= **left + STEP);
    let (darker, lighter) = (darker.count(), lighter.count());
    if darker + lighter < STEPS || darker.min(lighter) < EACH_WAY {
        return None;
    }
    Some(steps().fold(0, |hash, (left, right)| hash << 1 | u64::from(left > right)))
}

/// Se a imagem está toda no ficheiro. O leitor de JPEG pinta de cinzento o que falta a um cortado, e não o diz: para
/// ver serve, mas para comparar parecia-se com qualquer outro cortado. Os outros leitores recusam-nos.
fn is_whole(source: &impl ReadAt) -> bool {
    let mut input = BufReader::with_capacity(1 << 16, Input { source, at: 0 });
    let mut start = [0; 2];
    // O que não é um JPEG, ou nem se lê, fica para quem converte.
    if input.read_exact(&mut start).is_err() || start != [0xff, 0xd8] {
        return true;
    }
    reaches_the_end(&mut input).is_some()
}

/// Salta de marca em marca até à do fim (`FF D9`), sem descodificar nada. A miniatura do EXIF vem dentro de um segmento,
/// e o fim dela não conta. `None` se o ficheiro acaba antes.
fn reaches_the_end(input: &mut BufReader<Input<'_, impl ReadAt>>) -> Option<()> {
    let mut byte = [0];
    loop {
        // Entre segmentos, ou nos pontos comprimidos, tudo o que não é uma marca passa.
        loop {
            let waiting = input
                .fill_buf()
                .ok()
                .filter(|waiting| !waiting.is_empty())?;
            let length = waiting.len();
            let found = waiting.iter().position(|byte| *byte == 0xff);
            input.consume(found.map_or(length, |at| at.saturating_add(1)));
            if found.is_some() {
                break;
            }
        }
        // Podem vir vários FF antes da marca.
        byte[0] = 0xff;
        while byte[0] == 0xff {
            input.read_exact(&mut byte).ok()?;
        }
        match byte[0] {
            0xd9 => return Some(()),
            // Um FF dos pontos, e as marcas sem tamanho.
            0x00 | 0x01 | 0xd0..=0xd8 => {}
            _ => {
                let mut length = [0; 2];
                input.read_exact(&mut length).ok()?;
                let rest = u16::from_be_bytes(length).checked_sub(2)?;
                input.seek(SeekFrom::Current(rest.into())).ok()?;
            }
        }
    }
}
