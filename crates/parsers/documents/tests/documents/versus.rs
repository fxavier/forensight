//! DOC-001: o texto é o que outro programa lê no mesmo ficheiro. Como se fez o corpus está em `fixtures/make.py`.

use std::{collections::BTreeMap, fs, path::PathBuf};

use super::{Doc, one};

/// A fonte dele não diz que letras são.
const NO_MAP: &str = "sem-mapa.pdf";

fn fixtures() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures"]
        .iter()
        .collect()
}

fn corpus() -> BTreeMap<String, (Vec<u8>, String)> {
    let mut found = BTreeMap::new();
    for file in fs::read_dir(fixtures()).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if name.ends_with(".txt") || name.ends_with(".py") {
            continue;
        }
        let expected = fs::read_to_string(path.with_file_name(format!("{name}.txt"))).unwrap();
        found.insert(name, (fs::read(&path).unwrap(), expected));
    }
    found
}

/// As palavras de cada parte. Os espaços e as mudanças de linha são de cada programa.
fn told(doc: &Doc) -> Vec<(String, String)> {
    let mut parts: Vec<(String, String)> = Vec::new();
    for piece in &doc.text {
        let title = format!(
            "== {} {} {}",
            piece.kind,
            piece.part.unwrap_or(0),
            piece.name
        );
        let title = title.trim_end().to_owned();
        match parts.last_mut().filter(|last| last.0 == title) {
            Some(last) => last.1.push_str(&piece.text),
            None => parts.push((title, piece.text.clone())),
        }
    }
    parts
        .iter()
        .map(|(title, text)| (title.clone(), words(text)))
        .collect()
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn expected(text: &str) -> Vec<(String, String)> {
    let mut parts: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with("== ") {
            parts.push((line.to_owned(), String::new()));
        } else {
            let last = &mut parts.last_mut().unwrap().1;
            last.push_str(line);
            last.push('\n');
        }
    }
    parts
        .iter()
        .map(|(title, text)| (title.clone(), words(text)))
        .collect()
}

fn listed(doc: &Doc) -> Vec<String> {
    let line = |entry: &super::Listed| {
        let encrypted = u8::from(entry.encrypted);
        format!(
            "{} {} {} {encrypted} {}",
            entry.size, entry.packed, entry.modified, entry.name
        )
    };
    doc.entries.iter().map(line).collect()
}

fn same(doc: &Doc, text: &str) -> bool {
    if doc.format == "ZIP" {
        listed(doc) == text.lines().collect::<Vec<_>>()
    } else {
        told(doc) == expected(text)
    }
}

#[test]
fn every_document_says_what_another_program_reads() {
    let corpus = corpus();
    // Se um deles desaparecesse, isto deixava de o comparar sem ninguém dar por isso.
    let names: Vec<_> = corpus.keys().map(String::as_str).collect();
    let known = [
        ("chrome.pdf", "PDF"),
        ("cifrado-sem-pedir.pdf", "PDF"),
        ("cifrado.pdf", "PDF"),
        ("digitalizado.pdf", "PDF"),
        ("ditto.zip", "ZIP"),
        ("fpdf2.pdf", "PDF"),
        ("infozip-cifrado.zip", "ZIP"),
        ("infozip.zip", "ZIP"),
        ("libarchive.zip", "ZIP"),
        ("matplotlib.pdf", "PDF"),
        ("openpyxl.xlsx", "XLSX"),
        ("pypdf-acrescentado.pdf", "PDF"),
        ("python.docx", "DOCX"),
        ("python.pptx", "PPTX"),
        ("python.zip", "ZIP"),
        ("qpdf-fluxos.pdf", "PDF"),
        ("qpdf-linear.pdf", "PDF"),
        ("quartz.pdf", "PDF"),
        ("reportlab-macroman.pdf", "PDF"),
        ("reportlab-winansi.pdf", "PDF"),
        ("reportlab.pdf", "PDF"),
        ("sem-mapa.pdf", "PDF"),
        ("textutil.docx", "DOCX"),
        ("xlsxwriter.xlsx", "XLSX"),
    ];
    assert_eq!(names, known.map(|(name, _)| name));
    for (name, format) in known {
        let (bytes, text) = &corpus[name];
        let doc = one(bytes);
        // Um PDF que se abre sem perguntar nada também está cifrado.
        let state = if name.starts_with("cifrado") {
            "ENCRYPTED"
        } else {
            "READ"
        };
        assert_eq!((&*doc.format, &*doc.state), (format, state), "{name}");
        assert_eq!(
            (doc.cut, doc.damaged, doc.overlaps),
            (false, name == NO_MAP, false),
            "{name}"
        );
        if format == "ZIP" {
            assert_eq!(listed(&doc), text.lines().collect::<Vec<_>>(), "{name}");
        } else if name == NO_MAP {
            // Os outros inventam: o PDFium dá letras que não são as que se veem.
            assert!(!doc.text.is_empty());
            for piece in &doc.text {
                let unknown = |letter: char| letter.is_whitespace() || letter == '\u{fffd}';
                assert!(piece.text.chars().all(unknown), "{piece:?}");
            }
        } else {
            assert_eq!(told(&doc), expected(text), "{name}");
        }
    }
}

/// A comparação falha com uma letra a menos, uma parte a menos ou uma parte com outro número.
#[test]
fn the_comparison_notices_every_difference() {
    let (mut compared, mut parts) = (0, 0);
    for (name, (bytes, text)) in corpus() {
        if name == NO_MAP {
            continue;
        }
        let doc = one(&bytes);
        assert!(same(&doc, &text), "{name}");
        for (at, letter) in text
            .char_indices()
            .filter(|(_, letter)| !letter.is_whitespace())
        {
            // Uma linha que deixa de ser um título junta-se à parte anterior; antes da primeira não há nenhuma.
            if at < 3 && doc.format != "ZIP" {
                continue;
            }
            let changed = [&text[..at], &text[at + letter.len_utf8()..]].concat();
            assert!(!same(&doc, &changed), "{name}: {at}");
            compared += 1;
        }
        parts += doc.text.len() + doc.entries.len();
    }
    assert!(compared > 1_500 && parts > 25, "{compared} {parts}");
}

/// Os que outros programas também escreveram, com o que cada um diz de si.
#[test]
fn metadata_is_what_the_program_wrote() {
    let corpus = corpus();
    for (name, expected) in [
        (
            "python.docx",
            [
                "TITLE=Relatório",
                "CREATOR=Ana Macuácua",
                "CREATED=2026-03-14T09:26:52Z",
            ],
        ),
        (
            "xlsxwriter.xlsx",
            ["TITLE=Contas", "CREATOR=Rui", "APPLICATION=Microsoft Excel"],
        ),
        (
            "reportlab.pdf",
            [
                "TITLE=Situação — março",
                "CREATOR=Zé da Silva",
                "PRODUCER=ReportLab PDF Library - (opensource)",
            ],
        ),
    ] {
        let doc = one(&corpus[name].0);
        for one in expected {
            assert!(
                doc.metadata.contains(&one.to_owned()),
                "{name}: {:?}",
                doc.metadata
            );
        }
    }
}

/// Medição, e não verificação: o que se lê em cada ficheiro da pasta `FORENSIGHT_DOCUMENTS`, no formato do corpus,
/// para o ficheiro com o mesmo nome mais `.lido`.
#[test]
#[ignore = "precisa de uma pasta com documentos"]
fn tell_every_document() {
    let folder = PathBuf::from(std::env::var_os("FORENSIGHT_DOCUMENTS").unwrap());
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path
            .extension()
            .is_none_or(|kind| kind == "lido" || kind == "txt")
        {
            continue;
        }
        let doc = one(&fs::read(&path).unwrap());
        let (cut, damaged) = (doc.cut, doc.damaged);
        let mut told = format!(
            "{} {} cortado {cut} estragado {damaged} partes {:?} {:?}\n",
            doc.format, doc.state, doc.parts, doc.metadata
        );
        for piece in &doc.text {
            let part = piece.part.unwrap_or(0);
            told += &format!("== {} {part} {}\n{}\n", piece.kind, piece.name, piece.text);
        }
        let mut name = path.into_os_string();
        name.push(".lido");
        fs::write(name, told).unwrap();
    }
}

/// Verificação à parte: `FORENSIGHT_DOCUMENTS` é uma pasta com documentos de Word verdadeiros. Compara o corpo de
/// cada um com o que o `textutil` do macOS lê. Diz os nomes dos que não condizem, e nunca o texto. O `textutil` salta as
/// equações e repete as caixas de texto (lê a forma nova e a antiga de cada uma), o que se tira antes de comparar.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "precisa de uma pasta com documentos"]
fn versus_textutil() {
    let folder = PathBuf::from(std::env::var_os("FORENSIGHT_DOCUMENTS").unwrap());
    let (mut equal, mut empty, mut total, mut different) = (0, 0, 0, Vec::new());
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let doc = one(&fs::read(&path).unwrap());
        assert_eq!(doc.format, "DOCX", "{}", path.display());
        let body = doc.text.iter().filter(|piece| piece.kind == "PAGE");
        let body: String = body.map(|piece| &*piece.text).collect();
        let command = std::process::Command::new("textutil")
            .args(["-convert", "txt", "-encoding", "UTF-8", "-stdout"])
            .arg(&path)
            .output()
            .unwrap();
        let other = String::from_utf8(command.stdout).unwrap();
        // Os espaços à parte: um separa as células, e o outro não.
        let letters = |text: &str| text.split_whitespace().collect::<String>();
        if letters(&body) == letters(&other) {
            equal += 1;
            total += letters(&body).len();
            empty += u32::from(body.is_empty());
        } else {
            let (own, other) = (letters(&body).len(), letters(&other).len());
            different.push(format!("{}: {own} e {other}", path.display()));
        }
    }
    println!("{equal} iguais ({empty} sem texto), {total} bytes; diferentes: {different:#?}");
    assert!(total > 0);
}
