//! O que se diz de um ficheiro a partir do formato que os seus bytes mostram: a categoria, o tipo MIME, e se
//! condiz com o nome.

/// O formato de um ficheiro sem nada dentro.
pub const EMPTY: &str = "EMPTY";
/// O de um que não se reconheceu.
pub const UNKNOWN: &str = "UNKNOWN";

/// O que um parser pode dizer que prova a cifra.
pub const PROOFS: [&str; 9] = [
    "ZIP_ENTRY",
    "ZIP_DIRECTORY",
    "OFFICE_PACKAGE",
    "PDF_TRAILER",
    "RAR_FILE",
    "RAR_HEADERS",
    "SEVENZIP_FILE",
    "SEVENZIP_HEADERS",
    "ODF_MANIFEST",
];

/// Pela ordem em que se mostram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Database,
    Text,
    App,
    Unknown,
    Empty,
}

impl Category {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Video => "VIDEO",
            Self::Audio => "AUDIO",
            Self::Document => "DOCUMENT",
            Self::Archive => "ARCHIVE",
            Self::Database => "DATABASE",
            Self::Text => "TEXT",
            Self::App => "APP",
            Self::Unknown => "UNKNOWN",
            Self::Empty => "EMPTY",
        }
    }
}

/// O nome de um ficheiro comparado com o conteúdo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameMatch {
    Match,
    /// A extensão é de outro formato. Só se diz com certeza.
    Mismatch,
    NoExtension,
    /// Não se conhece a extensão ou o conteúdo, ou não chega para comparar.
    Unknown,
}

impl NameMatch {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Match => "MATCH",
            Self::Mismatch => "MISMATCH",
            Self::NoExtension => "NO_EXTENSION",
            Self::Unknown => "UNKNOWN",
        }
    }
}

// Uma extensão pode ser de vários formatos: o contentor e o que ele leva condizem os dois com o nome.
const JPEG: &str = "jpg jpeg jpe jfif jif jps mpo thm";
const TIFF: &str =
    "tif tiff dng nef nrw cr2 arw sr2 srf srw pef orf iiq 3fr erf mef mos dcr kdc gpr";
const HEIF: &str = "heic heif hif heics heifs avif avifs";
/// Da mesma família: os gravadores dos telefones trocam-lhes os nomes.
const ISO_MEDIA: &str = "mp4 m4v m4a m4b m4p m4r mp4v f4v f4a mov qt 3gp 3gpp 3g2 3gp2 3gpa 3ga aac amr awb aax lrv insv cr3";
const WORD: &str = "docx docm dotx dotm";
const EXCEL: &str = "xlsx xlsm xltx xltm";
const POWERPOINT: &str = "pptx pptm potx potm ppsx ppsm";
const OPEN_DOCUMENT: &str =
    "odt ods odp odg odf odb odc odi odm ott ots otp otg oth sxw sxc sxi sxd stw";
const OLE: &str = "doc dot xls xlt xla xlw ppt pot pps ppa pub vsd vss vst mpp mpt msg oft msi msp mst db wps hwp suo snt";
const PACKAGES: &str = "zip jar aar aab apks apkm xapk";
const OTHER_ZIP: &str =
    "zipx war ear epub kmz cbz ipa ipsw xpi pages numbers key vsdx vsdm xps oxps 3mf";
/// Texto simples, com qualquer coisa escrita.
const PLAIN: &str = "txt text log csv tsv md markdown rst ini cfg conf config properties env toml yaml yml js mjs cjs jsx \
     tsx css scss less c h cc cpp hpp cs java kt kts py rb pl php sh bash bat cmd ps1 sql go rs swift lua srt vtt \
     lrc cue m3u m3u8 pls vcf vcard ics eml mbox mht mhtml reg url desktop pem asc";
const JSON: &str = "json jsonl ndjson geojson topojson webmanifest har ipynb gltf map";
const XML: &str = "xml html htm xhtml xht shtml svg rss atom gpx kml xsd xsl xslt wsdl fodt fods fb2 dae musicxml plist \
     mobileconfig webloc strings stringsdict storyboard xib";

/// Outros programas dão estas extensões a ficheiros de outros formatos: nunca provam que o nome está errado.
const SHARED: &str = "ai conf config db dot env fla gem key map msg mst nib pages pot properties pub storedata strings stw \
                      sxc sxd sxi sxw thm webarchive";

/// Cada formato que o parser diz, a categoria, o tipo MIME e as extensões que condizem com ele.
const FORMATS: &[(&str, Category, &str, &[&str])] = &[
    ("JPEG", Category::Image, "image/jpeg", &[JPEG]),
    ("PNG", Category::Image, "image/png", &["png apng"]),
    ("GIF", Category::Image, "image/gif", &["gif"]),
    ("BMP", Category::Image, "image/bmp", &["bmp dib"]),
    ("WEBP", Category::Image, "image/webp", &["webp"]),
    ("TIFF", Category::Image, "image/tiff", &[TIFF]),
    ("HEIF", Category::Image, "image/heif", &[HEIF]),
    ("AVIF", Category::Image, "image/avif", &[HEIF]),
    ("MP4", Category::Video, "video/mp4", &[ISO_MEDIA]),
    ("MOV", Category::Video, "video/quicktime", &[ISO_MEDIA]),
    ("3GP", Category::Video, "video/3gpp", &[ISO_MEDIA]),
    (
        "WEBM",
        Category::Video,
        "video/webm",
        &["webm weba mkv mka mk3d"],
    ),
    (
        "MP3",
        Category::Audio,
        "audio/mpeg",
        &["mp3 mp2 mp1 mpga mpa m2a"],
    ),
    (
        "AAC",
        Category::Audio,
        "audio/aac",
        &["aac adts adt m4a mp4"],
    ),
    (
        "AMR",
        Category::Audio,
        "audio/amr",
        &["amr awb 3ga 3gp 3gpp"],
    ),
    (
        "OGG",
        Category::Audio,
        "audio/ogg",
        &["ogg oga ogv ogx ogm opus spx"],
    ),
    ("WAV", Category::Audio, "audio/wav", &["wav wave bwf rf64"]),
    ("FLAC", Category::Audio, "audio/flac", &["flac fla"]),
    ("CAF", Category::Audio, "audio/x-caf", &["caf caff"]),
    ("PDF", Category::Document, "application/pdf", &["pdf ai"]),
    (
        "DOCX",
        Category::Document,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        &[WORD, "zip"],
    ),
    (
        "XLSX",
        Category::Document,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        &[EXCEL, "zip"],
    ),
    (
        "PPTX",
        Category::Document,
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        &[POWERPOINT, "zip"],
    ),
    (
        "ODF",
        Category::Document,
        "application/vnd.oasis.opendocument",
        &[OPEN_DOCUMENT, "zip"],
    ),
    ("RTF", Category::Document, "application/rtf", &["rtf"]),
    (
        "OLE",
        Category::Document,
        "application/x-ole-storage",
        &[OLE],
    ),
    (
        "ZIP",
        Category::Archive,
        "application/zip",
        &[PACKAGES, OTHER_ZIP],
    ),
    (
        "APK",
        Category::App,
        "application/vnd.android.package-archive",
        &["apk", PACKAGES],
    ),
    (
        "7Z",
        Category::Archive,
        "application/x-7z-compressed",
        &["7z cb7"],
    ),
    (
        "RAR",
        Category::Archive,
        "application/vnd.rar",
        &["rar cbr rev r00 r01"],
    ),
    (
        "GZIP",
        Category::Archive,
        "application/gzip",
        &["gz gzip tgz taz svgz emz wmz"],
    ),
    (
        "TAR",
        Category::Archive,
        "application/x-tar",
        &["tar cbt ova gem"],
    ),
    (
        "SQLITE",
        Category::Database,
        "application/vnd.sqlite3",
        &["db db3 sqlite sqlite3 sqlitedb s3db sl3 storedata mbtiles gpkg"],
    ),
    // Um em XML pode reconhecer-se como uma coisa ou como a outra.
    (
        "PLIST",
        Category::Database,
        "application/x-plist",
        &["plist strings stringsdict mobileconfig webloc webarchive nib xml"],
    ),
    ("JSON", Category::Text, "application/json", &[JSON, PLAIN]),
    ("XML", Category::Text, "application/xml", &[XML, PLAIN]),
    // O que não se confirmou que é JSON ou XML continua a ser texto.
    ("TEXT", Category::Text, "text/plain", &[PLAIN, JSON, XML]),
    (UNKNOWN, Category::Unknown, "application/octet-stream", &[]),
    (EMPTY, Category::Empty, "application/x-empty", &[]),
];

fn row(
    format: &str,
) -> Option<&'static (
    &'static str,
    Category,
    &'static str,
    &'static [&'static str],
)> {
    FORMATS.iter().find(|row| row.0 == format)
}

/// Um formato que o parser disse, se é um dos que se conhecem.
#[must_use]
pub fn known(format: &str) -> Option<&'static str> {
    row(format).map(|row| row.0)
}

/// `None` se não é um dos que se conhecem.
#[must_use]
pub fn category(format: &str) -> Option<Category> {
    row(format).map(|row| row.1)
}

/// Os formatos desta categoria. Nenhum, se não é uma das que se conhecem.
#[must_use]
pub fn formats(category: &str) -> Vec<&'static str> {
    let own = FORMATS.iter().filter(|row| row.1.as_str() == category);
    own.map(|row| row.0).collect()
}

/// `None` como em [`category`].
#[must_use]
pub fn mime(format: &str) -> Option<&'static str> {
    row(format).map(|row| row.2)
}

/// Se o nome condiz com o conteúdo. `partial` se se reconheceu, mas falta uma parte, e `encrypted` se a
/// estrutura prova que está cifrado. `None` se o ficheiro não se leu.
#[must_use]
pub fn name_match(format: Option<&str>, partial: bool, encrypted: bool, name: &str) -> NameMatch {
    let Some((format, _, _, own)) = format.and_then(row) else {
        return NameMatch::Unknown;
    };
    if own.is_empty() {
        return NameMatch::Unknown;
    }
    let Some(extension) = extension(name) else {
        return NameMatch::NoExtension;
    };
    let among = |lists: &[&str]| {
        lists
            .iter()
            .any(|list| list.split_whitespace().any(|one| one == extension))
    };
    if among(own) {
        return NameMatch::Match;
    }
    let office = among(&[WORD, EXCEL, POWERPOINT]);
    match *format {
        _ if among(&[SHARED]) => NameMatch::Unknown,
        // Sem o diretório não se sabe o que leva dentro, e um documento ou uma aplicação também são um ZIP.
        "ZIP" if partial && (office || among(&[OPEN_DOCUMENT, "apk"])) => NameMatch::Unknown,
        // Um documento novo do Office com palavra-passe guarda-se dentro de um OLE.
        "OLE" if office && encrypted => NameMatch::Match,
        "OLE" if office && partial => NameMatch::Unknown,
        _ if FORMATS.iter().any(|row| among(row.3)) => NameMatch::Mismatch,
        _ => NameMatch::Unknown,
    }
}

/// Em minúsculas. Só da última parte do caminho, e o ponto de um nome escondido (`.nomedia`) não conta.
fn extension(name: &str) -> Option<String> {
    // O que um telefone respondeu (`content://…`) não é um ficheiro com nome.
    if name.contains("://") {
        return None;
    }
    let last = name.rsplit(['/', '\\']).next()?;
    let (stem, extension) = last.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{NameMatch::*, *};

    fn whole(format: &str, name: &str) -> NameMatch {
        name_match(Some(format), false, false, name)
    }

    #[test]
    fn each_format_agrees_with_its_name_and_with_no_other() {
        for (format, right, wrong, group) in [
            ("JPEG", "DCIM/IMG_1.JPG", "a.png", "IMAGE"),
            ("PNG", "a.png", "a.jpg", "IMAGE"),
            ("GIF", "a.gif", "a.jpg", "IMAGE"),
            ("BMP", "a.bmp", "a.jpg", "IMAGE"),
            ("WEBP", "a.webp", "a.jpg", "IMAGE"),
            ("TIFF", "a.dng", "a.jpg", "IMAGE"),
            ("HEIF", "a.heic", "a.jpg", "IMAGE"),
            ("AVIF", "a.avif", "a.jpg", "IMAGE"),
            ("MP4", "a.m4a", "a.jpg", "VIDEO"),
            ("MOV", "a.mp4", "a.pdf", "VIDEO"),
            ("3GP", "a.mp4", "a.jpg", "VIDEO"),
            ("WEBM", "a.webm", "a.mp4", "VIDEO"),
            ("MP3", "a.mp3", "a.wav", "AUDIO"),
            ("AAC", "a.aac", "a.mp3", "AUDIO"),
            ("AMR", "a.amr", "a.mp3", "AUDIO"),
            ("OGG", "a.opus", "a.mp3", "AUDIO"),
            ("WAV", "a.wav", "a.mp3", "AUDIO"),
            ("FLAC", "a.flac", "a.mp3", "AUDIO"),
            ("CAF", "a.caf", "a.mp3", "AUDIO"),
            ("PDF", "a.pdf", "a.docx", "DOCUMENT"),
            ("DOCX", "a.docx", "a.xlsx", "DOCUMENT"),
            ("XLSX", "a.xlsm", "a.pdf", "DOCUMENT"),
            ("PPTX", "a.pptx", "a.jpg", "DOCUMENT"),
            ("ODF", "a.ods", "a.docx", "DOCUMENT"),
            ("RTF", "a.rtf", "a.pdf", "DOCUMENT"),
            ("OLE", "a.xls", "a.pdf", "DOCUMENT"),
            ("ZIP", "a.epub", "a.jpg", "ARCHIVE"),
            ("APK", "a.apk", "a.jpg", "APP"),
            ("7Z", "a.7z", "a.zip", "ARCHIVE"),
            ("RAR", "a.rar", "a.zip", "ARCHIVE"),
            ("GZIP", "a.tar.gz", "a.zip", "ARCHIVE"),
            ("TAR", "a.tar", "a.zip", "ARCHIVE"),
            ("SQLITE", "msgstore.db", "foto.jpg", "DATABASE"),
            ("PLIST", "Info.plist", "a.jpg", "DATABASE"),
            ("JSON", "a.json", "a.html", "TEXT"),
            ("XML", "a.svg", "a.json", "TEXT"),
            ("TEXT", "a.log", "a.jpg", "TEXT"),
        ] {
            assert_eq!(whole(format, right), Match, "{format} {right}");
            assert_eq!(whole(format, wrong), Mismatch, "{format} {wrong}");
            assert_eq!(whole(format, "ficheiro"), NoExtension, "{format}");
            assert_eq!(whole(format, "a.xpto"), Unknown, "{format}");
            assert_eq!(category(format).unwrap().as_str(), group, "{format}");
            assert!(mime(format).unwrap().contains('/'), "{format}");
        }
        // Os formatos todos passaram por aqui, além de `UNKNOWN` e `EMPTY`.
        assert_eq!(FORMATS.len(), 39);
        assert_eq!(
            (category("EXE"), mime("EXE"), known("EXE")),
            (None, None, None)
        );
        assert_eq!(known("JPEG"), Some("JPEG"));
    }

    #[test]
    fn a_container_agrees_with_what_it_may_hold() {
        for (format, names) in [
            ("DOCX", "a.zip"),
            ("APK", "a.jar a.zip a.xapk a.aar"),
            ("ZIP", "a.jar a.epub a.xapk a.aab a.cbz"),
            ("MP4", "a.m4v a.mov a.3gp a.aac"),
            ("OGG", "a.ogg a.oga"),
            ("TEXT", "a.csv a.html a.svg a.json a.xml a.vcf a.plist"),
            ("XML", "a.html a.plist a.txt a.gpx"),
            ("JSON", "a.txt a.log a.har"),
            ("PLIST", "a.xml a.strings"),
            ("OLE", "a.doc a.ppt Thumbs.db a.msi"),
        ] {
            for name in names.split(' ') {
                assert_eq!(whole(format, name), Match, "{format} {name}");
            }
        }
    }

    /// Na dúvida diz-se que não se sabe.
    #[test]
    fn a_document_seen_only_in_part_is_not_called_wrong() {
        for name in ["a.docx", "a.xlsx", "a.pptx", "a.odt", "a.apk"] {
            assert_eq!(
                name_match(Some("ZIP"), true, false, name),
                Unknown,
                "{name}"
            );
            assert_eq!(whole("ZIP", name), Mismatch, "{name}");
        }
        assert_eq!(name_match(Some("ZIP"), true, false, "a.jpg"), Mismatch);
        // Um .docx com palavra-passe é um OLE.
        assert_eq!(name_match(Some("OLE"), false, true, "a.docx"), Match);
        assert_eq!(name_match(Some("OLE"), true, false, "a.docx"), Unknown);
        assert_eq!(whole("OLE", "a.docx"), Mismatch);
        assert_eq!(name_match(Some("OLE"), false, true, "a.jpg"), Mismatch);
    }

    /// Uma chave pública do SSH, um modelo de tradução e um Illustrator antigo são texto.
    #[test]
    fn an_extension_of_many_programs_never_proves_a_wrong_name() {
        for name in ["id_rsa.pub", "pt.pot", "logo.ai", "tls.key", "app.db"] {
            assert_eq!(whole("TEXT", name), Unknown, "{name}");
        }
        // Um arquivo do Core Data é uma base, um XML ou uma lista; um Flash antigo é um OLE, e um novo um ZIP.
        for name in "a.storedata a.fla a.sxw a.sxc a.sxi a.sxd a.stw".split(' ') {
            for format in ["PLIST", "XML", "ZIP", "OLE"] {
                assert_ne!(whole(format, name), Mismatch, "{format} {name}");
            }
        }
    }

    #[test]
    fn what_was_not_recognised_is_not_compared() {
        for format in [Some(UNKNOWN), Some(EMPTY), Some("EXE"), None] {
            for name in ["a.jpg", "a", "a.xpto"] {
                assert_eq!(name_match(format, false, false, name), Unknown);
            }
        }
    }

    #[test]
    fn the_extension_is_only_the_one_of_the_last_part() {
        for (name, found) in [
            ("a.b/foto.JPG", Some("jpg")),
            (r"C:\x.png\foto.jpg", Some("jpg")),
            (r"C:\x.png\foto", None),
            ("AppDomain-com.whatsapp/Media/foto", None),
            ("x/.nomedia", None),
            ("x/.foto.jpg", Some("jpg")),
            ("foto.", None),
            ("", None),
            ("content://com.android.contacts/data", None),
            ("shell://packages.xml", None),
        ] {
            assert_eq!(extension(name).as_deref(), found, "{name}");
        }
    }
}
