//! O mesmo, dito por outro programa: o `file`, que não partilha nada com este. As versões diferem (5.41 no
//! macOS, 5.45 no Ubuntu), e por isso cada formato aceita todos os nomes que lhe dão.

use std::{fs, io::ErrorKind, process::Command};

use super::{corpus::samples, one};

/// O que o `file` diz de cada formato: o tipo, ou parte da descrição, para os que não têm um.
const SAME: [(&str, &[&str]); 38] = [
    ("JPEG", &["image/jpeg"]),
    ("PNG", &["image/png"]),
    ("GIF", &["image/gif"]),
    ("BMP", &["image/bmp", "image/x-ms-bmp"]),
    ("WEBP", &["image/webp"]),
    ("TIFF", &["image/tiff"]),
    ("HEIF", &["image/heic", "image/heif"]),
    // Com a marca principal `mif1`, o `file` não olha para as outras.
    ("AVIF", &["image/avif", "image/heif"]),
    (
        "MP4",
        &["video/mp4", "audio/mp4", "audio/x-m4a", "video/x-m4v"],
    ),
    ("MOV", &["video/quicktime"]),
    ("3GP", &["video/3gpp", "audio/3gpp"]),
    ("WEBM", &["video/webm"]),
    ("MP3", &["audio/mpeg"]),
    ("AAC", &["audio/x-hx-aac-adts", "audio/aac"]),
    ("AMR", &["audio/amr", "audio/AMR", "audio/AMR-WB"]),
    ("OGG", &["audio/ogg", "application/ogg"]),
    ("WAV", &["audio/x-wav", "audio/wav", "audio/vnd.wave"]),
    ("FLAC", &["audio/flac", "audio/x-flac"]),
    ("CAF", &["CoreAudio Format"]),
    ("PDF", &["application/pdf"]),
    (
        "DOCX",
        &["application/vnd.openxmlformats-officedocument.wordprocessingml.document"],
    ),
    (
        "XLSX",
        &["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
    ),
    (
        "PPTX",
        &["application/vnd.openxmlformats-officedocument.presentationml.presentation"],
    ),
    ("ODF", &["application/vnd.oasis.opendocument.text"]),
    ("RTF", &["text/rtf", "application/rtf"]),
    (
        "OLE",
        &[
            "application/CDFV2",
            "application/x-ole-storage",
            "application/msword",
            "application/encrypted",
        ],
    ),
    ("ZIP", &["application/zip"]),
    ("7Z", &["application/x-7z-compressed"]),
    ("RAR", &["application/x-rar", "application/vnd.rar"]),
    ("GZIP", &["application/gzip", "application/x-gzip"]),
    ("TAR", &["application/x-tar", "application/x-ustar"]),
    (
        "SQLITE",
        &["application/vnd.sqlite3", "application/x-sqlite3"],
    ),
    ("PLIST", &["Apple binary property list", "text/xml"]),
    ("JSON", &["application/json", "application/x-ndjson"]),
    ("XML", &["text/xml", "application/xml"]),
    ("EMPTY", &["inode/x-empty", "application/x-empty"]),
    // Os comprimidos que se conhecem e não estão na lista.
    (
        "UNKNOWN",
        &[
            "image/jp2",
            "video/x-ms-asf",
            "video/x-flv",
            "video/mpeg",
            "video/mp2t",
            "video/MP2T",
            "MPEG transport stream",
            "JVT NAL sequence",
            "Microsoft Cabinet archive",
            "LZ4 compressed data",
            "Web Open Font Format",
            "image/jxl",
            "video/x-matroska",
            "application/x-matroska",
            "video/x-msvideo",
            "video/vnd.avi",
            "audio/x-ape",
            "application/x-bzip2",
            "application/x-xz",
            "application/zstd",
            "application/x-zstd",
        ],
    ),
    ("TEXT", &["text/plain", "text/html", "text/csv"]),
];

/// Onde se sabe que não dizem o mesmo, e porquê. Aqui não se compara mais nada.
const APART: [(&str, &str); 22] = [
    (
        "mp4 after free",
        "o `file` só conhece o que começa pelo `ftyp`",
    ),
    ("mov after wide", "o mesmo"),
    (
        "mp4 fragment, styp",
        "o `file` não conhece todos os pedaços de um vídeo",
    ),
    ("mp4 fragment, moof", "o mesmo"),
    (
        "mpeg-ts",
        "o `file` quer ver as tabelas do MPEG, e aqui só há pacotes",
    ),
    ("mpeg-ts, 192 bytes", "o mesmo"),
    (
        "h264 with a delimiter",
        "o `file` só o conhece sem delimitador",
    ),
    ("apk, decoy", "o mesmo que nos outros APK"),
    (
        "xml, long",
        "algumas versões do `file` tomam as vírgulas do texto por CSV",
    ),
    ("plist in xml, long", "o mesmo"),
    (
        "png of an iphone app",
        "o `file` só conhece um PNG que comece pelo `IHDR`",
    ),
    (
        "other main brand",
        "o `file` só olha para a marca principal",
    ),
    (
        "no known brand",
        "o mesmo; aqui é UNKNOWN, e ele diz `ISO Media`",
    ),
    (
        "old mov, wide",
        "o `file` não conhece um filme que comece por `wide`",
    ),
    (
        "xlsb",
        "o `file` vê a pasta `xl/`; o contrato não tem este formato",
    ),
    (
        "odt, first entry is another",
        "o `file` só conhece o OpenDocument pelo primeiro ficheiro",
    ),
    ("apk", "algumas versões do `file` só dizem que é um ZIP"),
    (
        "aar",
        "é uma biblioteca, e o `file` do Ubuntu diz que é uma aplicação",
    ),
    (
        "epub",
        "o contrato não tem este formato, e por dentro é um ZIP",
    ),
    ("text, one letter", "o `file` não diz nada de um só byte"),
    (
        "text about pdf",
        "o `file` acredita num `%PDF-` solto no meio de um texto",
    ),
    ("latin-1", "sem marca nem UTF-8 não se prova que é texto"),
];

#[test]
#[cfg_attr(windows, ignore = "não há o programa `file` no Windows")]
fn the_file_program_says_the_same() {
    let folder = tempfile();
    let mut apart = Vec::new();
    let mut compared = 0;
    for (at, sample) in samples().iter().enumerate() {
        let path = folder.join(at.to_string());
        fs::write(&path, &sample.data).unwrap();
        let ask = |options: &[&str]| {
            let output = Command::new("file").args(options).arg(&path).output();
            output.map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        let kind = match ask(&["--brief", "--mime-type"]) {
            Ok(kind) => kind,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // No CI tem de haver: sem isto, deixava de se comparar sem ninguém dar por isso.
                assert!(
                    std::env::var_os("CI").is_none(),
                    "o programa `file` não está instalado"
                );
                eprintln!("NÃO SE COMPAROU NADA: o programa `file` não está instalado");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let about = ask(&["--brief"]).unwrap();
        let ours = one(&sample.data).format;
        let same = SAME.iter().find(|(format, _)| *format == ours);
        let same = same.is_some_and(|(_, names)| {
            names
                .iter()
                .any(|name| kind == *name || about.contains(name))
        });
        let known = APART.iter().any(|(name, _)| *name == sample.name);
        if !same && !known {
            apart.push(format!(
                "{}: {ours}, e o `file` diz {kind} ({about})",
                sample.name
            ));
        }
        compared += usize::from(same);
    }
    fs::remove_dir_all(&folder).unwrap();
    assert!(apart.is_empty(), "{}", apart.join("\n"));
    assert!(compared > 60, "{compared}");
}

fn tempfile() -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("parser-signature-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}
