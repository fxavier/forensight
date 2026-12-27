//! LIC-001 e LIC-002, com o relógio a fingir.

use components::licence::Licence;
use protocol::INGEST_FINISHED;

use super::{
    imports::{finished, item_ready, start},
    *,
};
use crate::command::LicenceStatus;

const SEED: [u8; 32] = [9; 32];
const DAY: Duration = Duration::from_secs(24 * 3600);
const REQUIRED: Option<CommandErrorCode> = Some(CommandErrorCode::LicenceRequired);

pub(super) fn public_key() -> String {
    components::public_key(&SEED)
}

/// À parte do que o produto usa: senão, bloquear mais um comando não se notava aqui.
const fn creates(command: &Command) -> bool {
    matches!(
        command,
        Command::CreateCase(_)
            | Command::SelectImportSource(_)
            | Command::SelectDevice
            | Command::PrepareImport(_)
            | Command::StartImport(_)
    )
}

impl App {
    fn licence(&self) -> LicenceStatus {
        self.core.status().licence.unwrap()
    }

    /// Mexe só no relógio que se pode acertar.
    fn set_clock(&self, change: impl FnOnce(OffsetDateTime) -> OffsetDateTime) {
        let mut now = lock(&self.clock.0);
        now.wall = change(now.wall);
    }

    /// Uma licença desta instalação, válida até ao fim do dia de daqui a `days`.
    fn issue(&self, seed: &[u8; 32], days: u32) -> String {
        let day = (self.clock.now().wall + DAY * days).date().to_string();
        let licence = Licence::issue(seed, "Polícia", &self.licence().installation, &day);
        serde_json::to_string(&licence.unwrap()).unwrap()
    }

    fn install(&self, text: &str) -> Option<CommandErrorCode> {
        let path = self.folder.path().join("licenca.json");
        fs::write(&path, text).unwrap();
        self.code(Command::InstallLicence(path))
    }

    /// O que cada comando que cria responde, antes de olhar para o que lhe deram.
    fn creations(&self, case_id: &str) -> Vec<Option<CommandErrorCode>> {
        let commands = every_command().into_iter();
        let mut codes: Vec<_> = commands
            .filter(creates)
            .flat_map(|command| {
                // Também antes de escolher um ficheiro.
                let checked = self.core.check(&command).err().map(|error| error.code);
                [checked, self.code(command)]
            })
            .collect();
        assert_eq!(codes.len(), 10);
        codes.push(self.code(start(case_id, "x")));
        codes
    }
}

/// LIC-001: ao fim de 30 dias, ou da licença, não se cria nada. O que existe continua a abrir.
#[test]
fn after_the_trial_nothing_new_is_created() {
    let app = App::new();
    assert_eq!(app.core.status().licence, None);
    drop(app);

    let (app, id) = App::with_case();
    let trial = app.licence();
    assert_eq!((trial.client, trial.days_left), (None, 30));
    assert_eq!(trial.clock_behind_ms, None);
    // Uma importação já começada acaba.
    assert_eq!(app.import(&id), None);

    app.advance(DAY * 30 - Duration::from_secs(1));
    app.enter("rui", PASSWORD);
    assert_eq!(app.licence().days_left, 1);
    assert!(app.creations(&id).iter().all(|code| *code != REQUIRED));
    app.advance(Duration::from_secs(1));
    assert_eq!(app.licence().days_left, 0);
    assert!(app.creations(&id).iter().all(|code| *code == REQUIRED));
    let (_, plan, _) = app.received();
    app.sealed(&item_ready(&plan, 0));
    app.event(INGEST_FINISHED, &finished(&plan));
    assert_eq!(app.evidence(&id)[0].acquired, 1);

    // Nenhum outro comando pede licença, seja qual for o estado.
    let app = app.restart();
    app.enter("rui", PASSWORD);
    let others = every_command()
        .into_iter()
        .filter(|command| !creates(command) && !matches!(command, Command::Logout | Command::Lock));
    for command in others {
        let shown = format!("{command:?}");
        assert_ne!(app.code(command), REQUIRED, "{shown}");
    }
    app.enter("rui", PASSWORD);
    assert_eq!(app.code(Command::GetCase(case(&id))), None);
    let session = app.evidence(&id)[0].session_id.clone();
    let outside = tempfile::tempdir().unwrap();
    app.export(&id, &[&session], outside.path());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 2);
    let verify = Command::VerifyEvidence(VerifyEvidenceInput {
        case_id: id.clone(),
        object_id: None,
    });
    assert_eq!(app.code(verify), None);

    // Com uma licença, volta tudo, até ela acabar.
    assert_eq!(app.install(&app.issue(&SEED, 365)), None);
    let licence = app.licence();
    assert_eq!(licence.client.as_deref(), Some("Polícia"));
    assert_eq!(licence.days_left, 366);
    let shorter = Some(CommandErrorCode::LicenceShorter);
    assert_eq!(app.install(&app.issue(&SEED, 40)), shorter);
    assert_eq!(app.licence(), licence);
    let (action, event) = app.audit().pop().unwrap();
    assert_eq!(action, action::LICENCE_INSTALLED);
    assert_eq!(event["payload"]["client"], "Polícia");
    assert!(app.creations(&id).iter().all(|code| *code != REQUIRED));
    let app = app.restart();
    assert_eq!(app.licence(), licence);
    app.advance(DAY * 366);
    app.enter("rui", PASSWORD);
    assert!(app.creations(&id).iter().all(|code| *code == REQUIRED));
    assert_eq!(app.licence().client.as_deref(), Some("Polícia"));
}

/// LIC-002: só serve a que foi assinada para esta instalação, e enquanto durar.
#[test]
fn an_altered_foreign_or_expired_licence_is_refused() {
    let app = App::logged_in();
    let before = app.licence();
    let good = app.issue(&SEED, 365);
    let other = App::logged_in();
    assert_ne!(other.licence().installation, before.installation);
    let invalid = Some(CommandErrorCode::InvalidLicence);
    for wrong in [
        "",
        "{}",
        &good.replace("Polícia", "Outra"),
        &app.issue(&[8; 32], 365),
        &" ".repeat(20_000),
    ] {
        assert_eq!(app.install(wrong), invalid, "{wrong}");
    }
    let folder = app.folder.path().to_owned();
    assert_eq!(app.code(Command::InstallLicence(folder)), invalid);
    let foreign = Some(CommandErrorCode::LicenceOfAnotherInstallation);
    assert_eq!(app.install(&other.issue(&SEED, 365)), foreign);
    let short = app.issue(&SEED, 0);
    app.advance(DAY);
    app.enter("ana", PASSWORD);
    let expired = Some(CommandErrorCode::LicenceExpired);
    assert_eq!(app.install(&short), expired);
    let unchanged = app.licence();
    assert_eq!(
        (unchanged.client, unchanged.ends_ms),
        (None, before.ends_ms)
    );
    assert!(
        !app.actions()
            .contains(&action::LICENCE_INSTALLED.to_owned())
    );

    // Uma licença mais curta do que o período experimental não o encurta.
    assert_eq!(app.install(&app.issue(&SEED, 3)), None);
    assert_eq!(app.licence().ends_ms, before.ends_ms);
    assert_eq!(app.install(&good), None);
}

/// LIC-002: atrasar o relógio não prolonga o prazo, nem com a aplicação fechada.
#[test]
fn setting_the_clock_back_does_not_extend_the_deadline() {
    let app = App::installed();
    app.advance(DAY * 29);
    app.core.tick();
    let ends = app.licence().ends_ms;
    let seen = app.clock.now().unix_ms();
    app.set_clock(|wall| wall - DAY * 200);
    let behind = app.licence();
    assert_eq!((behind.days_left, behind.ends_ms), (1, ends));
    assert_eq!(behind.clock_behind_ms, Some(seen));

    // Fechada e aberta outra vez. E o tempo com ela aberta conta.
    let app = app.restart();
    assert_eq!(app.licence(), behind);
    app.advance(DAY);
    assert_eq!(app.licence().days_left, 0);
    app.enter("ana", PASSWORD);
    app.core.close();
    let app = app.restart();
    assert_eq!(app.licence().days_left, 0);

    // Com a licença, o mesmo: uma que já passou não serve por se atrasar o relógio.
    app.enter("ana", PASSWORD);
    let old = app.issue(&SEED, 0);
    assert_eq!(app.install(&old), Some(CommandErrorCode::LicenceExpired));
}

/// Uma hora adiantada só por uns minutos também conta: é a mais tardia que se viu.
#[test]
fn a_clock_ahead_for_a_moment_is_noted() {
    let app = App::installed();
    app.set_clock(|wall| wall + DAY * 40);
    app.advance(EXPIRY_CHECK);
    app.core.tick();
    app.set_clock(|wall| wall - DAY * 40);
    assert_eq!(app.licence().days_left, 0);
    assert_eq!(app.restart().licence().days_left, 0);

    // Dentro da hora em que não se escreve no disco, conta na mesma até se fechar.
    let app = App::installed();
    app.set_clock(|wall| wall + DAY * 3);
    app.advance(EXPIRY_CHECK);
    app.core.tick();
    app.set_clock(|wall| wall + Duration::from_secs(1800));
    app.advance(EXPIRY_CHECK);
    app.core.tick();
    let seen = app.clock.now().unix_ms();
    app.set_clock(|wall| wall - DAY * 3);
    assert_eq!(app.licence().clock_behind_ms, Some(seen));
    app.core.close();
    assert_eq!(app.restart().licence().clock_behind_ms, Some(seen));
}

/// Só a primeira conta conta, e só a partir dela.
#[test]
fn the_trial_starts_with_the_first_account() {
    // Outra conta, criada com o relógio atrasado.
    let app = App::logged_in();
    app.set_clock(|wall| wall - DAY * 60);
    app.create("rui", Role::Examiner);
    app.set_clock(|wall| wall + DAY * 60);
    assert_eq!(app.restart().licence().days_left, 30);

    // Um relógio adiantado, que se acerta antes de criar a primeira.
    let app = App::new();
    app.set_clock(|wall| wall + DAY * 400);
    app.advance(EXPIRY_CHECK);
    app.core.tick();
    app.core.close();
    let app = app.restart();
    app.set_clock(|wall| wall - DAY * 400);
    app.core.dispatch(bootstrap("ana")).unwrap();
    assert_eq!(app.licence().days_left, 30);
    assert_eq!(app.licence().clock_behind_ms, None);
    assert_eq!(app.restart().licence().days_left, 30);
}
