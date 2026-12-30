//! O texto dos documentos e a lista dos ZIP, com o broker e os workers verdadeiros (DOC-001, DOC-002, DB-001).

use app_services::{
    DocumentInput, DocumentState, DocumentTotalsView, DocumentView, ImportInput, JobStatus,
};

use super::{files::damage, *};

#[path = "../../../../parsers/documents/tests/documents/build.rs"]
#[allow(dead_code)]
mod build;

use build::{Entry, entry, paragraph, sheet, word, zip};

impl Lab {
    fn read_documents(&self) -> Result<(), CommandErrorCode> {
        self.run(Command::ReadDocuments(ImportInput {
            case_id: self.case_id.clone(),
            session_id: self.evidence().remove(0).session_id,
        }))
    }

    fn document_totals(&self) -> DocumentTotalsView {
        self.evidence().remove(0).documents.unwrap()
    }

    /// Lê os documentos da última importação, e espera que os lotes acabem.
    fn documents_read(&self) -> DocumentTotalsView {
        let before = self.batches("documents").len();
        self.read_documents().unwrap();
        self.settled("documents", before);
        self.document_totals()
    }

    fn try_document(&self, name: &str, after: i64) -> Result<DocumentView, CommandErrorCode> {
        let input = DocumentInput {
            case_id: self.case_id.clone(),
            object_id: self.sealed(name),
            after,
        };
        match self.app.dispatch(Command::GetDocument(input)) {
            Ok(Reply::Document(view)) => Ok(*view),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    /// O que a `case.db` ocupa, com o que ainda está na `-wal`.
    fn database_size(&self) -> u64 {
        let folder = fs::read_dir(self.case_folder()).unwrap().flatten();
        let own = folder.filter(|file| file.file_name().to_string_lossy().starts_with("case.db"));
        own.map(|file| file.metadata().unwrap().len()).sum()
    }

    fn document(&self, name: &str) -> DocumentView {
        self.try_document(name, 0).unwrap()
    }
}

/// De que parte é cada pedaço, e o texto dele sem os espaços do fim.
fn pieces(view: &DocumentView) -> Vec<(&str, Option<u64>, Option<&str>, &str)> {
    let pieces = view.text.iter();
    pieces
        .map(|piece| {
            (
                &*piece.kind,
                piece.part,
                piece.name.as_deref(),
                piece.text.trim_end(),
            )
        })
        .collect()
}

/// Um documento do Word com zeros que não acabam: 200 MiB em 200 KiB.
fn bomb() -> Vec<u8> {
    let mut parts = word("");
    let last = parts.last_mut().unwrap();
    *last = entry("word/document.xml", vec![b' '; 200 << 20]);
    zip(&parts)
}

/// DOC-001 e DOC-002, de ponta a ponta: cada um diz o que é e como ficou, e os hostis e os que o cofre não dá não
/// tiram nada aos outros.
#[test]
fn every_document_says_its_text_and_a_hostile_one_takes_nothing_from_the_others() {
    let lab = Lab::new();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parsers/documents/tests/fixtures");
    for name in [
        "textutil.docx",
        "openpyxl.xlsx",
        "python.pptx",
        "infozip-cifrado.zip",
    ] {
        lab.source(name, &fs::read(fixtures.join(name)).unwrap());
    }
    let named = |name: &str| Entry {
        name: name.as_bytes().to_vec(),
        ..entry("", "x")
    };
    let hostile = zip(&[
        named("../../fora.txt"),
        named("/etc/absoluta.txt"),
        named("C:\\janela.txt"),
        named("foto\u{202e}gpj.exe"),
        entry("dentro.zip", zip(&[entry("neto.txt", "segredo")])),
    ]);
    lab.source("nomes.zip", &hostile);
    lab.source("bomba.docx", &bomb());
    let mut twice = vec![entry("um.txt", "conteúdo"), entry("dois.txt", "conteúdo")];
    twice[1].at = Some(0);
    lab.source("sobreposto.zip", &zip(&twice));
    lab.source("paginas.docx", &{
        let turn = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
        zip(&word(
            &[&paragraph("primeira"), turn, &paragraph("segunda")].concat(),
        ))
    });
    lab.source(
        "folha.xlsx",
        &zip(&sheet(
            "",
            r#"<row r="1"><c r="A1" t="inlineStr"><is><t>&lt;b&gt;cru&lt;/b&gt;</t></is></c></row>"#,
        )),
    );
    lab.source("vazio.docx", &zip(&word("")));
    lab.source("nota.txt", "linha um\nlinha dois".as_bytes());
    lab.source("mudada.txt", b"isto perdeu-se");
    for name in ["reportlab.pdf", "cifrado-sem-pedir.pdf", "digitalizado.pdf"] {
        lab.source(name, &fs::read(fixtures.join(name)).unwrap());
    }
    lab.source("antiga.rtf", b"{\\rtf1 ola}");
    lab.source("foto.jpg", images::JPEG);
    // «ação» em Windows-1252.
    lab.source("antigo.txt", b"a\xe7\xe3o \x96 mal");
    lab.import_all();

    // Sem se saber o que são, não há o que ler.
    assert_eq!(lab.document("nota.txt").state, DocumentState::NotIdentified);
    assert_eq!(
        lab.read_documents(),
        Err(CommandErrorCode::NothingToAnalyse)
    );
    lab.identified();
    assert_eq!(lab.document("nota.txt").state, DocumentState::Pending);
    let before = lab.document_totals();
    assert_eq!((before.pending, before.unsupported), (15, 1));
    let lost = lab.object(&lab.sealed("mudada.txt"));
    let whole = fs::read(&lost).unwrap();
    damage(&lost, 0..=0);
    let on_disk = files(&lab.folder.join("data")).len();

    let totals = lab.documents_read();
    let expected = DocumentTotalsView {
        read: 10,
        listed: 3,
        // A bomba não conta: não se sabe se tinha texto no que não se leu.
        // O outro é o PDF que só tem uma imagem.
        empty: 2,
        encrypted: 1,
        cut: 1,
        damaged: totals.damaged,
        pending: 1,
        unreadable: 1,
        unsupported: 1,
        archives: 0,
        unrecognised: 1,
        structured: 0,
    };
    assert_eq!(totals, expected);
    let jobs = lab.batches("documents");
    assert!(
        jobs.iter().all(|job| job.status == JobStatus::Completed),
        "{jobs:?}"
    );

    let word = lab.document("textutil.docx");
    assert_eq!(word.state, DocumentState::Read);
    assert_eq!(word.format.as_deref(), Some("DOCX"));
    assert!(word.text[0].text.contains("ação, coração"));
    let sheets = lab.document("openpyxl.xlsx");
    assert_eq!(sheets.text[0].kind, "SHEET");
    assert!(sheets.text[0].name.is_some() && sheets.parts > Some(1));
    let slides = lab.document("python.pptx");
    assert_eq!(
        (&*slides.text[0].kind, slides.text[0].part),
        ("SLIDE", Some(1))
    );
    assert_eq!(
        pieces(&lab.document("paginas.docx")),
        [
            ("PAGE", Some(1), None, "primeira"),
            ("PAGE", Some(2), None, "segunda")
        ]
    );
    // Marcas de HTML são texto como o outro.
    let cell = lab.document("folha.xlsx");
    assert!(cell.text[0].text.contains("<b>cru</b>"));
    assert!(lab.document("vazio.docx").empty);
    let note = lab.document("nota.txt");
    assert_eq!(
        pieces(&note),
        [("LINE", Some(1), None, "linha um\nlinha dois")]
    );
    assert_eq!(lab.document("mudada.txt").state, DocumentState::Unreadable);
    let pdf = lab.document("reportlab.pdf");
    assert_eq!((pdf.format.as_deref(), pdf.parts), (Some("PDF"), Some(2)));
    assert_eq!(
        pieces(&pdf)[1],
        (
            "PAGE",
            Some(2),
            None,
            "Segunda página, com o número +258 84 000 0000."
        )
    );
    let scan = lab.document("digitalizado.pdf");
    assert!(scan.empty && scan.parts == Some(1) && !scan.damaged);
    // Abre-se com a palavra-passe vazia, e mesmo assim não se tentou.
    let locked = lab.document("cifrado-sem-pedir.pdf");
    assert_eq!(locked.state, DocumentState::Encrypted);
    assert!(locked.text.is_empty() && locked.metadata.is_empty());
    assert_eq!(lab.document("antiga.rtf").state, DocumentState::Unsupported);
    assert_eq!(
        lab.document("antigo.txt").state,
        DocumentState::Unrecognised
    );
    assert_eq!(lab.document("foto.jpg").state, DocumentState::NotADocument);

    let bomb = lab.document("bomba.docx");
    assert!(bomb.cut && !bomb.empty && bomb.text.is_empty(), "{bomb:?}");
    assert!(lab.document("sobreposto.zip").overlaps);
    let locked = lab.document("infozip-cifrado.zip");
    assert!(locked.listed.iter().any(|entry| entry.encrypted));
    let listed = lab.document("nomes.zip").listed;
    let names: Vec<_> = listed.iter().map(|entry| &*entry.name).collect();
    assert_eq!(
        names,
        [
            "../../fora.txt",
            "/etc/absoluta.txt",
            "C:\\janela.txt",
            "foto[U+202E]gpj.exe",
            "dentro.zip"
        ]
    );

    // Os nomes de dentro não chegam ao disco, nem mais ficheiro nenhum.
    let all = files(&lab.folder);
    let inside = ["fora", "absoluta", "janela", "gpj", "dentro", "neto"];
    for path in &all {
        let path = path.to_string_lossy();
        assert!(!inside.iter().any(|name| path.contains(name)), "{path}");
    }
    assert_eq!(files(&lab.folder.join("data")).len(), on_disk);
    // DB-001: nem o texto, nem os nomes, nem o que está nos registos ficam em claro.
    for file in files(&lab.folder.join("data")) {
        if file.ends_with("app.lock") {
            continue;
        }
        let bytes = fs::read(&file).unwrap();
        for text in ["primeira", "linha dois", "coração", "fora.txt", "neto.txt"] {
            assert!(!contains(&bytes, text.as_bytes()), "{text}: {file:?}");
        }
    }

    // Com o cofre inteiro outra vez, só esse se lê, e o resto não se repete.
    fs::remove_file(&lost).unwrap();
    fs::write(&lost, whole).unwrap();
    let totals = lab.documents_read();
    assert_eq!((totals.read, totals.pending, totals.unreadable), (11, 0, 0));
    assert_eq!(lab.batches("documents")[0].files, 1);
    assert_eq!(lab.document("mudada.txt").text[0].text, "isto perdeu-se");
    assert_eq!(
        lab.read_documents(),
        Err(CommandErrorCode::NothingToAnalyse)
    );

    // Quem só consulta lê o texto, e não o pede.
    lab.enter("eva", &phrase("eva"));
    assert_eq!(lab.document("nota.txt"), note);
    assert_eq!(lab.read_documents(), Err(CommandErrorCode::Forbidden));
}

/// DOC-002: um ficheiro de poucos KiB que repete um nome enorme, ou milhões de linhas de uma letra, fica registado
/// como cortado, e a `case.db` não cresce mais do que o limite dele.
#[test]
fn a_small_file_cannot_fill_the_case() {
    let lab = Lab::new();
    let author = zip(&build::commented(200_000, 20_000));
    let pages = zip(&word(
        &r#"<w:t>a</w:t><w:br w:type="page"/>"#.repeat(500_000),
    ));
    assert!(author.len() < 10_000 && pages.len() < 100_000);
    lab.source("autor.docx", &author);
    lab.source("quebras.docx", &pages);
    lab.source("nota.txt", b"nota");
    lab.import_all();
    lab.identified();
    let before = lab.database_size();
    let totals = lab.documents_read();
    let grown = lab.database_size() - before;
    println!("mais {} KiB", grown >> 10);
    assert_eq!((totals.read, totals.cut, totals.pending), (3, 2, 0));
    // Duas vezes 4 MiB, e o que a `case.db` põe à volta de cada linha.
    assert!(grown < 24 << 20, "{grown}");
    let author = lab.document("autor.docx");
    assert_eq!(author.text[0].name.as_ref().map(String::len), Some(1024));
    assert_eq!((author.text[1].name.as_deref(), author.cut), (None, true));
    assert_eq!(lab.document("nota.txt").text[0].text, "nota");
}

/// Um texto maior do que uma página do ecrã vem inteiro, pedaço a pedaço e pela ordem.
#[test]
fn a_long_text_comes_whole_page_by_page() {
    let lab = Lab::new();
    let long: String = (0..60_000).map(|line| format!("linha {line}\n")).collect();
    lab.source("longo.txt", long.as_bytes());
    lab.import_all();
    lab.identified();
    assert_eq!(lab.documents_read().read, 1);
    let (mut text, mut after, mut asked) = (String::new(), 0, 0);
    loop {
        let view = lab.try_document("longo.txt", after).unwrap();
        for piece in &view.text {
            let line = 1 + text.matches('\n').count() as u64;
            assert_eq!(piece.part, Some(line));
            text.push_str(&piece.text);
        }
        asked += 1;
        match view.more {
            Some(more) => after = more,
            None => break,
        }
    }
    assert!(text == long && asked > 1, "{asked}: {}", text.len());
}

/// Medição, e não verificação: quanto crescem a `case.db` e o tempo com 1 000 documentos.
/// `FORENSIGHT_LARGE_FILE` é a pasta deles.
#[cfg(unix)]
#[test]
#[ignore = "precisa de uma pasta grande e demora"]
fn measure_many_documents() {
    let lab = Lab::new();
    let path = PathBuf::from(std::env::var_os("FORENSIGHT_LARGE_FILE").unwrap());
    let sizes = files(&path).into_iter();
    let sizes: Vec<_> = sizes
        .map(|file| fs::metadata(file).unwrap().len())
        .collect();
    println!(
        "{} ficheiros, {} KiB",
        sizes.len(),
        sizes.iter().sum::<u64>() >> 10
    );
    lab.start(&lab.plan(&path)).unwrap();
    while lab.importing() {
        thread::sleep(Duration::from_secs(1));
    }
    lab.enter("rui", &phrase("rui"));
    let database = || lab.database_size();
    let imported = database();
    lab.identified();
    let identified = database();
    let watch = super::files::Watch::start(lab.app.broker().pid().unwrap());
    let started = Instant::now();
    let totals = lab.documents_read();
    let took = started.elapsed();
    let (broker, worker) = watch.end();
    println!("lidos em {took:?}: {totals:?}");
    println!("memória: broker {broker} MiB, worker {worker} MiB");
    println!(
        "case.db: {} KiB importada, {} identificada, {} com o texto; {} lotes",
        imported >> 10,
        identified >> 10,
        database() >> 10,
        lab.batches("documents").len()
    );
}
