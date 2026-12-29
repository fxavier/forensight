//! As imagens parecidas de um caso, com o broker e os workers verdadeiros (SIM-001).

use app_services::{JobStatus, NotComparedView, SimilarInput, SimilarView, VoidImportInput};
use image::{RgbImage, codecs::jpeg::JpegEncoder, imageops};

use super::{
    backup::{Backup, PASSWORD},
    images::alter,
    *,
};

/// Uma cena feita só de manchas, sempre a mesma para cada `seed`. Nenhuma é de alguém.
fn scene(seed: u32, width: u32, height: u32) -> RgbImage {
    let level = |x: u32, y: u32| {
        let mixed = (seed ^ (x * 73 + y * 179 + 1)).wrapping_mul(2_654_435_761);
        (mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 24
    };
    let small = RgbImage::from_fn(9, 8, |x, y| image::Rgb([level(x, y) as u8; 3]));
    imageops::resize(&small, width, height, imageops::FilterType::Triangle)
}

fn jpeg(image: &RgbImage, quality: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
    encoder.encode_image(image).unwrap();
    bytes
}

impl Lab {
    fn compare(&self) -> Result<(), CommandErrorCode> {
        self.run(Command::CompareImages(CaseInput {
            case_id: self.case_id.clone(),
        }))
    }

    /// Compara as imagens do caso, e espera que os lotes acabem.
    fn compared(&self) {
        let before = self.batches("likeness").len();
        self.compare().unwrap();
        self.settled("likeness", before);
    }

    fn similar(&self, object_id: &str) -> Result<SimilarView, CommandErrorCode> {
        let input = SimilarInput {
            case_id: self.case_id.clone(),
            object_id: object_id.to_owned(),
            skip: 0,
        };
        match self.app.dispatch(Command::ListSimilarImages(input)) {
            Ok(Reply::Similar(view)) => Ok(view),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }
}

fn missing(view: &SimilarView) -> &NotComparedView {
    view.missing.as_ref().unwrap()
}

fn names(view: &SimilarView) -> Vec<&str> {
    let paths = view.images.iter().map(|image| Path::new(&image.path));
    let mut names: Vec<_> = paths
        .map(|path| path.file_name().unwrap().to_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

/// SIM-001: a mesma fotografia com outra compressão e outro tamanho encontra-se, com a origem de cada uma, e outra não. O
/// que não se comparou conta-se, e uma imagem má não muda as outras.
#[test]
fn a_changed_copy_is_found_and_what_was_not_compared_is_told() {
    let lab = Lab::new();
    let photo = scene(1, 800, 600);
    let original = jpeg(&photo, 92);
    let small = imageops::thumbnail(&photo, 300, 225);
    lab.source("a.jpg", &original);
    lab.source("igual.jpg", &original);
    lab.source("comprimida.jpg", &jpeg(&photo, 40));
    lab.source("pequena.JPG", &jpeg(&small, 70));
    lab.source("outra.jpg", &jpeg(&scene(2, 800, 600), 92));
    lab.source(
        "lisa.jpg",
        &jpeg(&RgbImage::from_pixel(400, 300, image::Rgb([90; 3])), 90),
    );
    lab.source("iphone.heic", images::HEIC);
    lab.source("cortada.jpg", &original[..200]);
    lab.source("falsa.jpg", b"isto nao e uma imagem");
    lab.source("mudada.jpg", &original);
    lab.source("nota.txt", b"nada");
    lab.import_all();
    alter(&lab.object(&lab.sealed("mudada.jpg")));
    let chosen = lab.sealed("a.jpg");
    let before = lab.similar(&chosen).unwrap();
    assert_eq!(
        (before.state.as_deref(), missing(&before).pending),
        (None, 10)
    );

    lab.compared();
    let found = lab.similar(&chosen).unwrap();
    assert_eq!(found.state.as_deref(), Some("READ"));
    assert_eq!(
        names(&found),
        ["comprimida.jpg", "igual.jpg", "pequena.JPG"]
    );
    for image in &found.images {
        assert!(image.distance <= found.limit);
        // Só o SHA-256 diz que é a mesma.
        assert_eq!(image.identical, image.path.ends_with("igual.jpg"));
        assert!(!image.source.is_empty() && !image.imported_at.is_empty());
    }
    assert_eq!(found.compared, 5, "{found:?}");
    assert_eq!(
        (
            missing(&found).flat,
            missing(&found).pending,
            missing(&found).unreadable
        ),
        (1, 1, 1)
    );
    // O HEIC e o que não é uma imagem; a cortada não tem os pontos.
    assert_eq!(
        (missing(&found).unsupported, missing(&found).failed),
        (2, 1),
        "{found:?}"
    );
    let state = |name: &str| lab.similar(&lab.sealed(name)).unwrap().state;
    for (name, expected) in [
        ("lisa.jpg", "FLAT"),
        ("iphone.heic", "UNSUPPORTED"),
        ("mudada.jpg", "UNREADABLE"),
    ] {
        assert_eq!(state(name).as_deref(), Some(expected), "{name}");
    }
    let job = lab.batches("likeness").remove(0);
    assert_eq!((job.status, job.files), (JobStatus::Completed, 10));
    assert!(job.gaps, "one was not read");

    // Outra importação do mesmo caso: vê-se a origem, e desaparece com ela.
    let first = lab.evidence()[0].session_id.clone();
    lab.compared();
    lab.import_all();
    lab.compared();
    let both = lab.similar(&chosen).unwrap();
    // A que se tinha mudado no cofre foi importada outra vez, e lê-se bem.
    assert_eq!(both.total, 8);
    let second = lab.evidence()[0].session_id.clone();
    let own = both.images.iter().filter(|one| one.session_id == second);
    assert_eq!(own.count(), 5);
    lab.run(Command::VoidImport(VoidImportInput {
        case_id: lab.case_id.clone(),
        session_id: second,
        reason: "Engano".to_owned(),
    }))
    .unwrap();
    let left = lab.similar(&chosen).unwrap();
    assert_eq!(left.total, 3);
    assert!(left.images.iter().all(|one| one.session_id == first));

    // Quem administra não vê nada disto.
    lab.enter("ana", &phrase("ana"));
    assert_eq!(lab.similar(&chosen), Err(CommandErrorCode::Forbidden));
    assert_eq!(lab.compare(), Err(CommandErrorCode::Forbidden));
}

/// SIM-001: parar a meio não perde nem repete nenhuma, onde quer que se pare.
#[test]
fn a_stopped_comparison_continues() {
    let lab = Lab::new();
    for seed in 0..12 {
        let photo = scene(seed, 1_200, 900);
        lab.source(&format!("{seed:02}.jpg"), &jpeg(&photo, 90));
    }
    lab.import_all();
    let chosen = lab.sealed("00.jpg");
    for wait in [0, 300, 900] {
        if lab.compare().is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(wait));
        // Numa máquina rápida já pode ter acabado.
        let _ = lab.run(Command::CancelJob(CaseInput {
            case_id: lab.case_id.clone(),
        }));
        lab.wait();
        let found = lab.similar(&chosen).unwrap();
        assert_eq!(found.compared + missing(&found).pending, 12);
        let last = lab.batches("likeness").remove(0);
        assert_ne!(last.status, JobStatus::Interrupted);
    }
    if lab.similar(&chosen).unwrap().missing.unwrap().pending > 0 {
        lab.compared();
    }
    let found = lab.similar(&chosen).unwrap();
    assert_eq!((found.compared, missing(&found).pending), (12, 0));
    assert_eq!(lab.compare(), Err(CommandErrorCode::NothingToAnalyse));
}

/// Num backup cifrado, cada imagem compara-se decifrada, com o nome do telefone. Por abrir, diz-se que faltam ficheiros.
#[test]
fn the_images_of_an_encrypted_backup_are_compared_decrypted() {
    let lab = Lab::new();
    let mut backup = Backup::new(lab.folder.join("origem").join("cifrado"), true);
    let photo = scene(1, 640, 480);
    let photos = [
        ("Media/DCIM/a.JPG", jpeg(&photo, 90)),
        ("Media/DCIM/b.JPG", jpeg(&photo, 50)),
        ("Media/DCIM/c.JPG", jpeg(&scene(2, 640, 480), 90)),
    ];
    for (name, content) in &photos {
        backup.add("CameraRollDomain", name, 1, Some(content));
    }
    backup.finish();
    lab.import_all();
    assert_eq!(lab.compare(), Err(CommandErrorCode::NothingToAnalyse));
    let manifest = lab.similar(&lab.sealed("Manifest.plist")).unwrap();
    assert!(missing(&manifest).pending == 0 && missing(&manifest).unidentified >= 3);
    lab.opened("cifrado", Some(PASSWORD));
    lab.compared();
    let view = lab.images_read();
    let images = lab.images(&view.job);
    let named = |name: &str| {
        let mut images = images.iter();
        let own = images.find(|image| image.original.as_ref().unwrap().ends_with(name));
        own.unwrap().object_id.clone()
    };
    let found = lab.similar(&named("a.JPG")).unwrap();
    assert_eq!((found.compared, found.total), (3, 1), "{found:?}");
    assert_eq!(found.images[0].object_id, named("b.JPG"));
    let original = found.images[0].original.as_deref().unwrap();
    assert!(original.starts_with("CameraRollDomain/Media/DCIM/"));
    assert!(!found.images[0].identical);
}
