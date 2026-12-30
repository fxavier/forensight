//! Importar um ficheiro ou uma pasta: escolher, planear, confirmar e registar o que o broker selou.
//!
//! O plano fica em memória até ser confirmado. O que o operador confirma é o hash do plano, que
//! cobre tudo o que o ecrã mostra: qualquer mudança dá outro hash, e o anterior deixa de servir.

use std::collections::HashSet;

use domain_acquisition::{ImportDetails, SessionStatus};
use domain_custody::canonical;
use protocol::{
    ANDROID_PROVIDER, BackupPassword, BackupPasswordChanged, CancelIngestRequest,
    CommitObjectRequest, DeviceArea, Event, ExecutionGrant, IMPORT_PROVIDER, INGEST_CANCEL,
    INGEST_FINISHED, INGEST_ITEM_FINISHED, INGEST_ITEMS_FOUND, INGEST_OBJECTS_READY,
    INGEST_PASSWORD, INGEST_PLAN_PART, INGEST_PROGRESS, INGEST_REFUSE, INGEST_START, IOS_PROVIDER,
    Id, ImportPlan, IngestFinished, IngestProgress, ItemFinished, ItemsFound, JOURNAL_PENDING,
    JOURNAL_RESUME, MAX_PLAN, OBJECT_COMMIT, OBJECT_VERIFIED, ObjectReady, ObjectsReady,
    PACKAGE_FINISHED, PARSE_FINISHED, PARSE_OUTPUT, Payload, PendingObjects, PendingRequest,
    PlanItem, PlanPartRequest, PlanVersion, ProviderId, ReasonCode, ResumeRequest, Secret, Sha256,
    StartIngestRequest, Timestamp, from_payload,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use storage_sqlite::{
    CaseCopy, CaseDb, CustodyEvent, ImportChange, ImportCounts, ImportItemRecord, ImportRecord,
    NewEvidence, NewImport, ObjectRecord, UserRecord,
};
use uuid::Uuid;

use super::{
    Core, Session, Work, action,
    analyses::{Analysis, Follow},
    bookmarks,
    cases::{change_error, custody_event, person},
    device, documents,
    files::{self, Span},
    lock,
    packages::Outgoing,
    report,
    scan::Source,
    verifications::{Check, incident_view},
};
use crate::{
    broker::RequestError,
    command::{
        Activity, ActivityKind, BackupPasswordState, BackupPasswordView, BackupSource,
        CommandError, CommandErrorCode, EvidenceView, ImportItemView, ImportItemsInput,
        ImportPlanView, ImportSource, ImportView, PrepareImportInput, ProblemView, RejectedItem,
        StartImportInput, VoidView,
    },
    keys::ask,
};

/// Prazo entre a confirmação e o arranque, que são imediatos.
const GRANT_LIFETIME: time::Duration = time::Duration::minutes(5);

/// Bytes de plano em cada mensagem. Num JSON dentro de outro, cada carácter ocupa no máximo o dobro.
pub(super) const PLAN_PART: usize = 256 * 1024;
/// Itens de cada vez no ecrã.
const ITEMS_PAGE: u32 = 50;
/// Recusas que o plano mostra. Todas ficam nele e, depois, na lista de evidência.
const REJECTED_SHOWN: usize = 100;

/// O que se escolheu no diálogo nativo. A interface só conhece o `id`.
pub(super) struct Selection {
    id: String,
    user_id: String,
    source: Source,
}

/// Um plano por confirmar.
pub(super) struct Draft {
    user_id: String,
    plan: ImportPlan,
    jcs: String,
    hash: Sha256,
}

/// O que se está a fazer no cofre. Uma coisa de cada vez.
pub(super) enum Job {
    /// `session_id` é o da importação.
    Import {
        /// Alguém pediu para parar.
        cancelled: bool,
        /// E o pedido ficou na custódia.
        cancel_recorded: bool,
        /// Não se conseguiu pôr no caso o que ia chegando: não se pode dar por acabada.
        unrecorded: bool,
    },
    /// Apurar o que uma interrupção deixou: `session_id` é o deste trabalho, e os objetos podem ser
    /// de várias importações.
    Recovery,
    Verification(Check),
    Export(Outgoing),
    Analysis(Box<Analysis>),
}

/// O trabalho que corre, para dizer a quem perguntar.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) kind: ActivityKind,
    pub(super) percent: u8,
    case_id: String,
    /// Quem é membro do caso: só a estes se diz qual é.
    members: Vec<String>,
    /// Ainda não começou: só se diz a quem o pediu, e com a sessão aberta, porque de outra maneira não começa.
    waiting: bool,
}

impl Shown {
    /// O próximo lote de `files`, que quem o pediu ainda espera.
    pub(super) fn waiting(case_id: &str, user_id: &str, files: &files::Files) -> Self {
        Self {
            kind: files.task.activity(),
            percent: files.percent(),
            case_id: case_id.to_owned(),
            members: vec![user_id.to_owned()],
            waiting: true,
        }
    }

    /// Alguém entrou no caso, ou saiu dele, com o trabalho a meio.
    pub(super) fn member(&mut self, case_id: &str, user_id: &str, member: bool) {
        if self.case_id == case_id {
            self.members.retain(|id| id != user_id);
            // O que ainda espera é só de quem o pediu.
            if member && !self.waiting {
                self.members.push(user_id.to_owned());
            }
        }
    }

    pub(super) fn to(&self, session: Option<&Session>) -> Option<Activity> {
        let member = session.filter(|session| self.members.contains(&session.user_id));
        if self.waiting && member.is_none_or(|session| session.locked) {
            return None;
        }
        Some(Activity {
            kind: self.kind,
            percent: self.percent,
            case_id: member.map(|_| self.case_id.clone()),
        })
    }
}

/// Um trabalho em curso. Mantém a base do caso aberta: a sessão da pessoa pode bloquear ou
/// acabar, e o que já foi confirmado prossegue.
pub(super) struct Running {
    pub(super) session_id: Id,
    pub(super) case_id: Id,
    pub(super) key_version: u32,
    pub(super) operator_id: String,
    pub(super) operator_name: String,
    pub(super) job: Job,
    pub(super) file: CaseDb,
}

impl Running {
    pub(super) fn is_for(&self, case_id: &str) -> bool {
        String::from(self.case_id) == case_id
    }

    /// Que parte é do que se pediu, se se pediu mais do que cabe num trabalho.
    fn span(&self) -> Option<Span> {
        match &self.job {
            Job::Analysis(analysis) => analysis.files.map(|(_, span)| span),
            _ => None,
        }
    }

    /// Se o caso está a receber evidência.
    pub(super) fn seals_in(&self, case_id: &str) -> bool {
        self.is_for(case_id) && matches!(self.job, Job::Import { .. } | Job::Recovery)
    }

    /// Se escreve neste caso o que ele só recebe aberto.
    pub(super) fn writes_in(&self, case_id: &str) -> bool {
        self.seals_in(case_id) || (self.is_for(case_id) && matches!(self.job, Job::Analysis(_)))
    }

    /// Se é este caso que se está a verificar.
    pub(super) fn verifies(&self, case_id: &str) -> bool {
        self.is_for(case_id) && matches!(self.job, Job::Verification(_))
    }

    /// Se é deste caso o pacote que está a sair.
    pub(super) fn exports(&self, case_id: &str) -> bool {
        self.is_for(case_id) && matches!(self.job, Job::Export(_))
    }

    /// Se um resultado desta importação é deste trabalho.
    fn expects(&self, session_id: Id) -> bool {
        match self.job {
            Job::Import { .. } => self.session_id == session_id,
            Job::Recovery => true,
            Job::Verification(_) | Job::Export(_) | Job::Analysis(_) => false,
        }
    }

    const fn kind(&self) -> ActivityKind {
        match self.job {
            Job::Import { .. } => ActivityKind::Import,
            Job::Recovery => ActivityKind::Recovery,
            Job::Verification(_) => ActivityKind::Verification,
            Job::Export(_) => ActivityKind::Export,
            Job::Analysis(_) => ActivityKind::Analysis,
        }
    }
}

impl Core {
    /// Guarda o que a pessoa escolheu.
    pub(super) fn select_import_source(
        &self,
        work: &mut Work,
        user_id: String,
        source: Source,
    ) -> Result<ImportSource, CommandError> {
        // Percorrer uma pasta demora: entretanto pode ter entrado outra pessoa.
        if self.session()?.user_id != user_id {
            return Err(CommandErrorCode::NotAuthenticated.into());
        }
        let selection = Selection {
            id: Uuid::new_v4().to_string(),
            user_id,
            source,
        };
        let items = &selection.source.items;
        let (files, size_bytes) = readable(items);
        let device = selection.source.device.as_ref();
        let source = ImportSource {
            selection_id: selection.id.clone(),
            name: selection.source.name.clone(),
            files,
            size_bytes,
            device: device.map(|device| device::view(device, items, &DeviceArea::ALL)),
        };
        // Um plano feito com outra escolha deixa de poder ser confirmado.
        work.draft = None;
        work.selection = Some(selection);
        Ok(source)
    }

    pub(super) fn prepare_import(
        &self,
        work: &mut Work,
        input: &PrepareImportInput,
    ) -> Result<ImportPlanView, CommandError> {
        work.draft = None;
        let user_id = self.session()?.user_id;
        let details = ImportDetails::parse(
            &input.source_description,
            &input.purpose,
            &input.authorization_reference,
        )
        .ok_or(CommandErrorCode::InvalidImportDetails)?;
        let selection = work
            .selection
            .as_ref()
            .filter(|chosen| chosen.id == input.selection_id && chosen.user_id == user_id)
            .ok_or(CommandErrorCode::PlanChanged)?;
        let source = &selection.source;
        // Só um Android se escolhe por partes.
        let provider = match &source.device {
            Some(device) if device.info.iphone.is_some() => IOS_PROVIDER,
            Some(_) => ANDROID_PROVIDER,
            None => IMPORT_PROVIDER,
        };
        if (provider == ANDROID_PROVIDER) == input.areas.is_empty() {
            return Err(CommandErrorCode::InvalidImportDetails.into());
        }
        // Uma que alguém já tenha posto nunca se muda, nem quando não se sabe se há.
        let iphone = source.device.as_ref();
        let iphone = iphone.and_then(|device| device.info.iphone.as_ref());
        let none_yet = iphone.is_some_and(|iphone| iphone.encrypts_backup == Some(false));
        if input.temporary_password && !none_yet {
            return Err(CommandErrorCode::InvalidImportDetails.into());
        }
        let (items, device) = match &source.device {
            Some(device) => {
                let (items, mut plan) = device::choose(device, &source.items, &input.areas);
                plan.temporary_password = input.temporary_password;
                (items, Some(plan))
            }
            None => (source.items.clone(), None),
        };
        if readable(&items).0 == 0 {
            return Err(CommandErrorCode::SourceNotUsable.into());
        }
        let shown = source.device.as_ref();
        let shown = shown.map(|device| device::view(device, &source.items, &input.areas));
        let db = self.db(&mut work.db)?;
        // Confirma que é membro; se o caso está aberto decide-se ao confirmar.
        self.open_case(db, &input.case_id)?;
        let plan = ImportPlan {
            plan_version: PlanVersion::V1,
            case_id: parse_id(&input.case_id)?,
            session_id: new_id()?,
            provider_id: ProviderId::try_from(provider.to_owned()).map_err(internal)?,
            provider_version: env!("CARGO_PKG_VERSION").to_owned(),
            source_path: source.path.clone(),
            source_description: details.source_description,
            purpose: details.purpose,
            authorization_reference: details.authorization_reference,
            device,
            items,
        };
        let jcs = to_canonical(&plan)?;
        if jcs.len() > MAX_PLAN {
            return Err(CommandErrorCode::TooManyFiles.into());
        }
        let hash = Sha256::of(jcs.as_bytes());
        let (files, size_bytes) = readable(&plan.items);
        let groups: HashSet<Id> = plan.items.iter().filter_map(|item| item.group_id).collect();
        let rejected = plan.items.iter().filter_map(|item| {
            Some(RejectedItem {
                path: item.path.clone(),
                reason_code: item.rejected?.as_str(),
            })
        });
        let view = ImportPlanView {
            plan_hash: hash.as_str().to_owned(),
            temporary_password: input.temporary_password,
            path: plan.source_path.clone(),
            files,
            size_bytes,
            groups: count(groups.len()),
            rejected: count(plan.items.len()).saturating_sub(files),
            rejected_items: rejected.take(REJECTED_SHOWN).collect(),
            source_description: plan.source_description.clone(),
            purpose: plan.purpose.clone(),
            authorization_reference: plan.authorization_reference.clone(),
            device: shown,
        };
        work.draft = Some(Draft {
            user_id,
            plan,
            jcs,
            hash,
        });
        Ok(view)
    }

    /// Confirma o plano com este hash e começa. Não espera pelo fim.
    pub(super) fn start_import(
        &self,
        work: &mut Work,
        input: &StartImportInput,
    ) -> Result<(), CommandError> {
        if work.running.is_some() {
            return Err(CommandErrorCode::ImportRunning.into());
        }
        drop(self.phone()?);
        let user_id = self.session()?.user_id;
        let case_id = parse_id(&input.case_id)?;
        // Um plano só se confirma uma vez, mesmo que a tentativa falhe.
        let draft = work
            .draft
            .take_if(|draft| {
                draft.hash.as_str() == input.plan_hash
                    && draft.user_id == user_id
                    && draft.plan.case_id == case_id
            })
            .ok_or(CommandErrorCode::PlanChanged)?;
        // Os identificadores dos itens são da escolha, e não se repetem noutra sessão.
        work.selection = None;
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let users = db.users()?;
        let operator = users.iter().find(|user| user.id == user_id);
        let operator = operator.ok_or(CommandErrorCode::AccountChanged)?;

        let expires_at = self.clock.now().wall + GRANT_LIFETIME;
        let expires_at = expires_at
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(internal)?;
        let grant = ExecutionGrant {
            grant_id: Id::random(),
            session_id: draft.plan.session_id,
            case_id,
            plan_hash: draft.hash.clone(),
            provider_id: draft.plan.provider_id.clone(),
            device_ref: draft
                .plan
                .device
                .as_ref()
                .map(|plan| plan.device.reference()),
            expires_at: Timestamp::try_from(expires_at.clone()).map_err(internal)?,
        };
        let grant_hash = Sha256::of(to_canonical(&grant)?.as_bytes());
        let mut running = Running {
            session_id: draft.plan.session_id,
            case_id,
            key_version: case.copy.key_version,
            operator_id: user_id,
            operator_name: person(operator),
            job: Job::Import {
                cancelled: false,
                cancel_recorded: false,
                unrecorded: false,
            },
            file: case.file,
        };
        let device = draft.plan.device.as_ref();
        let password = device.is_some_and(|plan| plan.temporary_password);
        let password = password.then(temporary_password);
        // Fica no caso antes de o telefone a ter.
        let stored = password.as_ref();
        self.confirm(&mut running, &draft, &grant_hash, &expires_at, stored)?;

        let request = StartIngestRequest {
            grant,
            case_key_version: case.copy.key_version,
            wrapped_key: case.copy.wrapped_key,
            backup_password: password,
        };
        let session_id = String::from(running.session_id);
        let started = self
            .send_plan(running.session_id, &draft.jcs)
            .and_then(|()| ask(&*self.broker, INGEST_START, &request).map(|_: Payload| ()));
        if let Err(error) = started {
            // Uma recusa é um resultado; sem resposta, não se sabe o que o broker fez.
            let status = match error {
                RequestError::Refused(_) | RequestError::Malformed => SessionStatus::Failed,
                RequestError::Unavailable | RequestError::TimedOut => SessionStatus::Interrupted,
            };
            if status == SessionStatus::Failed && request.backup_password.is_some() {
                // O broker nem começou.
                self.password_changed(&mut running, BackupPassword::NotSet);
            }
            if error == RequestError::TimedOut {
                // Pode tê-la começado: só um processo novo garante que não continua às escondidas.
                self.broker.replace();
            }
            self.finish(&mut running, status);
            return Err(error.into());
        }
        // Só depois de o broker aceitar. Os eventos dele esperam por `work`, que está ocupado.
        let detail = json!({"sessionId": session_id});
        let change = ImportChange::Started {
            session_id: &session_id,
        };
        let recorded = self.record(&mut running, None, action::IMPORT_STARTED, &change, detail);
        if let Err(error) = recorded {
            report("import start not recorded", &error);
        }
        self.begin(work, running);
        Ok(())
    }

    pub(super) fn begin(&self, work: &mut Work, running: Running) {
        let members = running.file.members().unwrap_or_else(|error| {
            report("members not listed", &change_error(error));
            Vec::new()
        });
        lock(&self.view).activity = Some(Shown {
            kind: running.kind(),
            percent: 0,
            case_id: String::from(running.case_id),
            members,
            waiting: false,
        });
        work.running = Some(running);
    }

    /// Em partes: por inteiro, o plano de uma pasta não cabe numa mensagem.
    pub(super) fn send_plan(&self, session_id: Id, jcs: &str) -> Result<(), RequestError> {
        let mut offset = 0;
        while let Some(rest) = jcs.get(offset..).filter(|rest| !rest.is_empty()) {
            let (text, _) = rest.split_at(rest.floor_char_boundary(PLAN_PART));
            let part = PlanPartRequest {
                session_id,
                offset,
                text: text.to_owned(),
            };
            let _: Payload = ask(&*self.broker, INGEST_PLAN_PART, &part)?;
            offset += text.len();
        }
        Ok(())
    }

    /// Manda parar a importação deste caso. O que já está selado fica, e o que falta fica por
    /// tentar. Se já acabou, não há nada a fazer.
    pub(super) fn cancel_import(&self, work: &mut Work, case_id: &str) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        // Confirma que é membro.
        self.open_case(db, case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let running = work.running.as_mut();
        let Some(running) = running.filter(|running| running.seals_in(case_id)) else {
            return Ok(());
        };
        // Apurar não se cancela: só confirma o que já está selado.
        let Job::Import {
            cancelled,
            cancel_recorded,
            ..
        } = &mut running.job
        else {
            return Err(CommandErrorCode::ImportRunning.into());
        };
        *cancelled = true;
        let mut recorded = Ok(());
        if !*cancel_recorded {
            let session_id = String::from(running.session_id);
            let change = ImportChange::Cancelling {
                session_id: &session_id,
            };
            let detail = json!({"sessionId": session_id});
            // Pode não ser quem a começou.
            let actor = Some((user_id, person(user)));
            let action = action::IMPORT_CANCEL_REQUESTED;
            // Se não se conseguir registar, pára-se na mesma, e diz-se. O pedido seguinte regista-se.
            recorded = self.record(running, actor, action, &change, detail);
            if let Job::Import {
                cancel_recorded, ..
            } = &mut running.job
            {
                *cancel_recorded = recorded.is_ok();
            }
        }
        let session_id = running.session_id;
        let request = CancelIngestRequest { session_id };
        let _: Payload = ask(&*self.broker, INGEST_CANCEL, &request)?;
        recorded
    }

    fn confirm(
        &self,
        running: &mut Running,
        draft: &Draft,
        grant_hash: &Sha256,
        expires_at: &str,
        password: Option<&Secret>,
    ) -> Result<(), CommandError> {
        let plan = &draft.plan;
        let items = plan
            .items
            .iter()
            .map(|item| Ok((String::from(item.plan_item_id), to_canonical(item)?)))
            .collect::<Result<Vec<_>, CommandError>>()?;
        let mut detail = json!({
            "sessionId": plan.session_id,
            "planHash": draft.hash,
            "grantHash": grant_hash,
            "clearance": "CONFIRMED",
            "thirdPartyApproval": false,
            "items": items.len(),
            "sourceDescription": plan.source_description,
            "purpose": plan.purpose,
            "authorizationReference": plan.authorization_reference,
        });
        if let Some(device) = &plan.device {
            // Podem ser milhares: ficam no plano, que o hash prende, e aqui só o número.
            detail["device"] = json!(protocol::DevicePlan {
                bare_folder_paths: Vec::new(),
                ..device.clone()
            });
        }
        let change = ImportChange::Confirmed(NewImport {
            session_id: &String::from(plan.session_id),
            plan_id: &Uuid::now_v7().to_string(),
            clearance_id: &Uuid::now_v7().to_string(),
            source_description: &plan.source_description,
            purpose: plan.purpose.as_deref(),
            authorization_reference: plan.authorization_reference.as_deref(),
            plan_jcs: &draft.jcs,
            plan_hash: draft.hash.as_str(),
            provider_id: plan.provider_id.as_str(),
            provider_version: &plan.provider_version,
            items: &items,
            grant_hash: grant_hash.as_str(),
            expires_at,
            backup_password: password.map(Secret::expose),
        });
        self.record(running, None, action::IMPORT_CONFIRMED, &change, detail)
    }

    /// Regista o que o broker diz de uma importação. Devolve depois de estar no disco.
    pub fn ingest_event(&self, event: Event) {
        let mut work = lock(&self.work);
        let kind = event.message_type.as_str().to_owned();
        if let Err(error) = self.apply(&mut work, &kind, event.payload) {
            // O journal do cofre continua aberto: o objeto não se perde.
            report("import result not recorded", &error);
        }
    }

    fn apply(&self, work: &mut Work, kind: &str, payload: Payload) -> Result<(), CommandError> {
        // Um evento de uma sessão que já foi dada como interrompida não muda nada.
        let Some(running) = &mut work.running else {
            return Ok(());
        };
        match kind {
            INGEST_OBJECTS_READY => {
                let ObjectsReady { mut objects } = parse(payload)?;
                objects.retain(|ready| running.expects(ready.session_id));
                self.seal(running, &objects)?;
            }
            INGEST_ITEMS_FOUND => {
                let found: ItemsFound = parse(payload)?;
                if running.expects(found.session_id)
                    && let Err(error) = self.items_found(running, &found)
                {
                    // O broker espera por isto para os selar: assim não os sela, e pára. Se se seguisse em frente, a
                    // extração podia parecer completa sem eles.
                    if let Job::Import { unrecorded, .. } = &mut running.job {
                        *unrecorded = true;
                    }
                    let session_id = running.session_id;
                    let request = CancelIngestRequest { session_id };
                    let _: Payload = ask(&*self.broker, INGEST_REFUSE, &request)?;
                    return Err(error);
                }
            }
            INGEST_PASSWORD => {
                let changed: BackupPasswordChanged = parse(payload)?;
                if running.expects(changed.session_id) {
                    self.password_changed(running, changed.state);
                }
            }
            INGEST_ITEM_FINISHED => {
                let item: ItemFinished = parse(payload)?;
                if running.expects(item.session_id) {
                    self.item_failed(running, &item)?;
                }
            }
            OBJECT_VERIFIED => self.object_verified(running, &parse(payload)?)?,
            PARSE_OUTPUT => self.parse_output(running, &parse(payload)?),
            PARSE_FINISHED => Self::parse_finished(running, &parse(payload)?),
            PACKAGE_FINISHED => Self::package_finished(running, parse(payload)?),
            INGEST_PROGRESS => {
                let progress: IngestProgress = parse(payload)?;
                if progress.session_id == running.session_id
                    && let Some(shown) = &mut lock(&self.view).activity
                {
                    shown.percent = percentage(&progress, running.span());
                }
            }
            INGEST_FINISHED => {
                let IngestFinished { session_id } = parse(payload)?;
                if session_id == running.session_id
                    && let Some(running) = work.running.take()
                {
                    let case_id = String::from(running.case_id);
                    let ended = self.ended(work, running);
                    // Pode haver mais mensagens ou documentos.
                    work.indexing = Some(super::index::Indexing::new(case_id));
                    self.rest(work);
                    ended?;
                }
            }
            _ => return Err(CommandErrorCode::InternalError.into()),
        }
        Ok(())
    }

    /// Regista de uma vez os objetos de um lote, cada um com o seu evento. Esperar pelo disco por cada um demoraria
    /// tanto como selá-los um a um.
    fn seal(&self, running: &mut Running, ready: &[ObjectReady]) -> Result<(), CommandError> {
        if ready.is_empty() {
            return Ok(());
        }
        let ids = |ready: &ObjectReady| {
            [ready.session_id, ready.plan_item_id, ready.object_id].map(String::from)
        };
        let ids: Vec<_> = ready.iter().map(ids).collect();
        let mut changes = Vec::with_capacity(ready.len());
        for (ready, [session, item, object]) in ready.iter().zip(&ids) {
            let detail = json!({
                "sessionId": session,
                "planItemId": item,
                "objectId": object,
                "sha256": ready.sha256,
                "sizeBytes": ready.size_bytes,
                "keyVersion": running.key_version,
            });
            let detail = recovered(running, detail);
            let event = self.custody_event(running, None, action::EVIDENCE_SEALED, detail)?;
            let evidence = NewEvidence {
                object_id: object,
                session_id: session,
                plan_item_id: item,
                key_version: running.key_version,
                sealed: Some((ready.sha256.as_str(), ready.size_bytes)),
            };
            changes.push((ImportChange::Sealed(evidence), event));
        }
        let recorded = running.file.change_imports(&changes);
        recorded.map_err(change_error)?;
        let objects = ready.iter().map(|ready| ready.object_id).collect();
        self.commit(running.case_id, objects);
        Ok(())
    }

    /// Põe no caso os ficheiros de que só se soube ao recebê-los. Na custódia ficam quantos são, e o hash da lista.
    fn items_found(&self, running: &mut Running, found: &ItemsFound) -> Result<(), CommandError> {
        let session = String::from(found.session_id);
        let mut list = Vec::with_capacity(found.items.len());
        let mut items = Vec::with_capacity(found.items.len());
        for file in &found.items {
            let descriptor = json!({
                "planItemId": file.plan_item_id,
                "path": file.path,
                "sizeBytes": file.size_bytes,
                "foundIn": found.plan_item_id,
            });
            items.push((
                String::from(file.plan_item_id),
                canonical(&descriptor).map_err(internal)?,
            ));
            list.push(descriptor);
        }
        let list = canonical(&list.into()).map_err(internal)?;
        let detail = json!({
            "sessionId": session,
            "planItemId": found.plan_item_id,
            "items": items.len(),
            "itemsHash": Sha256::of(list.as_bytes()),
        });
        let change = ImportChange::Found {
            session_id: &session,
            items: &items,
        };
        self.record(running, None, action::IMPORT_ITEMS_FOUND, &change, detail)
    }

    /// Se não se conseguir registar, fica como estava: que pode ter ficado no telefone.
    fn password_changed(&self, running: &mut Running, state: BackupPassword) {
        let session = String::from(running.session_id);
        let action = match state {
            BackupPassword::Set => action::BACKUP_PASSWORD_SET,
            BackupPassword::NotSet => action::BACKUP_PASSWORD_NOT_SET,
            BackupPassword::Removed => action::BACKUP_PASSWORD_REMOVED,
            BackupPassword::Left => action::BACKUP_PASSWORD_LEFT,
        };
        let change = ImportChange::BackupPassword {
            session_id: &session,
            state: state.as_str(),
        };
        let detail = json!({"sessionId": session});
        if let Err(error) = self.record(running, None, action, &change, detail) {
            report("backup password not recorded", &error);
        }
    }

    fn item_failed(&self, running: &mut Running, item: &ItemFinished) -> Result<(), CommandError> {
        let [session, id] = [item.session_id, item.plan_item_id].map(String::from);
        let object = item.quarantined_object_id.map(String::from);
        let reason = item.reason_code.as_str();
        let detail = json!({
            "sessionId": session,
            "planItemId": id,
            "reasonCode": reason,
            "quarantinedObjectId": object,
        });
        let detail = recovered(running, detail);
        let change = ImportChange::ItemFailed {
            plan_item_id: &id,
            outcome: match item.reason_code {
                ReasonCode::PermissionDenied => "PERMISSION_DENIED",
                ReasonCode::SourceNotFound => "NOT_AVAILABLE",
                ReasonCode::Cancelled => "CANCELLED",
                _ => "FAILED",
            },
            reason_code: reason,
            quarantined: object.as_deref().map(|object_id| NewEvidence {
                object_id,
                session_id: &session,
                plan_item_id: &id,
                key_version: running.key_version,
                sealed: None,
            }),
        };
        self.record(running, None, action::IMPORT_ITEM_FAILED, &change, detail)?;
        if let Some(object) = item.quarantined_object_id {
            self.commit(running.case_id, vec![object]);
        }
        Ok(())
    }

    /// Diz ao broker que o resultado destes já está no caso. Se falhar, o journal fica aberto e apura-se
    /// depois: os objetos já estão registados.
    fn commit(&self, case_id: Id, object_ids: Vec<Id>) -> bool {
        let request = CommitObjectRequest {
            case_id,
            object_ids,
        };
        let done = ask(&*self.broker, OBJECT_COMMIT, &request).map(|_: Payload| ());
        done.map_err(|error| report("object not committed", &error.into()))
            .is_ok()
    }

    /// Um trabalho chegou ao fim: guarda-se como acabou, e o que se lhe segue.
    fn ended(&self, work: &mut Work, mut running: Running) -> Result<(), CommandError> {
        match running.job {
            // Agora só sobra o que não se conseguiu ler.
            Job::Recovery => self.sweep(&mut running).map(|_| ())?,
            Job::Verification(_) => self.verification_ended(work, &mut running)?,
            Job::Export(_) => self.export_ended(&mut running),
            Job::Analysis(_) => {
                let ended = self.analysis_ended(&mut running);
                files::batch_ended(work, &running, ended.err());
            }
            Job::Import {
                cancelled,
                unrecorded,
                ..
            } => {
                let counts = running
                    .file
                    .import_counts(&String::from(running.session_id));
                // Sem se saber o que ficou, não se diz que acabou.
                let counts = counts.ok().filter(|_| !unrecorded);
                let status = counts.map_or(SessionStatus::Interrupted, |counts| {
                    let cancelled = cancelled && counts.stopped > 0;
                    SessionStatus::finished(counts.acquired, counts.total, cancelled)
                });
                self.finish(&mut running, status);
                self.sign_after(&mut running.file, &String::from(running.case_id));
                let ended = matches!(status, SessionStatus::Completed | SessionStatus::Partial);
                if ended && !cancelled {
                    work.follow.extend(Follow::after(&running));
                }
            }
        }
        Ok(())
    }

    /// Já nada corre: o ecrã deixa de o dizer, a não ser que falte identificar ficheiros a quem está na sessão.
    pub(super) fn rest(&self, work: &Work) {
        if work.running.is_some() {
            return;
        }
        let user_id = self.session().ok().map(|session| session.user_id);
        let mut waiting = work.follow.iter();
        let waiting = waiting.find_map(|follow| follow.waiting(user_id.as_deref()?));
        lock(&self.view).activity = waiting;
    }

    /// O broker morreu ou a aplicação vai fechar: o que faltava fica por apurar, ou por verificar.
    pub(super) fn interrupt_import(&self, work: &mut Work) {
        work.attempted.clear();
        work.follow.clear();
        let running = work.running.take();
        self.rest(work);
        if let Some(mut running) = running {
            match running.job {
                Job::Import { .. } => self.finish(&mut running, SessionStatus::Interrupted),
                Job::Recovery => {}
                Job::Export(_) => self.export_ended(&mut running),
                Job::Analysis(_) => {
                    // Já ficou na custódia, e nada se segue.
                    let _ = self.analysis_ended(&mut running);
                }
                Job::Verification(_) => {
                    if let Err(error) = self.verification_ended(work, &mut running) {
                        report("verification end not recorded", &error);
                    }
                }
            }
        }
    }

    /// Apura o que ficou por confirmar no cofre deste caso, depois de uma interrupção. O que obriga
    /// a reler objetos continua depois de devolver, como uma importação. Devolve quantos ficaram por
    /// apurar, que nada apaga, ou `None` se há outro trabalho a correr e nem se pôde ver.
    ///
    /// Precisa da chave do caso, por isso só acontece quando um membro o abre.
    pub(super) fn recover_imports(
        &self,
        work: &mut Work,
        case_id: &str,
        file: CaseDb,
        copy: &CaseCopy,
        opened_by: &UserRecord,
    ) -> Result<Option<u32>, CommandError> {
        // Neste caso, o que está aberto no cofre é o que está a ser importado.
        if work.running.is_some() {
            return Ok(None);
        }
        let mut running = Running {
            session_id: Id::random(),
            case_id: parse_id(case_id)?,
            key_version: copy.key_version,
            operator_id: opened_by.id.clone(),
            operator_name: person(opened_by),
            job: Job::Recovery,
            file,
        };
        let Left {
            mut complete,
            unknown,
        } = self.sweep(&mut running)?;
        let found = complete.len();
        // Uma vez por processo: um disco que não deixa ler não pode prender o caso em tentativas.
        complete.retain(|object| !work.attempted.contains(object));
        let unresolved = unknown.saturating_add(count(found.saturating_sub(complete.len())));
        if complete.is_empty() {
            return Ok(Some(unresolved));
        }
        work.attempted.extend(&complete);
        let request = ResumeRequest {
            resume_id: running.session_id,
            case_id: running.case_id,
            case_key_version: copy.key_version,
            wrapped_key: copy.wrapped_key.clone(),
            object_ids: complete,
        };
        let started = ask(&*self.broker, JOURNAL_RESUME, &request).map(|_: Payload| ());
        if started == Err(RequestError::TimedOut) {
            // Pode ter começado: só um processo novo garante que não continua às escondidas.
            self.broker.replace();
        }
        started?;
        self.begin(work, running);
        Ok(Some(unresolved))
    }

    /// Compara o cofre com o caso. Fecha o que já está registado, dá por interrompido o que ficou
    /// incompleto, e fecha as importações de que não falte apurar nada.
    fn sweep(&self, running: &mut Running) -> Result<Left, CommandError> {
        let request = PendingRequest {
            case_id: running.case_id,
        };
        let mut left: Left;
        // Importações com objetos por apurar.
        let mut open = HashSet::new();
        loop {
            let pending: PendingObjects = ask(&*self.broker, JOURNAL_PENDING, &request)?;
            left = Left {
                unknown: pending.unreadable,
                ..Left::default()
            };
            open.clear();
            let mut closed = false;
            for object in pending.objects {
                let [session, item, id] =
                    [object.session_id, object.plan_item_id, object.object_id].map(String::from);
                let record = running.file.object_record(&session, &item, &id);
                match (record.map_err(change_error)?, object.complete) {
                    // Um incompleto de um item que já tem resultado: só faltava fechar o journal.
                    (ObjectRecord::Recorded, _)
                    // E também o de um que ainda não se tinha dito ao caso.
                    | (
                        ObjectRecord::StorageFailed
                        | ObjectRecord::Settled
                        | ObjectRecord::Unannounced,
                        false,
                    ) => {}
                    (ObjectRecord::Open, false) => {
                        self.interrupted(running, &session, &item, &id)?;
                    }
                    (ObjectRecord::Open | ObjectRecord::StorageFailed, true) => {
                        open.insert(session);
                        left.complete.push(object.object_id);
                        continue;
                    }
                    (ObjectRecord::Unknown, _)
                    | (ObjectRecord::Settled | ObjectRecord::Unannounced, true) => {
                        left.unknown = left.unknown.saturating_add(1);
                        continue;
                    }
                }
                closed |= self.commit(running.case_id, vec![object.object_id]);
            }
            if !pending.more {
                break;
            }
            // Sem ver todos, não se fecha nenhuma importação.
            if !closed {
                return Ok(left);
            }
        }
        let mut reconciled = false;
        for import in running.file.unsettled_imports().map_err(change_error)? {
            let id = import.session_id;
            let status = SessionStatus::parse(&import.status);
            if !matches!(
                status,
                Some(SessionStatus::Interrupted | SessionStatus::Failed)
            ) {
                self.end(running, &id, SessionStatus::Interrupted)?;
            }
            if !open.contains(&id) {
                let status = SessionStatus::reconciled(import.acquired).as_str();
                let change = ImportChange::Reconciled {
                    session_id: &id,
                    status,
                };
                let detail = json!({"sessionId": id, "status": status});
                self.record(running, None, action::IMPORT_RECONCILED, &change, detail)?;
                reconciled = true;
            }
        }
        if reconciled {
            self.sign_after(&mut running.file, &String::from(running.case_id));
        }
        Ok(left)
    }

    /// Um objeto cuja escrita não chegou ao fim. O que se escreveu fica no disco.
    fn interrupted(
        &self,
        running: &mut Running,
        session_id: &str,
        plan_item_id: &str,
        object_id: &str,
    ) -> Result<(), CommandError> {
        let reason_code = ReasonCode::Interrupted.as_str();
        let change = ImportChange::ItemFailed {
            plan_item_id,
            outcome: "FAILED",
            reason_code,
            quarantined: None,
        };
        let detail = json!({
            "sessionId": session_id,
            "planItemId": plan_item_id,
            "reasonCode": reason_code,
            "quarantinedObjectId": null,
            "incompleteObjectId": object_id,
        });
        let detail = recovered(running, detail);
        self.record(running, None, action::IMPORT_ITEM_FAILED, &change, detail)
    }

    fn finish(&self, running: &mut Running, status: SessionStatus) {
        let session_id = String::from(running.session_id);
        if let Err(error) = self.end(running, &session_id, status) {
            // Fica como estava, e apura-se quando alguém abrir o caso.
            report("import end not recorded", &error);
        }
    }

    fn end(
        &self,
        running: &mut Running,
        session_id: &str,
        status: SessionStatus,
    ) -> Result<(), CommandError> {
        let change = ImportChange::Finished {
            session_id,
            status: status.as_str(),
        };
        let detail = json!({"sessionId": session_id, "status": status.as_str()});
        let action = match status {
            SessionStatus::Interrupted => action::IMPORT_INTERRUPTED,
            _ => action::IMPORT_FINISHED,
        };
        self.record(running, None, action, &change, detail)
    }

    /// `actor` é quem o fez, se não for quem confirmou a importação.
    fn record(
        &self,
        running: &mut Running,
        actor: Option<(String, String)>,
        action: &'static str,
        change: &ImportChange<'_>,
        detail: Value,
    ) -> Result<(), CommandError> {
        let event = self.custody_event(running, actor, action, detail)?;
        let changed = running.file.change_import(change, &event);
        changed.map_err(change_error)
    }

    /// `actor` é quem o fez, se não for quem começou o trabalho.
    pub(super) fn custody_event(
        &self,
        running: &Running,
        actor: Option<(String, String)>,
        action: &'static str,
        detail: Value,
    ) -> Result<CustodyEvent, CommandError> {
        let occurred_at = self.clock.now().text();
        let operator = || (running.operator_id.clone(), running.operator_name.clone());
        let (actor_id, actor_name) = actor.unwrap_or_else(operator);
        Ok(CustodyEvent {
            id: Uuid::now_v7().to_string(),
            actor_id,
            actor_name,
            action,
            detail,
            occurred_at: occurred_at.ok_or(CommandErrorCode::InternalError)?,
        })
    }

    pub(super) fn evidence(
        &self,
        work: &mut Work,
        case_id: &str,
    ) -> Result<Vec<ImportView>, CommandError> {
        let current = work.running.as_ref();
        let current = current.map(|running| String::from(running.session_id));
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        let imports = case.file.imports(ITEMS_PAGE).map_err(change_error)?;
        let views = imports.into_iter().map(|import| {
            let is_current = current.as_ref() == Some(&import.session_id);
            view(import, is_current)
        });
        views.collect()
    }

    /// Anula uma importação, com um motivo, ou tira-lhe a marca. Não toca nos objetos, e serve em
    /// qualquer estado do caso: um engano pode descobrir-se depois de o fechar.
    pub(super) fn mark_import(
        &self,
        work: &mut Work,
        case_id: &str,
        session_id: &str,
        reason: Option<&str>,
    ) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        // O pacote já pode levá-la. Quem anula espera, ou cancela a exportação.
        let leaving = work.running.as_ref();
        if reason.is_some() && leaving.is_some_and(|running| running.exports(case_id)) {
            return Err(CommandErrorCode::ImportRunning.into());
        }
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let imports = case.file.imports(0).map_err(change_error)?;
        let import = imports
            .iter()
            .find(|import| import.session_id == session_id);
        let import = import.ok_or(CommandErrorCode::CaseChanged)?;
        let mut detail = json!({
            "sessionId": session_id,
            "sourceDescription": import.source_description,
        });
        let (action, change) = match reason {
            Some(reason) => {
                detail["reason"] = json!(reason);
                let change = ImportChange::Voided { session_id, reason };
                (action::IMPORT_VOIDED, change)
            }
            None => (
                action::IMPORT_RESTORED,
                ImportChange::Restored { session_id },
            ),
        };
        let event = self.event(None, action, None, Value::Null)?;
        let event = custody_event(user, &event, detail);
        let changed = case.file.change_import(&change, &event);
        changed.map_err(change_error)
    }

    /// Mais itens de uma importação, pela ordem em que [`Core::evidence`] deu os primeiros.
    pub(super) fn import_items(
        &self,
        work: &mut Work,
        input: &ImportItemsInput,
    ) -> Result<Vec<ImportItemView>, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let items = case
            .file
            .import_items(&input.session_id, input.offset, ITEMS_PAGE)
            .map_err(change_error)?;
        Ok(items.into_iter().map(item_view).collect())
    }
}

/// O que ficou no cofre por apurar.
#[derive(Default)]
struct Left {
    /// Completos: falta relê-los.
    complete: Vec<Id>,
    /// Registos ilegíveis ou de que o caso não sabe.
    unknown: u32,
}

/// Na custódia vê-se que não foi durante a importação.
fn recovered(running: &Running, mut detail: Value) -> Value {
    if matches!(running.job, Job::Recovery)
        && let Some(detail) = detail.as_object_mut()
    {
        detail.insert("recovered".to_owned(), true.into());
    }
    detail
}

pub(super) fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}

/// Quantos se vão tentar ler, e os bytes que têm.
fn readable(items: &[PlanItem]) -> (u32, u64) {
    let items = items.iter().filter(|item| item.rejected.is_none());
    items.fold((0, 0), |(files, bytes), item| {
        (files + 1, bytes.saturating_add(item.size_bytes))
    })
}

/// Com `span`, do que se pediu todo, e não só deste trabalho.
fn percentage(progress: &IngestProgress, span: Option<Span>) -> u8 {
    let alone = Span {
        before: 0,
        own: 1,
        whole: 1,
    };
    let span = span.unwrap_or(alone);
    span.percent(progress.done_bytes, progress.total_bytes)
}

pub(super) fn status(text: &str, is_current: bool) -> Result<SessionStatus, CommandError> {
    match SessionStatus::parse(text) {
        // Ficou assim porque a aplicação foi morta: não está a correr.
        Some(SessionStatus::Ready | SessionStatus::Running | SessionStatus::Cancelling)
            if !is_current =>
        {
            Ok(SessionStatus::Interrupted)
        }
        Some(status) => Ok(status),
        None => Err(CommandErrorCode::CaseUnreadable.into()),
    }
}

/// Fácil de copiar do ecrã para o telefone, com 64 bits ao acaso.
fn temporary_password() -> Secret {
    let id = String::from(Id::random());
    // Sem os algarismos que num UUID são sempre os mesmos.
    let random: Vec<_> = id.split('-').collect();
    let (first, last) = (random.first(), random.last());
    let digits = format!("{}{}", first.unwrap_or(&""), last.unwrap_or(&""));
    let digits: Vec<_> = digits.chars().take(16).collect();
    let groups: Vec<String> = digits.chunks(4).map(|four| four.iter().collect()).collect();
    Secret::from(groups.join("-"))
}

fn view(import: ImportRecord, is_current: bool) -> Result<ImportView, CommandError> {
    let ImportCounts {
        acquired,
        failed,
        stopped: _,
        total,
    } = import.counts;
    let status = status(&import.status, is_current)?;
    Ok(ImportView {
        session_id: import.session_id,
        status: status.into(),
        source_description: import.source_description,
        purpose: import.purpose,
        authorization_reference: import.authorization_reference,
        operator: import.operator_name,
        created_at: import.created_at,
        finished_at: import.finished_at,
        plan_hash: import.plan_hash,
        total: u32::try_from(total).unwrap_or(u32::MAX),
        acquired: u32::try_from(acquired).unwrap_or(u32::MAX),
        failed: u32::try_from(failed).unwrap_or(u32::MAX),
        problems: import
            .problems
            .into_iter()
            .map(|(reason_code, count)| ProblemView { reason_code, count })
            .collect(),
        items: import.items.into_iter().map(item_view).collect(),
        bare_folders: device::bare_folders(import.bare_folders.len() as u64, &import.bare_folders),
        backups: sources(import.backups),
        copies: sources(import.copies),
        key_files: sources(import.key_files),
        answers: sources(import.answers),
        images: import.images,
        unread_images: import.unread_images,
        files: import.files.map(files::view),
        documents: import.documents.map(documents::totals),
        voided: import.voided.map(|mark| VoidView {
            by: mark.voided_by,
            at: mark.voided_at,
            reason: mark.reason,
        }),
        // Uma que nunca chegou a ser posta não abre nada.
        backup_password: import
            .backup_password
            .filter(|(_, state)| state != "NOT_SET")
            .map(|(password, state)| {
                let state = match state.as_str() {
                    "REMOVED" => BackupPasswordState::Off,
                    _ if is_current => BackupPasswordState::On,
                    _ => BackupPasswordState::MaybeOn,
                };
                BackupPasswordView {
                    password: Secret::from(password),
                    state,
                }
            }),
    })
}

fn sources(found: Vec<(String, String)>) -> Vec<BackupSource> {
    let found = found.into_iter();
    found
        .map(|(object_id, path)| BackupSource { object_id, path })
        .collect()
}

fn item_view(item: ImportItemRecord) -> ImportItemView {
    ImportItemView {
        path: item.path,
        original: item.original,
        size_bytes: item.size_bytes,
        outcome: item.outcome,
        reason_code: item.reason_code,
        evidence: item.evidence.map(|evidence| EvidenceView {
            object_id: evidence.object_id,
            quarantined: evidence.state != "SEALED",
            sha256: evidence.sha256,
            acquired_at: evidence.acquired_at,
            incident: evidence.incident.map(incident_view),
            identity: evidence.identity.map(files::identity),
            unreadable: evidence.unreadable,
            bookmark: evidence.mark.map(bookmarks::view),
        }),
    }
}

pub(super) fn internal<E>(_: E) -> CommandErrorCode {
    CommandErrorCode::InternalError
}

/// UUIDv7, como os outros identificadores da base.
pub(super) fn new_id() -> Result<Id, CommandError> {
    parse_id(&Uuid::now_v7().to_string())
}

pub(super) fn parse_id(text: &str) -> Result<Id, CommandError> {
    // Um identificador que não o é não é de nenhum caso.
    Ok(Id::try_from(text.to_owned()).map_err(|_| CommandErrorCode::CaseNotFound)?)
}

pub(super) fn to_canonical(value: &impl Serialize) -> Result<String, CommandError> {
    let value = serde_json::to_value(value).map_err(internal)?;
    Ok(canonical(&value).map_err(internal)?)
}

fn parse<T: DeserializeOwned>(payload: Payload) -> Result<T, CommandError> {
    Ok(from_payload(payload).map_err(internal)?)
}
