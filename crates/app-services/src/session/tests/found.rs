//! SEARCH-002 e TL-002: as imagens, os ficheiros e os documentos na pesquisa e na timeline.

use std::{collections::HashMap, fs, path::Path, time::SystemTime};

use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, wire::Encoder};
use protocol::{OpenedBackup, PARSE_FINISHED, ParseFinished, ParseStop, Parser};

use super::{
    analyses::{analyse, sms},
    documents::{Row, ended, entry, page, read, told},
    exports::mark,
    files::{Said, identify, output},
    imports::start,
    *,
};
use crate::command::{
    DocumentTotalsView, FoundView, Included, ReadImagesInput, SearchInput, SearchView,
    SearchedFilesView,
};

/// 2025-03-07T16:21:05Z, que é a hora da fotografia com fuso.
const TAKEN: i64 = 1_741_364_465_000;
const DAY: i64 = 86_400_000;

/// Um caso com uma importação, e o objeto de cada ficheiro dela pelo nome.
struct Case {
    app: App,
    id: String,
    session: String,
    objects: HashMap<&'static str, Id>,
}

/// O que uma fotografia diz: a hora da câmara, o fuso, e se tem a dos satélites, que é um segundo antes de [`TAKEN`].
/// Com [`NOT_IMAGE`] no lugar do fuso, o leitor não a reconhece.
type Photo = (&'static str, Option<&'static str>, &'static str, bool);

const NOT_IMAGE: &str = "?";

impl Case {
    /// Com estes ficheiros selados, modificados nestas datas.
    fn new(files: &[(&'static str, i64)]) -> Self {
        let mut paths = Vec::new();
        let (app, id, objects) = App::with_sealed(|app, id| {
            let folder = app.folder.path().join("origem");
            fs::create_dir(&folder).unwrap();
            for (name, modified) in files {
                fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
                fs::write(folder.join(name), "x").unwrap();
                let time = Duration::from_millis(u64::try_from(*modified).unwrap());
                let file = fs::File::options().write(true).open(folder.join(name));
                let modified = SystemTime::UNIX_EPOCH + time;
                file.unwrap().set_modified(modified).unwrap();
            }
            let source = app.select(&folder).unwrap();
            let plan = app.prepare(id, &source, "Pasta");
            assert_eq!(app.code(start(id, &plan.plan_hash)), None);
            let plan = app.received().1;
            // A ordem do plano não é a dos nomes que se deram.
            let named = |item: &protocol::PlanItem| {
                let mut names = files.iter().map(|(name, _)| *name);
                names.find(|name| Path::new(&item.path).ends_with(name))
            };
            paths = plan.items.iter().map(|item| named(item).unwrap()).collect();
            plan
        });
        let session = app.evidence(&id).remove(0).session_id;
        assert_eq!(objects.len(), files.len());
        Self {
            app,
            id,
            session,
            objects: paths.into_iter().zip(objects).collect(),
        }
    }

    /// Os nomes do último lote que se enviou, com o número de cada um.
    fn batch(&self, parser: Parser) -> Vec<(i64, &'static str)> {
        let batch = self.app.batch_for(parser);
        let name = |id: Id| *self.objects.iter().find(|(_, own)| **own == id).unwrap().0;
        (1..).zip(batch.into_iter().map(name)).collect()
    }

    fn running(&self) -> bool {
        self.app.core.tick();
        lock(&self.app.core.work).running.is_some()
    }

    /// Identifica todos. O que não se diz é um `JPEG`.
    fn identify(&self, formats: &[(&'static str, Said)]) {
        assert_eq!(self.app.code(identify(&self.id, &self.session)), None);
        while self.running() {
            let batch = self.batch(Parser::Signature).into_iter();
            let said = batch.map(|(file, name)| {
                let found = formats.iter().find(|(own, _)| *own == name);
                (file, found.map_or(is("JPEG"), |(_, said)| *said))
            });
            let said: Vec<_> = said.collect();
            self.app.output(self.app.parsing(), &output(&said, true));
            self.app.finish(self.app.parsing(), None);
        }
    }

    /// Lê todos os documentos. `rows` diz as linhas de cada um, com o número que ele tem no lote. Num que não tenha
    /// nenhuma, o parser morre: nem ele nem os seguintes acabam nesse lote.
    fn read(&self, rows: impl Fn(&str, i64) -> Vec<Row>) {
        assert_eq!(self.app.code(read(&self.id, &self.session)), None);
        while self.running() {
            let mut said = Vec::new();
            let mut stop = None;
            for (file, name) in self.batch(Parser::Documents) {
                let own = rows(name, file);
                if own.is_empty() {
                    stop = Some(ParseStop::Crashed);
                    break;
                }
                said.extend(own);
            }
            self.app
                .output(self.app.parsing(), &told(said, stop.is_none()));
            self.app.finish(self.app.parsing(), stop);
        }
    }

    fn photos(&self, photos: &[Photo]) {
        let command = Command::ReadImages(ReadImagesInput {
            case_id: self.id.clone(),
            session_id: self.session.clone(),
        });
        assert_eq!(self.app.code(command), None);
        let batch = self.batch(Parser::Exif).into_iter();
        let photos: Vec<_> = batch
            .filter_map(|(number, name)| {
                let photo = photos.iter().find(|(own, ..)| *own == name)?;
                Some((number, *photo))
            })
            .collect();
        self.app.output(self.app.parsing(), &exif(&photos));
        self.app.finish(self.app.parsing(), None);
    }

    fn search_once(&self, input: &SearchInput) -> SearchView {
        let input = SearchInput {
            case_id: self.id.clone(),
            kind: None,
            ..input.clone()
        };
        match self.app.core.dispatch(Command::SearchArtifacts(input)) {
            Ok(Reply::Search(found)) => found,
            other => panic!("{other:?}"),
        }
    }

    /// SEARCH-003: a ler tudo, e o mesmo com o índice a meio e com ele inteiro.
    fn search(&self, input: &SearchInput) -> SearchView {
        let found = self.search_once(input);
        for batches in [2, usize::MAX] {
            self.app.index(&self.id, batches);
            assert_eq!(self.search_once(input), found);
        }
        // A seguir volta a ler-se tudo.
        self.app
            .tamper(&self.id, "UPDATE search_index SET rule = 0");
        found
    }

    /// O que se encontra em ficheiros com estas palavras: o que é, o nome, onde está e o que se mostra.
    fn text(&self, text: &str) -> Vec<String> {
        let found = self.search(&input(text, &[Included::Files]));
        assert_eq!(found.files.unwrap().total, found.found.len() as u64);
        let mut lines: Vec<_> = found.found.iter().map(|view| self.line(view)).collect();
        lines.sort();
        lines
    }

    fn line(&self, view: &FoundView) -> String {
        let name = |view| {
            let object = file_of(view);
            let mut names = self.objects.iter();
            *names
                .find(|(_, id)| String::from(**id) == object)
                .unwrap()
                .0
        };
        match view {
            FoundView::Record(record) => record.artifact.text.clone().unwrap(),
            FoundView::Image { time_ms, image, .. } => {
                assert_eq!(image.object_id, file_of(view));
                format!("IMAGE {} {time_ms:?}", name(view))
            }
            FoundView::File { .. } => format!("FILE {}", name(view)),
            FoundView::Document { place, excerpt, .. } => {
                let part = place.part.map_or(String::new(), |part| part.to_string());
                format!("DOCUMENT {} {}{part}: {excerpt}", name(view), place.kind)
            }
        }
    }

    fn lines(&self, input: &SearchInput) -> Vec<String> {
        let found = self.search(input).found;
        found.iter().map(|view| self.line(view)).collect()
    }
}

fn file_of(view: &FoundView) -> &str {
    let (FoundView::Image { file, .. }
    | FoundView::File { file, .. }
    | FoundView::Document { file, .. }) = view
    else {
        panic!("a record");
    };
    &file.item.evidence.as_ref().unwrap().object_id
}

const fn is(format: &'static str) -> Said {
    (format, "NOT_SEEN", "", None, "READ")
}

fn input(text: &str, include: &[Included]) -> SearchInput {
    SearchInput {
        case_id: String::new(),
        text: text.to_owned(),
        person: String::new(),
        from_ms: None,
        until_ms: None,
        application: None,
        session_id: None,
        kind: None,
        lost: false,
        marked: false,
        include: include.to_vec(),
        skip: 0,
    }
}

/// O que o parser diz destas fotografias.
fn exif(photos: &[(i64, Photo)]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| data.extend_from_slice(bytes));
    for (name, columns) in [
        ("images", &["image", "format", "tags", "state"][..]),
        ("exif", &["image", "block", "group", "tag", "name", "value"]),
    ] {
        out.table(Table {
            name,
            previous: false,
            columns: Some(&mut columns.iter().copied()),
        });
    }
    let text = |text: &'static str| Cell::Text(text.as_bytes().into());
    let mut rows = 0;
    let mut row = |table, cells: Vec<Cell<'static>>| {
        let meta = Meta {
            origin: Origin::Live,
            table: Some(table),
            rowid: None,
            page: 1,
            offset: 0,
            truncated: false,
            version: None,
        };
        rows += 1;
        out.row(&meta, &mut cells.into_iter());
    };
    for &(number, (_, date, zone, satellites)) in photos {
        let mut tag = |group, tag, value| {
            let head = [Cell::Int(number), Cell::Int(1), text(group), Cell::Int(tag)];
            row(1, [&head[..], &[Cell::Null, value]].concat());
        };
        if let Some(date) = date {
            tag("exif", 0x9003, text(date));
        }
        if zone == NOT_IMAGE {
            let end = [Cell::Int(number), text("UNKNOWN"), Cell::Int(0)];
            row(0, [&end[..], &[text("UNKNOWN")]].concat());
            continue;
        }
        if !zone.is_empty() {
            tag("exif", 0x9011, text(zone));
        }
        if satellites {
            tag("gps", 0x1d, text("2025:03:07"));
            tag("gps", 7, text("16/1 21/1 4/1"));
        }
        let end = [Cell::Int(number), text("JPEG"), Cell::Int(1), text("READ")];
        row(0, end.into());
    }
    out.end(&Summary {
        rows,
        ..Summary::default()
    });
    data
}

/// SEARCH-002.
#[test]
fn words_are_found_in_names_and_in_documents_and_what_was_not_searched_is_said() {
    let case = Case::new(&[
        ("Relatório de MARÇO.docx", DAY),
        ("partido.docx", DAY),
        ("coisas.zip", DAY),
        ("praia.jpg", DAY),
        ("vazio.docx", DAY),
        ("cofre.docx", DAY),
        ("cortado.txt", DAY),
        ("ilegível.docx", DAY),
        ("contas.pdf", DAY),
        ("por ler.docx", DAY),
        ("ilegível.bin", DAY),
    ]);
    // Antes de se identificar, só os nomes, e diz-se.
    let found = case.search(&input("março", &[Included::Files]));
    let files = found.files.unwrap();
    assert_eq!((files.total, files.unidentified), (1, 11));

    case.identify(&[
        ("Relatório de MARÇO.docx", is("DOCX")),
        ("partido.docx", is("DOCX")),
        ("coisas.zip", is("ZIP")),
        ("vazio.docx", is("DOCX")),
        (
            "cofre.docx",
            ("OLE", "ENCRYPTED", "OFFICE_PACKAGE", None, "READ"),
        ),
        ("cortado.txt", is("TEXT")),
        ("ilegível.docx", is("DOCX")),
        ("contas.pdf", is("PDF")),
        ("por ler.docx", is("DOCX")),
        ("ilegível.bin", ("", "NOT_SEEN", "", None, "UNREADABLE")),
    ]);
    case.read(|name, file| match name {
        "Relatório de MARÇO.docx" => vec![
            page(file, 0, "cabeçalho"),
            page(file, 1, "Entrega do\n\tARMAZÉM \u{202e}novo 🚓"),
            page(file, 2, "O armazém e a chapa do carro"),
            ended(file, ("DOCX", "READ", false, 9)),
        ],
        "partido.docx" => vec![
            page(file, 1, "vai para a Matól"),
            // Um cabeçalho no meio não separa o que continua.
            page(file, 0, "folha"),
            page(file, 1, "a Rio e depois Xi"),
            page(file, 2, "ma"),
            ended(file, ("DOCX", "READ", false, 9)),
        ],
        "coisas.zip" => vec![
            entry(file, "fotos/praia do Bilene.jpg"),
            entry(file, "outra"),
            ended(file, ("ZIP", "READ", false, 0)),
        ],
        "cortado.txt" => vec![
            page(file, 1, "início"),
            ended(file, ("TEXT", "READ", true, 6)),
        ],
        "contas.pdf" => vec![
            page(file, 3, "fatura do porto"),
            ended(file, ("PDF", "READ", false, 3)),
        ],
        "por ler.docx" => vec![],
        "ilegível.docx" => vec![ended(file, ("", "UNREADABLE", false, 0))],
        _ => vec![ended(file, ("DOCX", "READ", false, 0))],
    });

    let march = "Relatório de MARÇO.docx";
    let wanted = format!("DOCUMENT {march} PAGE1: Entrega do ARMAZÉM [U+202E]novo 🚓");
    for text in ["armazem", "ARMAZÉM novo", "mazém 🚓", "março armazém"] {
        assert_eq!(case.text(text), [&*wanted], "{text}");
    }
    let on_two = format!("DOCUMENT {march} PAGE2: O armazém e a chapa do carro");
    assert_eq!(case.text("chapa"), [&*on_two]);
    // Todas as palavras: umas numa página, outras noutra, ou no nome. Só no nome não é o texto que se encontra.
    assert_eq!(
        case.text("carro cabeçalho"),
        [on_two.replace("PAGE2: O armazém e a chapa do carro", "HEADER: cabeçalho")]
    );
    assert_eq!(case.text("relatorio marco"), [format!("FILE {march}")]);
    assert_eq!(case.text("relatório barco"), [""; 0]);
    // Uma palavra partida em dois pedaços da mesma página, mas não em duas páginas.
    let joined = "DOCUMENT partido.docx PAGE1: vai para a Matóla Rio e depois Xi";
    assert_eq!(case.text("matola"), [joined]);
    assert_eq!(case.text("xima"), [""; 0]);
    assert_eq!(
        case.text("fatura"),
        ["DOCUMENT contas.pdf PAGE3: fatura do porto"]
    );
    let inside = "DOCUMENT coisas.zip ENTRY: fotos/praia do Bilene.jpg";
    assert_eq!(case.text("PRAIA"), [inside, "FILE praia.jpg"]);

    let found = case.search(&input("x", &[Included::Files]));
    let expected = SearchedFilesView {
        total: found.found.len() as u64,
        // Já se tentou identificar: não está por identificar.
        unreadable: 1,
        documents: Some(DocumentTotalsView {
            read: 5,
            listed: 1,
            empty: 1,
            encrypted: 1,
            cut: 1,
            pending: 2,
            unreadable: 1,
            ..DocumentTotalsView::default()
        }),
        ..SearchedFilesView::default()
    };
    assert_eq!(found.files, Some(expected));

    // Não são de ninguém nem de uma aplicação: não é o mesmo que não haver nenhum.
    let only = |change: fn(&mut SearchInput)| {
        let mut input = input("armazém", &[Included::Records, Included::Files]);
        change(&mut input);
        case.search(&input)
    };
    for change in [
        (|input| input.person = "Ana".to_owned()) as fn(&mut SearchInput),
        |input| input.application = Some("WHATSAPP".to_owned()),
    ] {
        let found = only(change);
        assert!(found.files.is_none() && found.found.is_empty());
    }
    // Nada disto se perdeu: contam-se, e não se mostram.
    let lost = only(|input| input.lost = true);
    assert_eq!((lost.files.unwrap().total, lost.found.len()), (1, 0));

    assert_eq!(case.app.code(void(&case.id, &case.session, "engano")), None);
    let nothing = SearchedFilesView {
        documents: Some(DocumentTotalsView::default()),
        ..SearchedFilesView::default()
    };
    let found = case.search(&input("a", &[Included::Files]));
    assert_eq!(found.files, Some(nothing));
}

/// SEARCH-003: um documento maior do que um lote do índice, com uma palavra partida entre cada dois pedaços.
#[test]
fn a_word_between_two_pieces_is_in_the_index_of_a_long_document() {
    const PIECES: usize = 14;
    let case = Case::new(&[("longo.docx", DAY), ("outro.docx", DAY)]);
    let docx = [("longo.docx", is("DOCX")), ("outro.docx", is("DOCX"))];
    case.identify(&docx);
    // «Ligação0x», «Ligação1x»…: cada uma acaba no pedaço a seguir ao que a começa.
    let body = |piece: usize| {
        let end = if piece == 0 {
            String::new()
        } else {
            format!("ção{}x", piece - 1)
        };
        let text = format!("{end} {}Liga", "Entrega no ARMAZÉM. ".repeat(700));
        &*Box::leak(text.into_boxed_str())
    };
    case.read(|name, file| {
        let mut rows = Vec::new();
        for piece in (0..PIECES).filter(|_| name == "longo.docx") {
            rows.push(page(file, 1, body(piece)));
            rows.push(page(file, 0, "folha"));
        }
        rows.push(ended(file, ("DOCX", "READ", false, 9)));
        rows
    });
    for piece in 0..PIECES - 1 {
        let found = case.text(&format!("LIGACAO{piece}x"));
        assert!(
            found.len() == 1 && found[0].contains(&format!("Ligação{piece}x")),
            "{found:?}"
        );
    }
    assert_eq!(case.text("ligacao13x"), [""; 0]);
}

/// SEARCH-003: o texto de um tipo que ainda não se mostra já está no índice, também quando vem partido.
#[test]
fn the_index_does_not_depend_on_the_kinds_of_text_that_are_shown() {
    let case = Case::new(&[("ficha.docx", DAY)]);
    case.identify(&[("ficha.docx", is("DOCX"))]);
    case.read(|_, file| {
        let new = |body| {
            let mut row = page(file, 1, body);
            row.1[1] = Cell::Text("NOVO".as_bytes().into());
            row
        };
        vec![
            new("Calei"),
            new("doscópio"),
            ended(file, ("DOCX", "READ", false, 9)),
        ]
    });
    assert_eq!(case.text("caleidoscopio"), [""; 0]);
    // «ido» só existe entre os dois pedaços.
    let all = case.app.indexed(&case.id);
    let ido = all
        .iter()
        .filter(|seen| seen.contains("search_document69646F "));
    assert_eq!(ido.count(), 1, "{all:?}");
}

/// TL-002.
#[test]
fn images_and_files_join_the_timeline_only_when_asked_each_with_its_own_date() {
    let case = Case::new(&[
        ("certa.jpg", TAKEN + 2 * DAY),
        ("outra.jpg", TAKEN + 3 * DAY),
        ("satélites.jpg", TAKEN + 4 * DAY),
        ("sem fuso.jpg", TAKEN + 5 * DAY),
        ("sem data.jpg", TAKEN + 6 * DAY),
        ("por ler.jpg", TAKEN + 7 * DAY),
        ("base", TAKEN - 9 * DAY),
    ]);
    let rows = [
        (Origin::Live, Some(1), TAKEN - DAY, "antes"),
        (Origin::Live, Some(2), TAKEN + DAY, "depois"),
        (Origin::Recovered, Some(3), TAKEN, "apagada"),
    ];
    let command = analyse(&case.id, case.objects["base"]);
    assert_eq!(case.app.code(command), None);
    let job = case.app.parsing();
    case.app.output(job, &sms(&rows, true));
    case.app.finish(job, None);
    let raw = Some("2025:03:07 18:21:05");
    case.photos(&[
        ("certa.jpg", raw, "+02:00", true),
        ("outra.jpg", Some("2025:03:12 16:21:05"), "+00:00", true),
        ("satélites.jpg", raw, "", true),
        ("sem fuso.jpg", raw, "", false),
        ("sem data.jpg", None, "", false),
    ]);

    // Sem pedir mais nada, só as mensagens.
    let found = case.search(&input("", &[]));
    assert_eq!((found.total, found.lost_total, &found.files), (2, 1, &None));
    assert_eq!(case.lines(&input("", &[])), ["depois", "antes"]);
    assert_eq!(found, case.search(&input("", &[Included::Records])));

    let photos = &[Included::Records, Included::Images];
    let with = case.search(&input("", photos));
    let expected = SearchedFilesView {
        total: 3,
        without_zone: 1,
        without_date: 1,
        images_unread: 1,
        // Pode haver imagens entre os que não se identificaram.
        unidentified: 7,
        ..SearchedFilesView::default()
    };
    assert_eq!(with.files, Some(expected));
    // O que se diz das mensagens não muda por haver fotografias.
    assert_eq!((with.total, with.lost_total), (2, 1));
    assert_eq!((&with.partial, &with.gaps), (&found.partial, &found.gaps));
    let image = |name: &str, time: i64| format!("IMAGE {name} {:?}", Some(time));
    let lines = case.lines(&input("", photos));
    assert_eq!(
        lines,
        [
            image("outra.jpg", TAKEN + 5 * DAY),
            "depois".to_owned(),
            image("certa.jpg", TAKEN),
            image("satélites.jpg", TAKEN - 1000),
            "antes".to_owned(),
        ]
    );
    // Vão as duas horas, que podem ser diferentes.
    let FoundView::Image { image: both, .. } = &with.found[0] else {
        panic!("{:?}", with.found[0]);
    };
    assert_eq!(both.taken_ms, Some(TAKEN + 5 * DAY));
    assert_eq!(both.gps_ms, Some(TAKEN - 1000));

    // Se só uma das horas é de entre as datas, é essa.
    let days = |from, until, include: &[Included]| SearchInput {
        from_ms: Some(from),
        until_ms: Some(until),
        ..input("", include)
    };
    let within = days(TAKEN - 1000, TAKEN, &[Included::Images]);
    let names = ["satélites.jpg", "outra.jpg", "certa.jpg"];
    let mut lines = case.lines(&within);
    lines.sort();
    let mut expected = names.map(|name| image(name, TAKEN - 1000));
    expected.sort();
    assert_eq!(lines, expected);

    // A que não tem fuso só na lista dela, com a hora que lá está e sem lugar na ordem.
    let unplaced = case.search(&input("", &[Included::ImagesWithoutZone]));
    assert_eq!(unplaced.files.as_ref().unwrap().total, 1);
    let [
        FoundView::Image {
            time_ms: None,
            image: own,
            ..
        },
    ] = &*unplaced.found
    else {
        panic!("{:?}", unplaced.found);
    };
    assert_eq!((own.taken_raw.as_deref(), own.taken_ms), (raw, None));
    let bounded = case.search(&days(0, i64::MAX, &[Included::ImagesWithoutZone]));
    assert_eq!((bounded.undated, bounded.found.len()), (1, 0));

    // Os ficheiros pela data de modificação: a mesma fotografia é também um ficheiro, noutra data.
    let all = [Included::Records, Included::Images, Included::Files];
    let lines = case.lines(&days(TAKEN, TAKEN + 2 * DAY + 1, &all));
    let expected = ["FILE certa.jpg", "depois", &image("certa.jpg", TAKEN)];
    assert_eq!(lines, expected);
    // Com palavras, uma imagem encontra-se pelo nome.
    let lines = case.lines(&input("satelites", &[Included::Images]));
    assert_eq!(lines, [image("satélites.jpg", TAKEN - 1000)]);

    // Marca-se o ficheiro, e não o que se encontrou dele.
    let object = String::from(case.objects["certa.jpg"]);
    let mark = mark(&case.id, &object, true, "é esta");
    assert_eq!(case.app.code(mark), None);
    let marked = SearchInput {
        marked: true,
        ..input("", &all)
    };
    let lines = case.lines(&marked);
    assert_eq!(lines, ["FILE certa.jpg", &*image("certa.jpg", TAKEN)]);
}

/// SEARCH-002. O que tem texto e não se leu, e as imagens sem data que se leia, contam-se: um zero não diz que não há.
#[test]
fn what_the_search_cannot_open_is_counted() {
    let case = Case::new(&[
        ("a.json", DAY),
        ("b.xml", DAY),
        ("c.plist", DAY),
        ("d.db", DAY),
        ("e.gif", DAY),
        ("f.bmp", DAY),
        ("g.jpg", DAY),
        ("h.jpg", DAY),
        ("i.mp4", DAY),
        ("j", DAY),
    ]);
    let images = || {
        let one = |include| case.search(&input("", &[include])).files.unwrap();
        let found = one(Included::Images);
        let unplaced = one(Included::ImagesWithoutZone);
        assert_eq!(found.unidentified, unplaced.unidentified);
        assert_eq!(found.images_unsupported, unplaced.images_unsupported);
        found
    };
    // Sem se identificar nada, só se sabe que podem lá estar.
    assert_eq!((images().total, images().unidentified), (0, 10));
    // Sem palavras não se procura no texto, e não se diz nada.
    let files = case.search(&input("", &[Included::Files])).files.unwrap();
    assert_eq!((files.unidentified, files.documents), (0, None));

    case.identify(&[
        ("a.json", is("JSON")),
        ("b.xml", is("XML")),
        ("c.plist", is("PLIST")),
        ("d.db", is("SQLITE")),
        ("e.gif", is("GIF")),
        ("f.bmp", is("BMP")),
        ("i.mp4", is("MP4")),
        ("j", ("", "NOT_SEEN", "", None, "UNREADABLE")),
    ]);
    let found = images();
    let counted = (found.unidentified, found.unreadable);
    assert_eq!(counted, (0, 1));
    assert_eq!((found.images_unsupported, found.images_unread), (2, 2));
    case.photos(&[
        ("g.jpg", None, NOT_IMAGE, false),
        ("h.jpg", Some("2025:03:07 18:21:05"), "+02:00", false),
    ]);
    let found = images();
    assert_eq!((found.total, found.images_unsupported), (1, 3));

    let texts = case.search(&input("x", &[Included::Files])).files.unwrap();
    assert_eq!(texts.documents.unwrap().structured, 4);
    assert_eq!(texts.images_unsupported, 0);
}

/// Abrir um backup entre duas páginas muda a data dos ficheiros, e a ordem, com o mesmo total. A marca di-lo.
#[test]
fn what_changes_the_order_between_two_pages_changes_the_revision() {
    let name = |file: i64| format!("ab/ab{file:038x}");
    let mut files = vec![("Manifest.db", DAY), ("Manifest.plist", DAY)];
    files.extend((0..60).map(|file| -> (&'static str, i64) {
        (Box::leak(name(file).into_boxed_str()), 9 * DAY + file)
    }));
    let case = Case::new(&files);
    let page = |skip| {
        let page = case.search(&SearchInput {
            skip,
            ..input("", &[Included::Files])
        });
        let names: Vec<_> = page.found.iter().map(|view| case.line(view)).collect();
        (page.files.unwrap().total, names, page.revision.unwrap())
    };
    // Os do backup por abrir ainda não se podem identificar, e pode haver imagens entre eles.
    let images = || {
        let found = case.search(&input("", &[Included::Images]));
        found.files.unwrap().unidentified
    };
    assert_eq!(images(), 62);
    let (total, first, before) = page(0);
    assert_eq!((total, first.len()), (62, 50));
    let (_, rest, same) = page(50);
    assert_eq!(same, before);
    assert!(rest.iter().all(|one| !first.contains(one)));

    let mut block = Vec::new();
    let mut out = Encoder::new(|bytes: &[u8]| block.extend_from_slice(bytes));
    let mut columns = ["fileID", "domain", "relativePath"].iter().copied();
    out.table(Table {
        name: "Files",
        previous: false,
        columns: Some(&mut columns),
    });
    for file in 0..60 {
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(file),
            page: 1,
            offset: 0,
            truncated: false,
            version: None,
        };
        let text = |text: String| Cell::Text(text.into_bytes().into());
        let id = text(name(file).split_off(3));
        let cells = [id, text("Home".to_owned()), text(format!("{file}.txt"))];
        out.row(&meta, &mut cells.into_iter());
    }
    out.end(&Summary {
        rows: 60,
        ..Summary::default()
    });
    let command = analyse(&case.id, case.objects["Manifest.db"]);
    assert_eq!(case.app.code(command), None);
    let job_id = case.app.parsing();
    case.app.output(job_id, &block);
    let finished = ParseFinished {
        job_id,
        stop: None,
        backup: Some(OpenedBackup { keys: None }),
        copy: None,
    };
    case.app.event(PARSE_FINISHED, &finished);
    case.app.end(job_id);

    // O mesmo total, e ficheiros que já estavam na primeira página: outros não apareceriam em nenhuma.
    let (total, second, opened) = page(50);
    assert_eq!(total, 62);
    assert!(second.iter().any(|one| first.contains(one)));
    assert_ne!(opened, before);
    // Agora não têm data, e ficam de fora se se pedirem dias.
    let bounded = case.search(&SearchInput {
        from_ms: Some(0),
        until_ms: Some(i64::MAX),
        ..input("", &[Included::Files])
    });
    assert_eq!((bounded.undated, bounded.found.len()), (60, 2));
    // Sem ficheiros não há marca.
    assert_eq!(case.search(&input("", &[])).revision, None);
}

/// O resto do que muda a ordem: ler imagens, anular e repor; e ler documentos, se há palavras. Identificar não a muda.
#[test]
fn only_what_changes_the_order_changes_the_revision() {
    let case = Case::new(&[("a.jpg", DAY), ("b.txt", DAY)]);
    let with = |text| {
        case.search(&input(text, &[Included::Files]))
            .revision
            .unwrap()
    };
    let revision = || with("");
    let mut seen = vec![revision()];
    let changed = |seen: &mut Vec<String>| {
        let now = revision();
        assert!(!seen.contains(&now), "{now} {seen:?}");
        seen.push(now);
    };
    case.identify(&[("b.txt", is("TEXT"))]);
    assert_eq!(revision(), seen[0]);
    case.photos(&[("a.jpg", None, "", false)]);
    changed(&mut seen);
    let (read, words) = (revision(), with("abc"));
    case.read(|_, file| {
        let end = ended(file, ("TEXT", "READ", false, 3));
        vec![page(file, 1, "abc"), end]
    });
    assert_eq!(revision(), read);
    assert_ne!(with("abc"), words);
    assert_eq!(case.app.code(void(&case.id, &case.session, "engano")), None);
    changed(&mut seen);
    let restore = restore_import(&case.id, &case.session);
    assert_eq!(case.app.code(restore), None);
    assert_eq!(revision(), read);
}

/// Dois tipos podem ter o mesmo número e a mesma data: nenhum se perde nem se repete de uma página para a outra.
#[test]
fn pages_have_every_result_once_even_with_the_same_number_and_date() {
    const NAMES: [&str; 40] = [
        "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14",
        "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29",
        "30", "31", "32", "33", "34", "35", "36", "37", "38", "39",
    ];
    let case = Case::new(&NAMES.map(|name| (name, TAKEN)));
    let bodies: Vec<_> = (0..40).map(|body| format!("sms {body}")).collect();
    let rows = (1..).zip(&bodies);
    let rows: Vec<_> = rows
        .map(|(row, body)| (Origin::Live, Some(row), TAKEN, &**body))
        .collect();
    let command = analyse(&case.id, case.objects["00"]);
    assert_eq!(case.app.code(command), None);
    let job = case.app.parsing();
    case.app.output(job, &sms(&rows, true));
    case.app.finish(job, None);
    case.identify(&[]);
    let photo = |name| (name, Some("2025:03:07 18:21:05"), "+02:00", false);
    case.photos(&NAMES.map(photo));

    let include = [Included::Records, Included::Images, Included::Files];
    let mut all = Vec::new();
    for (skip, count) in [(0, 50), (50, 50), (100, 20), (120, 0)] {
        let page = case.lines(&SearchInput {
            skip,
            ..input("", &include)
        });
        assert_eq!(page.len(), count, "{skip} {page:?}");
        all.extend(page);
    }
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 120);
}

/// Quanto demora procurar no texto: `FORENSIGHT_DOCUMENTS` documentos (1000), de 26 KiB cada um. É uma medição.
#[test]
#[ignore = "mede"]
fn measure_many_documents() {
    const WORDS: [&str; 8] = [
        "entrega",
        "armazém",
        "não",
        "Matola",
        "dinheiro",
        "à",
        "transferência",
        "ficou",
    ];
    let count = std::env::var("FORENSIGHT_DOCUMENTS").map_or(1000, |many| many.parse().unwrap());
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let names: Vec<_> = (0..count)
        .map(|name| (leak(format!("doc{name:05}.txt")), DAY))
        .collect();
    let case = Case::new(&names);
    let formats: Vec<_> = names.iter().map(|(name, _)| (*name, is("TEXT"))).collect();
    case.identify(&formats);
    // Os leitores dão pedaços de 16 KiB.
    let piece = |from: usize, bytes: usize| {
        let mut text = String::new();
        let mut word = from;
        while text.len() < bytes {
            text.push_str(WORDS[(word % 8) ^ (word / 8 % 8)]);
            text.push(' ');
            word += 1;
        }
        leak(text)
    };
    let pieces = [(0, 16), (3, 10)].map(|(from, kib)| piece(from, kib << 10));
    case.read(|name, file| {
        let mut rows = pieces.map(|text| page(file, 1, text)).to_vec();
        if name.ends_with("0.txt") {
            rows.push(page(file, 2, "caleidoscópio"));
        }
        rows.push(ended(file, ("TEXT", "READ", false, 9)));
        rows
    });
    for indexed in [false, true] {
        if indexed {
            let started = std::time::Instant::now();
            let batches = case.app.index(&case.id, usize::MAX);
            println!("índice em {:?}, {batches} lotes", started.elapsed());
        }
        for (what, text, include) in [
            ("sem ficheiros", "caleidoscopio", Included::Records),
            ("palavra que não há", "inexistente", Included::Files),
            ("palavra de um em dez", "caleidoscopio", Included::Files),
            ("palavra comum", "armazem", Included::Files),
            ("só o nome", "doc00001", Included::Files),
            ("sem palavras", "", Included::Files),
        ] {
            let input = input(text, &[include]);
            let mut taken: Vec<_> = (0..5)
                .map(|_| {
                    let started = std::time::Instant::now();
                    let found = case.search_once(&input).files;
                    (started.elapsed(), found.map_or(0, |files| files.total))
                })
                .collect();
            taken.sort();
            println!(
                "{what}: {} em {:?}, a menor {:?}",
                taken[0].1, taken[2].0, taken[0].0
            );
        }
    }
}
