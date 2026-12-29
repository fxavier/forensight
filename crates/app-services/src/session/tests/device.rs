//! Escolher um telefone, e o que dele entra no plano.

use protocol::{
    ANDROID_PROVIDER, BackupPassword, BackupPasswordChanged, DeviceArea, DeviceInfo, FoundFile,
    FoundItem, INGEST_FINISHED, INGEST_ITEMS_FOUND, INGEST_PASSWORD, IOS_PROVIDER, IngestFinished,
    IphoneInfo, ItemsFound, ObjectReady, OmittedArea, PasswordChange, ReasonCode, Sha256Hex,
};

use super::*;
use crate::{
    command::{BackupPasswordState, ImportSource, ImportStatus},
    session::{device::TakenOff, imports::to_canonical},
};

const SMS: &str = "content://sms";
const PHOTO: &str = "/storage/emulated/0/DCIM/1.jpg";
const CHAT: &str = "/storage/emulated/0/WhatsApp/Databases/msgstore.db.crypt14";
const BARE: &str = "/storage/emulated/0/Movies/";
const CLOSED: &str = "/storage/emulated/0/Android/data/";

pub(super) fn info() -> DeviceInfo {
    DeviceInfo {
        manufacturer: "samsung".to_owned(),
        model: "SM-A515F".to_owned(),
        android_version: "13".to_owned(),
        security_patch: "2023-08-01".to_owned(),
        serial: "R58".to_owned(),
        clock_ms: Some(1_790_000_060_000),
        other_users: Some(1),
        bare_folders: None,
        iphone: None,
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
            bare: false,
        };
        lines.push(serde_json::to_string(&item).unwrap());
    }
    let bare = FoundItem {
        path: BARE.to_owned(),
        size_bytes: 0,
        modified_at_ms: None,
        rejected: None,
        bare: true,
    };
    lines.push(serde_json::to_string(&bare).unwrap());
    lines.join("\n")
}

impl App {
    pub(super) fn select_device(&self) -> Result<ImportSource, CommandErrorCode> {
        match self.core.dispatch(Command::SelectDevice) {
            Ok(Reply::ImportSource(source)) => Ok(source),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }
}

pub(super) fn prepare(case_id: &str, source: &ImportSource, areas: &[DeviceArea]) -> Command {
    Command::PrepareImport(PrepareImportInput {
        case_id: case_id.to_owned(),
        selection_id: source.selection_id.clone(),
        source_description: "Telemóvel".to_owned(),
        purpose: String::new(),
        authorization_reference: String::new(),
        areas: areas.to_vec(),
        temporary_password: false,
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
    assert_eq!(seen.other_users, Some(1));
    let bare = seen.bare_folders.unwrap();
    assert_eq!((bare.count, bare.paths), (1, vec![BARE.to_owned()]));
    let counts: Vec<_> = seen.areas.iter().map(|area| area.files).collect();
    assert_eq!(counts, [1, 1, 1, 0]);
    // O que o telefone não deixa ler também se vê.
    assert_eq!(seen.areas[3].rejected, 1);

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
    let seen_info = DeviceInfo {
        bare_folders: Some(1),
        ..info()
    };
    assert_eq!(device.device, seen_info);
    assert_eq!(device.bare_folder_paths, [BARE]);
    let left = OmittedArea {
        area: DeviceArea::Media,
        files: 1,
        size_bytes: 10,
        rejected: 0,
    };
    assert_eq!(device.omitted, [left]);
    assert_eq!(view.device.unwrap().areas[3].rejected, 0);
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

fn iphone() -> String {
    let iphone = IphoneInfo {
        ios_version: "17.5.1".to_owned(),
        udid: "0000-1".to_owned(),
        encrypts_backup: Some(false),
        used_bytes: Some(5),
    };
    let item = FoundItem {
        path: iphone.path(protocol::BACKUP_INFO),
        size_bytes: 0,
        modified_at_ms: None,
        rejected: None,
        bare: false,
    };
    let info = DeviceInfo {
        android_version: String::new(),
        security_patch: String::new(),
        other_users: None,
        iphone: Some(iphone),
        ..info()
    };
    [
        serde_json::to_string(&info).unwrap(),
        serde_json::to_string(&item).unwrap(),
    ]
    .join("\n")
}

/// ACQ-006: o que chega de um iPhone fica no caso antes de ser selado; se não ficar, a extração não se dá por completa.
#[test]
fn files_of_an_iphone_are_in_the_case_before_they_are_sealed() {
    for lost in [false, true] {
        let (app, id) = App::with_case();
        lock(&app.broker).phone = Some(iphone());
        let source = app.select_device().unwrap();
        let invalid = Some(CommandErrorCode::InvalidImportDetails);
        assert_eq!(app.code(prepare(&id, &source, &DeviceArea::ALL)), invalid);
        let Ok(Reply::ImportPlan(view)) = app.core.dispatch(prepare(&id, &source, &[])) else {
            panic!("no plan");
        };
        assert_eq!((&*view.path, view.files), ("iphone://0000-1/", 1));
        assert_eq!(app.code(imports::start(&id, &view.plan_hash)), None);
        let (_, plan, _) = app.received();
        assert_eq!(plan.provider_id.as_str(), IOS_PROVIDER);

        let parent = plan.items[0].plan_item_id;
        let found = |plan_item_id| ItemsFound {
            session_id: plan.session_id,
            plan_item_id: parent,
            items: vec![FoundFile {
                plan_item_id,
                path: "iphone://0000-1/ab/ab01".to_owned(),
                size_bytes: 1,
            }],
        };
        let file = Id::random();
        app.event(INGEST_ITEMS_FOUND, &found(file));
        assert_eq!(app.evidence(&id)[0].total, 2);
        if lost {
            // O mesmo item outra vez: não se consegue registar.
            app.event(INGEST_ITEMS_FOUND, &found(file));
        }
        // O broker sabe-o antes da confirmação, e não os sela.
        let refused = lock(&app.broker).refused.clone();
        assert_eq!(refused, if lost { vec![plan.session_id] } else { vec![] });
        let seal = |plan_item_id| ObjectReady {
            session_id: plan.session_id,
            plan_item_id,
            object_id: Id::random(),
            sha256: Sha256Hex::from_digest(&[7; 32]),
            size_bytes: 1,
        };
        app.sealed(&seal(file));
        app.sealed(&seal(parent));
        let session_id = plan.session_id;
        app.event(INGEST_FINISHED, &IngestFinished { session_id });
        let import = app.evidence(&id).remove(0);
        assert_eq!((import.acquired, import.total), (2, 2));
        let expected = if lost {
            ImportStatus::Interrupted
        } else {
            ImportStatus::Completed
        };
        assert_eq!(import.status, expected);
    }
}

/// ADR-026: a palavra-passe temporária fica no caso antes de o broker a receber, vê-se se pode ter ficado no telefone, e
/// abre o backup sem que ninguém a escreva.
#[test]
fn a_temporary_password_is_kept_shown_and_used() {
    let (app, id) = App::with_case();
    lock(&app.broker).phone = Some(iphone());
    let source = app.select_device().unwrap();
    let Command::PrepareImport(mut input) = prepare(&id, &source, &[]) else {
        panic!("another command");
    };
    input.temporary_password = true;
    let Ok(Reply::ImportPlan(view)) = app.core.dispatch(Command::PrepareImport(input)) else {
        panic!("no plan");
    };
    assert!(view.temporary_password);
    assert_eq!(app.code(imports::start(&id, &view.plan_hash)), None);
    let (_, plan, jcs) = app.received();
    let sent = lock(&app.broker)
        .ingests
        .last()
        .unwrap()
        .0
        .backup_password
        .clone();
    let sent = sent.unwrap();
    assert_eq!(sent.expose().len(), 19);
    // Nem no plano, nem na custódia.
    assert!(jcs.contains("\"temporaryPassword\":true") && !jcs.contains(sent.expose()));

    let shown = || app.evidence(&id)[0].backup_password.clone().unwrap();
    assert_eq!(
        (shown().password, shown().state),
        (sent.clone(), BackupPasswordState::On)
    );
    let session_id = plan.session_id;
    let changed = |state| BackupPasswordChanged { session_id, state };
    app.event(INGEST_PASSWORD, &changed(BackupPassword::Set));
    let items = ["Manifest.db", "Manifest.plist"].map(|name| FoundFile {
        plan_item_id: Id::random(),
        path: format!("iphone://0000-1/{name}"),
        size_bytes: 1,
    });
    let found = ItemsFound {
        session_id,
        plan_item_id: plan.items[0].plan_item_id,
        items: items.to_vec(),
    };
    app.event(INGEST_ITEMS_FOUND, &found);
    for item in items {
        app.sealed(&ObjectReady {
            session_id,
            plan_item_id: item.plan_item_id,
            object_id: Id::random(),
            sha256: Sha256Hex::from_digest(&[7; 32]),
            size_bytes: 1,
        });
    }
    app.event(INGEST_PASSWORD, &changed(BackupPassword::Left));
    app.event(INGEST_FINISHED, &IngestFinished { session_id });
    assert_eq!(shown().state, BackupPasswordState::MaybeOn);

    let backup = app.evidence(&id)[0].backups[0].object_id.clone();
    let open = Command::StartProcessing(StartProcessingInput {
        case_id: id.clone(),
        object_id: backup,
        password: None,
        key_object_id: None,
    });
    assert_eq!(app.code(open), None);
    let given = lock(&app.broker).parses.last().unwrap().backup.clone();
    assert_eq!(given.unwrap().password, Some(sent));
}

/// O que ficou no iPhone tira-se na aplicação, e só se diz que saiu se ele o disser.
#[test]
fn a_password_left_in_the_phone_can_be_removed_later() {
    let (app, id) = App::with_case();
    lock(&app.broker).phone = Some(iphone());
    let source = app.select_device().unwrap();
    let Command::PrepareImport(mut input) = prepare(&id, &source, &[]) else {
        panic!("another command");
    };
    input.temporary_password = true;
    let Ok(Reply::ImportPlan(view)) = app.core.dispatch(Command::PrepareImport(input)) else {
        panic!("no plan");
    };
    assert_eq!(app.code(imports::start(&id, &view.plan_hash)), None);
    let session_id = app.received().1.session_id;
    let remove = || {
        app.code(Command::RemoveBackupPassword(ImportInput {
            case_id: id.clone(),
            session_id: session_id.into(),
        }))
    };
    assert_eq!(remove(), Some(CommandErrorCode::ImportRunning));
    app.event(INGEST_FINISHED, &IngestFinished { session_id });

    let state = || app.evidence(&id)[0].backup_password.clone().unwrap().state;
    let password = app.evidence(&id)[0]
        .backup_password
        .clone()
        .unwrap()
        .password;
    let before = app.custody(&id).unwrap().total;
    // Só um de cada vez fala com o telefone.
    let busy = app.core.phone().unwrap();
    assert_eq!(remove(), Some(CommandErrorCode::ImportRunning));
    assert_eq!(app.select_device(), Err(CommandErrorCode::ImportRunning));
    let start = imports::start(&id, &view.plan_hash);
    assert_eq!(app.code(start), Some(CommandErrorCode::ImportRunning));
    // Quem entrou entretanto não pediu nada.
    let taken = TakenOff {
        user_id: "outra".to_owned(),
        change: PasswordChange::Done,
        _phone: busy,
    };
    let input = ImportInput {
        case_id: id.clone(),
        session_id: session_id.into(),
    };
    let recorded = app
        .core
        .password_taken_off(&mut lock(&app.core.work), &input, &taken);
    assert_eq!(
        recorded.unwrap_err().code,
        CommandErrorCode::NotAuthenticated
    );
    drop(taken);
    for (phone, code, after, events) in [
        // Nem se falou com ele: nada mudou.
        (
            None,
            Some(CommandErrorCode::IphoneNotFound),
            BackupPasswordState::MaybeOn,
            0,
        ),
        (
            Some("REFUSED"),
            Some(CommandErrorCode::PasswordNotRemoved),
            BackupPasswordState::MaybeOn,
            1,
        ),
        (
            Some("UNKNOWN"),
            Some(CommandErrorCode::PasswordNotRemoved),
            BackupPasswordState::MaybeOn,
            2,
        ),
        (Some("ABSENT"), None, BackupPasswordState::Off, 3),
        // Já saiu: não se volta a pedir.
        (
            Some("DONE"),
            Some(CommandErrorCode::CaseChanged),
            BackupPasswordState::Off,
            3,
        ),
    ] {
        lock(&app.broker).phone = phone.map(|change| format!("{{\"change\":\"{change}\"}}"));
        assert_eq!((remove(), state()), (code, after), "{phone:?}");
        assert_eq!(
            app.custody(&id).unwrap().total,
            before + events,
            "{phone:?}"
        );
    }
    let actions = app.custody(&id).unwrap().events;
    let last = actions.last().unwrap().action.as_deref();
    assert_eq!(last, Some("BACKUP_PASSWORD_ABSENT"));
    // Pediu-se só a este iPhone, e só para tirar a que o programa lá pôs.
    let asked = lock(&app.broker).removals.last().cloned().unwrap();
    assert_eq!((&*asked.udid, asked.password), ("0000-1", password));
}

/// O que não se escolheu conta-se todo, mesmo o que o telefone não deixou ler.
#[test]
fn what_stays_in_the_phone_includes_what_it_refused() {
    let source = crate::session::device::source(&phone(), Some(5)).unwrap();
    let device = source.device.unwrap();
    let choose = |areas: &[DeviceArea]| {
        let (items, plan) = crate::session::device::choose(&device, &source.items, areas);
        // O ecrã diz o mesmo do que não se escolheu.
        let shown = crate::session::device::view(&device, &source.items, areas).areas;
        for left in &plan.omitted {
            let mut same = shown.iter().filter(|shown| shown.area == left.area);
            let same = same.next().map(|one| (one.files, one.rejected, one.chosen));
            assert_eq!(same, Some((left.files, left.rejected, false)));
        }
        let left = plan.omitted.into_iter();
        let left = left.map(|left| (left.area, left.files, left.rejected));
        (
            items.len(),
            plan.workstation_clock_ms,
            left.collect::<Vec<_>>(),
        )
    };
    let (media, other) = (DeviceArea::Media, DeviceArea::Other);
    let whatsapp = (DeviceArea::Whatsapp, 1, 0);
    let left = vec![whatsapp, (media, 1, 0), (other, 0, 1)];
    assert_eq!(choose(&[DeviceArea::Records]), (1, Some(5), left));
    let left = vec![(DeviceArea::Records, 1, 0), whatsapp];
    assert_eq!(choose(&[media]), (2, Some(5), left));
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

/// Sem nenhuma parte com ficheiros, fica o número de pastas sem nada, mas não quais são.
#[test]
fn folders_with_nothing_are_named_only_when_files_are_chosen() {
    let source = crate::session::device::source(&phone(), Some(5)).unwrap();
    let device = source.device.unwrap();
    for (areas, paths) in [
        (&[DeviceArea::Records][..], &[][..]),
        (&[DeviceArea::Records, DeviceArea::Media], &[BARE]),
    ] {
        let (_, plan) = crate::session::device::choose(&device, &source.items, areas);
        assert_eq!(plan.device.bare_folders, Some(1));
        assert_eq!(plan.bare_folder_paths, paths);
        let seen = crate::session::device::view(&device, &source.items, areas);
        let seen = seen.bare_folders.unwrap();
        assert_eq!((seen.count, seen.paths.len()), (1, paths.len()));
    }
}
