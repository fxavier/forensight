//! Período experimental e licença (ADR-024). Sem uma coisa nem outra não se cria nada de novo; o que
//! já existe continua a abrir, a verificar-se, a analisar-se e a exportar-se.

use std::time::Duration;

use components::licence::{Licence, MAX_LICENCE};
use serde_json::json;
use storage_sqlite::AppDb;

use super::{Core, Work, action, checkpoints::read_small, lock, millis, report};
use crate::{
    clock::Moment,
    command::{CommandError, CommandErrorCode, LicenceStatus},
};

const DAY: i64 = 24 * 3600 * 1000;
const TRIAL: i64 = 30 * DAY;
/// De quanto em quanto tempo se guarda a hora: é o que se perde se a aplicação for morta.
const KEEP_TIME: i64 = 3600 * 1000;
/// Uma diferença menor é o acerto normal de um relógio.
const CLOCK_BEHIND: i64 = DAY;

/// O que decide se se pode criar. Os tempos são milissegundos desde 1970.
#[derive(Debug, Clone)]
pub(super) struct Licensing {
    installation: String,
    /// `None` antes da primeira conta: os 30 dias ainda não começaram.
    trial_ends: Option<i64>,
    /// O cliente e o fim de uma licença desta instalação, mesmo que já tenha passado.
    licence: Option<(String, i64)>,
    /// A hora mais tardia que se viu, e quando foi, no relógio que não recua.
    seen: i64,
    seen_at: Duration,
    /// O que está na base.
    kept: i64,
}

impl Licensing {
    /// A hora que conta. Com o relógio atrasado, a última que se viu, mais o que passou desde então.
    fn now(&self, moment: Moment) -> i64 {
        let passed = millis(moment.monotonic.saturating_sub(self.seen_at));
        self.seen.saturating_add(passed).max(moment.unix_ms())
    }

    /// O fim do que durar mais, e o cliente se for a licença.
    fn end(&self) -> Option<(Option<&str>, i64)> {
        let licence = self.licence.as_ref();
        let licence = licence.map(|(client, ends)| (Some(client.as_str()), *ends));
        let trial = self.trial_ends.map(|ends| (None, ends));
        licence
            .into_iter()
            .chain(trial)
            .max_by_key(|(_, ends)| *ends)
    }

    fn is_valid(&self, moment: Moment) -> bool {
        let now = self.now(moment);
        self.end().is_some_and(|(_, ends)| now < ends)
    }

    pub(super) fn status(&self, moment: Moment) -> Option<LicenceStatus> {
        let (client, ends) = self.end()?;
        let now = self.now(moment);
        let left = ends.saturating_sub(now).max(0);
        Some(LicenceStatus {
            installation: self.installation.clone(),
            client: client.map(str::to_owned),
            ends_ms: ends,
            // Um dia começado conta: no último, falta 1.
            days_left: u32::try_from(left.saturating_add(DAY - 1) / DAY).unwrap_or(u32::MAX),
            clock_behind_ms: (now.saturating_sub(moment.unix_ms()) > CLOCK_BEHIND).then_some(now),
        })
    }
}

impl Core {
    /// Lê da base o que decide se se pode criar. Corre ao abrir a base, com a primeira conta e com
    /// uma licença nova.
    pub(super) fn load_licensing(&self, db: &AppDb) -> Result<(), CommandError> {
        let stored = db.installation()?;
        let moment = self.clock.now();
        let mut view = lock(&self.view);
        // Antes da primeira conta a hora não conta: ainda se pode acertar o relógio.
        let known = view.licensing.as_ref();
        let known = known.filter(|known| known.trial_ends.is_some());
        let known = known.map(|known| known.now(moment));
        let licence = stored.licence.as_deref();
        let licence = licence.and_then(|text| self.own_licence(text, &stored.id).ok());
        view.licensing = Some(Licensing {
            installation: stored.id,
            trial_ends: stored.started_at.map(|start| start.saturating_add(TRIAL)),
            licence: licence.map(|(licence, ends)| (licence.client().to_owned(), ends)),
            seen: known.unwrap_or(moment.unix_ms()).max(stored.latest_seen),
            seen_at: moment.monotonic,
            kept: stored.latest_seen,
        });
        Ok(())
    }

    /// Nota a hora mais tardia, e guarda-a se já passou o bastante desde a última vez ou se `closing`.
    pub(super) fn keep_time(&self, work: &mut Work, closing: bool) {
        let Some(db) = &mut work.db else { return };
        let mut view = lock(&self.view);
        let licensing = view.licensing.as_mut();
        let Some(licensing) = licensing.filter(|known| known.trial_ends.is_some()) else {
            return;
        };
        let moment = self.clock.now();
        let now = licensing.now(moment);
        (licensing.seen, licensing.seen_at) = (now, moment.monotonic);
        let since = now.saturating_sub(licensing.kept);
        if since < if closing { 1 } else { KEEP_TIME } {
            return;
        }
        // O ecrã não espera pelo disco.
        drop(view);
        match db.saw(now) {
            Ok(()) => {
                if let Some(licensing) = &mut lock(&self.view).licensing {
                    licensing.kept = now;
                }
            }
            Err(error) => report("latest time not kept", &error.into()),
        }
    }

    pub(super) fn require_licence(&self) -> Result<(), CommandError> {
        let view = lock(&self.view);
        let licensing = view.licensing.as_ref();
        if licensing.is_some_and(|licensing| licensing.is_valid(self.clock.now())) {
            Ok(())
        } else {
            Err(CommandErrorCode::LicenceRequired.into())
        }
    }

    /// Guarda a licença do ficheiro que se escolheu, já lido.
    pub(super) fn install_licence(&self, work: &mut Work, text: &str) -> Result<(), CommandError> {
        let db = self.db(&mut work.db)?;
        let (licence, ends) = self.own_licence(text, &db.installation()?.id)?;
        let moment = self.clock.now();
        let now = lock(&self.view)
            .licensing
            .as_ref()
            .map_or(moment.unix_ms(), |licensing| licensing.now(moment));
        if now >= ends {
            return Err(CommandErrorCode::LicenceExpired.into());
        }
        // Escolher por engano o ficheiro do ano passado não encurta o prazo.
        let current = lock(&self.view).licensing.as_ref().and_then(|licensing| {
            let (_, ends) = licensing.licence.as_ref()?;
            Some(*ends)
        });
        if current.is_some_and(|current| ends < current) {
            return Err(CommandErrorCode::LicenceShorter.into());
        }
        let session = self.session()?;
        let detail = json!({"client": licence.client(), "validUntil": licence.valid_until()});
        let event = self.event(
            Some(&session.user_id),
            action::LICENCE_INSTALLED,
            None,
            detail,
        )?;
        db.set_licence(text, &event)?;
        self.load_licensing(db)
    }

    /// A licença assinada em `text` e o seu fim, se for desta instalação.
    fn own_licence(&self, text: &str, installation: &str) -> Result<(Licence, i64), CommandError> {
        let invalid = CommandErrorCode::InvalidLicence;
        let key = self.licence_key.as_deref().ok_or(invalid)?;
        let licence = Licence::read(text, key).ok_or(invalid)?;
        if licence.installation() != installation {
            return Err(CommandErrorCode::LicenceOfAnotherInstallation.into());
        }
        let ends = licence.ends_ms().ok_or(invalid)?;
        Ok((licence, ends))
    }
}

/// O texto do ficheiro que se escolheu no diálogo.
pub(super) fn read(path: &std::path::Path) -> Result<String, CommandError> {
    read_small(path, MAX_LICENCE)
        .and_then(|content| String::from_utf8(content).ok())
        .ok_or(CommandErrorCode::InvalidLicence.into())
}
