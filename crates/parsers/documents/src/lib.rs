//! O texto e os metadados de PDF, de documentos do Office e de texto simples, e a lista do que um ZIP tem.
//!
//! Lê bytes hostis, de muitos ficheiros de cada vez: nada aqui confia num tamanho, numa posição nem no nome de
//! uma entrada. Cada ficheiro tem o seu limite, que acaba primeiro do que o do trabalho e fica dito. Um arquivo
//! dentro de outro só se lista.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod inflate;
mod office;
mod out;
mod pdf;
mod plain;
mod xml;
mod zip;

use parser_api::ReadAt;
use parser_sqlite::{Sink, Table};

pub use out::{Limits, Totals};
use out::{Out, Stop};

/// Uma linha por ficheiro, a seguir a tudo o que é dele nas outras tabelas. `file` conta a partir de 1, e é também a
/// página de um aviso.
///
/// `state` é `READ`; `ENCRYPTED`, se precisa de uma palavra-passe, que nunca se tenta; ou `UNREADABLE`, se não se
/// conseguiu ler do cofre. `cut` diz que se chegou a um limite, `damaged` que uma parte não se percebeu, e
/// `overlaps` que há entradas do ZIP a ocupar os mesmos bytes, o que nenhum programa faz. `letters` são os
/// caracteres que saíram, e zero é não ter texto nenhum. `parts` são as páginas, folhas ou diapositivos: NULL se
/// não os há, ou se o documento não diz onde as páginas acabam.
pub const DOCUMENTS: (&str, [&str; 9]) = (
    "documents",
    [
        "file", "format", "state", "cut", "damaged", "overlaps", "letters", "parts", "entries",
    ],
);
/// O texto, em pedaços, pela ordem do documento. `kind` é `PAGE`, `SHEET`, `SLIDE`, `SLIDE_NOTES`, `HEADER`,
/// `FOOTER`, `NOTE`, `COMMENT`, `FIELD` (o valor de um campo que não se vê na página), `LINK` (para onde vai uma
/// ligação), `LINK_TEXT` (o que ela diz de si), `OUTLINE` (os marcadores, um por linha), `DELETED` (apagado com o registo de alterações ligado) ou `LINE`, num texto simples.
/// `part` é o número da página, da folha, do diapositivo ou da linha, a partir de 1; `name`, o nome da folha, do campo ou de
/// quem comentou.
pub const TEXT: (&str, [&str; 5]) = ("text", ["file", "kind", "part", "name", "text"]);
/// O que o documento diz de si, e duas coisas que se veem nele: `TRAILING_BYTES`, os bytes a mais depois do fim, e
/// `OTHER_DOCUMENT`, a parte principal de outro documento no mesmo ZIP, que não se lê.
pub const METADATA: (&str, [&str; 3]) = ("metadata", ["file", "name", "value"]);
/// O que um ZIP tem, pela ordem do diretório. Os tamanhos são os que ele declara. `guessed` diz que o nome não traz
/// a codificação. `modified` é a hora como lá está, sem fuso.
pub const ENTRIES: (&str, [&str; 7]) = (
    "entries",
    [
        "file",
        "name",
        "guessed",
        "size",
        "packed",
        "modified",
        "encrypted",
    ],
);

/// Lê cada ficheiro. O que ficar por ler de um não impede os outros, e gera um aviso com o número dele.
pub fn analyze<I: ReadAt>(files: impl Iterator<Item = I>, sink: &mut impl Sink) -> Totals {
    analyze_with(files, sink, Limits::default())
}

pub fn analyze_with<I: ReadAt>(
    files: impl Iterator<Item = I>,
    sink: &mut impl Sink,
    limits: Limits,
) -> Totals {
    let tables: [(&str, &[&str]); 4] = [
        (DOCUMENTS.0, &DOCUMENTS.1),
        (TEXT.0, &TEXT.1),
        (METADATA.0, &METADATA.1),
        (ENTRIES.0, &ENTRIES.1),
    ];
    for (name, columns) in tables {
        sink.table(Table {
            name,
            previous: false,
            columns: Some(&mut columns.iter().copied()),
        });
    }
    let mut totals = Totals::default();
    for (number, file) in (1_u32..).zip(files) {
        let mut out = Out::new(sink, &mut totals, number, limits);
        let (format, result) = read(&file, &mut out);
        out.finish(format, result);
    }
    sink.end(&totals.summary);
    totals
}

/// O formato, pelos bytes, e se se chegou ao fim.
fn read(file: &dyn ReadAt, out: &mut Out<'_>) -> (Option<&'static str>, Result<(), Stop>) {
    let mut head = [0; 4];
    let length = file.size().min(4) as usize;
    let start = head.get_mut(..length).unwrap_or_default();
    if file.read_at(0, start).is_err() {
        return (None, Err(Stop::Unreadable));
    }
    if matches!(&head, b"PK\x03\x04" | b"PK\x05\x06") {
        return office::read(file, out);
    }
    match pdf::find(file) {
        Err(stop) => (None, Err(stop)),
        Ok(Some(start)) => (Some("PDF"), pdf::read(file, start, out)),
        Ok(None) => (Some("TEXT"), plain::read(file, out)),
    }
}
