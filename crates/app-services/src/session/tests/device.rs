//! Escolher um telefone, e o que dele entra no plano.

use protocol::{ANDROID_PROVIDER, DeviceArea, DeviceInfo, FoundItem, OmittedArea, ReasonCode};

use super::*;
use crate::{command::ImportSource, session::imports::to_canonical};

const SMS: &str = "content://sms";
const PHOTO: &str = "/storage/emulated/0/DCIM/1.jpg";
const CHAT: &str = "/storage/emulated/0/WhatsApp/Databases/msgstore.db.crypt14";
const CLOSED: &str = "/storage/emulated/0/Android/data/";

fn info() -> DeviceInfo {
    DeviceInfo {
        manufacturer: "samsung".to_owned(),
        model: "SM-A515F".to_owned(),
        android_version: "13".to_owned(),
        security_patch: "2023-08-01".to_owned(),
        serial: "R58".to_owned(),
        clock_ms: Some(1_790_000_060_000),
    }
}

/// Um telefone com um item de cada parte, e uma pasta que não se abre.
fn phone() -> String {
    let mut lines = vec![serde_json::to_string(&info()).unwrap()];
    for (path, size_bytes) in [(SMS, 0), (PHOTO, 10), (CHAT, 20), (CLOSED, 0)] {
        let item = FoundItem {
            path: path.to_owned(),
            size_bytes,
            modified_at_ms: None,
            rejected: (path == CLOSED).then_some(ReasonCode::PermissionDenied),
        };
        lines.push(serde_json::to_string(&item).unwrap());
    }
    lines.join("\n")
}

impl App {
    fn select_device(&self) -> Result<ImportSource, CommandErrorCode> {
        match self.core.dispatch(Command::SelectDevice) {
            Ok(Reply::ImportSource(source)) => Ok(source),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }
}

fn prepare(case_id: &str, source: &ImportSource, areas: &[DeviceArea]) -> Command {
    Command::PrepareImport(PrepareImportInput {
        case_id: case_id.to_owned(),
        selection_id: source.selection_id.clone(),
        source_description: "Telemóvel".to_owned(),
        purpose: String::new(),
        authorization_reference: String::new(),
        areas: areas.to_vec(),
    })
}

/// DEVICE-001 e ACQ-001: ver não extrai nada; só sai o que se escolheu, e o que ficou no telefone está no plano que se confirma.
#[test]
fn a_phone_is_extracted_by_the_parts_that_were_chosen() {
    let (app, id) = App::with_case();
    assert_eq!(app.select_device(), Err(CommandErrorCode::DeviceNotFound));

    lock(&app.broker).phone = Some(phone());
    let source = app.select_device().unwrap();
    assert_eq!((source.files, source.size_bytes), (3, 30));
    let seen = source.device.clone().unwrap();
    assert_eq!((&*seen.model, &*seen.serial), ("SM-A515F", "R58"));
    assert!(seen.workstation_clock_ms.is_some());
    let counts: Vec<_> = seen.areas.iter().map(|area| area.files).collect();
    assert_eq!(counts, [1, 1, 1, 0]);

    // Nada escolhido, ou só o que não existe, não é uma importação.
    let refused = |areas: &[DeviceArea]| app.code(prepare(&id, &source, areas));
    let invalid = Some(CommandErrorCode::InvalidImportDetails);
    assert_eq!(refused(&[]), invalid);
    let empty = Some(CommandErrorCode::SourceNotUsable);
    assert_eq!(refused(&[DeviceArea::Other]), empty);

    let chosen = [DeviceArea::Records, DeviceArea::Whatsapp];
    let command = prepare(&id, &source, &chosen);
    let Ok(Reply::ImportPlan(view)) = app.core.dispatch(command) else {
        panic!("no plan");
    };
    // A pasta que não se abre podia ter do que se pediu.
    assert_eq!((view.files, view.rejected), (2, 1));
    assert_eq!(app.code(imports::start(&id, &view.plan_hash)), None);

    let (grant, plan, jcs) = app.received();
    assert_eq!(grant.device_ref, Some(info().reference()));
    assert_eq!(plan.provider_id.as_str(), ANDROID_PROVIDER);
    let paths: Vec<_> = plan.items.iter().map(|item| &*item.path).collect();
    assert_eq!(paths, [SMS, CHAT, CLOSED]);
    let device = plan.device.clone().unwrap();
    assert_eq!(device.device, info());
    let left = OmittedArea {
        area: DeviceArea::Media,
        files: 1,
        size_bytes: 10,
    };
    assert_eq!(device.omitted, [left]);
    // O que se confirma é tudo o que o broker recebe.
    assert_eq!(to_canonical(&plan).unwrap(), jcs);
    assert_eq!(
        view.plan_hash,
        String::from(protocol::Sha256::of(jcs.as_bytes()))
    );
    let events = app.custody(&id).unwrap().events;
    let shown = events.into_iter().filter_map(|event| event.detail);
    let shown: Vec<_> = shown.collect();
    let telephone = "Telemóvel (samsung SM-A515F, R58)".to_owned();
    assert!(shown.contains(&telephone), "{shown:?}");
}

/// O que vem do telefone não é de confiança, e quem pediu pode já não estar.
#[test]
fn a_scan_that_makes_no_sense_or_outlives_the_session_is_dropped() {
    let (app, id) = App::with_case();
    for bad in ["{}", "", &phone().replace("sizeBytes", "size")] {
        lock(&app.broker).phone = Some(bad.to_owned());
        assert_eq!(
            app.select_device(),
            Err(CommandErrorCode::DeviceLost),
            "{bad}"
        );
    }
    // As partes só servem para um telefone.
    lock(&app.broker).phone = Some(phone());
    let path = app.folder.path().join("a.db");
    fs::write(&path, "a").unwrap();
    let file = app.select(&path).unwrap();
    let invalid = Some(CommandErrorCode::InvalidImportDetails);
    assert_eq!(app.code(prepare(&id, &file, &[DeviceArea::Media])), invalid);

    // Um telefone que nunca mais acaba.
    lock(&app.broker).phone = Some(phone() + "\n");
    thread::scope(|scope| {
        let waiting = scope.spawn(|| app.select_device());
        let asked = || lock(&app.broker).requests.last().cloned();
        while asked().as_deref() != Some(DEVICE_PART) {
            thread::yield_now();
        }
        app.core.dispatch(Command::Lock).unwrap();
        let locked = Err(CommandErrorCode::SessionLocked);
        assert_eq!(waiting.join().unwrap(), locked);
    });
}
