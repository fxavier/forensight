//! O que sai do conversor é a imagem que lá está, direita e reduzida, ou porque não há uma (VIEW-001).

#![forbid(unsafe_code)]

use std::{io::Cursor, panic, time::Instant};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use parser_image::{Refusal, SIDE, preview};

const FORMATS: [ImageFormat; 5] = [
    ImageFormat::Bmp,
    ImageFormat::Gif,
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::WebP,
];

fn write(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

/// As quatro medidas e os pontos.
fn read(bytes: &[u8]) -> ([u32; 4], Vec<[u8; 3]>) {
    let block = preview(&bytes);
    let (sizes, pixels) = block.split_at(16);
    let sizes: Vec<_> = sizes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|four| u32::from_le_bytes(*four))
        .collect();
    let sizes: [u32; 4] = sizes.try_into().unwrap();
    let (pixels, rest) = pixels.as_chunks::<3>();
    assert!(rest.is_empty() && pixels.len() as u32 == sizes[2] * sizes[3]);
    (sizes, pixels.to_vec())
}

/// Metade esquerda vermelha, metade direita azul.
fn halves(width: u32, height: u32) -> DynamicImage {
    RgbImage::from_fn(width, height, |x, _| {
        if x < width / 2 {
            Rgb([250, 0, 0])
        } else {
            Rgb([0, 0, 250])
        }
    })
    .into()
}

fn is(pixel: [u8; 3], color: [u8; 3]) -> bool {
    pixel
        .iter()
        .zip(color)
        .all(|(one, other)| one.abs_diff(other) < 30)
}

#[test]
fn every_format_gives_the_same_picture() {
    for format in FORMATS {
        let (sizes, pixels) = read(&write(&halves(64, 32), format));
        assert_eq!(sizes, [64, 32, 64, 32], "{format:?}");
        assert!(
            is(pixels[0], [250, 0, 0]) && is(pixels[63], [0, 0, 250]),
            "{format:?}"
        );
    }
}

#[test]
fn a_large_picture_is_reduced_and_keeps_its_shape() {
    let (sizes, pixels) = read(&write(&halves(4000, 1000), ImageFormat::Png));
    assert_eq!(sizes, [4000, 1000, SIDE, 400]);
    assert!(is(pixels[0], [250, 0, 0]) && is(pixels[SIDE as usize - 1], [0, 0, 250]));
}

/// O telefone guarda a fotografia deitada e diz como a virar.
#[test]
fn a_picture_comes_upright() {
    let jpeg = write(&halves(64, 32), ImageFormat::Jpeg);
    // Um EXIF só com a orientação 6: virar 90 graus no sentido dos ponteiros.
    let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let turned = [&jpeg[..2], exif, &jpeg[2..]].concat();
    let (sizes, pixels) = read(&turned);
    assert_eq!(sizes, [32, 64, 32, 64]);
    let last = pixels.len() - 1;
    assert!(is(pixels[0], [250, 0, 0]) && is(pixels[31], [250, 0, 0]));
    assert!(is(pixels[last], [0, 0, 250]));
}

/// Um autocolante transparente fica sobre branco.
#[test]
fn what_is_transparent_is_white() {
    let sticker = RgbaImage::from_fn(2, 1, |x, _| {
        if x == 0 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([10, 20, 30, 255])
        }
    });
    let (_, pixels) = read(&write(&sticker.into(), ImageFormat::Png));
    assert_eq!(pixels, [[255; 3], [10, 20, 30]]);
}

/// Metade de um JPEG, como a que se recupera de um telefone, ainda mostra o que tem.
#[test]
fn half_a_photo_still_shows_its_half() {
    let whole = write(&halves(256, 256), ImageFormat::Jpeg);
    let (sizes, pixels) = read(&whole[..whole.len() * 3 / 4]);
    assert_eq!(sizes, [256, 256, 256, 256]);
    assert!(is(pixels[0], [250, 0, 0]));
}

#[test]
fn what_is_not_a_picture_says_so() {
    let refused = |bytes: &[u8]| preview(&bytes);
    for other in [
        &b""[..],
        b"<svg/>",
        b"\0\0\0\x18ftypheic\0\0\0\0mif1heic",
        b"%PDF-1.7",
    ] {
        assert_eq!(refused(other), [Refusal::Unknown as u8]);
    }
    let png = write(&halves(64, 64), ImageFormat::Png);
    assert_eq!(refused(&png[..40]), [Refusal::Damaged as u8]);
    // Diz que tem 60 000 × 60 000 pontos: não se reserva memória para isso.
    let mut bomb = png;
    bomb[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
    let mut crc = 0xffff_ffff_u32;
    for byte in &bomb[12..29] {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    bomb[29..33].copy_from_slice(&(!crc).to_be_bytes());
    assert_eq!(refused(&bomb), [Refusal::TooLarge as u8]);
}

/// Ficheiros estragados ao acaso: `FUZZ_IMAGE` diz quantos. Uma falha do leitor seria, no WebAssembly, uma
/// imagem estragada; aqui conta-se, e o que importa é que acaba sempre, e com uma saída que faz sentido.
#[test]
fn damaged_files_always_end() {
    let cases = std::env::var("FUZZ_IMAGE").map_or(2_000, |cases| cases.parse().unwrap());
    let mut state = 7_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let files = FORMATS.map(|format| write(&halves(40, 30), format));
    let mut failed = 0;
    let started = Instant::now();
    for case in 0..cases {
        let mut bytes = files[case % files.len()].clone();
        for _ in 0..=random(6) {
            let at = random(bytes.len());
            bytes[at] = random(256) as u8;
        }
        if random(4) == 0 {
            bytes.truncate(random(bytes.len()));
        }
        match panic::catch_unwind(|| preview(&&bytes[..])) {
            Ok(block) if block.len() == 1 => assert!((1..=3).contains(&block[0])),
            Ok(block) => {
                let side = |at: usize| u32::from_le_bytes(block[at..at + 4].try_into().unwrap());
                let (width, height) = (side(8), side(12));
                assert!((1..=SIDE).contains(&width) && (1..=SIDE).contains(&height));
                assert_eq!(block.len(), 16 + (width * height * 3) as usize);
            }
            Err(_) => failed += 1,
        }
    }
    println!(
        "{cases} ficheiros, {failed} falhas do leitor, {:?}",
        started.elapsed()
    );
}
