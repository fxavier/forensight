//! Extrair um telefone Android falso, ligado por um cabo que não existe.

use app_services::{ArtifactKind, DeviceView, ImportSource, JobStatus, SearchInput};
use protocol::DeviceArea;

use super::*;

const SMS: &str = "\
Row: 0 _id=1, thread_id=1, address=+258841234567, date=1700000000000, date_sent=0, type=1, read=1, body=A polícia vem às 10
Row: 1 _id=2, thread_id=1, address=+258841234567, date=1700000100000, date_sent=0, type=2, read=1, body=duas\nlinhas
";
const CALLS: &str = "\
Row: 0 _id=1, number=+258841234567, date=1700000200000, duration=61, type=2, name=Ana
";
const CONTACTS: &str = "\
Row: 0 _id=1, contact_id=1, mimetype=vnd.android.cursor.item/name, display_name=Ana Sitoe, data1=Ana Sitoe
Row: 1 _id=2, contact_id=1, mimetype=vnd.android.cursor.item/phone_v2, display_name=Ana Sitoe, data1=84 123 4567
";
const ALL: [DeviceArea; 4] = DeviceArea::ALL;

impl Lab {
    /// Um telefone com mensagens, uma chamada, um contacto, uma fotografia e uma cópia do WhatsApp.
    pub(super) fn plug(&self) -> PathBuf {
        let phone = self.folder.join("phone");
        for (path, content) in [
            ("answers/sms", SMS.as_bytes()),
            ("answers/call_log+calls", CALLS.as_bytes()),
            ("answers/com.android.contacts+data", CONTACTS.as_bytes()),
            ("answers/mms", b"No result found.\n"),
            ("answers/mms+part", b"No result found.\n"),
            ("files/DCIM/1.jpg", &[7; 200_000]),
            ("files/WhatsApp/Databases/msgstore.db.crypt14", &[8; 90_000]),
        ] {
            let path = phone.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        phone
    }

    pub(super) fn select_device(&self) -> Result<(ImportSource, DeviceView), CommandErrorCode> {
        match self.app.dispatch(Command::SelectDevice) {
            Ok(Reply::ImportSource(source)) => {
                let device = source.device.clone().unwrap();
                Ok((source, device))
            }
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        }
    }

    pub(super) fn plan_device(&self, areas: &[DeviceArea]) -> ImportPlanView {
        let (source, _) = self.select_device().unwrap();
        let prepare = Command::PrepareImport(PrepareImportInput {
            case_id: self.case_id.clone(),
            selection_id: source.selection_id,
            source_description: "Telemóvel apreendido".to_owned(),
            purpose: String::new(),
            authorization_reference: String::new(),
            areas: areas.to_vec(),
            temporary_password: false,
        });
        match self.app.dispatch(prepare).unwrap() {
            Reply::ImportPlan(plan) => plan,
            other => panic!("unexpected {other:?}"),
        }
    }

    pub(super) fn extract(&self, plan: &ImportPlanView) -> ImportView {
        self.start(plan).unwrap();
        self.wait();
        self.evidence().remove(0)
    }
}

/// ACQ-001: do telefone até às conversas e ao pacote, sem nada pelo meio.
#[test]
fn a_phone_is_extracted_analysed_and_exported() {
    let lab = Lab::new();
    assert_eq!(
        lab.select_device().unwrap_err(),
        CommandErrorCode::DeviceNotFound
    );
    let phone = lab.plug();
    // Pergunta no ecrã, e alguém aceita.
    fs::write(phone.join("ask"), "").unwrap();
    let (_, seen) = lab.select_device().unwrap();
    assert_eq!(
        (&*seen.model, &*seen.android_version, &*seen.serial),
        ("Modelo 1", "13", "SERIE123")
    );
    assert_eq!(seen.clock_ms, Some(1_700_000_000_000));

    // Já está ligado, mas as horas voltam a ver-se.
    let (_, again) = lab.select_device().unwrap();
    assert_eq!(again.clock_ms, Some(1_700_000_010_000));

    let plan = lab.plan_device(&ALL);
    let done = lab.extract(&plan);
    let named = |name: &str| {
        let mut items = done.items.iter();
        items.find(|item| item.path.ends_with(name)).unwrap()
    };
    assert_eq!(done.status, ImportStatus::Completed, "{:?}", done.items);
    let hash = |name| named(name).evidence.clone().unwrap().sha256.unwrap();
    assert_eq!(hash("1.jpg"), sha256(&[7; 200_000]));
    assert_eq!(hash("msgstore.db.crypt14"), sha256(&[8; 90_000]));
    // O tamanho de uma resposta só se sabe depois.
    assert!(named("content://sms").size_bytes > 100);
    assert!(lab.actions().contains(&"IMPORT_CONFIRMED".to_owned()));

    lab.enter("rui", &phrase("rui"));
    let offered: Vec<_> = done.answers.iter().map(|answer| &*answer.path).collect();
    assert_eq!(offered, ANSWERS);
    for name in ANSWERS {
        lab.run(Command::StartProcessing(
            app_services::StartProcessingInput {
                case_id: lab.case_id.clone(),
                object_id: named(name).evidence.clone().unwrap().object_id,
                password: None,
                key_object_id: None,
            },
        ))
        .unwrap();
        lab.wait();
    }
    let jobs = lab.jobs();
    let texts = |job, kind| {
        let found = lab.artifacts(job, kind, false).into_iter();
        found.map(|one| one.text).collect::<Vec<_>>()
    };
    assert_eq!(
        texts(&jobs[1], ArtifactKind::Message),
        [
            Some("duas\nlinhas".to_owned()),
            Some("A polícia vem às 10".to_owned())
        ]
    );
    assert_eq!(texts(&jobs[0], ArtifactKind::Call).len(), 1);
    // O nome vem dos contactos do mesmo telefone.
    let search = Command::SearchArtifacts(SearchInput {
        case_id: lab.case_id.clone(),
        text: "policia".to_owned(),
        person: "ana sitoe".to_owned(),
        from_ms: None,
        until_ms: None,
        application: None,
        session_id: None,
        kind: None,
        lost: false,
        marked: false,
        include: Vec::new(),
        skip: 0,
    });
    let Ok(Reply::Search(found)) = lab.app.dispatch(search) else {
        panic!("no search");
    };
    assert_eq!(found.found.len(), 1);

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

const ANSWERS: [&str; 3] = [
    "content://com.android.contacts/data",
    "content://sms",
    "content://call_log/calls",
];

impl Lab {
    /// O que já se analisou, por ordem, e como acabou.
    fn analysed_so_far(&self) -> Vec<(String, JobStatus)> {
        let jobs = self.jobs().into_iter().rev();
        jobs.map(|job| (job.path, job.status)).collect()
    }

    fn started(&self) -> usize {
        let actions = self.actions().into_iter();
        actions
            .filter(|action| action == "ANALYSIS_STARTED")
            .count()
    }
}

/// Quem pode analisar não tem de o pedir. Uma extração demora mais do que a sessão a bloquear: o cofre
/// fechado não se abre para isto, e a análise espera por quem extraiu.
#[test]
fn what_a_phone_answered_is_analysed_when_who_extracted_it_is_back() {
    let lab = Lab::new();
    lab.plug();
    lab.enter("rui", &phrase("rui"));
    let plan = lab.plan_device(&ALL);
    lab.start(&plan).unwrap();
    lab.run(Command::Lock).unwrap();
    lab.wait();
    thread::sleep(Duration::from_secs(1));
    assert!(!lab.importing());

    // Outra pessoa não a faz começar em nome de quem saiu.
    lab.enter("eva", &phrase("eva"));
    thread::sleep(Duration::from_secs(1));
    assert_eq!((lab.analysed_so_far(), lab.started()), (Vec::new(), 0));

    lab.enter("rui", &phrase("rui"));
    let all = ANSWERS.map(|path| (path.to_owned(), JobStatus::Completed));
    wait_until("the analyses", || lab.analysed_so_far() == all);
    thread::sleep(Duration::from_secs(1));
    assert_eq!(lab.started(), 3);
    let nothing = lab.run(Command::AnalyseAnswers(lab.input()));
    assert_eq!(nothing, Err(CommandErrorCode::NothingToAnalyse));
}

/// Um operador extrai e não analisa. Quem analisa pede tudo de uma vez.
#[test]
fn who_may_not_analyse_leaves_the_answers_to_who_may() {
    let lab = Lab::new();
    lab.plug();
    lab.extract(&lab.plan_device(&ALL));
    thread::sleep(Duration::from_secs(1));
    assert_eq!(lab.started(), 0);
    let refused = lab.run(Command::AnalyseAnswers(lab.input()));
    assert_eq!(refused, Err(CommandErrorCode::Forbidden));
    lab.enter("rui", &phrase("rui"));
    lab.run(Command::AnalyseAnswers(lab.input())).unwrap();
    let all = ANSWERS.map(|path| (path.to_owned(), JobStatus::Completed));
    wait_until("the analyses", || lab.analysed_so_far() == all);
}

impl Lab {
    /// Quantos bytes o telefone envia até se ver o que há nele. Ao fim deles, o cabo sai.
    fn unplug_after_the_scan(&self, phone: &Path) -> usize {
        let (mut few, mut enough) = (0, 16_384);
        while few + 1 < enough {
            let bytes = usize::midpoint(few, enough);
            fs::write(phone.join("unplug"), bytes.to_string()).unwrap();
            self.replug();
            match self.select_device() {
                Ok(_) => enough = bytes,
                Err(CommandErrorCode::DeviceLost) => few = bytes,
                Err(other) => panic!("unexpected {other:?}"),
            }
        }
        fs::write(phone.join("unplug"), enough.to_string()).unwrap();
        self.replug();
        enough
    }

    /// O telefone larga-se ao sair da sessão, e volta a ligar-se de novo.
    fn replug(&self) {
        self.enter("eva", &phrase("eva"));
    }
}

/// ACQ-003: tirar o cabo a meio nunca parece um sucesso, e o que já estava selado fica.
#[test]
fn a_phone_unplugged_in_the_middle_is_never_a_success() {
    let lab = Lab::new();
    let phone = lab.plug();
    let scan = lab.unplug_after_the_scan(&phone);
    let mut sealed = Vec::new();
    for more in [500, 100_000, 280_000] {
        fs::write(phone.join("unplug"), (scan + more).to_string()).unwrap();
        lab.replug();
        let done = lab.extract(&lab.plan_device(&ALL));
        let lost = |item: &&app_services::ImportItemView| {
            item.reason_code.as_deref() == Some("DEVICE_UNAVAILABLE")
        };
        assert_ne!(done.status, ImportStatus::Completed, "{more}");
        assert_eq!(done.items.iter().filter(lost).count(), 1, "{more}");
        // O que falta fica por tentar, e não como se tivesse falhado.
        let untried = done
            .items
            .iter()
            .filter(|item| item.outcome == "NOT_ATTEMPTED");
        assert_eq!(
            untried.count() as u32 + 1,
            done.total - done.acquired,
            "{more}"
        );
        sealed.push(done.acquired);
    }
    assert!(sealed.is_sorted() && sealed[2] > sealed[0], "{sealed:?}");
    lab.enter("rui", &phrase("rui"));
    lab.verify(None);
    lab.wait();
    assert_eq!(lab.last_verification().0.failed, 0);
}

/// ACQ-002: se o cabo sair depois de confirmar, volta-se a ligar ao mesmo telefone, e só a ele.
#[test]
fn another_phone_on_the_same_cable_is_refused() {
    let lab = Lab::new();
    let phone = lab.plug();
    for other in [false, true] {
        lab.unplug_after_the_scan(&phone);
        let plan = lab.plan_device(&[DeviceArea::Records]);
        let areas = plan.device.clone().unwrap().areas.into_iter();
        let chosen: Vec<_> = areas.map(|area| area.chosen).collect();
        assert_eq!(chosen, [true, false, false, false]);
        fs::remove_file(phone.join("unplug")).unwrap();
        if other {
            fs::write(phone.join("serial"), "OUTRO").unwrap();
        }
        let done = lab.extract(&plan);
        let expected = if other {
            (0, ImportStatus::Failed)
        } else {
            (plan.files, ImportStatus::Completed)
        };
        assert_eq!((done.acquired, done.status), expected);
    }
}

/// O relatório diz que foi uma extração, de que telefone, e o que ficou nele por escolha.
#[test]
fn the_report_says_which_phone_and_what_stayed_in_it() {
    let lab = Lab::new();
    let users = "Users:\n\tUserInfo{0:Dono:c13} running\n\tUserInfo{10:Segredo:1030}\n";
    let phone = lab.plug();
    fs::write(phone.join("users"), users).unwrap();
    fs::create_dir(phone.join("files/Vazia")).unwrap();
    let plan = lab.plan_device(&[DeviceArea::Records, DeviceArea::Media]);
    let seen = plan.device.as_ref().unwrap();
    assert_eq!(seen.other_users, Some(1));
    let bare = seen.bare_folders.as_ref().unwrap();
    assert_eq!((bare.count, bare.paths.len()), (1, 1));
    // Uma pasta sem nada não é um problema.
    assert!(seen.areas.iter().all(|area| area.rejected == 0));
    let done = lab.extract(&plan);
    let bare = done.bare_folders.unwrap();
    assert_eq!(bare.paths, ["/storage/emulated/0/Vazia/"]);
    lab.enter("rui", &phrase("rui"));
    let input = ExportPackageInput {
        case_id: lab.case_id.clone(),
        kind: ExportKind::Report,
        session_ids: vec![done.session_id],
        custody_seq: lab.custody().total.into(),
        marks: 0,
        clear: false,
    };
    let exported = Command::ExportPackage(input, lab.folder.clone());
    let Ok(Reply::Exported(exported)) = lab.app.dispatch(exported) else {
        panic!("not exported");
    };
    let text = fs::read_to_string(lab.folder.join(&exported.file)).unwrap();
    assert!(text.contains(r#""sourceType":"ACQUISITION""#), "{text}");
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let events = report["custody"]["events"].as_array().unwrap().iter();
    let mut confirmed = events.filter(|event| event["payload"]["action"] == "IMPORT_CONFIRMED");
    // A mesma forma que o PDF lê.
    let plan = &confirmed.next().unwrap()["payload"]["detail"]["device"];
    assert_eq!(plan["device"]["serial"], "SERIE123");
    assert_eq!(plan["device"]["otherUsers"], 1);
    assert_eq!(plan["device"]["bareFolders"], 1);
    // Na custódia só o número: quais são está no plano, e no relatório.
    assert!(plan.get("bareFolderPaths").is_none());
    let bare = &report["imports"][0]["bareFolders"];
    assert_eq!(*bare, serde_json::json!(["/storage/emulated/0/Vazia/"]));
    // Só o número: o nome de um perfil é de quem o tem.
    assert!(!text.contains("Segredo"));
    assert!(plan["workstationClockMs"].is_i64());
    let left = plan["omitted"].as_array().unwrap().iter();
    let left: Vec<_> = left
        .map(|left| {
            (
                left["area"].as_str().unwrap(),
                left["files"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(left, [("WHATSAPP", 1)]);
}
