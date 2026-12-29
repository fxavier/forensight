//! O que é cada ficheiro, pelos bytes, com o broker e os workers verdadeiros (FILE-001 a FILE-004, BOOK-003 e HASH-001).

use app_services::{
    AddHashListInput, BookmarkFileInput, ExportKind, FileTotalsView, FilesInput, FilesView,
    ImportInput, Incomparable, JobStatus, JobView, StartProcessingInput, VoidImportInput,
};

use super::{
    backup::{Backup, PASSWORD},
    *,
};

/// Segmento de um objeto do cofre, com a sua marca, e o que está antes do primeiro.
const STORED: usize = 1024 * 1024 + 16;
const HEADER: usize = 40;

impl Lab {
    /// Importa a origem, sem limite de tempo: com milhares de ficheiros, uma máquina ocupada leva minutos.
    pub(super) fn import_many(&self) {
        self.start(&self.plan(&self.folder.join("origem"))).unwrap();
        while self.importing() {
            thread::sleep(Duration::from_millis(100));
        }
        self.enter("rui", &phrase("rui"));
    }

    fn identify(&self, session_id: &str) -> Result<(), CommandErrorCode> {
        self.run(Command::IdentifyFiles(ImportInput {
            case_id: self.case_id.clone(),
            session_id: session_id.to_owned(),
        }))
    }

    /// O que se sabe dos ficheiros da última importação.
    fn totals(&self) -> FileTotalsView {
        self.evidence().remove(0).files.unwrap()
    }

    /// Identifica os ficheiros da última importação, e espera que os lotes acabem.
    pub(super) fn identified(&self) -> FileTotalsView {
        let session_id = self.evidence().remove(0).session_id;
        let before = self.identifications().len();
        self.identify(&session_id).unwrap();
        self.settled("signature", before);
        self.totals()
    }

    /// Uma página do catálogo, com o que `change` pedir.
    fn catalogue(&self, change: impl FnOnce(&mut FilesInput)) -> FilesView {
        let mut input = FilesInput {
            case_id: self.case_id.clone(),
            ..FilesInput::default()
        };
        change(&mut input);
        match self.app.dispatch(Command::ListFiles(input)) {
            Ok(Reply::Files(view)) => view,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Entre dois lotes há um instante em que nada corre: só acabou se nada começa durante mais tempo.
    pub(super) fn settled(&self, parser: &str, before: usize) {
        let (mut quiet, mut last) = (0, Instant::now());
        let mut progress = (0, false);
        while quiet < 40 {
            // Esta espera se um lote estiver a começar, e então a seguir vê-se que ele corre.
            let now = (self.batches(parser).len(), self.importing());
            if now != progress {
                (progress, last) = (now, Instant::now());
            }
            quiet = if now.1 || now.0 == before {
                0
            } else {
                quiet + 1
            };
            assert!(last.elapsed() < Duration::from_secs(180), "timed out");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Os lotes, do último para o primeiro.
    pub(super) fn batches(&self, parser: &str) -> Vec<JobView> {
        let jobs = self.jobs().into_iter();
        jobs.filter(|job| job.parser == parser).collect()
    }

    fn identifications(&self) -> Vec<JobView> {
        self.batches("signature")
    }

    /// Formato, cifra, prova e estado de cada ficheiro de um lote, pela ordem por que o parser os recebeu.
    fn told(&self, job: &JobView) -> Vec<[String; 4]> {
        let rows = self.rows(job, Some(0), false).into_iter();
        let told = rows.enumerate().map(|(index, row)| {
            assert_eq!(row.values[0].text, (index + 1).to_string());
            [1, 2, 3, 5].map(|column| row.values[column].text.clone())
        });
        told.collect()
    }
}

fn categories(totals: &FileTotalsView) -> Vec<(&str, u64)> {
    let categories = totals.categories.iter();
    let mut found: Vec<_> = categories
        .map(|found| (&*found.category, found.count))
        .collect();
    found.sort_unstable();
    found
}

/// Estraga os segmentos `lost` de um objeto selado.
pub(super) fn damage(path: &Path, lost: std::ops::RangeInclusive<usize>) {
    let mut bytes = fs::read(path).unwrap();
    for index in lost {
        bytes[HEADER + index * STORED + 9] ^= 1;
    }
    replace(path, &bytes);
}

/// O cofre deixa os objetos só para leitura.
fn replace(path: &Path, bytes: &[u8]) {
    let _ = fs::remove_file(path);
    fs::write(path, bytes).unwrap();
}

/// Um ZIP sem compressão. De cada ficheiro, o nome, o conteúdo e se diz que está cifrado.
fn zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let (mut body, mut directory) = (Vec::new(), Vec::new());
    for (name, content, encrypted) in entries {
        let start = body.len() as u32;
        let size = (content.len() as u32).to_le_bytes();
        let shared = [
            &[20, 0, u8::from(*encrypted), 0, 0, 0, 0, 0, 0x21, 0x50][..],
            &[1, 2, 3, 4],
            &size,
            &size,
            &(name.len() as u16).to_le_bytes(),
            &[0, 0],
        ]
        .concat();
        body.extend([b"PK\x03\x04", &shared[..], name.as_bytes(), content].concat());
        let place = [&[0; 10][..], &start.to_le_bytes()].concat();
        directory.extend([b"PK\x01\x02\x14\0", &shared[..], &place, name.as_bytes()].concat());
    }
    let count = (entries.len() as u16).to_le_bytes();
    let end = [
        b"PK\x05\x06\0\0\0\0",
        &count[..],
        &count,
        &(directory.len() as u32).to_le_bytes(),
        &(body.len() as u32).to_le_bytes(),
        &[0, 0],
    ]
    .concat();
    [body, directory, end].concat()
}

/// Bytes sem forma nenhuma, sempre os mesmos.
fn noise(size: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let bytes = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    });
    bytes.take(size).collect()
}

/// FILE-001, FILE-002: conta o que os ficheiros são, e não o que se chamam. Os que o cofre não dá não
/// escondem os outros, e voltam a pedir-se.
#[test]
fn every_file_says_what_it_is_and_a_lost_one_hides_no_other() {
    let lab = Lab::new();
    let open = zip(&[("a.txt", b"texto", false)]);
    let sealed = zip(&[("a.txt", &noise(40), true)]);
    // Nome, conteúdo, e o que se espera: formato, cifra, prova e estado.
    let noise = noise(100_000);
    let files: [(&str, &[u8], [&str; 4]); 11] = [
        ("foto.jpg", images::JPEG, ["JPEG", "NOT_SEEN", "", "READ"]),
        // O WhatsApp faz disto.
        ("figura.jpg", images::WEBP, ["WEBP", "NOT_SEEN", "", "READ"]),
        ("semnome", images::JPEG, ["JPEG", "NOT_SEEN", "", "READ"]),
        ("vazio.txt", b"", ["EMPTY", "NOT_SEEN", "", "READ"]),
        ("nota.txt", MARK, ["TEXT", "NOT_SEEN", "", "READ"]),
        ("aberto.zip", &open, ["ZIP", "NOT_SEEN", "", "READ"]),
        (
            "cortado.zip",
            &open[..open.len() - 30],
            ["ZIP", "NOT_SEEN", "", "PARTIAL"],
        ),
        (
            "cifrado.zip",
            &sealed,
            ["ZIP", "ENCRYPTED", "ZIP_ENTRY", "READ"],
        ),
        ("acaso.bin", &noise, ["UNKNOWN", "POSSIBLE", "", "READ"]),
        (
            "mudada.jpg",
            images::JPEG,
            ["", "NOT_SEEN", "", "UNREADABLE"],
        ),
        (
            "falta.jpg",
            images::JPEG,
            ["", "NOT_SEEN", "", "UNREADABLE"],
        ),
    ];
    for (name, content, _) in files {
        lab.source(name, content);
    }
    lab.import_all();
    let lost = ["mudada.jpg", "falta.jpg"].map(|name| lab.object(&lab.sealed(name)));
    let whole = lost.each_ref().map(|path| fs::read(path).unwrap());
    damage(&lost[0], 0..=0);
    fs::remove_file(&lost[1]).unwrap();
    let before = lab.totals();
    assert_eq!((before.identified, before.pending), (0, 11));

    let totals = lab.identified();
    let jobs = lab.identifications();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!((jobs[0].status, jobs[0].files), (JobStatus::Completed, 11));
    let view = lab.job(&jobs[0].id);
    let codes: Vec<_> = view.warnings.iter().map(|warning| &*warning.code).collect();
    assert!(codes.iter().all(|code| *code == "FILE_UNREADABLE") && !codes.is_empty());
    // A ordem é a dos identificadores: cada linha é a do seu ficheiro.
    let mut expected: Vec<_> = files
        .iter()
        .map(|(name, _, told)| (lab.sealed(name), told.map(str::to_owned)))
        .collect();
    expected.sort_unstable();
    let expected: Vec<_> = expected.into_iter().map(|(_, told)| told).collect();
    assert_eq!(lab.told(&jobs[0]), expected);
    let found = [
        ("ARCHIVE", 3),
        ("EMPTY", 1),
        ("IMAGE", 3),
        ("TEXT", 1),
        ("UNKNOWN", 1),
    ];
    assert_eq!(categories(&totals), found);
    let counts = FileTotalsView {
        identified: 9,
        pending: 2,
        unreadable: 2,
        empty: 1,
        no_extension: 1,
        mismatched: 1,
        encrypted: 1,
        possible: 1,
        partial: 1,
        categories: totals.categories.clone(),
        ..FileTotalsView::default()
    };
    assert_eq!(totals, counts);

    // Enquanto o cofre não os der, pede-se outra vez e não muda nada.
    assert_eq!(lab.identified(), counts);
    let jobs = lab.identifications();
    assert_eq!((jobs.len(), jobs[0].files), (2, 2));
    for (path, bytes) in lost.iter().zip(&whole) {
        replace(path, bytes);
    }
    let totals = lab.identified();
    assert_eq!(
        (totals.identified, totals.pending, totals.unreadable),
        (11, 0, 0)
    );
    let jobs = lab.identifications();
    assert_eq!((jobs.len(), jobs[0].files), (3, 2));
    let session_id = lab.evidence().remove(0).session_id;
    let nothing = lab.identify(&session_id);
    assert_eq!(nothing, Err(CommandErrorCode::NothingToAnalyse));

    // Cada lote fica na custódia, com o princípio e o fim.
    let actions = lab.actions();
    let times = |name: &str| actions.iter().filter(|action| *action == name).count();
    assert_eq!(
        (times("ANALYSIS_STARTED"), times("ANALYSIS_COMPLETED")),
        (3, 3)
    );

    // Quem só consulta vê os totais, e não os pede.
    lab.enter("eva", &phrase("eva"));
    assert_eq!(lab.totals(), totals);
    let refused = lab.identify(&session_id);
    assert_eq!(refused, Err(CommandErrorCode::Forbidden));

    lab.enter("rui", &phrase("rui"));
    lab.run(Command::VoidImport(app_services::VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id: session_id.clone(),
        reason: "Engano".to_owned(),
    }))
    .unwrap();
    assert_eq!(lab.evidence()[0].files, None);
    let nothing = lab.identify(&session_id);
    assert_eq!(nothing, Err(CommandErrorCode::NothingToAnalyse));
}

/// O nome de cada ficheiro.
fn names(view: &FilesView) -> Vec<&str> {
    let paths = view.files.iter().map(|file| Path::new(&file.item.path));
    let mut names: Vec<_> = paths
        .map(|path| path.file_name().unwrap().to_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

/// FILE-003: as cópias de duas importações veem-se com a origem de cada uma, e saem com a importação que se anula. O mesmo
/// ficheiro noutro caso não aparece, nem diz que existe.
#[test]
fn copies_are_seen_with_their_origin_and_only_in_their_case() {
    let mut lab = Lab::new();
    lab.source("foto.jpg", images::JPEG);
    lab.source("igual.jpg", images::JPEG);
    lab.source("outra.jpg", images::WEBP);
    lab.import_all();
    lab.source("outra.jpg", b"mudou, com o mesmo nome");
    lab.import_all();
    let whole = lab.catalogue(|_| {});
    assert_eq!((whole.total, whole.unidentified), (6, 6));
    let [second, first] = [0, 1].map(|at| lab.evidence()[at].session_id.clone());
    let photo = lab.sealed("foto.jpg");
    let same = lab.catalogue(|input| input.copies_of = Some(photo.clone()));
    let mut origins: Vec<_> = same.files.iter().map(|file| &file.session_id).collect();
    origins.sort_unstable();
    let mut both = vec![&first, &first, &second, &second];
    both.sort_unstable();
    assert_eq!(origins, both);
    assert_eq!(
        names(&same),
        ["foto.jpg", "foto.jpg", "igual.jpg", "igual.jpg"]
    );
    assert!(
        same.files
            .iter()
            .all(|file| file.copies == 3 && file.incomparable.is_none())
    );
    assert_eq!(lab.catalogue(|input| input.copied = true).total, 4);

    lab.run(Command::VoidImport(VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id: second.clone(),
        reason: "Engano".to_owned(),
    }))
    .unwrap();
    let left = lab.catalogue(|input| input.copied = true);
    assert_eq!(names(&left), ["foto.jpg", "igual.jpg"]);
    assert!(
        left.files
            .iter()
            .all(|file| file.session_id == first && file.copies == 1)
    );
    assert_eq!(
        lab.catalogue(|input| input.session_id = Some(second)).total,
        0
    );

    let Reply::Users(users) = lab.app.dispatch(Command::ListUsers).unwrap() else {
        panic!("no users");
    };
    let eva = users.into_iter().find(|user| user.username == "eva");
    let create = Command::CreateCase(CreateCaseInput {
        reference: "Outro".to_owned(),
        title: "Outro".to_owned(),
        classification: "Interno".to_owned(),
        process_number: String::new(),
        second_member_id: eva.unwrap().id,
    });
    let Reply::CaseCreated(created) = lab.app.dispatch(create).unwrap() else {
        panic!("no case");
    };
    fs::remove_file(lab.folder.join("origem/igual.jpg")).unwrap();
    lab.case_id = created.id;
    lab.import_all();
    let other = lab.catalogue(|input| input.name = "FOTO".to_owned());
    assert_eq!(
        (names(&other), other.files[0].copies),
        (vec!["foto.jpg"], 0)
    );
    let foreign = lab.catalogue(|input| input.copies_of = Some(photo));
    assert_eq!(foreign.total, 0);
}

/// FILE-004: uma base com nome de fotografia abre-se como base, e uma fotografia sem extensão lê-se com as outras. O que já se
/// tinha analisado não muda.
#[test]
fn the_content_opens_what_the_name_hides() {
    let lab = Lab::new();
    let base = lab.folder.join("base.db");
    let db = rusqlite::Connection::open(&base).unwrap();
    db.execute_batch(
        "CREATE TABLE sms (_id INTEGER PRIMARY KEY, body TEXT); INSERT INTO sms VALUES (1, 'olá');",
    )
    .unwrap();
    drop(db);
    lab.source("foto.jpg", &fs::read(&base).unwrap());
    lab.source("semnome", images::JPEG);
    lab.source("outra.jpg", images::JPEG);
    lab.import_all();
    let analyse = |name: &str| {
        lab.run(Command::StartProcessing(StartProcessingInput {
            case_id: lab.case_id.clone(),
            object_id: lab.sealed(name),
            password: None,
            key_object_id: None,
        }))
    };
    let import = || lab.evidence().remove(0);
    assert_eq!(import().images, 2);
    // Antes de se identificar, decide o nome.
    analyse("foto.jpg").unwrap();
    lab.wait();
    let before = lab.jobs().remove(0);
    assert_eq!(before.parser, "exif");

    lab.identified();
    assert_eq!((import().images, import().unread_images), (2, 2));
    let read = lab.images_read();
    let mut seen: Vec<_> = lab
        .images(&read.job)
        .into_iter()
        .map(|image| image.path)
        .collect();
    seen.sort_unstable();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].ends_with("outra.jpg") && seen[1].ends_with("semnome"));
    assert!(read.images.unwrap().dated == 2);

    analyse("foto.jpg").unwrap();
    lab.wait();
    let job = lab.jobs().remove(0);
    assert_eq!((&*job.parser, job.status), ("sqlite", JobStatus::Completed));
    let rows = lab.rows(&job, Some(0), false);
    assert_eq!(rows[0].values[1].text, "olá");
    assert_eq!(lab.job(&before.id).job, before, "it did not change");

    // Quem só consulta vê o catálogo, e não analisa.
    lab.enter("eva", &phrase("eva"));
    let found = lab.catalogue(|input| input.category = Some("DATABASE".to_owned()));
    assert_eq!((names(&found), found.unidentified), (vec!["foto.jpg"], 0));
    assert_eq!(analyse("foto.jpg"), Err(CommandErrorCode::Forbidden));
    lab.enter("ana", &phrase("ana"));
    let input = FilesInput {
        case_id: lab.case_id.clone(),
        ..FilesInput::default()
    };
    let refused = lab.app.dispatch(Command::ListFiles(input)).unwrap_err();
    assert_eq!(refused.code, CommandErrorCode::Forbidden);
}

/// Num backup cifrado, dois ficheiros iguais ficam com bytes diferentes: diz-se que não se podem comparar.
#[test]
fn an_encrypted_backup_says_that_copies_cannot_be_found() {
    let lab = Lab::new();
    for (folder, encrypted) in [("aberto", false), ("cifrado", true)] {
        let mut backup = Backup::new(lab.folder.join("origem").join(folder), encrypted);
        backup.add("CameraRollDomain", "Media/IMG_1.JPG", 1, Some(images::JPEG));
        backup.add("CameraRollDomain", "Media/IMG_2.JPG", 1, Some(images::JPEG));
        backup.finish();
    }
    lab.import_all();
    let photos = || lab.catalogue(|input| input.name = "media img".to_owned());
    assert_eq!(photos().total, 0, "their names are not known yet");
    let whole = lab.catalogue(|_| {});
    let unopened = Some(Incomparable::UnopenedBackup);
    let waiting = whole
        .files
        .iter()
        .filter(|file| file.incomparable == unopened);
    let waiting = waiting.count() as u64;
    assert!(waiting >= 4);
    assert_eq!(whole.incomparable, None);
    let copied = || lab.catalogue(|input| input.copied = true);
    assert_eq!(copied().incomparable, Some(waiting));
    lab.opened("aberto", None);
    lab.opened("cifrado", Some(PASSWORD));
    let found = photos();
    let mut told: Vec<_> = found
        .files
        .iter()
        .map(|file| (file.copies, file.incomparable))
        .collect();
    told.sort_unstable_by_key(|(copies, _)| *copies);
    let encrypted = (0, Some(Incomparable::EncryptedBackup));
    assert_eq!(told, [encrypted, encrypted, (1, None), (1, None)]);
    // O filtro das cópias não os encontra, e diz quantos ficaram de fora: as duas fotos e a lista do backup.
    let photos = lab.catalogue(|input| {
        input.copied = true;
        input.name = "media img".to_owned();
    });
    assert_eq!((photos.total, photos.incomparable), (2, Some(3)));
}

/// A aplicação conhece todos os formatos e provas que o parser diz: uma palavra que não conhecesse deixava
/// o ficheiro por identificar, sem aviso.
#[test]
fn every_word_of_the_parser_is_known() {
    let lab = Lab::new();
    let samples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parsers/signature/tests/fixtures");
    for sample in files(&samples) {
        let name = sample.file_name().unwrap().to_str().unwrap();
        lab.source(name, &fs::read(&sample).unwrap());
    }
    lab.import_all();
    let totals = lab.identified();
    assert_eq!((totals.pending, totals.unreadable), (0, 0));
    let told = lab.told(&lab.identifications()[0]);
    for proof in [
        "SEVENZIP_FILE",
        "SEVENZIP_HEADERS",
        "PDF_TRAILER",
        "OFFICE_PACKAGE",
    ] {
        assert!(told.iter().any(|file| file[2] == proof), "{proof}");
    }
}

/// De um ficheiro grande só se lê o princípio e o fim: com o meio todo estragado, nada muda.
#[test]
fn only_the_ends_of_a_large_file_are_read() {
    let lab = Lab::new();
    let middle = noise(6 << 20);
    let video = [b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom", &middle[..]].concat();
    lab.source("video.mp4", &video);
    // O primeiro ficheiro não está cifrado; o que está só se vê no fim.
    let archive = zip(&[("a.bin", &middle, false), ("b.txt", &noise(40), true)]);
    lab.source("grande.zip", &archive);
    lab.import_all();
    for name in ["video.mp4", "grande.zip"] {
        damage(&lab.object(&lab.sealed(name)), 1..=4);
    }
    let totals = lab.identified();
    assert_eq!(categories(&totals), [("ARCHIVE", 1), ("VIDEO", 1)]);
    assert_eq!((totals.encrypted, totals.pending), (1, 0));
    let told = lab.told(&lab.identifications()[0]);
    let archive = ["ZIP", "ENCRYPTED", "ZIP_ENTRY", "READ"].map(str::to_owned);
    assert!(told.contains(&archive), "{told:?}");
}

/// Um pedido segue lote a lote até ao fim, sem ninguém pedir mais nada.
#[test]
fn batches_follow_each_other_until_nothing_is_left() {
    // Um lote tem no máximo 5 000.
    const FILES: usize = 5_010;
    let lab = Lab::new();
    for number in 0..FILES {
        lab.source(
            &format!("{number}.txt"),
            format!("nota {number}").as_bytes(),
        );
    }
    lab.import_many();
    let totals = lab.identified();
    assert_eq!((totals.identified, totals.pending), (FILES as u64, 0));
    assert_eq!(categories(&totals), [("TEXT", FILES as u64)]);
    let jobs = lab.identifications();
    let sizes: Vec<_> = jobs.iter().map(|job| (job.files, job.status)).collect();
    let expected = [(10, JobStatus::Completed), (5_000, JobStatus::Completed)];
    assert_eq!(sizes, expected);
}

/// Cancelar pára tudo, e o que já se leu fica: não se lê outra vez.
#[test]
fn cancelling_an_identification_keeps_what_was_read() {
    const FILES: u32 = 1_500;
    let lab = Lab::new();
    // Demora a ler, e por isso há tempo de parar a meio.
    let slow = [&b"["[..], &b"-1.5e-3,".repeat(40_000), b"1]"].concat();
    for number in 0..FILES {
        lab.source(&format!("{number}.json"), &slow);
    }
    lab.import_many();
    let session_id = lab.evidence().remove(0).session_id;
    lab.identify(&session_id).unwrap();
    let percent = || match lab.app.dispatch(Command::GetAppStatus) {
        Ok(Reply::AppStatus(status)) => status.activity.map_or(0, |activity| activity.percent),
        other => panic!("unexpected {other:?}"),
    };
    // O parser entrega de uma vez o que já disse de umas centenas.
    wait_until("a part of the files", || percent() >= 65);
    lab.run(Command::CancelJob(lab.input())).unwrap();
    lab.settled("signature", 0);
    let jobs = lab.identifications();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].status, JobStatus::Incomplete);
    assert_eq!(jobs[0].stop_reason.as_deref(), Some("CANCELLED"));
    assert!(lab.actions().contains(&"ANALYSIS_INCOMPLETE".to_owned()));
    let kept = lab.totals();
    assert!(kept.identified > 0 && kept.pending > 0, "{kept:?}");
    assert_eq!(kept.identified + kept.pending, u64::from(FILES));

    let totals = lab.identified();
    assert_eq!((totals.identified, totals.pending), (FILES.into(), 0));
    let asked = lab.identifications()[0].files;
    assert_eq!(u64::from(asked), kept.pending);
}

/// Um ficheiro de um backup cifrado nunca se diz cifrado por o backup o estar: antes de o abrir não se
/// pede, e depois lê-se decifrado, até ao seu fim verdadeiro.
#[test]
fn the_files_of_an_encrypted_backup_are_read_after_opening_it() {
    let lab = Lab::new();
    let folder = lab.folder.join("origem").join("cifrado");
    let mut backup = Backup::new(folder.clone(), true);
    // O diretório do ZIP está no fim, no terceiro segmento.
    let archive = zip(&[
        ("a.bin", &noise(2_500_000), false),
        ("b.txt", &noise(40), true),
    ]);
    let exact = zip(&[("a.txt", b"x", false)]);
    let files: [(&str, &[u8]); 8] = [
        ("Media/DCIM/a.JPG", images::JPEG),
        ("Media/DCIM/b.jpg", images::WEBP),
        ("Documents/grande.zip", &archive),
        ("Documents/pequeno.zip", &exact),
        ("Documents/vazio.txt", b""),
        ("Documents/mudada.jpg", images::JPEG),
        ("Documents/curta.jpg", images::JPEG),
        ("Documents/sobra.txt", b""),
    ];
    let mut names = Vec::new();
    for (name, content) in files {
        names.push(backup.add("CameraRollDomain", name, 1, Some(content)));
    }
    backup.finish();
    // Cortado a menos de um bloco, e um vazio com bytes a mais: não têm nada para decifrar, e não estão vazios.
    let on_disk = |name: &str| folder.join(&name[..2]).join(name);
    fs::write(on_disk(&names[6]), b"curto").unwrap();
    let longer = [&fs::read(on_disk(&names[7])).unwrap()[..], b"mais"].concat();
    assert_eq!(longer.len(), 20);
    fs::write(on_disk(&names[7]), longer).unwrap();
    // Está na pasta, e não na lista: não há chave para ele.
    let stray = "ab".repeat(20);
    fs::create_dir_all(folder.join("ab")).unwrap();
    fs::write(folder.join("ab").join(&stray), noise(5_000)).unwrap();
    lab.import_all();
    damage(&lab.object(&lab.sealed(&names[5])), 0..=0);

    // Só o `Manifest.plist` se pode ler. Os outros, e o `Manifest.db`, contam-se à parte.
    let closed = lab.totals();
    assert_eq!(
        (closed.pending, closed.not_opened, closed.no_key),
        (1, 10, 0)
    );
    let closed = lab.identified();
    assert_eq!((closed.identified, closed.pending), (1, 0));
    assert_eq!(categories(&closed), [("DATABASE", 1)]);
    assert_eq!((closed.not_opened, closed.possible), (10, 0));
    let session_id = lab.evidence().remove(0).session_id;
    let nothing = lab.identify(&session_id);
    assert_eq!(nothing, Err(CommandErrorCode::NothingToAnalyse));

    lab.opened("cifrado", Some(PASSWORD));
    let opened = lab.totals();
    assert_eq!(
        (opened.pending, opened.not_opened, opened.no_key),
        (8, 0, 2)
    );
    let totals = lab.identified();
    assert_eq!(
        (totals.identified, totals.pending, totals.unreadable),
        (6, 3, 3)
    );
    let found = [("ARCHIVE", 2), ("DATABASE", 1), ("EMPTY", 1), ("IMAGE", 2)];
    assert_eq!(categories(&totals), found);
    assert_eq!((totals.encrypted, totals.possible), (1, 0));
    assert_eq!((totals.mismatched, totals.partial), (1, 0));
    assert_eq!(totals.no_key, 2);

    // Primeiro as que o conteúdo diz que são imagens; depois, noutro trabalho, as que só o nome diz.
    assert_eq!(lab.images_read().job.images, 2);
    assert_eq!(lab.evidence()[0].unread_images, 2);
    // A cortada é uma que não se percebe, e não se volta a pedir. Só a alterada volta.
    assert_eq!(lab.images_read().job.images, 2);
    assert_eq!(lab.evidence()[0].unread_images, 1);
}

/// Identificar a resposta de um telefone não é lê-la: as mensagens continuam por analisar.
#[test]
fn the_answers_of_a_phone_are_still_analysed_after_being_identified() {
    let lab = Lab::new();
    lab.plug();
    lab.select_device().unwrap();
    // A `eva` extrai, e não pode analisar: nada começa sozinho.
    let done = lab.extract(&lab.plan_device(&protocol::DeviceArea::ALL));
    lab.enter("rui", &phrase("rui"));
    let totals = lab.identified();
    assert_eq!(totals.identified, u64::from(done.acquired));
    assert_eq!(totals.pending, 0);
    let answers = lab.evidence().remove(0).answers;
    assert_eq!(answers.len(), 3);
    lab.run(Command::AnalyseAnswers(lab.input())).unwrap();
    let read = || {
        let jobs = lab.jobs().into_iter();
        let read = jobs.filter(|job| job.parser == "content" && job.status == JobStatus::Completed);
        read.count()
    };
    wait_until("the answers", || read() == 3);
    let nothing = lab.run(Command::AnalyseAnswers(lab.input()));
    assert_eq!(nothing, Err(CommandErrorCode::NothingToAnalyse));

    // E ao contrário: uma já analisada identifica-se à mesma.
    lab.enter("eva", &phrase("eva"));
    lab.extract(&lab.plan_device(&protocol::DeviceArea::ALL));
    lab.enter("rui", &phrase("rui"));
    let sms = lab.evidence().remove(0).items.into_iter();
    let mut sms = sms.filter(|item| item.path == "content://sms");
    lab.run(Command::StartProcessing(StartProcessingInput {
        case_id: lab.case_id.clone(),
        object_id: sms.next().unwrap().evidence.unwrap().object_id,
        password: None,
        key_object_id: None,
    }))
    .unwrap();
    lab.wait();
    assert_eq!(lab.identified().pending, 0);
}

/// O maior tamanho que cada processo do broker teve em memória, visto de fora de 50 em 50 ms.
#[cfg(unix)]
pub(super) struct Watch {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: thread::JoinHandle<(u64, u64)>,
}

#[cfg(unix)]
impl Watch {
    pub(super) fn start(broker: u32) -> Self {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let (mut own, mut worker) = (0, 0);
            while !stopped.load(Ordering::Relaxed) {
                let mut list = std::process::Command::new("ps");
                let list = list.args(["-axo", "pid=,ppid=,rss="]).output().unwrap();
                for line in String::from_utf8_lossy(&list.stdout).lines() {
                    let mut numbers = line.split_whitespace().map(|it| it.parse().unwrap_or(0));
                    let mut next = || numbers.next().unwrap_or(0_u64);
                    let (pid, parent, size) = (next(), next(), next());
                    if pid == u64::from(broker) {
                        own = own.max(size);
                    } else if parent == u64::from(broker) {
                        worker = worker.max(size);
                    }
                }
                thread::sleep(Duration::from_millis(50));
            }
            (own, worker)
        });
        Self { stop, thread }
    }

    /// Em MiB, o broker e o maior dos workers.
    pub(super) fn end(self) -> (u64, u64) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let (own, worker) = self.thread.join().unwrap();
        (own >> 10, worker >> 10)
    }
}

/// Medição, e não verificação: `FORENSIGHT_LARGE_FILE` é uma pasta com milhares de ficheiros.
#[cfg(unix)]
#[test]
#[ignore = "precisa de uma pasta grande e demora"]
fn measure_many_files() {
    const SEGMENT: u64 = 1024 * 1024;
    let lab = Lab::new();
    let path = PathBuf::from(std::env::var_os("FORENSIGHT_LARGE_FILE").unwrap());
    let sizes = files(&path).into_iter();
    let sizes: Vec<_> = sizes
        .map(|file| fs::metadata(file).unwrap().len())
        .collect();
    println!(
        "{} ficheiros, {} MiB, {} com mais de 1 MiB",
        sizes.len(),
        sizes.iter().sum::<u64>() >> 20,
        sizes.iter().filter(|size| **size > SEGMENT).count()
    );
    // Abrir um objeto confirma o seu último segmento, e a seguir lê-se o primeiro. Quem precisa do fim volta a
    // ler o último.
    let last = |size: u64| size - size.saturating_sub(1) / SEGMENT * SEGMENT;
    let least: u64 = sizes
        .iter()
        .map(|size| last(*size) + size.min(&SEGMENT))
        .sum();
    let ends: u64 = sizes
        .iter()
        .filter(|size| **size > SEGMENT)
        .map(|size| last(*size))
        .sum();
    println!(
        "do cofre leem-se pelo menos {} MiB, e {} se todos precisassem do fim",
        least >> 20,
        (least + ends) >> 20
    );
    let started = Instant::now();
    lab.start(&lab.plan(&path)).unwrap();
    while lab.importing() {
        thread::sleep(Duration::from_secs(1));
    }
    println!("importados em {:?}", started.elapsed());
    lab.enter("rui", &phrase("rui"));
    let database = || {
        let folder = fs::read_dir(lab.case_folder()).unwrap().flatten();
        let own = folder.filter(|file| file.file_name().to_string_lossy().starts_with("case.db"));
        own.map(|file| file.metadata().unwrap().len()).sum::<u64>()
    };
    let before = database();
    let session_id = lab.evidence().remove(0).session_id;
    let watch = Watch::start(lab.app.broker().pid().unwrap());
    let started = Instant::now();
    lab.identify(&session_id).unwrap();
    println!("começou em {:?}", started.elapsed());
    // Conta-se o que falta: entre dois lotes há um instante em que nada corre.
    let (mut left, mut moved) = (u64::MAX, Instant::now());
    let totals = loop {
        let asked = Instant::now();
        let totals = lab.totals();
        if totals.pending != left {
            (left, moved) = (totals.pending, Instant::now());
            println!(
                "{:?}: {left} por identificar, dito em {:?}",
                started.elapsed(),
                asked.elapsed()
            );
        }
        // Os que o cofre não dá ficam sempre por identificar.
        if left == totals.unreadable && !lab.importing() {
            break totals;
        }
        assert!(moved.elapsed() < Duration::from_secs(1800), "{totals:?}");
        thread::sleep(Duration::from_millis(500));
    };
    let took = started.elapsed();
    let (broker, worker) = watch.end();
    println!("identificados em {took:?}: {totals:?}");
    println!("memória: broker {broker} MiB, worker {worker} MiB");
    println!("case.db: de {} para {} KiB", before >> 10, database() >> 10);
    for _ in 0..3 {
        let started = Instant::now();
        let jobs = lab.jobs().len();
        let listed = started.elapsed();
        lab.evidence();
        println!(
            "list_jobs, {jobs} trabalhos, em {listed:?}; list_evidence em {:?}",
            started.elapsed() - listed
        );
    }
}

/// BOOK-003: do ecrã ao `forensight-verify`, com os processos verdadeiros. O que se diz de cada ficheiro vem dos bytes.
#[test]
fn a_marked_file_goes_all_the_way_to_the_verifier() {
    let lab = Lab::new();
    lab.source("nota.txt", images::JPEG);
    lab.source("conta.zip", &zip(&[("a.txt", b"segredo dentro", true)]));
    lab.import_all();
    lab.identified();
    let chosen = lab.evidence()[0].session_id.clone();
    let mark = |object_id: String, note: &str| {
        let input = BookmarkFileInput {
            case_id: lab.case_id.clone(),
            object_id,
            marked: true,
            note: note.to_owned(),
        };
        match lab.app.dispatch(Command::BookmarkFile(input)) {
            Ok(Reply::Bookmark(Some(_))) => {}
            other => panic!("unexpected {other:?}"),
        }
    };
    let photo = lab.sealed("nota.txt");
    mark(photo.clone(), "a casa da praia");
    mark(lab.sealed("conta.zip"), "");
    // Outra importação, com um ficheiro por identificar.
    for name in ["nota.txt", "conta.zip"] {
        fs::remove_file(lab.folder.join("origem").join(name)).unwrap();
    }
    lab.source("fora.jpg", b"de fora");
    lab.import_all();
    let outside = lab.sealed("fora.jpg");
    mark(outside.clone(), "nota de fora");

    let export = |sessions: Vec<String>| {
        let input = PreviewExportInput {
            case_id: lab.case_id.clone(),
            kind: ExportKind::Report,
            session_ids: sessions.clone(),
        };
        let Ok(Reply::ExportPreview(seen)) = lab.app.dispatch(Command::PreviewExport(input)) else {
            panic!("no preview");
        };
        let input = ExportPackageInput {
            case_id: lab.case_id.clone(),
            kind: ExportKind::Report,
            session_ids: sessions,
            custody_seq: seen.custody_seq,
            marks: seen.marks,
            clear: false,
        };
        let command = Command::ExportPackage(input, lab.folder.clone());
        match lab.app.dispatch(command) {
            Ok(Reply::Exported(done)) => (seen, lab.folder.join(done.file)),
            other => panic!("unexpected {other:?}"),
        }
    };
    let (seen, path) = export(vec![chosen]);
    assert_eq!(
        (seen.included[0].marked_files, seen.included[0].marked),
        (2, 0)
    );
    let text = fs::read_to_string(path).unwrap();
    for hidden in ["fora.jpg", "nota de fora", &*outside, &*sha256(b"de fora")] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let files = report["markedFiles"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let of = |name: &str| {
        let mut files = files.iter();
        let own = |one: &&serde_json::Value| one["path"].as_str().unwrap().ends_with(name);
        files.find(own).unwrap()
    };
    let said = |one: &serde_json::Value| {
        [
            "identification",
            "format",
            "nameMatch",
            "encryption",
            "proof",
        ]
        .map(|name| one[name].clone())
    };
    let none = serde_json::Value::Null;
    let one = of("nota.txt");
    assert_eq!(
        said(one),
        [
            "READ".into(),
            "JPEG".into(),
            "MISMATCH".into(),
            "NOT_SEEN".into(),
            none
        ]
    );
    assert_eq!(one["sha256"], sha256(images::JPEG));
    assert_eq!(one["sizeBytes"], images::JPEG.len());
    assert_eq!(one["objectId"], photo);
    assert_eq!(one["mark"]["note"], "a casa da praia");
    let archive = ["READ", "ZIP", "MATCH", "ENCRYPTED", "ZIP_ENTRY"].map(serde_json::Value::from);
    assert_eq!(said(of("conta.zip")), archive);

    // O pacote leva o mesmo relatório, com tudo, e o verificador aceita-o.
    let (_, path) = lab.export(true);
    lab.wait();
    let extracted = lab.folder.join("extraido");
    fs::create_dir(&extracted).unwrap();
    let options = forensight_verify::Options {
        code: None,
        checkpoint: None,
        extract_to: Some(&extracted),
    };
    forensight_verify::verify(&*fs::read(&path).unwrap(), &options).unwrap();
    let text = fs::read_to_string(extracted.join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["reportVersion"], "1.3");
    let files = report["markedFiles"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[2]["format"], serde_json::Value::Null);
    assert_eq!(files[2]["identification"], "PENDING");
}

/// HASH-001: os ficheiros que estão na lista são a interseção, feita aqui à parte; os de um backup cifrado de iPhone
/// diz-se que não se podem comparar; e o que se disse chega ao relatório, que o verificador aceita.
#[test]
fn a_hash_list_finds_the_intersection_and_says_what_it_cannot_compare() {
    let lab = Lab::new();
    for (folder, encrypted) in [("aberto", false), ("cifrado", true)] {
        let mut backup = Backup::new(lab.folder.join("origem").join(folder), encrypted);
        backup.add("CameraRollDomain", "Media/IMG_1.JPG", 1, Some(images::JPEG));
        backup.finish();
    }
    for number in 0..40 {
        // Há iguais: o número repete-se de dez em dez.
        lab.source(
            &format!("{number}.txt"),
            format!("nota {}", number % 10).as_bytes(),
        );
    }
    lab.import_all();
    lab.opened("aberto", None);
    lab.opened("cifrado", Some(PASSWORD));

    // Alguns dos que lá estão, a fotografia que está nos dois backups, e outros que não estão em lado nenhum.
    let mut list: Vec<String> = (3..30)
        .map(|number| sha256(format!("nota {number}").as_bytes()))
        .collect();
    list.push(sha256(images::JPEG));
    let path = lab.folder.join("lista.txt");
    fs::write(
        &path,
        format!("# lista\r\n{}\r\n", list.join("\r\n").to_uppercase()),
    )
    .unwrap();
    let input = |name: &str| AddHashListInput {
        case_id: lab.case_id.clone(),
        name: name.to_owned(),
        version: String::new(),
        origin: "Laboratório".to_owned(),
    };
    let added = lab
        .app
        .dispatch(Command::AddHashList(input("Casos antigos"), path.clone()));
    let Ok(Reply::HashList(added)) = added else {
        panic!("unexpected {added:?}");
    };
    assert_eq!((added.hashes, added.repeated, added.invalid), (28, 0, 1));
    assert_eq!(added.sha256, sha256(&fs::read(&path).unwrap()));

    let whole = lab.catalogue(|input| input.limit = 1_000);
    let entries =
        |view: &FilesView| -> Vec<i64> { view.files.iter().map(|file| file.entry).collect() };
    let expected: Vec<_> = whole
        .files
        .iter()
        .filter(|file| {
            let hash = file.item.evidence.as_ref().unwrap().sha256.as_ref();
            list.contains(hash.unwrap())
        })
        .map(|file| file.entry)
        .collect();
    // Sete notas, quatro vezes cada uma, e a fotografia do backup que não está cifrado.
    assert_eq!(expected.len(), 7 * 4 + 1);
    let found = lab.catalogue(|input| {
        input.hash_lists = Some(vec![added.id.clone()]);
        input.limit = 1_000;
    });
    assert_eq!(entries(&found), expected);
    // A fotografia e a lista do backup cifrado.
    assert_eq!(found.incomparable, Some(2));
    for file in &whole.files {
        let own = file.hash_lists.iter().any(|list| list.id == added.id);
        assert_eq!(own, expected.contains(&file.entry), "{file:?}");
    }

    let photos = lab.catalogue(|input| input.name = "media img".to_owned());
    for file in &photos.files {
        let evidence = file.item.evidence.as_ref().unwrap();
        let input = BookmarkFileInput {
            case_id: lab.case_id.clone(),
            object_id: evidence.object_id.clone(),
            marked: true,
            note: String::new(),
        };
        lab.app.dispatch(Command::BookmarkFile(input)).unwrap();
    }
    let (_, path) = lab.export(true);
    lab.wait();
    let extracted = lab.folder.join("extraido");
    fs::create_dir(&extracted).unwrap();
    let options = forensight_verify::Options {
        code: None,
        checkpoint: None,
        extract_to: Some(&extracted),
    };
    forensight_verify::verify(&*fs::read(&path).unwrap(), &options).unwrap();
    let text = fs::read_to_string(extracted.join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["hashLists"][0]["name"], "Casos antigos");
    let mut said: Vec<_> = report["markedFiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["hashComparison"].to_string())
        .collect();
    said.sort_unstable();
    let open = format!("{{\"incomparable\":null,\"lists\":[\"{}\"]}}", added.id);
    let encrypted = "{\"incomparable\":\"ENCRYPTED_BACKUP\",\"lists\":[]}";
    assert_eq!(said, [encrypted, &*open]);
}
