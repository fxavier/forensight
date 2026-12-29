//! Data, local e câmara das imagens, e ficheiros de texto, com o broker e os workers verdadeiros
//! (IMG-001, TXT-001).

use app_services::{
    ImageCountsView, ImageView, ImagesInput, JobStatus, JobView, MediaInput, ParsedView,
    PreviewView, ReadImagesInput, StartProcessingInput, VoidImportInput,
};

use super::*;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../../../../parsers/exif/tests/fixtures/", $name))
    };
}

pub(super) const JPEG: &[u8] = fixture!("photo.jpg");
pub(super) const WEBP: &[u8] = fixture!("photo.webp");
pub(super) const HEIC: &[u8] = fixture!("photo.heic");

impl Lab {
    fn read_images(&self, session_id: &str) -> Result<(), CommandErrorCode> {
        self.run(Command::ReadImages(ReadImagesInput {
            case_id: self.case_id.clone(),
            session_id: session_id.to_owned(),
        }))
    }

    /// Lê as imagens da última importação, e espera.
    pub(super) fn images_read(&self) -> ParsedView {
        let session_id = self.evidence().remove(0).session_id;
        self.read_images(&session_id).unwrap();
        self.wait();
        self.job(&self.jobs().remove(0).id)
    }

    pub(super) fn images(&self, job: &JobView) -> Vec<ImageView> {
        let mut all: Vec<ImageView> = Vec::new();
        loop {
            let input = ImagesInput {
                case_id: self.case_id.clone(),
                job_id: job.id.clone(),
                skip: u32::try_from(all.len()).unwrap(),
            };
            match self.app.dispatch(Command::ListImages(input)) {
                Ok(Reply::Images(page)) if page.is_empty() => return all,
                Ok(Reply::Images(page)) => all.extend(page),
                other => panic!("unexpected {other:?}"),
            }
        }
    }
}

impl Lab {
    pub(super) fn preview(&self, object_id: String) -> Result<PreviewView, CommandErrorCode> {
        let input = MediaInput {
            case_id: self.case_id.clone(),
            object_id,
        };
        match self.app.dispatch(Command::PreviewMedia(input)) {
            Ok(Reply::Preview(view)) => Ok(view),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }
}

impl Lab {
    pub(super) fn media(&self, object_id: &str) -> MediaInput {
        MediaInput {
            case_id: self.case_id.clone(),
            object_id: object_id.to_owned(),
        }
    }

    fn open_media(&self, object_id: &str) -> (Option<String>, Option<String>) {
        match self
            .app
            .dispatch(Command::OpenMedia(self.media(object_id)))
            .unwrap()
        {
            Reply::OpenedMedia(opened) => (opened.format, opened.failure),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// O ficheiro todo, como quem o toca o vai buscar.
    pub(super) fn played(&self, object_id: &str) -> Result<Vec<u8>, CommandErrorCode> {
        let mut content = Vec::new();
        loop {
            let read = Command::ReadMedia(self.media(object_id), content.len() as u64);
            match self.app.dispatch(read) {
                Ok(Reply::MediaPart(part)) if part.bytes.is_empty() => {
                    assert_eq!(part.size, content.len() as u64);
                    return Ok(content);
                }
                Ok(Reply::MediaPart(part)) => content.extend(part.bytes),
                Ok(other) => panic!("unexpected {other:?}"),
                Err(error) => return Err(error.code),
            }
        }
    }
}

/// VIEW-002: a janela recebe um vídeo tal como foi selado, aos pedaços, enquanto a sessão e a importação valem.
#[test]
fn a_video_is_read_in_parts_while_the_session_lasts() {
    let lab = Lab::new();
    let video: Vec<u8> = b"\0\0\0\x18ftypmp42\0\0\0\0"
        .iter()
        .copied()
        .chain((0..2_500_000_u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8))
        .collect();
    lab.source("video.mp4", &video);
    lab.source("mudado.mp4", &video);
    lab.source("falso.mp4", b"<html><script>x()</script>");
    lab.source("vazio.mp4", b"");
    lab.import_all();
    let id = lab.sealed("video.mp4");
    alter(&lab.object(&lab.sealed("mudado.mp4")));
    let before = (files_with_hash(&lab), lab.custody().total);
    assert_eq!(lab.open_media(&id), (Some("mp4".to_owned()), None));
    assert!(lab.played(&id).unwrap() == video);
    for name in ["falso.mp4", "vazio.mp4"] {
        let unknown = (None, Some("UNKNOWN_FORMAT".to_owned()));
        assert_eq!(lab.open_media(&lab.sealed(name)), unknown, "{name}");
    }
    // O meio foi alterado: o princípio ainda se lê, mas o ficheiro não se toca até ao fim.
    let altered = lab.played(&lab.sealed("mudado.mp4"));
    assert_eq!(altered, Err(CommandErrorCode::NothingToAnalyse));
    assert_eq!((files_with_hash(&lab), lab.custody().total), before);

    // Quem não é do caso, com a sessão bloqueada, ou com a importação anulada: nada.
    lab.enter("ana", &phrase("ana"));
    assert_eq!(lab.played(&id), Err(CommandErrorCode::Forbidden));
    lab.enter("rui", &phrase("rui"));
    let session_id = lab.evidence().remove(0).session_id;
    lab.run(Command::Lock).unwrap();
    assert_eq!(lab.played(&id), Err(CommandErrorCode::SessionLocked));
    lab.enter("rui", &phrase("rui"));
    lab.run(Command::VoidImport(VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id,
        reason: "Engano".to_owned(),
    }))
    .unwrap();
    assert_eq!(lab.played(&id), Err(CommandErrorCode::NothingToAnalyse));
}

/// Muda um byte no meio de um objeto selado.
pub(super) fn alter(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    #[expect(clippy::permissions_set_readonly_false, reason = "a test file")]
    {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

/// IMG-001: todas as imagens de uma importação de uma vez, e uma estragada não esconde as outras.
#[test]
fn the_images_of_an_import_say_when_where_and_with_what() {
    let lab = Lab::new();
    let photos: [(&str, &[u8]); 5] = [
        ("foto.JPG", fixture!("photo.jpg")),
        ("foto.heic", fixture!("photo.heic")),
        ("foto.png", fixture!("photo.png")),
        ("foto.webp", fixture!("photo.webp")),
        ("foto.tif", fixture!("photo.tif")),
    ];
    for (name, content) in photos {
        lab.source(name, content);
    }
    lab.source("IMG-20250307-WA0001.jpg", fixture!("plain.jpg"));
    lab.source("mudada.jpg", fixture!("photo.jpg"));
    lab.source("cortada.jpg", &fixture!("photo.jpg")[..100]);
    lab.source("falsa.jpg", MARK);
    // Não tem nome de imagem.
    lab.source("nota.txt", MARK);
    lab.import_all();
    alter(&lab.object(&lab.sealed("mudada.jpg")));
    assert_eq!(lab.evidence()[0].unread_images, 9);

    let view = lab.images_read();
    assert_eq!(
        (view.job.status, view.job.images),
        (JobStatus::Completed, 9)
    );
    // A ordem é a das imagens, que é a dos identificadores.
    let mut codes: Vec<_> = view.warnings.iter().map(|warning| &*warning.code).collect();
    codes.sort_unstable();
    assert_eq!(codes, ["IMAGE_BROKEN", "IMAGE_UNKNOWN", "IMAGE_UNREADABLE"]);
    assert!(view.job.gaps);
    let counts = ImageCountsView {
        total: 9,
        dated: 5,
        placed: 5,
        with_camera: 5,
        bare: 1,
        damaged: 3,
    };
    assert_eq!(view.images, Some(counts));

    let images = lab.images(&view.job);
    assert_eq!(images.len(), 9);
    let named = |name: &str| {
        let mut found = images.iter();
        found
            .find(|image| Path::new(&image.path).ends_with(name))
            .unwrap()
    };
    for (name, _) in photos {
        let image = named(name);
        assert_eq!(image.object_id, lab.sealed(name));
        assert_eq!(image.state, "READ");
        assert_eq!(image.taken_raw.as_deref(), Some("2025:03:07 18:21:05"));
        assert_eq!(image.taken_kind.as_deref(), Some("ORIGINAL"));
        assert_eq!(image.taken_offset.as_deref(), Some("+02:00"));
        // 2025-03-07T16:21:05Z.
        assert_eq!(image.taken_ms, Some(1_741_364_465_000));
        let place = image.place.as_ref().unwrap();
        let latitude: f64 = place.latitude.parse().unwrap();
        assert!((latitude + 25.970_094).abs() < 1e-5, "{name} {latitude}");
        assert!(place.longitude.starts_with("32."), "{name} {place:?}");
        assert_eq!(image.make.as_deref(), Some("samsung"));
        assert_eq!(image.model.as_deref(), Some("SM-A155F"));
        // O número é o das tabelas, onde estão todos os campos.
        let table = view
            .tables
            .iter()
            .find(|table| table.name.as_deref() == Some("exif"));
        let rows = lab.rows(&view.job, table.unwrap().position, false);
        let number = image.number.to_string();
        let own = rows.iter().filter(|row| row.values[0].text == number);
        assert_eq!(own.count(), image.tags as usize);
    }
    let states = [
        ("IMG-20250307-WA0001.jpg", "READ"),
        ("mudada.jpg", "UNREADABLE"),
        ("cortada.jpg", "PARTIAL"),
        ("falsa.jpg", "UNKNOWN"),
    ];
    for (name, state) in states {
        let image = named(name);
        assert_eq!((&*image.state, image.tags), (state, 0), "{name}");
        assert!(image.taken_raw.is_none() && image.place.is_none());
    }

    // Só volta a pedir-se a que não se leu do cofre.
    let import = &lab.evidence()[0];
    assert_eq!((import.images, import.unread_images), (9, 1));
    let again = lab.images_read();
    assert_eq!((again.job.images, again.images.unwrap().damaged), (1, 1));

    // Quem só consulta vê, e não lê.
    let session_id = lab.evidence().remove(0).session_id;
    lab.enter("eva", &phrase("eva"));
    assert_eq!(lab.images(&view.job).len(), 9);
    let refused = lab.read_images(&session_id);
    assert_eq!(refused, Err(CommandErrorCode::Forbidden));

    // Anulada a importação, já não se vê nada dela.
    lab.enter("rui", &phrase("rui"));
    lab.run(Command::VoidImport(VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id: session_id.clone(),
        reason: "Engano".to_owned(),
    }))
    .unwrap();
    assert_eq!(lab.images(&view.job), []);
    let voided = lab.preview(lab.sealed("foto.JPG"));
    assert_eq!(voided, Err(CommandErrorCode::NothingToAnalyse));
    let import = &lab.evidence()[0];
    assert_eq!((import.images, import.unread_images), (0, 0));
    let nothing = lab.read_images(&session_id);
    assert_eq!(nothing, Err(CommandErrorCode::NothingToAnalyse));
}

/// TXT-001: um JSON e um XML dão as suas linhas, e um estragado diz que o está.
#[test]
fn text_files_give_their_values() {
    let lab = Lab::new();
    lab.source(
        "dados.json",
        br#"{"nome": "Ana", "idades": [1, 2.5, null]}"#,
    );
    lab.source(
        "sms.xml",
        "<?xml version='1.0' encoding='UTF-8'?>\n<smses count='1'><sms body='Olá &#55357;&#56842;'/></smses>"
            .as_bytes(),
    );
    lab.source("meio.json", br#"{"nome": "Ana", "idades": ["#);
    lab.import_all();
    let analysed = |name: &str| {
        lab.run(Command::StartProcessing(StartProcessingInput {
            case_id: lab.case_id.clone(),
            object_id: lab.sealed(name),
            password: None,
            key_object_id: None,
        }))
        .unwrap();
        lab.wait();
        let view = lab.job(&lab.jobs().remove(0).id);
        let rows = lab.rows(&view.job, view.tables[0].position, false);
        let texts: Vec<String> = rows
            .iter()
            .flat_map(|row| row.values.iter().map(|value| value.text.clone()))
            .collect();
        (view, texts)
    };
    let (json, values) = analysed("dados.json");
    assert_eq!((&*json.job.parser, json.job.gaps), ("json", false));
    for value in ["Ana", "2.5"] {
        assert!(values.iter().any(|found| found == value), "{values:?}");
    }
    let (xml, values) = analysed("sms.xml");
    assert_eq!((&*xml.job.parser, xml.job.gaps), ("xml", false));
    for value in ["smses[1]/sms[1]/@body", "Olá 😊"] {
        assert!(values.iter().any(|found| found == value), "{values:?}");
    }
    let (broken, values) = analysed("meio.json");
    assert_eq!(broken.warnings[0].code, "JSON_BROKEN");
    assert!(broken.job.gaps && values.iter().any(|found| found == "Ana"));
}

/// Medição, e não verificação: `FORENSIGHT_LARGE_FILE` é uma pasta com milhares de imagens.
#[test]
#[ignore = "precisa de uma pasta grande e demora"]
fn measure_many_images() {
    let lab = Lab::new();
    let path = PathBuf::from(std::env::var_os("FORENSIGHT_LARGE_FILE").unwrap());
    let started = Instant::now();
    lab.start(&lab.plan(&path)).unwrap();
    while lab.importing() {
        thread::sleep(Duration::from_secs(1));
    }
    println!("importada em {:?}", started.elapsed());
    lab.enter("rui", &phrase("rui"));
    loop {
        let started = Instant::now();
        let import = lab.evidence().remove(0);
        println!(
            "{} por ler, em {:?}",
            import.unread_images,
            started.elapsed()
        );
        if import.unread_images == 0 {
            return;
        }
        let started = Instant::now();
        lab.read_images(&import.session_id).unwrap();
        println!("começou em {:?}", started.elapsed());
        while lab.importing() {
            thread::sleep(Duration::from_millis(100));
        }
        println!("lidas em {:?}", started.elapsed());
        let job = lab.jobs().remove(0);
        let started = Instant::now();
        let view = lab.job(&job.id);
        println!("{:?} em {:?}", view.images, started.elapsed());
        for skip in [0, 4000] {
            let input = ImagesInput {
                case_id: lab.case_id.clone(),
                job_id: job.id.clone(),
                skip,
            };
            let started = Instant::now();
            assert!(lab.app.dispatch(Command::ListImages(input)).is_ok());
            println!("lista {skip} em {:?}", started.elapsed());
        }
    }
}

/// VIEW-001: vê-se uma cópia, e do que não se consegue ver diz-se porquê. A evidência e a custódia não mudam.
#[test]
fn a_sealed_image_is_seen_through_a_copy() {
    let lab = Lab::new();
    let files: [(&str, &[u8]); 7] = [
        ("foto.jpg", JPEG),
        ("foto.webp", WEBP),
        ("foto.png", fixture!("photo.png")),
        ("foto.heic", HEIC),
        ("falsa.jpg", b"<svg onload='x()'/>"),
        ("vazia.jpg", b""),
        ("mudada.jpg", JPEG),
    ];
    for (name, content) in files {
        lab.source(name, content);
    }
    lab.import_all();
    alter(&lab.object(&lab.sealed("mudada.jpg")));
    let before = (files_with_hash(&lab), lab.custody().total);
    for (name, failure) in [
        ("foto.jpg", None),
        ("foto.heic", Some("UNKNOWN_FORMAT")),
        ("foto.webp", None),
        ("falsa.jpg", Some("UNKNOWN_FORMAT")),
        ("vazia.jpg", Some("UNKNOWN_FORMAT")),
        ("mudada.jpg", Some("ALTERED")),
        ("foto.png", None),
    ] {
        let view = lab.preview(lab.sealed(name)).unwrap();
        assert_eq!(view.failure.as_deref(), failure, "{name}");
        assert_eq!(view.image.is_some(), failure.is_none(), "{name}");
        if let Some(image) = view.image {
            // Um JPEG, qualquer que fosse o formato, e nunca o próprio ficheiro.
            assert!(image.jpeg.starts_with("/9j/"), "{name}");
            assert!(image.width > 0 && image.height > 0, "{name}");
        }
    }
    // Nada ficou no disco, em claro ou não.
    assert_eq!((files_with_hash(&lab), lab.custody().total), before);

    // Com a sessão bloqueada não se vê nada; depois de entrar, volta a ver-se.
    let photo = lab.sealed("foto.jpg");
    lab.run(Command::Lock).unwrap();
    let locked = lab.preview(photo.clone());
    assert_eq!(locked, Err(CommandErrorCode::SessionLocked));
    lab.enter("rui", &phrase("rui"));
    assert!(lab.preview(photo.clone()).unwrap().image.is_some());
    assert_eq!(
        lab.preview("nada".to_owned()),
        Err(CommandErrorCode::NothingToAnalyse)
    );
}

/// VIEW-001: enquanto uma imagem demora, os outros comandos continuam. Bloquear pára-a, e ela já não se vê.
#[test]
fn a_slow_image_stops_nothing_and_ends_with_the_session() {
    let lab = Lab::new();
    let mut slow = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut slow)
        .encode(
            &vec![90; 12_000 * 12_000],
            12_000,
            12_000,
            image::ExtendedColorType::L8,
        )
        .unwrap();
    lab.source("grande.jpg", &slow);
    lab.source("foto.jpg", JPEG);
    lab.import_all();
    let (photo, slow) = (lab.sealed("foto.jpg"), lab.sealed("grande.jpg"));

    // Com o processo já aberto, só se conta a conversão.
    assert!(lab.preview(photo).unwrap().image.is_some());
    let started = Instant::now();
    // Voltar a autenticar-se, como para exportar, não a estraga.
    thread::scope(|scope| {
        let preview = scope.spawn(|| lab.preview(slow.clone()).unwrap());
        thread::sleep(Duration::from_millis(200));
        lab.run(Command::Reauthenticate(app_services::ReauthenticateInput {
            password: phrase("rui").into(),
        }))
        .unwrap();
        assert!(!preview.is_finished());
        assert!(preview.join().unwrap().image.is_some());
    });
    let whole = started.elapsed();

    thread::scope(|scope| {
        let preview = scope.spawn(|| lab.preview(slow));
        thread::sleep(whole / 8);
        lab.evidence();
        assert!(!preview.is_finished(), "the case waited for the image");
        let started = Instant::now();
        lab.run(Command::Lock).unwrap();
        let locking = started.elapsed();
        assert!(locking < whole / 2, "{locking:?} of {whole:?}");
        let answer = preview.join().unwrap();
        assert_eq!(answer, Err(CommandErrorCode::SessionLocked));
    });
}

/// VIEW-001: o processo que leu os ficheiros de um caso serve só para ele, e não passa da sessão.
#[cfg(unix)]
#[test]
fn a_converter_serves_one_case_and_one_session() {
    let mut lab = Lab::new();
    let converters = |lab: &Lab| {
        let broker = lab.app.broker().pid().unwrap().to_string();
        let mut children = std::process::Command::new("pgrep");
        let found = children.args(["-P", &broker]).output().unwrap().stdout;
        String::from_utf8(found).unwrap().trim().to_owned()
    };
    lab.source("foto.jpg", JPEG);
    lab.import_all();
    let photo = lab.sealed("foto.jpg");
    let seen = |lab: &Lab, photo: &str| {
        assert!(lab.preview(photo.to_owned()).unwrap().image.is_some());
        let open = converters(lab);
        open.parse::<u32>().unwrap()
    };
    lab.enter("rui", &phrase("rui"));
    let first = seen(&lab, &photo);
    assert_eq!(seen(&lab, &photo), first);

    let Ok(Reply::Users(users)) = lab.app.dispatch(Command::ListUsers) else {
        panic!("no users");
    };
    let eva = users.into_iter().find(|user| user.username == "eva");
    let create = Command::CreateCase(app_services::CreateCaseInput {
        reference: "Outro".to_owned(),
        title: "Outro".to_owned(),
        classification: "Interno".to_owned(),
        process_number: String::new(),
        second_member_id: eva.unwrap().id,
    });
    let Ok(Reply::CaseCreated(other)) = lab.app.dispatch(create) else {
        panic!("no case");
    };
    let one = std::mem::replace(&mut lab.case_id, other.id);
    lab.import_all();
    lab.enter("rui", &phrase("rui"));
    let before = seen(&lab, &lab.sealed("foto.jpg"));
    lab.case_id = one;
    assert_ne!(seen(&lab, &photo), before);

    lab.run(Command::Lock).unwrap();
    assert_eq!(converters(&lab), "");
}

/// O que há na pasta da aplicação, exceto a `app.db`, que regista as entradas.
fn files_with_hash(lab: &Lab) -> Vec<(PathBuf, String)> {
    let all = super::files(&lab.case_folder()).into_iter();
    all.map(|path| (path.clone(), sha256(&fs::read(path).unwrap())))
        .collect()
}
