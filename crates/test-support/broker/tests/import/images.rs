//! Data, local e câmara das imagens, e ficheiros de texto, com o broker e os workers verdadeiros
//! (IMG-001, TXT-001).

use app_services::{
    ImageCountsView, ImageView, ImagesInput, JobStatus, JobView, ParsedView, ReadImagesInput,
    StartProcessingInput, VoidImportInput,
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

/// Muda um byte no meio de um objeto selado.
fn alter(path: &Path) {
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
    assert_eq!(lab.evidence()[0].unread_images, 1);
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
    assert_eq!(lab.evidence()[0].unread_images, 0);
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
