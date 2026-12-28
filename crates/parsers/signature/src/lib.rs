//! Diz o que cada ficheiro é, pelos bytes. O nome não entra aqui.
//!
//! Lê bytes hostis, de muitos ficheiros de cada vez: nada aqui confia num tamanho nem numa posição, e um
//! ficheiro estragado nunca impede de ler os outros.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod archive;
mod entropy;
mod file;
mod magic;
mod media;
mod ole;
mod pdf;
mod text;
mod zip;

use std::borrow::Cow;

use file::{File, Miss};
use parser_api::ReadAt;
use parser_sqlite::{Meta, Origin, Sink, Summary, Table, Value, Warn};

/// O que se lê de cada ficheiro, no máximo: o princípio, e o fim só quando faz falta.
pub const HEAD: u64 = 64 << 10;
pub const TAIL: u64 = 128 << 10;

/// Uma linha por ficheiro. `file` conta a partir de 1, e é também a página de um aviso.
/// `state` é `READ`, `UNREADABLE`, ou `PARTIAL`: sabe-se o que é, mas não tudo o que aqui se diria dele. Falta uma
/// parte ao ficheiro; ou o que diz se está cifrado não está no que se lê, está comprimido ou contradiz-se; ou é
/// um texto com o meio por ler. Num `PARTIAL`, `NOT_SEEN` quer dizer que não se sabe.
pub const FILES: (&str, [&str; 6]) = (
    "files",
    ["file", "format", "encryption", "proof", "entropy", "state"],
);

/// Com menos bytes, dados quaisquer ficam abaixo do limite, e não se distinguem de outros.
const SAMPLE: usize = 8192;
/// Milésimos de bit por byte. Dados cifrados passam-no sempre; os comprimidos também: por isso só se diz
/// «pode estar».
const RANDOM: u64 = 7950;

/// O que prova que um ficheiro está cifrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Proof {
    ZipEntry,
    ZipDirectory,
    OfficePackage,
    PdfTrailer,
    RarFile,
    RarHeaders,
    SevenZipFile,
    SevenZipHeaders,
    OdfManifest,
}

impl Proof {
    const fn code(self) -> &'static str {
        match self {
            Self::ZipEntry => "ZIP_ENTRY",
            Self::ZipDirectory => "ZIP_DIRECTORY",
            Self::OfficePackage => "OFFICE_PACKAGE",
            Self::PdfTrailer => "PDF_TRAILER",
            Self::RarFile => "RAR_FILE",
            Self::RarHeaders => "RAR_HEADERS",
            Self::SevenZipFile => "SEVENZIP_FILE",
            Self::SevenZipHeaders => "SEVENZIP_HEADERS",
            Self::OdfManifest => "ODF_MANIFEST",
        }
    }
}

struct Found {
    format: &'static str,
    proof: Option<Proof>,
    partial: bool,
}

impl Found {
    /// Conhece-se, mas não está na lista dos que se dizem.
    const OTHER: &str = "UNKNOWN";

    const fn of(format: &'static str) -> Self {
        Self {
            format,
            proof: None,
            partial: false,
        }
    }

    const fn part(format: &'static str) -> Self {
        Self {
            partial: true,
            ..Self::of(format)
        }
    }

    /// Junta o que se soube da cifra. Se não se viu tudo o que o diria, falta uma parte.
    fn prove(&mut self, proof: Result<Option<Proof>, Miss>) -> Result<(), Miss> {
        match proof {
            Ok(proof) => self.proof = proof,
            Err(Miss::Unseen) => self.partial = true,
            Err(Miss::Unreadable) => return Err(Miss::Unreadable),
        }
        Ok(())
    }
}

type Reader = fn(&File) -> Result<Option<Found>, Miss>;

/// Por esta ordem: primeiro o que tem uma assinatura, e no fim o texto, que não tem nenhuma. Os pacotes do
/// MPEG vêm depois dele, porque o byte que os marca é uma letra.
const READERS: [Reader; 8] = [
    magic::read,
    zip::read,
    ole::read,
    archive::read,
    media::read,
    pdf::late,
    text::read,
    magic::transport,
];

/// `None` se não for nada do que se conhece.
fn identify(file: &File) -> Result<Option<Found>, Miss> {
    for reader in READERS {
        match reader(file) {
            Ok(None) | Err(Miss::Unseen) => {}
            found => return found,
        }
    }
    Ok(None)
}

/// O formato, a cifra, a prova, a entropia e o estado.
type Answer = (
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
    Option<u64>,
    &'static str,
);

fn answer(source: &dyn ReadAt) -> Result<Answer, Miss> {
    if source.size() == 0 {
        return Ok((Some("EMPTY"), "NOT_SEEN", None, None, "READ"));
    }
    let file = File::open(source)?;
    if let Some(found) = identify(&file)? {
        let encryption = if found.proof.is_some() {
            "ENCRYPTED"
        } else {
            "NOT_SEEN"
        };
        let state = if found.partial { "PARTIAL" } else { "READ" };
        let proof = found.proof.map(Proof::code);
        return Ok((Some(found.format), encryption, proof, None, state));
    }
    let (start, end) = file.end()?;
    let head = if start == 0 { &[] } else { file.head() };
    let entropy = entropy::entropy(&[head, end]);
    let possible = head.len() + end.len() >= SAMPLE && entropy >= RANDOM;
    let encryption = if possible { "POSSIBLE" } else { "NOT_SEEN" };
    let unknown = Some(Found::OTHER);
    Ok((unknown, encryption, None, Some(entropy), "READ"))
}

/// Identifica cada ficheiro. O que não se conseguir ler gera um aviso com o seu número.
pub fn analyze<I: ReadAt>(files: impl Iterator<Item = I>, sink: &mut impl Sink) {
    sink.table(Table {
        name: FILES.0,
        previous: false,
        columns: Some(&mut FILES.1.iter().copied()),
    });
    let mut summary = Summary::default();
    for (number, file) in (1_u32..).zip(files) {
        let (format, encryption, proof, entropy, state) = answer(&file).unwrap_or_else(|_| {
            summary.warnings += 1;
            sink.warn(Warn::FileUnreadable, Some(0), number, 0);
            (None, "NOT_SEEN", None, None, "UNREADABLE")
        });
        summary.rows += 1;
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(number.into()),
            page: number,
            offset: 0,
            truncated: false,
            version: None,
        };
        let text = |text: &'static str| Value::Text(Cow::Borrowed(text.as_bytes()));
        let entropy = entropy.and_then(|entropy| i64::try_from(entropy).ok());
        let values = [
            Value::Int(number.into()),
            format.map_or(Value::Null, text),
            text(encryption),
            proof.map_or(Value::Null, text),
            entropy.map_or(Value::Null, Value::Int),
            text(state),
        ];
        sink.row(&meta, &mut values.into_iter());
    }
    sink.end(&summary);
}
