//! Um resumo da imagem, para a comparar com outras: o dHash de 64 bits.
//!
//! A imagem direita divide-se em 9 colunas por 8 linhas, e cada bit diz se uma célula é mais clara do que a da sua
//! direita. Se a mesma imagem passar a dar outro resumo, muda também o nome dele, em `domain_processing::likeness`:
//! só se comparam os que têm o mesmo nome. Entre duas imagens contam-se os bits diferentes. É a ideia de Neal Krawetz,
//! «Kind of Like That» (2013).

use image::RgbImage;
use parser_api::ReadAt;

use crate::convert;

/// Em vez do resumo: a imagem é quase toda da mesma cor, e parecia-se com todas as que também o são.
pub const FLAT: u8 = 4;

const COLUMNS: usize = 9;
const ROWS: usize = 8;
/// Entre a célula mais clara e a mais escura, em milésimos de um nível de cinzento. Com menos, comparava-se o ruído da
/// câmara e da compressão. Medido em `docs/12-NATIVE-ANALYSIS.md`, secção 4.
const CONTRAST: u64 = 16_000;

/// Os 8 bytes do resumo, ou um só: um [`Refusal`](crate::Refusal) ou [`FLAT`].
pub fn likeness(source: &impl ReadAt) -> Vec<u8> {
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
    let cells = || grid.iter().flatten().copied();
    if cells().max()? - cells().min()? < CONTRAST {
        return None;
    }
    let bits = grid
        .iter()
        .flat_map(|row| row.iter().zip(row.iter().skip(1)));
    Some(bits.fold(0, |hash, (left, right)| hash << 1 | u64::from(left > right)))
}
