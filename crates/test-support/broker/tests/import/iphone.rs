//! Extrair um iPhone falso por backup, do cabo que não existe até às mensagens (ADR-026).

use app_services::{
    BackupPasswordState::{MaybeOn, Off},
    ImportItemView, JobStatus, JobView,
};
use protocol::DeviceArea;
use test_iphone::UDID;

use super::{
    backup::{Backup, PASSWORD, SMS},
    *,
};

const PHOTOS: usize = 150;

impl Lab {
    /// Um iPhone com uma base de mensagens e muitos ficheiros pequenos. Devolve onde ele está e o nome da base.
    fn plug_iphone(&self, encrypted: bool) -> (PathBuf, String) {
        let phone = self.folder.join("iphone");
        fs::create_dir(&phone).unwrap();
        let mut backup = Backup::new(phone.join("files"), encrypted);
        let path = self.folder.join("sms.db");
        let database = rusqlite::Connection::open(&path).unwrap();
        database
            .execute_batch("CREATE TABLE nota (texto TEXT); INSERT INTO nota VALUES ('às 10');")
            .unwrap();
        database.close().unwrap();
        let name = backup.add("HomeDomain", SMS, 1, Some(&fs::read(&path).unwrap()));
        fs::remove_file(path).unwrap();
        for i in 0..PHOTOS as u32 {
            let content = i.to_le_bytes().repeat(500);
            let path = format!("Media/DCIM/{i:03}.JPG");
            backup.add("CameraRollDomain", &path, 1, Some(&content));
        }
        backup.finish();
        if encrypted {
            fs::write(phone.join("encrypted"), "").unwrap();
        }
        (phone, name)
    }

    pub(super) fn plan_iphone(&self) -> ImportPlanView {
        self.plan_iphone_with(false).unwrap()
    }

    /// O plano, com ou sem uma palavra-passe temporária.
    pub(super) fn plan_iphone_with(
        &self,
        password: bool,
    ) -> Result<ImportPlanView, CommandErrorCode> {
        let (source, _) = self.select_device().unwrap();
        self.prepare_iphone(&source.selection_id, Vec::new(), password)
    }

    fn prepare_iphone(
        &self,
        selection_id: &str,
        areas: Vec<DeviceArea>,
        temporary_password: bool,
    ) -> Result<ImportPlanView, CommandErrorCode> {
        let prepare = Command::PrepareImport(PrepareImportInput {
            case_id: self.case_id.clone(),
            selection_id: selection_id.to_owned(),
            source_description: "iPhone apreendido".to_owned(),
            purpose: String::new(),
            authorization_reference: String::new(),
            areas,
            temporary_password,
        });
        match self.app.dispatch(prepare) {
            Ok(Reply::ImportPlan(plan)) => Ok(plan),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    fn all_items(&self, import: &ImportView) -> Vec<ImportItemView> {
        let mut all = Vec::new();
        loop {
            let input = app_services::ImportItemsInput {
                case_id: self.case_id.clone(),
                session_id: import.session_id.clone(),
                offset: u32::try_from(all.len()).unwrap(),
            };
            match self.app.dispatch(Command::ListImportItems(input)) {
                Ok(Reply::ImportItems(items)) if items.is_empty() => return all,
                Ok(Reply::ImportItems(items)) => all.extend(items),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    /// Nada por apurar, e cada objeto é o ficheiro que o telefone tinha. Devolve quantos se selaram.
    fn check_iphone(&self, phone: &Path, import: &ImportView) -> usize {
        assert!(files(&self.case_folder().join("journal")).is_empty());
        let root = format!("iphone://{UDID}/");
        let mut sealed = 0;
        for item in self.all_items(import) {
            let name = item.path.strip_prefix(&root).unwrap();
            assert_ne!(item.outcome, "NOT_ATTEMPTED", "{name}");
            let Some(evidence) = item.evidence else {
                continue;
            };
            sealed += 1;
            if let Ok(content) = fs::read(phone.join("files").join(name)) {
                assert_eq!(evidence.sha256.unwrap(), sha256(&content), "{name}");
                assert_eq!(item.size_bytes, content.len() as u64);
            } else {
                assert!(matches!(name, "Info.plist" | "Status.plist"), "{name}");
            }
        }
        assert_eq!(sealed, import.acquired as usize);
        sealed
    }

    fn parent(&self, import: &ImportView) -> ImportItemView {
        let items = self.all_items(import).into_iter();
        let mut parents = items.filter(|item| item.path.ends_with("/Info.plist"));
        parents.next().unwrap()
    }
}

/// Do telefone até ao conteúdo de uma base, e ao pacote, com e sem palavra-passe do backup.
#[test]
fn an_iphone_is_extracted_opened_and_exported() {
    for encrypted in [false, true] {
        let lab = Lab::new();
        let (phone, sms) = lab.plug_iphone(encrypted);
        fs::write(phone.join("ask"), "2").unwrap();
        let (source, seen) = lab.select_device().unwrap();
        let iphone = seen.iphone.clone().unwrap();
        assert_eq!(
            (&*seen.model, &*iphone.ios_version),
            ("iPhone12,1", "17.5.1")
        );
        assert_eq!(iphone.encrypts_backup, Some(encrypted));
        assert!(seen.areas.is_empty());
        // De um iPhone não se escolhem partes.
        let parts = lab.prepare_iphone(&source.selection_id, DeviceArea::ALL.to_vec(), false);
        assert_eq!(parts.unwrap_err(), CommandErrorCode::InvalidImportDetails);

        let done = lab.extract(&lab.plan_iphone());
        assert_eq!(done.status, ImportStatus::Completed, "{:?}", done.items);
        // Mais a base, as duas listas, o estado e a descrição.
        assert_eq!(lab.check_iphone(&phone, &done), PHOTOS + 5);
        assert_eq!(done.total as usize, PHOTOS + 5);
        let actions = lab.actions();
        assert!(actions.contains(&"EVIDENCE_SEALED".to_owned()));

        lab.enter("rui", &phrase("rui"));
        let view = lab.opened(UDID, encrypted.then_some(PASSWORD));
        assert_eq!(view.job.status, JobStatus::Completed);
        assert_eq!(view.backup.as_ref().unwrap().files as usize, PHOTOS + 1);
        let found = lab.files(&view, SMS, false).remove(0);
        assert!(found.object_id.is_some(), "{sms}");
        let read = lab.analyse_file(&found);
        let first: &JobView = &read.job;
        assert_eq!(lab.rows(first, Some(0), false)[0].values[0].text, "às 10");

        let (clear, path) = lab.export(true);
        lab.wait();
        let options = Options {
            code: None,
            checkpoint: None,
            extract_to: None,
        };
        let verified = verify(&*fs::read(path).unwrap(), &options).unwrap();
        assert_eq!(verified.objects, done.acquired as usize);
        assert_eq!(verified.manifest_sha256, clear.sha256);
    }
}

/// ACQ-003: o que corre mal nunca parece um backup completo, e o que chegou inteiro fica.
#[test]
fn an_iphone_that_stops_is_never_a_success() {
    let lab = Lab::new();
    let (phone, sms) = lab.plug_iphone(false);
    for (file, content, reason, sealed) in [
        ("end", "208", "DEVICE_LOCKED", PHOTOS + 2),
        ("end", "105", "STORAGE_FULL", PHOTOS + 2),
        ("end", "-1", "DEVICE_STOPPED", PHOTOS + 2),
        ("unfinished", "", "DEVICE_STOPPED", PHOTOS + 2),
        ("unplug", "150000", "DEVICE_UNAVAILABLE", 10),
    ] {
        let plan = lab.plan_iphone();
        fs::write(phone.join(file), content).unwrap();
        // Outro processo, para o telefone voltar a ler como se há de portar.
        let done = if file == "unplug" {
            // O cabo sai a meio, depois de se voltar a ligar.
            lab.enter("eva", &phrase("eva"));
            lab.extract(&plan_again(&lab, &phone, content))
        } else {
            lab.extract(&plan)
        };
        fs::remove_file(phone.join(file)).unwrap();
        lab.enter("eva", &phrase("eva"));
        assert_eq!(done.status, ImportStatus::Partial, "{file} {content}");
        let parent = lab.parent(&done);
        assert_eq!(parent.reason_code.as_deref(), Some(reason));
        assert!(parent.evidence.is_none());
        let found = lab.check_iphone(&phone, &done);
        assert!(found >= sealed, "{file} {content}: {found}");
    }

    // Um ficheiro que o telefone não conseguiu ler: diz-se qual, e o resto está completo.
    fs::write(phone.join("cut"), format!("{}/{sms}", &sms[..2])).unwrap();
    let done = lab.extract(&lab.plan_iphone());
    assert_eq!(done.status, ImportStatus::Partial);
    let items = lab.all_items(&done);
    let failed: Vec<_> = items
        .iter()
        .filter(|item| item.evidence.is_none())
        .collect();
    assert_eq!(failed.len(), 1);
    assert!(failed[0].path.ends_with(&sms));
    assert_eq!(failed[0].reason_code.as_deref(), Some("SOURCE_UNREADABLE"));

    lab.enter("rui", &phrase("rui"));
    lab.verify(None);
    lab.wait();
    assert_eq!(lab.last_verification().0.failed, 0);
}

/// O plano já existe quando o cabo passa a sair a meio.
fn plan_again(lab: &Lab, phone: &Path, bytes: &str) -> ImportPlanView {
    fs::remove_file(phone.join("unplug")).unwrap();
    let plan = lab.plan_iphone();
    fs::write(phone.join("unplug"), bytes).unwrap();
    plan
}

/// ACQ-002, e só um telefone de cada vez.
#[test]
fn only_the_iphone_of_the_plan_is_extracted() {
    let lab = Lab::new();
    let service = lab.folder.join("no-apple-service");
    fs::write(&service, "").unwrap();
    let missing = Err(CommandErrorCode::AppleServiceMissing);
    assert_eq!(lab.select_device().map(|_| ()), missing);
    // Um Android não precisa dele.
    let android = lab.plug();
    lab.select_device().unwrap();
    fs::remove_file(service).unwrap();
    lab.enter("eva", &phrase("eva"));

    let (phone, _) = lab.plug_iphone(false);
    let several = Err(CommandErrorCode::SeveralDevices);
    assert_eq!(lab.select_device().map(|_| ()), several);
    fs::remove_dir_all(android).unwrap();

    let plan = lab.plan_iphone();
    fs::write(phone.join("serial"), "OUTRO").unwrap();
    let done = lab.extract(&plan);
    assert_eq!((done.acquired, done.status), (0, ImportStatus::Failed));
    let reason = done.items[0].reason_code.as_deref();
    assert_eq!(reason, Some("DEVICE_UNAVAILABLE"));
}

/// ADR-026: a palavra-passe temporária sai do telefone aconteça o que acontecer ao backup, e o que não se conseguir tirar
/// fica à vista.
#[test]
fn a_temporary_password_does_not_stay_in_the_phone() {
    let lab = Lab::new();
    let (phone, _) = lab.plug_iphone(false);
    let encrypted = phone.join("encrypted");
    for (file, content, status, history, action, state) in [
        (
            "",
            "",
            ImportStatus::Completed,
            "set backup off",
            "REMOVED",
            Some(Off),
        ),
        (
            "end",
            "-1",
            ImportStatus::Partial,
            "set backup off",
            "REMOVED",
            Some(Off),
        ),
        ("never", "", ImportStatus::Failed, "", "NOT_SET", None),
        // Outro telefone: a este não se pediu nada.
        ("serial", "OUTRO", ImportStatus::Failed, "", "NOT_SET", None),
        (
            "mute",
            "",
            ImportStatus::Failed,
            "set off",
            "REMOVED",
            Some(Off),
        ),
        // Bloqueou-se durante o backup: insiste-se até alguém o desbloquear.
        (
            "locks",
            "2",
            ImportStatus::Completed,
            "set backup off",
            "REMOVED",
            Some(Off),
        ),
        (
            "keep",
            "",
            ImportStatus::Completed,
            "set backup",
            "LEFT",
            Some(MaybeOn),
        ),
    ] {
        let plan = lab.plan_iphone_with(true).unwrap();
        assert!(plan.temporary_password);
        if !file.is_empty() {
            fs::write(phone.join(file), content).unwrap();
        }
        // Outro processo, para o telefone voltar a ler como se há de portar.
        let done = lab.extract(&plan);
        assert_eq!(done.status, status, "{file}");
        let asked = fs::read_to_string(phone.join("history")).unwrap_or_default();
        assert_eq!(asked.replace('\n', " "), history, "{file}");
        let shown = done.backup_password;
        assert_eq!(shown.as_ref().map(|it| it.state), state, "{file}");
        assert_eq!(encrypted.exists(), state == Some(MaybeOn), "{file}");
        if encrypted.exists() {
            let left = fs::read_to_string(&encrypted).unwrap();
            assert_eq!(shown.unwrap().password.expose(), left);
        }
        let last = format!("BACKUP_PASSWORD_{action}");
        let actions = lab.actions();
        let changed = actions
            .iter()
            .filter(|it| it.starts_with("BACKUP_PASSWORD"));
        assert!(
            changed.clone().any(|it| **it == last),
            "{file}: {actions:?}"
        );
        for name in [file, "history"] {
            let _ = fs::remove_file(phone.join(name));
        }
        lab.enter("eva", &phrase("eva"));
    }
    // Agora tem uma, e nem se propõe mudá-la.
    let refused = lab.plan_iphone_with(true);
    assert_eq!(refused.err(), Some(CommandErrorCode::InvalidImportDetails));
    fs::remove_file(&encrypted).unwrap();

    // Cancelar pára o backup, e não o que falta fazer ao telefone.
    fs::write(phone.join("files/zz"), vec![9; 60 << 20]).unwrap();
    let plan = lab.plan_iphone_with(true).unwrap();
    lab.start(&plan).unwrap();
    wait_until("the backup", || {
        phone.join("history").exists() && {
            fs::read_to_string(phone.join("history"))
                .unwrap()
                .ends_with("backup")
        }
    });
    lab.run(Command::CancelImport(lab.input())).unwrap();
    lab.wait();
    let done = lab.evidence().remove(0);
    assert_eq!(done.status, ImportStatus::Cancelled);
    assert_eq!(done.backup_password.unwrap().state, Off);
    assert!(!encrypted.exists());

    // Enquanto se insiste, alguém liga outro: a esse não se pede nada, nem que confie neste computador.
    fs::remove_file(phone.join("history")).unwrap();
    lab.enter("eva", &phrase("eva"));
    let plan = lab.plan_iphone_with(true).unwrap();
    let locks = phone.join("locks");
    fs::write(&locks, "1000").unwrap();
    lab.start(&plan).unwrap();
    wait_until("the first attempt", || {
        fs::read_to_string(&locks).is_ok_and(|left| left != "1000")
    });
    let away = lab.folder.join("away");
    fs::rename(&phone, &away).unwrap();
    thread::sleep(Duration::from_secs(2));
    fs::create_dir(&phone).unwrap();
    fs::write(phone.join("udid"), "00008030-FFFFFFFFFFFFFFFF").unwrap();
    wait_until("the other phone to be seen", || phone.join("key").exists());
    thread::sleep(Duration::from_secs(3));
    assert!(!phone.join("trusted").exists());
    fs::remove_dir_all(&phone).unwrap();
    fs::remove_file(away.join("locks")).unwrap();
    fs::rename(&away, &phone).unwrap();
    lab.wait();
    let done = lab.evidence().remove(0);
    assert_eq!(done.backup_password.unwrap().state, Off);
    assert!(!encrypted.exists());
}

/// O que ficou no iPhone, por a aplicação e o broker terem morrido a meio, tira-se depois. A outro não se pede nada.
#[test]
fn a_password_left_in_the_phone_is_removed_on_request() {
    let mut lab = Lab::new();
    let (phone, _) = lab.plug_iphone(false);
    fs::write(lab.folder.join("with-password"), "").unwrap();
    lab = lab.reopened_after(|lab| {
        lab.kill_at("both STAGING", false);
    });
    lab.settle();
    let session_id = lab.evidence()[0].session_id.clone();
    let state = |lab: &Lab| lab.evidence()[0].backup_password.as_ref().unwrap().state;
    assert_eq!(state(&lab), MaybeOn);
    let encrypted = phone.join("encrypted");
    assert!(encrypted.exists());
    let remove = |lab: &Lab| {
        let input = app_services::ImportInput {
            case_id: lab.input().case_id,
            session_id: session_id.clone(),
        };
        let done = lab.app.dispatch(Command::RemoveBackupPassword(input));
        done.map(|_| ()).map_err(|error| error.code)
    };

    let away = lab.folder.join("away");
    fs::rename(&phone, &away).unwrap();
    fs::create_dir(&phone).unwrap();
    fs::write(phone.join("udid"), "00008030-FFFFFFFFFFFFFFFF").unwrap();
    assert_eq!(remove(&lab), Err(CommandErrorCode::IphoneNotFound));
    assert!(phone.join("key").exists() && !phone.join("trusted").exists());
    fs::remove_dir_all(&phone).unwrap();
    fs::rename(&away, &phone).unwrap();

    // Não a deixa tirar, e depois deixa.
    fs::write(phone.join("keep"), "").unwrap();
    assert_eq!(remove(&lab), Err(CommandErrorCode::PasswordNotRemoved));
    assert_eq!(state(&lab), MaybeOn);
    fs::remove_file(phone.join("keep")).unwrap();
    assert_eq!(remove(&lab), Ok(()));
    assert_eq!(state(&lab), Off);
    assert!(!encrypted.exists());
    assert_eq!(lab.actions().last().unwrap(), "BACKUP_PASSWORD_REMOVED");

    // Outra vez, mas tiram-na no programa da Apple: não foi este que a tirou.
    lab = lab.reopened_after(|lab| {
        lab.kill_at("both STAGING", false);
    });
    lab.settle();
    let session_id = lab.evidence()[0].session_id.clone();
    fs::remove_file(&encrypted).unwrap();
    let input = app_services::ImportInput {
        case_id: lab.input().case_id,
        session_id,
    };
    lab.run(Command::RemoveBackupPassword(input)).unwrap();
    assert_eq!(state(&lab), Off);
    assert_eq!(lab.actions().last().unwrap(), "BACKUP_PASSWORD_ABSENT");
}

/// Cancelar fecha a extração, e o que já estava inteiro fica.
#[test]
fn an_iphone_can_be_cancelled() {
    let lab = Lab::new();
    let (phone, _) = lab.plug_iphone(false);
    fs::write(phone.join("files/zz"), vec![9; 60 << 20]).unwrap();
    let plan = lab.plan_iphone();
    lab.start(&plan).unwrap();
    let objects = lab.case_folder().join("objects");
    wait_until("the first objects", || !files(&objects).is_empty());
    lab.run(Command::CancelImport(lab.input())).unwrap();
    lab.wait();
    let done = lab.evidence().remove(0);
    assert_eq!(done.status, ImportStatus::Cancelled);
    assert_eq!(lab.parent(&done).outcome, "CANCELLED");
    assert!(lab.check_iphone(&phone, &done) >= 60);
}

/// REC-001: morto em cada passo, com ficheiros de que o caso ainda não sabia ou já sabia.
#[test]
fn an_iphone_killed_at_any_step_is_settled() {
    let mut lab = Lab::new();
    let (phone, _) = lab.plug_iphone(false);
    for step in [
        "JOURNAL",
        "STAGING",
        "WRITTEN",
        "HASHED",
        "MOVED",
        "VERIFIED",
        "COMMITTED",
    ] {
        for who in ["broker", "both"] {
            let at = format!("{who} {step}");
            lab = lab.reopened_after(|lab| {
                lab.kill_at(&at, false);
            });
            assert_eq!(lab.settle(), Some(0), "{at}");
            let import = lab.evidence().remove(0);
            let sealed = import.acquired;
            let expected = if sealed == 0 {
                ImportStatus::Failed
            } else {
                ImportStatus::Partial
            };
            assert_eq!(import.status, expected, "{at}");
            assert!(lab.parent(&import).evidence.is_none(), "{at}");
            assert!(files(&lab.case_folder().join("journal")).is_empty(), "{at}");
            let whole = matches!(step, "HASHED" | "MOVED" | "VERIFIED" | "COMMITTED");
            assert_eq!(sealed > 0, whole, "{at}: {sealed}");
            for item in lab.all_items(&import) {
                let Some(evidence) = item.evidence else {
                    continue;
                };
                let name = item.path.rsplit_once(&format!("{UDID}/")).unwrap().1;
                let content = fs::read(phone.join("files").join(name)).unwrap();
                assert_eq!(evidence.sha256.unwrap(), sha256(&content), "{at}");
            }
        }
    }
}
