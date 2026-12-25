//! Imagens escritas por outros programas (a Pillow e, no HEIC, o macOS), e estragadas de muitas maneiras.
//! Mais tempo: `FUZZ_EXIF=1000000 cargo test --release -p parser-exif`.

#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use parser_api::{ReadAt, ReadError};
use parser_exif::analyze;
use parser_sqlite::wire::{Decoder, Encoder, Event, Owned};

const IMAGES: [(&str, &[u8]); 5] = [
    ("JPEG", include_bytes!("fixtures/photo.jpg")),
    ("HEIF", include_bytes!("fixtures/photo.heic")),
    ("PNG", include_bytes!("fixtures/photo.png")),
    ("WEBP", include_bytes!("fixtures/photo.webp")),
    ("TIFF", include_bytes!("fixtures/photo.tif")),
];

#[derive(Default)]
struct Read {
    /// O formato e o número de campos de cada imagem.
    images: Vec<(Option<String>, i64)>,
    states: Vec<String>,
    /// Pelo número da imagem, o grupo e o campo, os do primeiro bloco.
    tags: BTreeMap<(i64, String, i64), (Owned, bool)>,
    /// As marcas das câmaras, com o bloco de onde vieram.
    makes: Vec<(i64, Owned)>,
    warnings: Vec<(u32, &'static str)>,
}

/// O que sai, já passado pelo formato em que chega à aplicação.
fn read<I: ReadAt>(images: impl IntoIterator<Item = I>) -> Read {
    let mut blocks = Vec::new();
    analyze(
        images.into_iter(),
        &mut Encoder::new(|block: &[u8]| blocks.push(block.to_vec())),
    );
    let mut decoder = Decoder::default();
    let mut read = Read::default();
    for block in blocks {
        let decoded = decoder.decode(&block, |_, event| match event {
            Event::Row {
                values, truncated, ..
            } => match &values[..] {
                [
                    Owned::Int(image),
                    format,
                    Owned::Int(tags),
                    Owned::Text(state),
                ] => {
                    assert_eq!(*image, read.images.len() as i64 + 1);
                    let format = match format {
                        Owned::Text(format) => Some(string(format)),
                        _ => None,
                    };
                    read.images.push((format, *tags));
                    read.states.push(string(state));
                }
                [
                    Owned::Int(image),
                    Owned::Int(block),
                    Owned::Text(group),
                    Owned::Int(tag),
                    _,
                    value,
                ] => {
                    if (&group[..], *tag) == (b"image", 0x010f) {
                        read.makes.push((*block, value.clone()));
                    }
                    if *block != 1 {
                        return;
                    }
                    let key = (*image, string(group), *tag);
                    read.tags.insert(key, (value.clone(), truncated));
                }
                values => panic!("{values:?}"),
            },
            Event::Warn { kind, page, .. } => read.warnings.push((page, kind.code())),
            Event::Table | Event::End(_) => {}
        });
        decoded.unwrap();
    }
    assert!(decoder.ended());
    read
}

fn string(text: &[u8]) -> String {
    String::from_utf8(text.to_vec()).unwrap()
}

fn text(text: &str) -> Owned {
    Owned::Text(text.as_bytes().to_vec())
}

#[test]
fn every_format_gives_the_same_date_place_and_camera() {
    let found = read(IMAGES.map(|(_, data)| data));
    assert_eq!(found.warnings, []);
    for (index, (format, _)) in IMAGES.iter().enumerate() {
        let image = index as i64 + 1;
        assert_eq!(found.images[index].0.as_deref(), Some(*format));
        for (group, tag, value) in [
            ("image", 0x010f, text("samsung")),
            ("image", 0x0110, text("SM-A155F")),
            ("exif", 0x9003, text("2025:03:07 18:21:05")),
            ("exif", 0x9011, text("+02:00")),
            ("exif", 0x829a, text("1/50")),
            ("gps", 1, text("S")),
            ("gps", 3, text("E")),
            ("gps", 0x1d, text("2025:03:07")),
        ] {
            let read = found.tags.get(&(image, group.to_owned(), tag));
            assert_eq!(read, Some(&(value, false)), "{format} {group} {tag:#x}");
        }
        // Quem escreve pode reduzir a fração.
        let latitude = &found.tags[&(image, "gps".to_owned(), 2)].0;
        let Owned::Text(latitude) = latitude else {
            panic!("{latitude:?}");
        };
        let parts: Vec<f64> = string(latitude)
            .split(' ')
            .map(|part| {
                let (above, below) = part.split_once('/').unwrap();
                above.parse::<f64>().unwrap() / below.parse::<f64>().unwrap()
            })
            .collect();
        let degrees = parts[0] + parts[1] / 60.0 + parts[2] / 3600.0;
        assert!((degrees - 25.970_094).abs() < 1e-5, "{format} {parts:?}");
    }
    let of = |tag| &found.tags[&(1, "exif".to_owned(), tag)].0;
    let orientation = &found.tags[&(1, "image".to_owned(), 0x0112)].0;
    assert_eq!(orientation, &Owned::Int(6));
    assert_eq!((of(0x9204), of(0x9286)), (&text("-1/3"), &text("ola")));
}

struct Lost(u64);

impl ReadAt for Lost {
    fn size(&self) -> u64 {
        self.0
    }
    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> Result<(), ReadError> {
        Err(ReadError)
    }
}

#[test]
fn an_image_that_cannot_be_read_says_so_and_the_others_are_read() {
    let photo = IMAGES[0].1;
    let plain = &include_bytes!("fixtures/plain.jpg")[..];
    let images: [&dyn ReadAt; 6] = [
        &plain,
        &Lost(1000),
        &&b"SQLite format 3\0"[..],
        &&b""[..],
        &&photo[..100],
        &photo,
    ];
    let found = read(images);
    assert_eq!(
        found.warnings,
        [
            (2, "IMAGE_UNREADABLE"),
            (3, "IMAGE_UNKNOWN"),
            (4, "IMAGE_UNKNOWN"),
            (5, "IMAGE_BROKEN"),
        ]
    );
    assert_eq!(
        found.states,
        [
            "READ",
            "UNREADABLE",
            "UNKNOWN",
            "UNKNOWN",
            "PARTIAL",
            "READ"
        ]
    );
    // Sem EXIF não é um estrago: foi lida, e não tem nenhum campo.
    assert_eq!(found.images[0], (Some("JPEG".to_owned()), 0));
    assert_eq!((&found.images[1], found.images.len()), (&(None, 0), 6));
    assert!(found.images[5].1 > 15);
}

/// Um bloco de EXIF num TIFF, com os campos dados: número, tipo, quantos e valor.
fn tiff(entries: &[(u16, u16, u32, u32)], after: &[u8]) -> Vec<u8> {
    let mut data = b"MM\0\x2a\0\0\0\x08".to_vec();
    data.extend((entries.len() as u16).to_be_bytes());
    for (tag, kind, count, value) in entries {
        data.extend(tag.to_be_bytes());
        data.extend(kind.to_be_bytes());
        data.extend(count.to_be_bytes());
        data.extend(value.to_be_bytes());
    }
    data.extend([0; 4]);
    data.extend(after);
    data
}

#[test]
fn one_impossible_field_does_not_hide_the_others() {
    let data = tiff(
        &[
            (0x010f, 2, 3, u32::from_be_bytes(*b"HP\0\0")),
            // Fora do ficheiro, e de um tipo que não existe.
            (0x0110, 2, 100, 0xffff_fff0),
            (0x0131, 99, 1, 0),
            (0x0112, 3, 1, 6 << 16),
            // Aponta para a lista em que está.
            (0x8769, 4, 1, 8),
        ],
        &[],
    );
    let found = read([&data[..]]);
    let of = |group: &str, tag| found.tags[&(1, group.to_owned(), tag)].clone();
    assert_eq!(of("image", 0x010f), (text("HP"), false));
    assert_eq!(of("image", 0x0110), (Owned::Null, true));
    assert_eq!(of("image", 0x0131), (Owned::Null, true));
    assert_eq!(of("image", 0x0112), (Owned::Int(6), false));
    assert_eq!(of("exif", 0x0112), (Owned::Int(6), false));
    assert_eq!(found.warnings, [(1, "IMAGE_BROKEN")]);
}

#[test]
fn a_long_value_is_cut_and_a_small_image_cannot_ask_for_endless_work() {
    let long = tiff(&[(0x927c, 7, 100_000, 26)], &[7; 100_000]);
    let found = read([&long[..]]);
    let (value, cut) = &found.tags[&(1, "image".to_owned(), 0x927c)];
    assert_eq!((value, *cut), (&Owned::Blob(vec![7; 65_536]), true));
    assert_eq!(found.warnings, []);

    // Milhares de campos com o mesmo valor grande.
    let many = vec![(0x927c, 7, 60_000, 8); 60_000];
    let many = tiff(&many, &[]);
    let started = Instant::now();
    let found = read([&many[..], IMAGES[0].1]);
    assert_eq!(found.warnings, [(1, "BUDGET_EXHAUSTED")]);
    assert!(found.images[0].1 < 100 && found.images[1].1 > 15);
    assert!(started.elapsed() < Duration::from_secs(20));
}

/// As fotografias de verdade guardam a posição do EXIF depois das imagens, às vezes dentro da própria lista.
#[test]
fn the_exif_of_a_heif_can_be_inside_its_own_list() {
    let make = |kind: &[u8; 4], content: &[&[u8]]| {
        let content = content.concat();
        let size = (content.len() as u32 + 8).to_be_bytes();
        [&size[..], kind, &content].concat()
    };
    let exif = tiff(&[(0x0112, 3, 1, 3 << 16)], &[]);
    let item = [&2_u32.to_be_bytes()[..], b"MM", &exif].concat();
    let build = |length: u32| {
        let infe = make(b"infe", &[&[2, 0, 0, 0, 0, 9, 0, 0], b"Exif\0"]);
        let iinf = make(b"iinf", &[&[0; 4], &[0, 1], &infe]);
        let place = [
            &[0, 9, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0][..],
            &length.to_be_bytes(),
        ]
        .concat();
        let iloc = make(b"iloc", &[&[1, 0, 0, 0, 0x44, 0, 0, 1], &place]);
        let idat = make(b"idat", &[&item]);
        let ftyp = make(b"ftyp", &[b"heic\0\0\0\0"]);
        [ftyp, make(b"meta", &[&[0; 4], &iinf, &idat, &iloc])].concat()
    };
    let (good, long) = (build(item.len() as u32), build(item.len() as u32 + 1));
    let found = read([&good[..], &long]);
    assert_eq!(found.images[0], (Some("HEIF".to_owned()), 1));
    assert_eq!(found.warnings, [(2, "IMAGE_BROKEN")]);
}

/// Um HEIF com o EXIF de duas imagens, em que a principal é a `main`.
fn two_in_one(main: u8) -> Vec<u8> {
    let make = |kind: &[u8; 4], content: &[&[u8]]| {
        let content = content.concat();
        let size = (content.len() as u32 + 8).to_be_bytes();
        [&size[..], kind, &content].concat()
    };
    let item = |name: &[u8; 4]| {
        let exif = tiff(&[(0x010f, 2, 4, u32::from_be_bytes(*name))], &[]);
        [&0_u32.to_be_bytes()[..], &exif].concat()
    };
    let (one, two) = (item(b"UM\0\0"), item(b"DOIS"));
    let infe = |id: u8| make(b"infe", &[&[2, 0, 0, 0, 0, id, 0, 0], b"Exif\0"]);
    let iinf = make(b"iinf", &[&[0; 4], &[0, 2], &infe(11), &infe(12)]);
    let place = |id: u8, at: usize, length: usize| {
        let (at, length) = ((at as u32).to_be_bytes(), (length as u32).to_be_bytes());
        [&[0, id, 0, 1, 0, 0, 0, 1][..], &at, &length].concat()
    };
    let places = [place(11, 0, one.len()), place(12, one.len(), two.len())].concat();
    let iloc = make(b"iloc", &[&[1, 0, 0, 0, 0x44, 0, 0, 2], &places]);
    let link = |from: u8, to: u8| make(b"cdsc", &[&[0, from, 0, 1, 0, to]]);
    let iref = make(b"iref", &[&[0; 4], &link(11, 1), &link(12, 2)]);
    let pitm = make(b"pitm", &[&[0; 4], &[0, main]]);
    let idat = make(b"idat", &[&one, &two]);
    let meta = make(b"meta", &[&[0; 4], &pitm, &iinf, &iref, &idat, &iloc]);
    [make(b"ftyp", &[b"heic\0\0\0\0"]), meta].concat()
}

/// O EXIF de outra imagem do mesmo ficheiro diz outro sítio e outra hora: nunca se junta ao da principal.
#[test]
fn the_exif_of_the_main_image_is_the_first_and_apart() {
    let found = read([&two_in_one(1)[..]]);
    assert_eq!(found.warnings, []);
    assert_eq!(found.makes, [(1, text("UM")), (2, text("DOIS"))]);
    let found = read([&two_in_one(2)[..]]);
    assert_eq!(found.makes, [(1, text("DOIS")), (2, text("UM"))]);

    let part = |name: &[u8; 4]| {
        let exif = tiff(&[(0x010f, 2, 4, u32::from_be_bytes(*name))], &[]);
        let length = (exif.len() as u16 + 8).to_be_bytes();
        [&[0xff, 0xe1][..], &length, b"Exif\0\0", &exif].concat()
    };
    let jpeg = [
        &[0xff, 0xd8][..],
        &part(b"UM\0\0"),
        &part(b"DOIS"),
        &[0xff, 0xda],
    ]
    .concat();
    let found = read([&jpeg[..]]);
    assert_eq!(found.makes, [(1, text("UM")), (2, text("DOIS"))]);
}

#[test]
fn a_cut_webp_is_damaged_and_never_without_exif() {
    let whole = IMAGES[3].1;
    for length in 12..whole.len() - 1 {
        let found = read([&whole[..length]]);
        assert_eq!(found.states, ["PARTIAL"], "{length}");
    }
    // O que vier depois do fim não é dele.
    let found = read([&[whole, &b"mais"[..]].concat()[..]]);
    assert_eq!(found.states, ["READ"]);
}

#[test]
fn text_in_utf8_and_a_bad_next_list_are_not_damage() {
    let mut data = tiff(&[(0x010f, 129, 4, u32::from_be_bytes(*b"A\xc3\xa3o"))], &[]);
    let end = data.len();
    data[end - 4..].copy_from_slice(&[0xff; 4]);
    let found = read([&data[..]]);
    assert_eq!(found.makes, [(1, text("Aão"))]);
    assert_eq!((found.warnings, &*found.states[0]), (vec![], "READ"));
}

#[test]
fn a_damaged_image_never_stops_the_parser() {
    let cases = std::env::var("FUZZ_EXIF").map_or(50_000, |cases| cases.parse().unwrap());
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let (mut warned, mut kept) = (0, 0);
    for case in 0..cases {
        let mut data = IMAGES[case % IMAGES.len()].1.to_vec();
        for _ in 0..=below(4) {
            let at = below(data.len());
            match below(5) {
                0 => data[at] ^= 1 << below(8),
                1 => data[at] = [0, 0xff, 0x7f, 1, 8, 0x80][below(6)],
                2 if below(4) == 0 => data.truncate(at.max(1)),
                3 => {
                    let from = below(data.len());
                    let copy = data[from..(from + below(40)).min(data.len())].to_vec();
                    data.splice(at..at, copy);
                }
                _ => data[at] = data[at].wrapping_add(1),
            }
        }
        let started = Instant::now();
        let found = read([&data[..], IMAGES[0].1]);
        assert!(started.elapsed() < Duration::from_secs(20), "case {case}");
        // A imagem seguinte não sofre com esta.
        assert!(found.images.len() == 2 && found.images[1].1 > 15);
        warned += usize::from(!found.warnings.is_empty());
        kept += usize::from(found.images[0].1 > 5);
    }
    assert!(warned > cases / 8 && kept > cases / 8, "{warned} {kept}");
}
