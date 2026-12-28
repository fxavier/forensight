//! Cada formato reconhecido, inteiro, cortado e estragado, e a cifra só quando se prova.
//! Mais tempo: `FUZZ_SIGNATURE=1000000 cargo test --release -p parser-signature`.

#![forbid(unsafe_code)]

mod corpus;
mod versus_file;

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use corpus::{Entry, Random, Sample, entry, noise, ole, pdf, samples, stream_pdf, zip};
use parser_api::{ReadAt, ReadError};
use parser_signature::{HEAD, TAIL, analyze};
use parser_sqlite::wire::{Decoder, Encoder, Event, Owned};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    format: String,
    encryption: String,
    proof: String,
    entropy: Option<i64>,
    state: String,
}

const FORMATS: &str = "JPEG PNG GIF BMP WEBP TIFF HEIF AVIF MP4 MOV 3GP WEBM MP3 AAC AMR OGG WAV FLAC CAF PDF \
     DOCX XLSX PPTX ODF RTF OLE ZIP APK 7Z RAR GZIP TAR SQLITE PLIST JSON XML TEXT UNKNOWN EMPTY";

/// O que sai, já passado pelo formato em que chega à aplicação, e com o que é sempre verdade já visto.
fn read<I: ReadAt>(files: impl IntoIterator<Item = I>) -> (Vec<Row>, Vec<(u32, &'static str)>) {
    let mut blocks = Vec::new();
    analyze(
        files.into_iter(),
        &mut Encoder::new(|block: &[u8]| blocks.push(block.to_vec())),
    );
    let mut decoder = Decoder::default();
    let (mut rows, mut warnings) = (Vec::new(), Vec::new());
    let text = |value: &Owned| match value {
        Owned::Text(text) => String::from_utf8(text.clone()).unwrap(),
        Owned::Null => String::new(),
        value => panic!("{value:?}"),
    };
    for block in blocks {
        let decoded = decoder.decode(&block, |_, event| match event {
            Event::Row { values, .. } => {
                let [file, format, encryption, proof, entropy, state] = &values[..] else {
                    panic!("{values:?}");
                };
                assert_eq!(file, &Owned::Int(rows.len() as i64 + 1));
                rows.push(Row {
                    format: text(format),
                    encryption: text(encryption),
                    proof: text(proof),
                    entropy: match entropy {
                        Owned::Int(entropy) => Some(*entropy),
                        _ => None,
                    },
                    state: text(state),
                });
            }
            Event::Warn { kind, page, .. } => warnings.push((page, kind.code())),
            Event::Table | Event::End(_) => {}
        });
        decoded.unwrap();
    }
    assert!(decoder.ended());
    for (row, number) in rows.iter().zip(1..) {
        let unreadable = warnings.contains(&(number, "FILE_UNREADABLE"));
        assert_eq!(unreadable, row.state == "UNREADABLE");
        assert_eq!(unreadable, row.format.is_empty());
        assert!(unreadable || FORMATS.split(' ').any(|format| format == row.format));
        assert_eq!(row.encryption == "ENCRYPTED", !row.proof.is_empty());
        let possible = row.encryption == "POSSIBLE";
        assert!(!possible || row.format == "UNKNOWN" && row.entropy >= Some(7950));
        assert!(
            row.entropy
                .is_none_or(|entropy| (0..=8000).contains(&entropy))
        );
        assert!(row.entropy.is_none() || row.format == "UNKNOWN");
    }
    (rows, warnings)
}

fn one(data: &[u8]) -> Row {
    let (mut rows, warnings) = read([data]);
    assert_eq!((rows.len(), warnings), (1, vec![]));
    rows.remove(0)
}

/// Conta o que lhe pedem.
struct Counted<'a> {
    data: &'a [u8],
    asked: RefCell<Vec<(u64, u64)>>,
}

impl<'a> Counted<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            asked: RefCell::default(),
        }
    }

    /// Nunca mais do que o princípio e o fim, nem o mesmo byte duas vezes.
    fn check(&self) {
        let mut asked = self.asked.borrow().clone();
        asked.sort_unstable();
        assert!(asked.len() <= 2, "{asked:?}");
        assert!(asked.windows(2).all(|two| two[0].0 + two[0].1 <= two[1].0));
        assert!(asked.iter().map(|(_, length)| length).sum::<u64>() <= HEAD + TAIL);
    }
}

impl ReadAt for Counted<'_> {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        self.asked.borrow_mut().push((off, buf.len() as u64));
        self.data.read_at(off, buf)
    }
}

/// Só se lê até aqui.
struct Broken<'a>(&'a [u8], u64);

impl ReadAt for Broken<'_> {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        if off + buf.len() as u64 > self.1 {
            return Err(ReadError);
        }
        self.0.read_at(off, buf)
    }
}

#[test]
fn every_sample_is_what_it_is() {
    let samples = samples();
    let (rows, warnings) = read(samples.iter().map(|sample| &sample.data[..]));
    assert_eq!((rows.len(), warnings), (samples.len(), vec![]));
    for (sample, row) in samples.iter().zip(&rows) {
        let name = sample.name;
        assert_eq!(row.format, sample.format, "{name}");
        assert_eq!(row.proof, sample.proof.unwrap_or_default(), "{name}");
        assert_ne!(row.encryption, "POSSIBLE", "{name}");
        let state = if sample.partial { "PARTIAL" } else { "READ" };
        assert_eq!(row.state, state, "{name}");
    }
    // Não falta nenhum formato.
    for format in FORMATS.split(' ') {
        assert!(samples.iter().any(|one| one.format == format), "{format}");
    }
}

/// O que um pedaço do princípio ainda pode ser, com verdade.
fn may_be(sample: &Sample, part: &[u8], format: &str) -> bool {
    let inner: &[&str] = match sample.format {
        "DOCX" | "XLSX" | "PPTX" | "APK" => &["ZIP"],
        // O de um OpenDocument que não começa pelo `mimetype`.
        "ODF" => &["ZIP"],
        "PLIST" => &["XML"],
        _ => &[],
    };
    let text = || {
        let wide = part.starts_with(b"\xff\xfe") || part.starts_with(b"\xfe\xff");
        wide || std::str::from_utf8(part).is_ok()
    };
    format == sample.format
        || format == "UNKNOWN"
        || inner.contains(&format)
        || (format == "EMPTY" && part.is_empty())
        || (format == "TEXT" && text())
}

#[test]
fn a_cut_file_is_never_something_else() {
    let mut cases = 0;
    for sample in samples() {
        let whole = sample.data.len();
        let near = (0..whole.min(2048)).chain((2048..whole).step_by(whole.max(4096) / 64));
        for length in near.chain(whole.saturating_sub(80)..whole) {
            let part = &sample.data[..length];
            let row = one(part);
            let name = sample.name;
            assert!(
                may_be(&sample, part, &row.format),
                "{name} {length} {row:?}"
            );
            assert!(
                sample.proof.is_some() || row.proof.is_empty(),
                "{name} {length}"
            );
            cases += 1;
        }
    }
    assert!(cases > 40_000, "{cases}");
}

#[test]
fn random_bytes_are_never_a_format() {
    for seed in 0..20_000 {
        let size = 64 + seed as usize % 2000;
        assert_eq!(one(&noise(seed, size)).format, "UNKNOWN", "{seed}");
    }
    for (seed, size) in (0..40).zip(
        [8192, 65_536, 70_000, 196_608, 196_609, 500_000]
            .iter()
            .cycle(),
    ) {
        let row = one(&noise(seed, *size));
        assert_eq!(
            (&*row.format, &*row.encryption),
            ("UNKNOWN", "POSSIBLE"),
            "{seed}"
        );
    }
    // Um byte a menos do que a amostra mínima não chega para o dizer, mas mede-se.
    let row = one(&noise(1, 8191));
    assert_eq!(
        (&*row.encryption, row.entropy > Some(7950)),
        ("NOT_SEEN", true)
    );
    let row = one(&[0; 100_000]);
    assert_eq!((&*row.encryption, row.entropy), ("NOT_SEEN", Some(0)));
}

/// O princípio e o fim juntam-se sem contar nada duas vezes.
#[test]
fn the_entropy_counts_each_byte_once() {
    // Só o princípio é ao acaso; contado duas vezes, os zeros pesavam menos.
    let mut data = noise(9, 65_536);
    data.extend([0; 30_000]);
    let shares = |zeros: f64, total: f64| {
        let share = zeros / total;
        let other = (1.0 - share) / 255.0;
        -share * share.log2() - 255.0 * other * other.log2()
    };
    let exact = shares(30_000.0 + 256.0, 95_536.0) * 1000.0;
    let found = one(&data).entropy.unwrap() as f64;
    assert!((found - exact).abs() < 15.0, "{found} {exact}");
}

#[test]
fn pictures_and_videos_never_look_encrypted() {
    for sample in samples() {
        // O filme cortado não tem mais nada depois dos dados: com lixo a seguir, já não é um.
        let known = matches!(sample.format, "JPEG" | "MP4" | "MOV" | "HEIF");
        if known && !sample.partial {
            let mut data = sample.data;
            data.extend(noise(4, 300_000));
            let counted = Counted::new(&data);
            let (rows, _) = read([&counted]);
            assert_eq!(rows[0].encryption, "NOT_SEEN");
            if sample.format != "MOV" {
                // O princípio chega: o fim custava mais um pedaço do cofre.
                assert_eq!(*counted.asked.borrow(), [(0, HEAD)]);
            }
        }
    }
}

#[test]
fn a_file_that_cannot_be_read_says_so_and_the_others_are_read() {
    let noise = noise(1, 300_000);
    let jpeg = samples().remove(0).data;
    let long = [jpeg.clone(), noise.clone()].concat();
    let files: [&dyn ReadAt; 6] = [
        &&jpeg[..],
        // Nem o princípio.
        &Broken(&jpeg, 0),
        // O princípio lê-se, mas é o fim que diria o que é.
        &Broken(&noise, HEAD),
        // Aqui não faz falta.
        &Broken(&long, HEAD),
        &&b""[..],
        &&noise[..],
    ];
    let (rows, warnings) = read(files);
    let formats = rows.iter().map(|row| &*row.format).collect::<Vec<_>>();
    assert_eq!(formats, ["JPEG", "", "", "JPEG", "EMPTY", "UNKNOWN"]);
    assert_eq!(warnings, [(2, "FILE_UNREADABLE"), (3, "FILE_UNREADABLE")]);
    // Cada formato que precisa do fim também o pede outra vez.
    let mut asked = 0;
    for sample in samples()
        .iter()
        .filter(|sample| sample.data.len() as u64 > HEAD)
    {
        let counted = Counted::new(&sample.data);
        read([&counted]);
        counted.check();
        let needs = counted.asked.borrow().len() == 2;
        let (rows, _) = read([Broken(&sample.data, HEAD)]);
        assert_eq!(rows[0].state == "UNREADABLE", needs, "{}", sample.name);
        asked += usize::from(needs);
    }
    assert!(asked > 8, "{asked}");
}

/// A assinatura está certa, mas o que vem a seguir não pode ser desse formato.
#[test]
fn a_signature_alone_is_not_enough() {
    let changed = |name: &str, at: usize, bytes: &[u8]| {
        let mut data = samples()
            .into_iter()
            .find(|sample| sample.name == name)
            .unwrap()
            .data;
        data[at..at + bytes.len()].copy_from_slice(bytes);
        one(&data)
    };
    for (name, at, bytes) in [
        ("jpeg", 3, &[0xd9][..]),
        ("jpeg", 3, &[0]),
        ("png", 12, b"IDAT"),
        ("gif", 25, &[0]),
        ("bmp", 26, &[2]),
        ("bmp", 14, &[41]),
        ("webp", 12, b"XXXX"),
        ("tiff", 4, &[0xff; 4]),
        ("mp4", 3, &[13]),
        ("mp3", 417, &[0]),
        ("aac", 0, &[0xfe]),
        ("ogg", 5, &[0]),
        ("wav", 12, &[1]),
        ("flac", 7, &[35]),
        ("caf", 8, b"data"),
        ("sqlite", 16, &[3, 0]),
        ("sqlite", 21, &[65]),
        ("gzip", 3, &[0xe0]),
        ("tar", 0, b"N"),
        ("tar v7", 148, b"0000001"),
        ("ole", 26, &[5]),
        ("7z", 6, &[1]),
        ("rar4", 9, &[0x74]),
        ("rar5", 13, &[3]),
        ("old mov", 12, b"xxxx"),
        ("webm", 4, &[0xff]),
        ("mp4 fragment, moof", 12, b"xxxx"),
        ("mp4 fragment, styp", 3, &[13]),
    ] {
        assert_eq!(changed(name, at, bytes).format, "UNKNOWN", "{name} {at}");
    }
    // Os que se conhecem e não estão na lista: aqui, deixar de os reconhecer é passarem a parecer cifrados.
    for (name, at, bytes) in [
        ("asf", 15, &[0][..]),
        ("flv", 4, &[2]),
        ("mpeg-ts", 188, &[0x46]),
        ("mpeg-ts", 1, &[0x80]),
        ("mpeg-ts, 192 bytes", 196, &[0]),
        ("mpeg-ps", 6, &[0]),
        ("mpeg-ps of mpeg-1", 6, &[0]),
        ("h264", 5, &[1]),
        ("h264", 18, &[0x65]),
        ("woff2", 8, &[1]),
        ("lz4", 5, &[0x41]),
        ("cab", 25, &[2]),
    ] {
        assert_eq!(
            changed(name, at, bytes).encryption,
            "POSSIBLE",
            "{name} {at}"
        );
    }
    // Um texto com um `G` de 188 em 188 letras é um texto.
    let lines = format!("G{}\n", "a".repeat(186)).repeat(20);
    assert_eq!(one(lines.as_bytes()).format, "TEXT");
    // Sem o fim, uma lista de propriedades não se lê, por mais que o princípio esteja certo.
    let end = include_bytes!("../fixtures/binary.plist").len() - 32;
    for (at, bytes) in [(6, &[0][..]), (8, &[0xff]), (16, &[9]), (24, &[9])] {
        let row = changed("plist", end + at, bytes);
        assert_eq!((&*row.format, &*row.state), ("PLIST", "PARTIAL"), "{at}");
    }
}

fn proof(data: &[u8], format: &str) -> String {
    let row = one(data);
    assert_eq!(row.format, format);
    row.proof
}

#[test]
fn a_pdf_is_encrypted_only_by_the_key_of_its_trailer() {
    const YES: &str = "PDF_TRAILER";
    for (body, trailer, expected) in [
        ("", "<< /Size 1 /Encrypt 5 0 R >>", YES),
        (
            "",
            "<</Size 1/Encrypt<</Filter/Standard>>/ID[<00><00>]>>",
            YES,
        ),
        ("", "<< /Size 1 /#45ncrypt 5 0 R >>", YES),
        (
            "",
            "<< /Info (a \\) (b) /Encrypt) % >>\n /Encrypt 5 0 R >> % fim",
            YES,
        ),
        ("", "<< /Size 1 >>", ""),
        ("", "<< /Size 1 /Encrypt null >>", ""),
        ("", "<< /Size 1 /EncryptMetadata 5 0 R >>", ""),
        ("", "<< /Size 1 % /Encrypt 5 0 R\n >>", ""),
        ("", "<< /Info (/Encrypt 5 0 R) >>", ""),
        (
            "",
            "<< /Info (\\(/Encrypt 5 0 R) /ID [/Encrypt 5 0 R] >>",
            "",
        ),
        ("", "<< /Extra << /Encrypt 5 0 R >> >>", ""),
        ("", "<< /Extra /Encrypt /Size 1 >>", ""),
        (
            "1 0 obj (/Encrypt 5 0 R) endobj % /Encrypt 5 0 R",
            "<< /Size 1 >>",
            "",
        ),
        (
            "1 0 obj << >> stream\ntrailer << /Encrypt 5 0 R >>\nstartxref\n0\n%%EOF\nendstream",
            "<< /Size 1 >>",
            "",
        ),
    ] {
        let row = one(&pdf(body, trailer));
        assert_eq!((&*row.proof, &*row.state), (expected, "READ"), "{trailer}");
    }
    // Sem `/Type /XRef` não é o dicionário das referências, e não prova nada.
    let other = String::from_utf8(stream_pdf("/Encrypt 5 0 R"))
        .unwrap()
        .replace("X#52ef", "Other");
    let row = one(other.as_bytes());
    assert_eq!((&*row.proof, &*row.state), ("", "PARTIAL"));
    // O sítio não está certo: vale o «trailer» que está mesmo antes do fim, mas só para provar.
    for (trailer, expected) in [("<< /Encrypt 5 0 R >>", YES), ("<< /Size 1 >>", "")] {
        let moved = String::from_utf8(pdf("", trailer))
            .unwrap()
            .replace("startxref\n10", "startxref\n12");
        let row = one(moved.as_bytes());
        let state = if expected.is_empty() {
            "PARTIAL"
        } else {
            "READ"
        };
        assert_eq!((&*row.proof, &*row.state), (expected, state));
    }
    // Um PDF cortado, com outro, cifrado, lá dentro.
    let inner = pdf("", "<< /Encrypt 5 0 R >>");
    let cut = [
        &b"%PDF-1.4\n1 0 obj << >> stream\n"[..],
        &inner,
        &[b'a'; 3000],
    ]
    .concat();
    assert_eq!(proof(&cut, "PDF"), "");
}

#[test]
fn an_office_document_is_encrypted_only_by_the_streams_of_its_root() {
    let both = ["EncryptionInfo", "EncryptedPackage"];
    assert_eq!(proof(&ole(&both, &[]), "OLE"), "OFFICE_PACKAGE");
    assert_eq!(
        proof(&ole(&["ENCRYPTIONINFO", "encryptedpackage"], &[]), "OLE"),
        "OFFICE_PACKAGE"
    );
    assert_eq!(proof(&ole(&both[1..], &[]), "OLE"), "");
    // Um documento às claras com outro, cifrado, lá dentro.
    assert_eq!(proof(&ole(&["WordDocument"], &both), "OLE"), "");
    // As mesmas letras, mas no texto do documento.
    let mut text = ole(&["WordDocument"], &[]);
    for name in both {
        text.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        text.extend([0; 2]);
    }
    assert_eq!(proof(&text, "OLE"), "");

    // O diretório no meio de um ficheiro grande não se vê; no fim, sim.
    let small = ole(&both, &[]);
    let place = |sector: u32, size: usize| {
        let mut data = small.clone();
        data.resize(size, 0);
        let at = 512 * (sector as usize + 1);
        data.copy_within(1024..1536, at);
        data[1024..1536].fill(0);
        data[48..52].copy_from_slice(&sector.to_le_bytes());
        // A FAT vai com ele: é o seu próprio fim da cadeia.
        let fat = at + 512;
        data[fat..fat + 512].fill(0xff);
        data[fat + 4 * (sector as usize % 128)..][..4]
            .copy_from_slice(&0xffff_fffe_u32.to_le_bytes());
        data[76 + 4 * (sector as usize / 128)..][..4].copy_from_slice(&(sector + 1).to_le_bytes());
        let counted = Counted::new(&data);
        let (rows, _) = read([&counted]);
        assert_eq!(
            counted.asked.borrow().len(),
            if sector < 1000 { 1 } else { 2 }
        );
        rows[0].clone()
    };
    // E o fim não se vai buscar para nada.
    let row = place(400, 1 << 20);
    assert_eq!((&*row.proof, &*row.state), ("", "PARTIAL"));
    let row = place(2000, 1 << 20);
    assert_eq!((&*row.proof, &*row.state), ("OFFICE_PACKAGE", "READ"));

    // Uma cadeia e uma árvore que voltam atrás.
    let mut round = ole(&["WordDocument"], &[]);
    round[512 + 4..512 + 8].copy_from_slice(&1_u32.to_le_bytes());
    round[1024 + 128 + 72..][..4].copy_from_slice(&1_u32.to_le_bytes());
    let row = one(&round);
    assert_eq!((&*row.proof, &*row.state), ("", "PARTIAL"));
}

#[test]
fn a_zip_with_lies_is_only_a_zip() {
    let good = zip(&[
        entry("[Content_Types].xml", b"1"),
        entry("_rels/.rels", b"2"),
        entry("word/document.xml", b"3"),
    ]);
    assert_eq!(one(&good).format, "DOCX");
    let end = good.len() - 22;
    let entry_at = corpus::find(&good, b"PK\x01\x02");
    // O tamanho e o sítio do diretório, os do comentário, e os dos nomes.
    for (at, bytes) in [
        (end + 12, &[0xff, 0xff, 0xff, 0x7f][..]),
        (end + 12, &[5, 0, 0, 0]),
        (end + 16, &[0xff, 0xff, 0xff, 0x7f]),
        (end + 20, &[1, 0]),
        (entry_at + 28, &[0xff, 0xff]),
        (entry_at + 30, &[9, 0]),
        (entry_at, b"PK\x03\x04"),
    ] {
        let mut data = good.clone();
        data[at..at + bytes.len()].copy_from_slice(bytes);
        let row = one(&data);
        assert_eq!(
            (&*row.format, &*row.proof, &*row.state),
            ("ZIP", "", "PARTIAL"),
            "{at}"
        );
    }
    // Um comentário que finge ser o fim de outro ZIP: vale o último.
    let fake = [&good[..end + 20], &[22, 0], &zip(&[])].concat();
    assert_eq!(one(&fake).format, "ZIP");
    // Um nome só conta na raiz, e inteiro.
    let near = zip(&[
        entry("a/AndroidManifest.xml", b"1"),
        entry("androidmanifest.xml", b"2"),
    ]);
    assert_eq!(one(&near).format, "ZIP");
    // Os dois ao mesmo tempo não são nenhum.
    let two = [
        entry("[Content_Types].xml", b"1"),
        entry("_rels/.rels", b"2"),
        entry("word/document.xml", b"3"),
        entry("xl/workbook.xml", b"4"),
    ];
    let row = one(&zip(&two));
    assert_eq!((&*row.format, &*row.state), ("ZIP", "PARTIAL"));
    // O diretório e os ficheiros têm de dizer o mesmo da cifra. Aqui, só um deles é que está mesmo cifrado.
    let files = [
        entry("a", b"1"),
        Entry {
            flags: 1,
            ..entry("b", b"2")
        },
    ];
    let row = one(&corpus::decoy(&zip(&files)));
    assert_eq!((&*row.proof, &*row.state), ("ZIP_ENTRY", "READ"));
    let mut hidden = zip(&files[1..]);
    let at = corpus::find(&hidden, b"PK\x01\x02");
    hidden[at + 8] = 0;
    let row = one(&hidden);
    assert_eq!((&*row.proof, &*row.state), ("", "PARTIAL"));
    // Se o princípio de um ficheiro não se vê, vale o que diz o diretório.
    static LARGE: [u8; 400_000] = [7; 400_000];
    let last = Entry {
        flags: 1,
        ..entry("c", b"3")
    };
    let mut far = zip(&[entry("a", &LARGE), last, entry("b", &LARGE)]);
    let row = one(&far);
    assert_eq!((&*row.proof, &*row.state), ("ZIP_ENTRY", "READ"));
    far[400_031 + 6] = 0;
    assert_eq!(one(&far), row);
    // Sem o diretório à vista, o primeiro ficheiro ainda o diz, e sem ele não se inventa.
    let many = |flags| {
        let one = Entry {
            flags,
            ..entry("um/nome/de/tamanho/normal", b"")
        };
        zip(&vec![one; 3000])
    };
    assert_eq!(proof(&many(1), "ZIP"), "ZIP_ENTRY");
    assert_eq!(proof(&many(0), "ZIP"), "");
}

#[test]
fn text_and_json_are_what_the_whole_window_says() {
    for (text, format) in [
        ("[1, 2", "TEXT"),
        ("[1, 2]]", "TEXT"),
        ("{\"a\" 1}", "TEXT"),
        ("{\"a\": 01}", "TEXT"),
        ("[1.]", "TEXT"),
        ("[1,]", "TEXT"),
        ("{} {}", "TEXT"),
        ("\"a\"", "TEXT"),
        ("[\"a\nb\"]", "TEXT"),
        ("[\"\\x\"]", "TEXT"),
        ("\u{feff}{\"a\": -0.5E-2}", "JSON"),
        ("[]", "JSON"),
        ("<plist version=\"1.0\"/>", "PLIST"),
        ("<!-- <plist> --><a/>", "TEXT"),
        ("<?xml version=\"1.0\"?><!-- <plist > --><a/>", "XML"),
        ("a\0b", "UNKNOWN"),
        ("a\x7f", "UNKNOWN"),
        ("\x1b[31mvermelho", "TEXT"),
    ] {
        assert_eq!(one(text.as_bytes()).format, format, "{text:?}");
    }
    let deep = "[".repeat(80_000) + &"]".repeat(80_000);
    assert_eq!(one(deep.as_bytes()).format, "JSON");
    // Um texto que deixa de o ser no fim, ou só por ter um número ímpar de bytes.
    let mut text = "Olá\n".repeat(60_000).into_bytes();
    *text.last_mut().unwrap() = 0;
    assert_eq!(one(&text).format, "UNKNOWN");
    assert_eq!(one(b"\xff\xfea\0b").format, "UNKNOWN");
    assert_eq!(one(b"\xff\xfe\0\0a\0\0\0").format, "UNKNOWN");
}

/// Estraga as amostras e junta-lhes bytes ao acaso: nada para o parser, nem o faz ler mais ou inventar.
#[test]
fn a_damaged_file_never_stops_the_parser() {
    let number = |name, other| std::env::var(name).map_or(other, |text| text.parse().unwrap());
    let cases: usize = number("FUZZ_SIGNATURE", 20_000);
    let mut random = Random::new(number("FUZZ_SEED", 0) as u64);
    let samples = samples();
    let (mut slowest, mut kept, mut lost) = (Duration::ZERO, 0, 0);
    for case in 0..cases {
        let mut data = if case % 8 == 7 {
            // Só ruído, com o princípio de um formato.
            let sample = &samples[random.below(samples.len())].data;
            let start = &sample[..random.below(40).min(sample.len())];
            let size = [100, 3000, 70_000, 250_000][random.below(4) & random.below(4)];
            [start, &noise(random.next(), size)].concat()
        } else {
            let mut sample = samples[case % samples.len()].data.clone();
            // As grandes mudam-se quase sempre onde se leem.
            if sample.len() > 100_000 && random.below(4) != 0 {
                sample.drain(1000..sample.len() - 60_000);
            }
            sample
        };
        for _ in 0..=random.below(6) {
            if data.is_empty() {
                break;
            }
            // Metade perto das pontas: é aí que está quase tudo o que se lê.
            let near = data.len().min(200);
            let at = match random.below(4) {
                0 => random.below(near),
                1 => data.len() - 1 - random.below(near),
                _ => random.below(data.len()),
            };
            match random.below(7) {
                0 => data[at] ^= 1 << random.below(8),
                1 => data[at] = [0, 0xff, 0x7f, 1, 8, 0x80][random.below(6)],
                2 if random.below(4) == 0 => data.truncate(at),
                3 => {
                    let from = random.below(data.len());
                    let copy = data[from..(from + random.below(40)).min(data.len())].to_vec();
                    data.splice(at..at, copy);
                }
                4 => {
                    let size = random.next().to_le_bytes();
                    let length = (data.len() - at).min(1 << random.below(4));
                    data[at..at + length].copy_from_slice(&size[..length]);
                }
                5 => {
                    let end = (at + random.below(16)).min(data.len());
                    data[at..end].fill([0, 0xff][random.below(2)]);
                }
                _ => data[at] = data[at].wrapping_add(1),
            }
        }
        let counted = Counted::new(&data);
        let after = Counted::new(&samples[0].data);
        let started = Instant::now();
        let (rows, warnings) = read([&counted, &after]);
        slowest = slowest.max(started.elapsed());
        counted.check();
        // O ficheiro seguinte não sofre com este.
        assert!(rows.len() == 2 && warnings.is_empty(), "case {case}");
        assert_eq!(rows[1].format, "JPEG", "case {case}");
        kept += usize::from(rows[0].format != "UNKNOWN");
        lost += usize::from(rows[0].format == "UNKNOWN");
    }
    println!("{cases} cases, {kept} recognised, {lost} not, slowest {slowest:?}");
    assert!(slowest < Duration::from_secs(5));
    assert!(kept > cases / 8 && lost > cases / 20, "{kept} {lost}");
}
