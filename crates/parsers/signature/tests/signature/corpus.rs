//! As amostras: as que vieram de programas a sério (`fixtures/make.py`), e as que se fazem aqui a partir das
//! normas.

/// Um ficheiro, e o que se tem de dizer dele.
pub struct Sample {
    pub name: &'static str,
    pub format: &'static str,
    pub proof: Option<&'static str>,
    pub partial: bool,
    pub data: Vec<u8>,
}

fn sample(name: &'static str, format: &'static str, data: impl Into<Vec<u8>>) -> Sample {
    Sample {
        name,
        format,
        proof: None,
        partial: false,
        data: data.into(),
    }
}

impl Sample {
    fn proved(mut self, proof: &'static str) -> Self {
        self.proof = Some(proof);
        self
    }

    fn part(mut self) -> Self {
        self.partial = true;
        self
    }
}

macro_rules! fixture {
    ($name:literal) => {
        &include_bytes!(concat!("../fixtures/", $name))[..]
    };
}

macro_rules! photo {
    ($name:literal) => {
        &include_bytes!(concat!("../../../exif/tests/fixtures/", $name))[..]
    };
}

pub fn samples() -> Vec<Sample> {
    let mut samples = images();
    samples.extend(media());
    samples.extend(documents());
    samples.extend(archives());
    samples.extend(texts());
    samples
}

fn images() -> Vec<Sample> {
    vec![
        sample("jpeg", "JPEG", photo!("photo.jpg")),
        sample("png", "PNG", photo!("photo.png")),
        sample(
            "png of an iphone app",
            "PNG",
            *b"\x89PNG\r\n\x1a\n\0\0\0\x04CgBI\x50\0\x20\x02",
        ),
        sample("webp", "WEBP", photo!("photo.webp")),
        sample("tiff", "TIFF", photo!("photo.tif")),
        sample("heic", "HEIF", photo!("photo.heic")),
        sample("gif", "GIF", fixture!("cor.gif")),
        sample("bmp", "BMP", fixture!("cor.bmp")),
        sample("jp2", "UNKNOWN", fixture!("cor.jp2")),
        sample(
            "jxl",
            "UNKNOWN",
            *b"\0\0\0\x0cJXL \r\n\x87\n\0\0\0\x14ftypjxl ",
        ),
        sample("avif", "AVIF", ftyp(b"avif", &[b"mif1", b"miaf"])),
        sample("avif mif1", "AVIF", ftyp(b"mif1", &[b"miaf", b"avif"])),
        sample("heif mif1", "HEIF", ftyp(b"mif1", &[b"mif1", b"heic"])),
    ]
}

fn media() -> Vec<Sample> {
    let moov = atom(b"moov", &atom(b"mvhd", &[0; 100]));
    let mdat = atom(b"mdat", &[7; 50]);
    let mp3 = mp3_frame().repeat(4);
    vec![
        sample("mp4", "MP4", ftyp(b"isom", &[b"isom", b"iso2", b"mp41"])),
        // O iPhone e o Android escrevem marcas de umas e de outras: manda a principal.
        sample("mov", "MOV", ftyp(b"qt  ", &[b"qt  "])),
        sample("3gp", "3GP", ftyp(b"3gp4", &[b"isom", b"3gp4"])),
        sample(
            "other main brand",
            "MP4",
            ftyp(b"XYZW", &[b"XYZW", b"mp42"]),
        ),
        sample("no known brand", "UNKNOWN", ftyp(b"XYZW", &[b"XYZW"])),
        sample("old mov", "MOV", moov.clone()),
        sample(
            "old mov, wide",
            "MOV",
            [atom(b"wide", &[]), mdat.clone(), moov].concat(),
        ),
        sample("old mov, cut", "MOV", mdat).part(),
        sample("m4a", "MP4", fixture!("som.m4a")),
        sample("3gp audio", "3GP", fixture!("som.3gp")),
        sample("mp4 after free", "MP4", [atom(b"free", &[0; 30]), ftyp(b"isom", &[b"mp41"])].concat()),
        sample("mov after wide", "MOV", [atom(b"wide", &[]), ftyp(b"qt  ", &[b"qt  "])].concat()),
        sample("mp4 fragment, styp", "MP4", [atom(b"styp", b"msdh\0\0\0\0msdhmsix"), moof(), atom(b"mdat", &noise(8, 20_000))].concat()).part(),
        sample("mp4 fragment, moof", "MP4", [moof(), atom(b"mdat", &noise(8, 20_000))].concat()).part(),
        sample("asf", "UNKNOWN", with_noise(b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\0\xaa\0\x62\xce\x6c\x1e\x02\0\0\0\0\0\0\x06\0\0\0\x01\x02")),
        sample("flv", "UNKNOWN", with_noise(b"FLV\x01\x05\0\0\0\x09\0\0\0\0\x09\0\0\x30")),
        sample("mpeg-ts", "UNKNOWN", packets(0)),
        sample("mpeg-ts, 192 bytes", "UNKNOWN", packets(4)),
        sample("mpeg-ps", "UNKNOWN", with_noise(b"\0\0\x01\xba\x44\0\x04\0\x04\x01\x01\x89\xc3\xf8\0\0\x01\xbb")),
        sample("mpeg-ps of mpeg-1", "UNKNOWN", with_noise(b"\0\0\x01\xba\x21\0\x01\0\x01\x80\x1b\x91\0\0\x01\xbb")),
        sample("h264", "UNKNOWN", with_noise(b"\0\0\0\x01\x67\x42\xc0\x1e\xd9\0\xa0\x47\xfe\xc8\0\0\0\x01\x68\xce\x3c\x80\0\0\0\x01\x65\x88")),
        sample("h264 with a delimiter", "UNKNOWN", with_noise(b"\0\0\0\x01\x09\xf0\0\0\0\x01\x27\x64\0\x1f\xac\x2b\x40\0\0\0\x01\x28\xee\x3c\xb0\0\0\x01\x65")),
        sample("webm", "WEBM", ebml(b"webm")),
        sample("matroska", "UNKNOWN", ebml(b"matroska")),
        sample(
            "avi",
            "UNKNOWN",
            *b"RIFF\x20\0\0\0AVI LIST\x14\0\0\0hdrlavih",
        ),
        sample("mp3", "MP3", mp3.clone()),
        sample("mp3 with id3", "MP3", id3(30, &mp3)),
        sample("mp3 with a cover", "MP3", id3(100_000, &mp3)),
        sample(
            "mp3 with a big cover",
            "MP3",
            id3(300_000, &mp3_frame().repeat(400)),
        )
        .part(),
        sample("aac with id3", "AAC", id3(30, fixture!("som.aac"))),
        sample("flac with id3", "FLAC", id3(30, fixture!("som.flac"))),
        sample(
            "ape with id3",
            "UNKNOWN",
            id3(30, b"MAC \x96\x0f\0\0\x34\0\0\0"),
        ),
        sample("aac", "AAC", fixture!("som.aac")),
        sample(
            "amr",
            "AMR",
            [&b"#!AMR\n"[..], &[&[0x3c][..], &[9; 31]].concat().repeat(4)].concat(),
        ),
        sample(
            "amr-wb",
            "AMR",
            [&b"#!AMR-WB\n"[..], &[&[4][..], &[9; 17]].concat().repeat(4)].concat(),
        ),
        sample("ogg", "OGG", ogg()),
        sample("wav", "WAV", fixture!("som.wav")),
        sample("flac", "FLAC", fixture!("som.flac")),
        sample("caf", "CAF", fixture!("som.caf")),
    ]
}

fn documents() -> Vec<Sample> {
    let office = |main: &'static str| {
        zip(&[
            entry("[Content_Types].xml", b"<Types/>"),
            entry("_rels/.rels", b"<Relationships/>"),
            entry(main, b"<x/>"),
        ])
    };
    let odf = |manifest: &'static [u8]| {
        zip(&[
            entry("mimetype", b"application/vnd.oasis.opendocument.text"),
            entry("content.xml", b"\x01\x02\x03\x04"),
            entry("META-INF/manifest.xml", manifest),
        ])
    };
    let word: &[&str] = &["WordDocument", "1Table"];
    vec![
        sample("pdf", "PDF", fixture!("plain.pdf")),
        sample("pdf rc4", "PDF", fixture!("rc4.pdf")).proved("PDF_TRAILER"),
        sample("pdf aes", "PDF", fixture!("aes.pdf")).proved("PDF_TRAILER"),
        sample("pdf, large", "PDF", large_pdf("")),
        sample("pdf, large, encrypted", "PDF", large_pdf("/Encrypt 5 0 R")).proved("PDF_TRAILER"),
        sample("pdf, stream", "PDF", stream_pdf("/ID [(a) (b)]")),
        sample("pdf, stream, encrypted", "PDF", stream_pdf("/Encrypt 5 0 R")).proved("PDF_TRAILER"),
        sample("pdf, cut", "PDF", &fixture!("rc4.pdf")[..300]).part(),
        sample("pdf after other bytes", "PDF", [b"lixo\n".repeat(20), fixture!("rc4.pdf").to_vec()].concat())
            .proved("PDF_TRAILER"),
        // O dicionário lia-se duas vezes, e cada número procurava uma referência: era o ficheiro mais caro.
        sample("pdf, endless keys", "PDF", [&b"%PDF-1.4\nxref\n0 1\ntrailer<<"[..], &b"/A 1".repeat(49_000), b"\nstartxref\n9\n%%EOF"].concat()).part(),
        sample("rtf", "RTF", fixture!("nota.rtf")),
        sample("doc", "OLE", fixture!("nota.doc")),
        sample("ole", "OLE", ole(word, &[])),
        sample("docx encrypted", "OLE", fixture!("encrypted.docx")).proved("OFFICE_PACKAGE"),
        sample("ole encrypted", "OLE", ole(&["EncryptionInfo", "EncryptedPackage"], &[]))
            .proved("OFFICE_PACKAGE"),
        sample("docx", "DOCX", fixture!("nota.docx")),
        sample("docx, by hand", "DOCX", office("word/document.xml")),
        sample("xlsx", "XLSX", office("xl/workbook.xml")),
        sample("pptx", "PPTX", office("ppt/presentation.xml")),
        sample("xlsb", "ZIP", office("xl/workbook.bin")).part(),
        sample("odt", "ODF", fixture!("nota.odt")),
        sample("odt encrypted", "ODF", odf(b"<manifest:manifest><manifest:file-entry><manifest:encryption-data manifest:checksum=\"x\"/>"))
            .proved("ODF_MANIFEST"),
        // O manifesto está comprimido. Um ficheiro cifrado fica sempre sem compressão: um destes não está, e do
        // outro não se sabe.
        sample("odt, manifest compressed", "ODF", odf_packed(8)),
        sample("odt, manifest and content unknown", "ODF", odf_packed(0)).part(),
        sample("odt, only a comment", "ODF", odf(b"<manifest:manifest><!-- <manifest:encryption-data > --></manifest:manifest>")),
        sample("odt, first entry is another", "ODF", zip(&[
            entry("content.xml", b"<x/>"),
            entry("mimetype", b"application/vnd.oasis.opendocument.text"),
            entry("META-INF/manifest.xml", b"<x/>"),
        ])),
    ]
}

fn archives() -> Vec<Sample> {
    let android = entry("AndroidManifest.xml", b"\x03\0\x08\0");
    let mut masked = zip(&[Entry {
        flags: 1 | 1 << 13,
        ..entry("1", b"abc")
    }]);
    // Um diretório cifrado já não começa por uma entrada.
    let at = find(&masked, b"PK\x01\x02");
    masked[at..at + 40].fill(0xa7);
    vec![
        sample("zip", "ZIP", fixture!("plain.zip")),
        sample("zip, empty", "ZIP", zip(&[])),
        sample("zip, zip64", "ZIP", zip64(&zip(&[entry("a", b"1")]))),
        sample(
            "zip after other bytes",
            "ZIP",
            [zip(&[entry("a", b"1")]), zip(&[entry("b", b"2")])].concat(),
        ),
        sample("zip -P", "ZIP", fixture!("crypto.zip")).proved("ZIP_ENTRY"),
        sample("zip aes", "ZIP", fixture!("aes.zip")).proved("ZIP_ENTRY"),
        // Um IPA da Apple usa o 99 para outra compressão.
        sample(
            "zip, method 99",
            "ZIP",
            zip(&[Entry {
                method: 99,
                ..entry("a", b"1")
            }]),
        ),
        sample("zip, directory encrypted", "ZIP", masked)
            .proved("ZIP_DIRECTORY")
            .part(),
        sample(
            "zip, large directory",
            "ZIP",
            zip(&vec![entry("um/nome/de/tamanho/normal", b""); 3000]),
        )
        .part(),
        sample(
            "zip, one encrypted",
            "ZIP",
            zip(&[
                entry("a", b"1"),
                Entry {
                    flags: 1,
                    ..entry("b", b"2")
                },
            ]),
        )
        .proved("ZIP_ENTRY"),
        sample(
            "apk",
            "APK",
            zip(&[android, entry("classes.dex", b"dex\n")]),
        ),
        sample("aar", "ZIP", zip(&[android, entry("classes.jar", b"PK")])),
        sample(
            "epub",
            "ZIP",
            zip(&[
                entry("mimetype", b"application/epub+zip"),
                entry("META-INF/container.xml", b"<x/>"),
            ]),
        ),
        // Não há programa livre que escreva RAR: estes vêm só da nota técnica.
        sample("rar4", "RAR", rar4(0, 0)),
        sample("rar4, file encrypted", "RAR", rar4(0, 4)).proved("RAR_FILE"),
        sample("rar4, headers encrypted", "RAR", rar4(0x80, 0)).proved("RAR_HEADERS"),
        sample(
            "rar5",
            "RAR",
            rar5(&[&rar5_main(), &rar5_file(&[2, 2, 0]), &rar5_end()]),
        ),
        sample(
            "rar5, file encrypted",
            "RAR",
            rar5(&[
                &rar5_main(),
                &rar5_file(&[2, 2, 0]),
                &rar5_file(&[2, 2, 0, 3, 1, 0, 0]),
                &rar5_end(),
            ]),
        )
        .proved("RAR_FILE"),
        sample(
            "rar5, headers encrypted",
            "RAR",
            rar5(&[&rar5_block(&[4, 0, 0, 0, 15, 1, 2, 3, 4, 5, 6, 7, 8], &[])]),
        )
        .proved("RAR_HEADERS"),
        sample(
            "rar5, cut",
            "RAR",
            rar5(&[&rar5_main(), &rar5_file(&[])[..60]]),
        )
        .part(),
        // Um APK com o bit da cifra só no diretório: o Android abre-o na mesma.
        sample(
            "apk, decoy",
            "APK",
            decoy(&zip(&[
                entry("AndroidManifest.xml", b"1"),
                entry("classes.dex", b"2"),
            ])),
        )
        .part(),
        sample("7z", "7Z", fixture!("plain.7z")),
        sample("7z of 7-zip, one file", "7Z", fixture!("one-7zip.7z")).proved("SEVENZIP_FILE"),
        // Um cabeçalho comprimido diz se há cifra, mas só a quem o descomprimir.
        sample("7z of 7-zip, two files", "7Z", fixture!("two-7zip.7z")).part(),
        sample("7z of 7-zip, headers", "7Z", fixture!("headers-7zip.7z"))
            .proved("SEVENZIP_HEADERS"),
        // Só a segunda pasta é que está cifrada.
        sample("7z of 7-zip, mixed", "7Z", fixture!("mixed-7zip.7z")).proved("SEVENZIP_FILE"),
        sample(
            "cab",
            "UNKNOWN",
            with_noise(
                b"MSCF\0\0\0\0\x30\x4e\0\0\0\0\0\0\x2c\0\0\0\0\0\0\0\x03\x01\x01\0\x01\0\0\0",
            ),
        ),
        sample(
            "lz4",
            "UNKNOWN",
            with_noise(b"\x04\x22\x4d\x18\x64\x40\xa7\x10\x4e\0\0"),
        ),
        sample("woff2", "UNKNOWN", web_font(b"wOF2")),
        sample("woff", "UNKNOWN", web_font(b"wOFF")),
        sample("7z, headers encrypted", "7Z", fixture!("headers.7z")).proved("SEVENZIP_HEADERS"),
        sample("7z, content encrypted", "7Z", fixture!("content.7z")).part(),
        sample("7z, cut", "7Z", &fixture!("headers.7z")[..150]).part(),
        // O cabeçalho escreve-se no fim: a zeros, com dados a seguir, ficou por acabar.
        sample(
            "7z, never finished",
            "7Z",
            with_noise(&[&b"7z\xbc\xaf\x27\x1c\0\x04"[..], &[0; 24]].concat()),
        )
        .part(),
        sample("gzip", "GZIP", fixture!("nota.gz")),
        sample("tar", "TAR", fixture!("ustar.tar")),
        sample("tar v7", "TAR", tar_v7()),
        sample("bzip2", "UNKNOWN", fixture!("nota.bz2")),
        sample("xz", "UNKNOWN", *b"\xfd7zXZ\0\0\x04\xe6\xd6\xb4\x46"),
        sample(
            "zstd",
            "UNKNOWN",
            *b"\x28\xb5\x2f\xfd\x24\x03\x19\0\0abc\0\0\0\0",
        ),
        sample("sqlite", "SQLITE", fixture!("base.db")),
        sample("plist", "PLIST", fixture!("binary.plist")),
        sample("plist, cut", "PLIST", &fixture!("binary.plist")[..60]).part(),
        sample("plist in xml", "PLIST", fixture!("xml.plist")),
    ]
}

fn texts() -> Vec<Sample> {
    let wide = |text: &str, order: fn(u16) -> [u8; 2]| -> Vec<u8> {
        format!("\u{feff}{text}")
            .encode_utf16()
            .flat_map(order)
            .collect()
    };
    let long = "São Tomé e Príncipe, 30 € \u{1f600}\n".repeat(9000);
    let many: String = (0..20_000).map(|at| format!("{{\"n\":{at}}},")).collect();
    vec![
        sample("empty", "EMPTY", *b""),
        sample("text", "TEXT", "Olá, Moçambique\r\n"),
        sample("text, one letter", "TEXT", *b"a"),
        sample("text, long", "TEXT", long.clone()).part(),
        // Cada corte cai num sítio diferente de uma letra.
        sample("text, long, moved", "TEXT", format!("a{long}")).part(),
        sample(
            "text, utf-16le",
            "TEXT",
            wide("Olá \u{1f600}", u16::to_le_bytes),
        ),
        sample(
            "text, utf-16be, long",
            "TEXT",
            wide(&"\u{1f600}a".repeat(50_000), u16::to_be_bytes),
        )
        .part(),
        sample(
            "text about pdf",
            "TEXT",
            "O ficheiro começa por %PDF-1.4 e acaba em startxref.\n",
        ),
        sample("text like json", "TEXT", "[INFO] começou\n[INFO] acabou\n"),
        sample(
            "html",
            "TEXT",
            "<!DOCTYPE html>\n<html><body>Olá</body></html>\n",
        ),
        sample("xml", "XML", "<?xml version=\"1.0\"?>\n<a>Olá</a>\n"),
        sample(
            "xml, utf-16",
            "XML",
            wide("<?xml version=\"1.0\"?><a/>", u16::to_le_bytes),
        ),
        sample(
            "json",
            "JSON",
            "{\"a\": [1, -2.5e3, true, null, \"\\u00e1\\n\"], \"b\": {}}\n",
        ),
        sample("json, lines", "JSON", "{\"a\":1}\n{\"a\":2}\n"),
        sample("json, long", "JSON", format!("[{}0]", "17,".repeat(40_000))),
        sample(
            "json, longer than what is read",
            "JSON",
            format!("[{many}{many}0]"),
        )
        .part(),
        sample(
            "xml, long",
            "XML",
            format!("<?xml version=\"1.0\"?><a>{long}</a>"),
        )
        .part(),
        sample(
            "plist in xml, long",
            "PLIST",
            format!("<plist version=\"1.0\"><string>{long}</string></plist>"),
        )
        .part(),
        sample("latin-1", "UNKNOWN", *b"Mo\xe7ambique e Pal\xe1cio\n"),
    ]
}

pub fn atom(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = (content.len() as u32 + 8).to_be_bytes();
    [&size[..], kind, content].concat()
}

fn moof() -> Vec<u8> {
    atom(b"moof", &atom(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, 1]))
}

/// O princípio de um formato comprimido, e muito do que lá vem dentro.
fn with_noise(start: &[u8]) -> Vec<u8> {
    [start, &noise(7, 20_000)].concat()
}

/// Os pacotes de um MPEG-TS, com estes bytes antes de cada um.
fn packets(before: usize) -> Vec<u8> {
    let packet = |at: u8| {
        [
            &noise(90 + u64::from(at), before)[..],
            &[0x47, 0x01, 0, 0x10 | at & 15],
            &noise(at.into(), 184),
        ]
        .concat()
    };
    (0..100).flat_map(packet).collect()
}

fn web_font(kind: &[u8; 4]) -> Vec<u8> {
    let mut font = [
        kind,
        &[0, 1, 0, 0][..],
        &20_000_u32.to_be_bytes(),
        &[0, 12, 0, 0],
    ]
    .concat();
    font.extend(noise(6, 20_000 - 16));
    font
}

/// Um OpenDocument com o manifesto comprimido, e o texto gravado com este método.
fn odf_packed(method: u16) -> Vec<u8> {
    zip(&[
        entry("mimetype", b"application/vnd.oasis.opendocument.text"),
        Entry {
            method,
            ..entry("content.xml", b"\x01\x02\x03\x04")
        },
        Entry {
            method: 8,
            ..entry("META-INF/manifest.xml", b"\x05\x06")
        },
    ])
}

/// O bit da cifra em todas as entradas do diretório, e em mais nada.
pub fn decoy(file: &[u8]) -> Vec<u8> {
    let mut file = file.to_vec();
    for at in 0..file.len() - 8 {
        if file[at..].starts_with(b"PK\x01\x02") {
            file[at + 8] |= 1;
        }
    }
    file
}

/// Um vídeo inteiro só no nome: a caixa das marcas, e a dos dados.
fn ftyp(main: &[u8; 4], others: &[&[u8; 4]]) -> Vec<u8> {
    let brands: Vec<u8> = others.iter().flat_map(|brand| **brand).collect();
    let first = atom(b"ftyp", &[main, &[0, 0, 2, 0][..], &brands].concat());
    [first, atom(b"mdat", &noise(3, 20_000))].concat()
}

fn ebml(kind: &[u8]) -> Vec<u8> {
    let mut content = b"\x42\x86\x81\x01\xec\x82\0\0\x42\x82".to_vec();
    content.push(0x80 | kind.len() as u8);
    content.extend(kind);
    content.extend(b"\x42\x87\x81\x04");
    let start = [0x1a, 0x45, 0xdf, 0xa3, 0x80 | content.len() as u8];
    [
        &start[..],
        &content,
        b"\x18\x53\x80\x67\x01\xff\xff\xff\xff\xff\xff\xff",
    ]
    .concat()
}

/// MPEG 1, camada 3, 128 kbit/s, 44 100 Hz: 417 bytes.
fn mp3_frame() -> Vec<u8> {
    let mut frame = vec![0x55; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0xc4]);
    frame
}

fn id3(size: u32, audio: &[u8]) -> Vec<u8> {
    let sizes = [21, 14, 7, 0].map(|bits| (size >> bits & 0x7f) as u8);
    let picture = noise(5, size as usize);
    [b"ID3\x03\0\0", &sizes[..], &picture, audio].concat()
}

fn ogg() -> Vec<u8> {
    let page = |kind: u8, content: &[u8]| {
        let header = [&b"OggS\0"[..], &[kind], &[0; 20], &[1, content.len() as u8]].concat();
        [&header, content].concat()
    };
    let head = page(2, b"OpusHead\x01\x01\0\0\x40\x1f\0\0\0\0\0");
    [head, page(0, b"OpusTags\0\0\0\0\0\0\0\0")].concat()
}

/// Um cabeçalho de antes do POSIX, sem assinatura.
fn tar_v7() -> Vec<u8> {
    let mut block = vec![0; 1024];
    block[..8].copy_from_slice(b"nota.txt");
    for (at, text) in [
        (100, "0000644\0"),
        (124, "00000000003\0"),
        (148, "        "),
    ] {
        block[at..at + text.len()].copy_from_slice(text.as_bytes());
    }
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    block[512..515].copy_from_slice(b"ola");
    block
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub name: &'static str,
    pub data: &'static [u8],
    pub flags: u16,
    pub method: u16,
}

pub fn entry(name: &'static str, data: &'static [u8]) -> Entry {
    Entry {
        name,
        data,
        flags: 0,
        method: 0,
    }
}

/// Um ZIP, do APPNOTE. A soma de verificação não se lê, e fica a zero.
pub fn zip(entries: &[Entry]) -> Vec<u8> {
    let (mut file, mut directory) = (Vec::new(), Vec::new());
    for Entry {
        name,
        data,
        flags,
        method,
    } in entries
    {
        let size = (data.len() as u32).to_le_bytes();
        let common = [
            &20_u16.to_le_bytes()[..],
            &flags.to_le_bytes(),
            &method.to_le_bytes(),
            &[0; 8],
            &size,
            &size,
            &(name.len() as u16).to_le_bytes(),
            &[0; 2],
        ]
        .concat();
        let at = (file.len() as u32).to_le_bytes();
        directory.extend(
            [
                b"PK\x01\x02\x14\0",
                &common[..],
                &[0; 10],
                &at,
                name.as_bytes(),
            ]
            .concat(),
        );
        file.extend([b"PK\x03\x04", &common[..], name.as_bytes(), data].concat());
    }
    let count = (entries.len() as u16).to_le_bytes();
    let (size, at) = (directory.len() as u32, file.len() as u32);
    let end = [
        &b"PK\x05\x06\0\0\0\0"[..],
        &count,
        &count,
        &size.to_le_bytes(),
        &at.to_le_bytes(),
        &[0; 2],
    ];
    [file, directory, end.concat()].concat()
}

/// O mesmo, com os números a sério no fim do Zip64.
fn zip64(file: &[u8]) -> Vec<u8> {
    let (body, end) = file.split_at(file.len() - 22);
    let long = |at: usize| {
        u64::from(u32::from_le_bytes(end[at..at + 4].try_into().unwrap())).to_le_bytes()
    };
    let one = 1_u64.to_le_bytes();
    let record = [
        &b"PK\x06\x06"[..],
        &44_u64.to_le_bytes(),
        &[45, 0, 45, 0],
        &[0; 8],
        &one,
        &one,
        &long(12),
        &long(16),
    ];
    let locator = [
        &b"PK\x06\x07"[..],
        &[0; 4],
        &(body.len() as u64).to_le_bytes(),
        &1_u32.to_le_bytes(),
    ];
    let end = [&b"PK\x05\x06\0\0\0\0"[..], &[0xff; 12], &[0; 2]];
    [body, &record.concat(), &locator.concat(), &end.concat()].concat()
}

/// Um ficheiro composto (MS-CFB), com os ficheiros da raiz e os que estão numa pasta. Todos vazios: só conta o
/// diretório. A FAT é o setor 0, e o diretório começa no 1.
pub fn ole(root: &[&str], inside: &[&str]) -> Vec<u8> {
    const NONE: u32 = 0xffff_ffff;
    let entry = |name: &str, kind: u8, right: u32, child: u32| {
        let mut entry = vec![0; 128];
        let letters: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        entry[..letters.len()].copy_from_slice(&letters);
        entry[64..66].copy_from_slice(&(letters.len() as u16 + 2).to_le_bytes());
        entry[66] = kind;
        for (at, value) in [(68, NONE), (72, right), (76, child)] {
            entry[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        entry
    };
    // Cada um aponta para o seguinte, e o último da raiz é a pasta.
    let folder = 1 + root.len() as u32;
    let mut directory = entry("Root Entry", 5, NONE, 1);
    for (at, name) in (2..).zip(root) {
        directory.extend(entry(name, 2, at, NONE));
    }
    let first = if inside.is_empty() { NONE } else { folder + 1 };
    directory.extend(entry("ObjectPool", 1, NONE, first));
    for (at, name) in (folder + 2..).zip(inside) {
        let next = if at - folder - 2 + 1 == inside.len() as u32 {
            NONE
        } else {
            at
        };
        directory.extend(entry(name, 2, next, NONE));
    }
    directory.resize(directory.len().next_multiple_of(512), 0);
    let sectors = directory.len() as u32 / 512;
    let mut fat = vec![0xffff_fffd_u32];
    fat.extend((1..sectors).map(|at| at + 1));
    fat.push(0xffff_fffe);
    fat.resize(128, NONE);

    let mut header = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    header.resize(512, 0xff);
    header[8..76].fill(0);
    for (at, value) in [(24, 0x3e_u16), (26, 3), (28, 0xfffe), (30, 9), (32, 6)] {
        header[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    for (at, value) in [
        (44, 1),
        (48, 1),
        (56, 4096),
        (60, 0xffff_fffe),
        (68, 0xffff_fffe),
        (76, 0_u32),
    ] {
        header[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let fat: Vec<u8> = fat.into_iter().flat_map(u32::to_le_bytes).collect();
    [header, fat, directory].concat()
}

/// Um PDF com um objeto grande, e uma tabela que não cabe no que se lê do fim.
fn large_pdf(extra: &str) -> Vec<u8> {
    let mut file = format!(
        "%PDF-1.4\n1 0 obj\n(trailer << /Encrypt 5 0 R >>)\nendobj\n{}",
        "% enche\n".repeat(20_000)
    );
    let at = file.len();
    file += "xref\n0 9000\n";
    file += &"0000000009 00000 n \n".repeat(9000);
    file += &format!("trailer\n<< /Size 9000 /Root 1 0 R {extra} >>\nstartxref\n{at}\n%%EOF\n");
    file.into_bytes()
}

/// Um PDF em que as referências vêm num fluxo, como os de quase todos os programas de hoje.
pub fn stream_pdf(extra: &str) -> Vec<u8> {
    let mut file = String::from("%PDF-1.5\n1 0 obj\n<< /Type /Catalog >>\nendobj\n");
    let at = file.len();
    file += &format!(
        "7 0 obj\n<< /Type /X#52ef /W [1 2 1] /Index [0 8] /DecodeParms << /Columns 4 /Encrypt 9 0 R >> /Size 8 {extra} \
         /Length 4 >>\nstream\n/Encrypt 5 0 R\nendstream\nendobj\nstartxref\n{at}\n%%EOF"
    );
    file.into_bytes()
}

/// Um PDF com este «trailer», e estes bytes antes.
pub fn pdf(body: &str, trailer: &str) -> Vec<u8> {
    let start = format!("%PDF-1.4\n{body}\n");
    let table = "xref\n0 1\n0000000000 65535 f \n";
    let at = start.len();
    format!("{start}{table}trailer\n{trailer}\nstartxref\n{at}\n%%EOF\n").into_bytes()
}

fn rar4(archive: u16, file: u16) -> Vec<u8> {
    let block = |kind: u8, flags: u16, content: &[u8]| {
        let size = (content.len() as u16 + 7).to_le_bytes();
        [&[1, 2, kind][..], &flags.to_le_bytes(), &size, content].concat()
    };
    let packed = b"dados";
    let mut header = vec![0; 25];
    header[0] = packed.len() as u8;
    header[19] = 5;
    header.extend(b"a.txt");
    [
        &b"Rar!\x1a\x07\0"[..],
        &block(0x73, archive, &[0; 6]),
        &block(0x74, 0x8000 | file, &header),
        packed,
        &block(0x7b, 0x4000, &[]),
    ]
    .concat()
}

fn rar5(blocks: &[&[u8]]) -> Vec<u8> {
    [b"Rar!\x1a\x07\x01\0", &blocks.concat()[..]].concat()
}

fn rar5_block(header: &[u8], data: &[u8]) -> Vec<u8> {
    [&[1, 2, 3, 4, header.len() as u8][..], header, data].concat()
}

fn rar5_main() -> Vec<u8> {
    rar5_block(&[1, 0, 0], &[])
}

fn rar5_end() -> Vec<u8> {
    rar5_block(&[5, 0, 0], &[])
}

/// Um ficheiro de 200 bytes, com estes registos na área extra.
fn rar5_file(extra: &[u8]) -> Vec<u8> {
    // 200 em sete bits de cada vez.
    let start = [2, 3, extra.len() as u8, 0xc8, 1];
    let fields = [0, 0xc8, 1, 0x20, 0, 1, 5];
    rar5_block(
        &[&start[..], &fields, b"a.txt", extra].concat(),
        &[0x5a; 200],
    )
}

pub fn find(data: &[u8], bytes: &[u8]) -> usize {
    data.windows(bytes.len())
        .position(|window| window == bytes)
        .unwrap()
}

/// Bytes ao acaso, sempre os mesmos para cada `seed`.
pub fn noise(seed: u64, size: usize) -> Vec<u8> {
    let mut random = Random::new(seed);
    let mut data = Vec::with_capacity(size + 8);
    while data.len() < size {
        data.extend(random.next().to_le_bytes());
    }
    data.truncate(size);
    data
}

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        // Misturada: com sementes seguidas, as sequências não podem ser a mesma, só mais à frente.
        Self(mix(seed ^ 0x5555_5555))
    }

    /// SplitMix64.
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }
}

fn mix(mut value: u64) -> u64 {
    value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ value >> 31
}
