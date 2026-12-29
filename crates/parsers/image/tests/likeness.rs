//! O que o resumo de uma imagem acha, e o que deixa escapar (SIM-001).
//!
//! As imagens são inventadas aqui: não dizem quanto erra com fotografias verdadeiras.

#![forbid(unsafe_code)]

use std::io::Cursor;

use image::{
    Rgb, RgbImage,
    codecs::jpeg::JpegEncoder,
    imageops::{self, FilterType},
};

use parser_image::{FLAT, Refusal, likeness};

/// Ao acaso, e sempre o mesmo.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        // SplitMix64, de Sebastiano Vigna, no domínio público.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1 << 24) as f32
    }
    fn within(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.next()
    }
    fn color(&mut self) -> [f32; 3] {
        [0; 3].map(|_| self.within(0.0, 255.0))
    }
}

const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;

fn paint(image: &mut RgbImage, inside: impl Fn(f32, f32) -> bool, color: [f32; 3]) {
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        if inside(x as f32, y as f32) {
            *pixel = Rgb(color.map(|one| one as u8));
        }
    }
}

/// Uma cena: dois tons de fundo, formas de todos os tamanhos, e manchas cada vez mais finas, como numa fotografia.
fn scene(random: &mut Random) -> RgbImage {
    let (top, bottom) = (random.color(), random.color());
    let slant = random.within(-0.5, 0.5);
    let mut image = RgbImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let at = y as f32 / HEIGHT as f32 + slant * (x as f32 / WIDTH as f32 - 0.5);
        let at = at.clamp(0.0, 1.0);
        let mix = |(a, b): (f32, f32)| (a + (b - a) * at) as u8;
        Rgb([
            (top[0], bottom[0]),
            (top[1], bottom[1]),
            (top[2], bottom[2]),
        ]
        .map(mix))
    });
    for _ in 0..random.within(3.0, 14.0) as u32 {
        let (cx, cy) = (random.within(0.0, 640.0), random.within(0.0, 480.0));
        let (rx, ry) = (random.within(10.0, 200.0), random.within(10.0, 200.0));
        let color = random.color();
        if random.next() < 0.5 {
            let round = |x: f32, y: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0;
            paint(&mut image, round, color);
        } else {
            let square = |x: f32, y: f32| (x - cx).abs() < rx && (y - cy).abs() < ry;
            paint(&mut image, square, color);
        }
    }
    for (side, strength) in [
        (8_u32, 60.0),
        (16, 40.0),
        (32, 25.0),
        (64, 15.0),
        (160, 10.0),
    ] {
        // O `resize` corta os números com vírgula a 0..1: a escala só se muda depois.
        let small = image::Rgb32FImage::from_fn(side, side, |_, _| Rgb([random.next(); 3]));
        let large = imageops::resize(&small, WIDTH, HEIGHT, FilterType::Triangle);
        for (to, from) in image.pixels_mut().zip(large.pixels()) {
            for (to, from) in to.0.iter_mut().zip(from.0) {
                let from = (from * 2.0 - 1.0) * strength;
                *to = (f32::from(*to) + from).clamp(0.0, 255.0) as u8;
            }
        }
    }
    image
}

/// Uma captura de uma conversa: a mesma aplicação, com outras mensagens.
fn chat(random: &mut Random) -> RgbImage {
    let mut image = RgbImage::from_pixel(360, 780, Rgb([236, 229, 221]));
    paint(&mut image, |_, y| y < 60.0, [0.0, 128.0, 105.0]);
    let mut y = random.within(64.0, 90.0);
    while y < 720.0 {
        let (own, long) = (random.next() < 0.5, random.within(80.0, 280.0));
        let lines = random.within(1.0, 5.0).floor();
        let left = if own { 350.0 - long } else { 10.0 };
        let end = y + 10.0 + 16.0 * lines;
        let color = if own {
            [220.0, 248.0, 198.0]
        } else {
            [255.0; 3]
        };
        paint(
            &mut image,
            |x, at| x > left && x < left + long && at > y && at < end,
            color,
        );
        for line in 0..lines as u32 {
            let at = y + 6.0 + 16.0 * line as f32;
            let mut x = left + 8.0;
            while x < left + long - 12.0 {
                let word = random.within(6.0, 40.0).min(left + long - 8.0 - x);
                let text = |px: f32, py: f32| {
                    px > x
                        && px < x + word
                        && py > at
                        && py < at + 9.0
                        && !(px as u32).is_multiple_of(3)
                };
                paint(&mut image, text, [40.0; 3]);
                x += word + 5.0;
            }
        }
        y = end + random.within(5.0, 14.0);
    }
    paint(&mut image, |_, y| y > 730.0, [255.0; 3]);
    image
}

/// Uma folha escrita, fotografada direita.
fn page(random: &mut Random) -> RgbImage {
    let mut image = RgbImage::from_pixel(480, 640, Rgb([250, 250, 248]));
    let mut y = random.within(30.0, 70.0);
    while y < 600.0 {
        let end = if random.next() < 0.25 {
            random.within(60.0, 440.0)
        } else {
            440.0
        };
        let line =
            |x: f32, at: f32| x > 40.0 && x < end && at > y && at < y + 8.0 && x as u32 % 7 < 4;
        paint(&mut image, line, [30.0; 3]);
        y += if random.next() < 0.15 {
            random.within(20.0, 70.0)
        } else {
            14.0
        };
    }
    image
}

/// Um céu, uma parede ou uma fotografia às escuras: quase tudo da mesma cor, com o ruído da câmara.
fn plain(random: &mut Random) -> RgbImage {
    let color = random.color();
    let slope = random.within(0.0, 12.0);
    let mut image = RgbImage::from_fn(WIDTH, HEIGHT, |x, _| {
        Rgb(color.map(|one| (one * 0.9 + slope * x as f32 / 640.0) as u8))
    });
    for pixel in image.pixels_mut() {
        let noise = random.within(-4.0, 4.0);
        pixel.0 = pixel
            .0
            .map(|one| (f32::from(one) + noise).clamp(0.0, 255.0) as u8);
    }
    image
}

/// Uma parede com a luz de um lado: clareia sempre para o mesmo.
fn wall(random: &mut Random) -> RgbImage {
    let base = random.within(20.0, 200.0);
    let (across, down) = (random.within(-150.0, 150.0), random.within(-60.0, 60.0));
    RgbImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let light = across * (x as f32 / 640.0 - 0.5) + down * (y as f32 / 480.0 - 0.5);
        let light = base + light + random.within(-4.0, 4.0);
        Rgb([light.clamp(0.0, 255.0) as u8; 3])
    })
}

/// Um objeto sozinho sobre branco, como num anúncio ou num logótipo.
fn object(random: &mut Random) -> RgbImage {
    let mut image = RgbImage::from_pixel(WIDTH, HEIGHT, Rgb([255; 3]));
    let (rx, ry) = (random.within(20.0, 90.0), random.within(20.0, 90.0));
    let (cx, cy) = (random.within(rx, 640.0 - rx), random.within(ry, 480.0 - ry));
    let color = random.color();
    if random.next() < 0.5 {
        let round = |x: f32, y: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0;
        paint(&mut image, round, color);
    } else {
        let square = |x: f32, y: f32| (x - cx).abs() < rx && (y - cy).abs() < ry;
        paint(&mut image, square, color);
    }
    image
}

/// Um autocolante: 3 a 7 formas sobre transparente, que se vê branco.
fn sticker(random: &mut Random) -> RgbImage {
    let mut image = RgbImage::from_pixel(512, 512, Rgb([255; 3]));
    for _ in 0..random.within(3.0, 8.0) as u32 {
        let (cx, cy) = (random.within(100.0, 412.0), random.within(100.0, 412.0));
        let (rx, ry) = (random.within(15.0, 70.0), random.within(15.0, 70.0));
        let color = random.color();
        let round = |x: f32, y: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0;
        paint(&mut image, round, color);
    }
    image
}

fn jpeg(image: &RgbImage, quality: u8) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
    image.write_with_encoder(encoder).unwrap();
    bytes.into_inner()
}

fn crop(image: &RgbImage, part: f32) -> RgbImage {
    // Um canto mais do que o outro, como faz quem corta.
    let (w, h) = (image.width() as f32, image.height() as f32);
    let (x, y) = (w * part * 0.7, h * part * 0.4);
    imageops::crop_imm(
        image,
        x as u32,
        y as u32,
        (w * (1.0 - part)) as u32,
        (h * (1.0 - part)) as u32,
    )
    .to_image()
}

fn turn(image: &RgbImage, degrees: f32) -> RgbImage {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (cx, cy) = (image.width() as f32 / 2.0, image.height() as f32 / 2.0);
    RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
        let (x, y) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
        image
            .get_pixel_checked(x.max(0.0) as u32, y.max(0.0) as u32)
            .copied()
            .unwrap_or(Rgb([0; 3]))
    })
}

type Change = (&'static str, fn(&RgbImage) -> Vec<u8>);

const CHANGES: [Change; 15] = [
    ("JPEG 85", |image| jpeg(image, 85)),
    ("JPEG 50", |image| jpeg(image, 50)),
    ("JPEG 20", |image| jpeg(image, 20)),
    ("reduzida a 50%, JPEG 80", |image| {
        jpeg(&resized(image, 0.5), 80)
    }),
    ("reduzida a 25%, JPEG 60", |image| {
        jpeg(&resized(image, 0.25), 60)
    }),
    ("mais clara, JPEG 80", |image| {
        jpeg(&imageops::brighten(image, 30), 80)
    }),
    ("mais contraste, JPEG 80", |image| {
        jpeg(&imageops::contrast(image, 25.0), 80)
    }),
    ("cortada 2%", |image| jpeg(&crop(image, 0.02), 80)),
    ("cortada 5%", |image| jpeg(&crop(image, 0.05), 80)),
    ("cortada 10%", |image| jpeg(&crop(image, 0.10), 80)),
    ("cortada 20%", |image| jpeg(&crop(image, 0.20), 80)),
    ("rodada 2 graus", |image| jpeg(&turn(image, 2.0), 80)),
    ("rodada 5 graus", |image| jpeg(&turn(image, 5.0), 80)),
    ("rodada 90 graus", |image| {
        jpeg(&imageops::rotate90(image), 80)
    }),
    ("ao espelho", |image| {
        jpeg(&imageops::flip_horizontal(image), 80)
    }),
];

fn resized(image: &RgbImage, by: f32) -> RgbImage {
    let side = |side: u32| (side as f32 * by) as u32;
    imageops::resize(
        image,
        side(image.width()),
        side(image.height()),
        FilterType::Triangle,
    )
}

/// Até aqui diz-se parecida: o mesmo que `domain_processing::likeness::LIMIT`.
const LIMIT: u32 = 10;

fn hash(bytes: &[u8]) -> Option<u64> {
    let found = likeness(&bytes);
    if found == [FLAT] {
        return None;
    }
    Some(u64::from_be_bytes(found.try_into().unwrap()))
}

fn distance(one: u64, other: u64) -> u32 {
    (one ^ other).count_ones()
}

/// SIM-001: a mesma cena recomprimida, reduzida ou pouco cortada parece-se; uma cena diferente não.
#[test]
fn a_changed_copy_is_near_and_another_scene_is_far() {
    let scenes: Vec<_> = (0..12).map(|seed| scene(&mut Random(seed))).collect();
    let own: Vec<u64> = scenes
        .iter()
        .map(|one| hash(&jpeg(one, 95)).unwrap())
        .collect();
    for (scene, own) in scenes.iter().zip(&own) {
        for (name, change) in [CHANGES[1], CHANGES[3], CHANGES[4], CHANGES[7]] {
            let changed = hash(&change(scene)).unwrap();
            assert!(distance(*own, changed) <= LIMIT, "{name}");
        }
    }
    for (at, one) in own.iter().enumerate() {
        for other in &own[at + 1..] {
            assert!(distance(*one, *other) > LIMIT);
        }
    }
}

/// SIM-001: uma imagem lisa, com qualquer ruído, uma parede com a luz de um lado e um objeto sozinho sobre branco não têm
/// resumo: pareciam-se com todas as outras assim; e o que não se converte diz porquê.
#[test]
fn a_plain_image_and_one_that_is_not_read_have_no_hash() {
    for seed in 0..12 {
        for make in [plain, wall, object] {
            assert_eq!(likeness(&&*jpeg(&make(&mut Random(seed)), 80)), [FLAT]);
        }
    }
    for (name, bytes, refusal) in [
        ("vazia", &b""[..], Refusal::Unknown),
        ("outra coisa", b"<svg onload='x()'/>", Refusal::Unknown),
        ("cortada", b"\x89PNG\r\n\x1a\n\0\0", Refusal::Damaged),
    ] {
        assert_eq!(likeness(&bytes), [refusal as u8], "{name}");
    }
}

/// SIM-001: de um ficheiro cortado não se faz resumo, em nenhum formato: o que falta pintava-se de cinzento, e dois
/// cortados pareciam-se. Um JPEG com outras coisas depois do fim está inteiro.
#[test]
fn a_file_that_was_cut_has_no_hash() {
    use image::ImageFormat::{Bmp, Gif, Png, WebP};
    let photo = scene(&mut Random(1));
    let mut files = vec![("jpeg", jpeg(&photo, 85))];
    for (name, format) in [("png", Png), ("gif", Gif), ("bmp", Bmp), ("webp", WebP)] {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::from(photo.clone())
            .write_to(&mut bytes, format)
            .unwrap();
        files.push((name, bytes.into_inner()));
    }
    for (name, bytes) in &files {
        assert!(hash(bytes).is_some(), "{name}");
        for part in [5, 50, 90, 99] {
            let cut = &bytes[..bytes.len() * part / 100];
            assert_eq!(likeness(&cut), [Refusal::Damaged as u8], "{name} {part}%");
        }
    }
    let whole = &files[0].1;
    // Uma miniatura, com o seu fim, num segmento do princípio; e um vídeo depois do fim.
    let mut long = whole[..2].to_vec();
    long.extend_from_slice(&[0xff, 0xe1, 0, 6, 0xff, 0xd9, 0xff, 0xd9]);
    long.extend_from_slice(&whole[2..]);
    let cut = &long[..long.len() / 2];
    assert_eq!(likeness(&cut), [Refusal::Damaged as u8]);
    long.extend_from_slice(b"ftypmp42");
    assert_eq!(hash(&long), hash(whole));
}

/// O valor de uma imagem conhecida. Se mudar, tem de mudar o nome do algoritmo em `domain_processing::likeness`, senão
/// comparavam-se resumos que não são da mesma conta.
#[test]
fn the_hash_of_a_known_image_does_not_change() {
    let dark = |x: u32, y: u32| (x / 10 + y / 10).is_multiple_of(2);
    let image = |scale: u32| {
        let image = RgbImage::from_fn(90 * scale, 80 * scale, |x, y| {
            Rgb([if dark(x / scale, y / scale) { 0 } else { 255 }; 3])
        });
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    };
    for scale in [1, 7] {
        assert_eq!(hash(&image(scale)), Some(0x55aa_55aa_55aa_55aa), "{scale}");
    }
    // Com menos pontos do que células também há resumo.
    let mut tiny = Cursor::new(Vec::new());
    let squares = RgbImage::from_fn(5, 4, |x, y| {
        Rgb([if (x + y).is_multiple_of(2) { 255 } else { 0 }; 3])
    });
    squares
        .write_to(&mut tiny, image::ImageFormat::Png)
        .unwrap();
    assert_eq!(hash(tiny.get_ref()), Some(0x4444_1111_4444_1111));
}

/// `cargo test --release -p parser-image --test likeness -- --ignored --nocapture`. `FORENSIGHT_IMAGES` diz quantas de
/// cada género.
#[test]
#[ignore = "mede"]
fn measure_likeness() {
    type Make = fn(&mut Random) -> RgbImage;
    let kinds: [(&str, Make); 7] = [
        ("cenas", scene),
        ("conversas", chat),
        ("folhas", page),
        ("lisas", plain),
        ("paredes", wall),
        ("objetos", object),
        ("autocolantes", sticker),
    ];
    let many = std::env::var("FORENSIGHT_IMAGES").map_or(300, |many| many.parse().unwrap());
    let limits = [4, 6, 8, 10, 12, 14, 16];
    let mut everything = Vec::new();
    for (kind, make) in kinds {
        let mut own = Vec::new();
        let mut changed = vec![Vec::new(); CHANGES.len()];
        for seed in 0..many {
            let image = make(&mut Random(seed * 7919 + 1));
            let Some(first) = hash(&jpeg(&image, 95)) else {
                continue;
            };
            own.push(first);
            for (distances, (_, change)) in changed.iter_mut().zip(CHANGES) {
                // Uma que ficou lisa não se acha.
                let other = hash(&change(&image));
                distances.push(other.map_or(65, |other| distance(first, other)));
            }
        }
        println!("{kind}: {} com resumo, de {many}", own.len());
        let shares = |distances: &[u32]| -> String {
            let of = |limit| distances.iter().filter(|one| **one <= limit).count();
            let shares =
                limits.map(|limit| 100.0 * of(limit) as f64 / distances.len().max(1) as f64);
            shares.map(|share| format!(" {share:.3}%")).concat()
        };
        let pairs = |own: &[u64]| -> Vec<u32> {
            let all = own.iter().enumerate();
            all.flat_map(|(at, one)| own[at + 1..].iter().map(|other| distance(*one, *other)))
                .collect()
        };
        println!("  até {limits:?}");
        println!("  imagens diferentes:{}", shares(&pairs(&own)));
        for (distances, (name, _)) in changed.iter_mut().zip(CHANGES) {
            distances.sort_unstable();
            if let Some(half) = distances.get(distances.len() / 2) {
                println!("  {name}: mediana {half}; achadas:{}", shares(distances));
            }
        }
        everything.push((kind, own));
    }
    for (at, (kind, own)) in everything.iter().enumerate() {
        for (other_kind, other) in &everything[at + 1..] {
            let near = own
                .iter()
                .flat_map(|one| other.iter().map(|other| distance(*one, *other)));
            let near = near.filter(|distance| *distance <= LIMIT).count();
            println!(
                "{kind} e {other_kind}: {near} de {} pares",
                own.len() * other.len()
            );
        }
    }
}
