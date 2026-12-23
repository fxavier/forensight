//! Importar um ficheiro: escolher, planear, confirmar e registar o que o broker selou.
//!
//! O plano fica em memória até ser confirmado. O que o operador confirma é o hash do plano, que
//! cobre tudo o que o ecrã mostra: qualquer mudança dá outro hash, e o anterior deixa de servir.

use std::{fs, path::Path};

use domain_acquisition::{ImportDetails, SessionStatus};
use domain_custody::canonical;
use protocol::{
    CommitObjectRequest, Event, ExecutionGrant, IMPORT_PROVIDER, INGEST_FINISHED,
    INGEST_ITEM_FINISHED, INGEST_OBJECT_READY, INGEST_START, Id, ImportPlan, IngestFinished,
    ItemFinished, OBJECT_COMMIT, ObjectReady, Payload, PlanItem, PlanVersion, ProviderId,
    ReasonCode, Sha256, StartIngestRequest, Timestamp, from_payload, unix_ms,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use storage_sqlite::{
    CaseDb, CustodyEvent, ImportChange, ImportItemRecord, ImportRecord, NewEvidence, NewImport,
};
use uuid::Uuid;

use super::{
    Core, Work, action,
    cases::{change_error, person},
    lock, report,
};
use crate::{
    broker::RequestError,
    command::{
        CommandError, CommandErrorCode, EvidenceView, ImportItemView, ImportPlanView, ImportSource,
        ImportView, PrepareImportInput, StartImportInput,
    },
    keys::ask,
};

/// Prazo entre a confirmação e o arranque, que são imediatos.
const GRANT_LIFETIME: time::Duration = time::Duration::minutes(5);

/// Um ficheiro escolhido no diálogo nativo. A interface só conhece o `id`.
pub(super) struct Selection {
    id: String,
    user_id: String,
    path: String,
    size_bytes: u64,
    modified_at_ms: Option<i64>,
}

/// Um plano por confirmar.
pub(super) struct Draft {
    user_id: String,
    plan: ImportPlan,
    jcs: String,
    hash: Sha256,
}

/// Uma importação em curso. Mantém a base do caso aberta: a sessão da pessoa pode bloquear ou
/// acabar, e o que já foi confirmado prossegue.
pub(super) struct Running {
    session_id: Id,
    case_id: Id,
    key_version: u32,
    operator_id: String,
    operator_name: String,
    file: CaseDb,
}

impl Running {
    pub(super) fn is_for(&self, case_id: &str) -> bool {
        String::from(self.case_id) == case_id
    }
}

impl Core {
    /// Regista o ficheiro que a pessoa escolheu. Só lhe lê os atributos: quem o abre é o worker.
    pub(super) fn select_import_source(
        &self,
        work: &mut Work,
        path: &Path,
    ) -> Result<ImportSource, CommandError> {
        let unusable = CommandErrorCode::SourceNotUsable;
        let metadata = fs::symlink_metadata(path).map_err(|_| unusable)?;
        let text = path.to_str().ok_or(unusable)?;
        let name = path.file_name().and_then(|name| name.to_str());
        if !path.is_absolute() || !metadata.is_file() {
            return Err(unusable.into());
        }
        let selection = Selection {
            id: Uuid::new_v4().to_string(),
            user_id: self.session()?.user_id,
            path: text.to_owned(),
            size_bytes: metadata.len(),
            modified_at_ms: metadata.modified().ok().and_then(unix_ms),
        };
        let source = ImportSource {
            selection_id: selection.id.clone(),
            name: name.ok_or(unusable)?.to_owned(),
            size_bytes: selection.size_bytes,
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
        let item = PlanItem {
            plan_item_id: new_id()?,
            path: selection.path.clone(),
            size_bytes: selection.size_bytes,
            modified_at_ms: selection.modified_at_ms,
        };
        let db = self.db(&mut work.db)?;
        // Confirma que é membro; se o caso está aberto decide-se ao confirmar.
        self.open_case(db, &input.case_id)?;
        let plan = ImportPlan {
            plan_version: PlanVersion::V1,
            case_id: parse_id(&input.case_id)?,
            session_id: new_id()?,
            provider_id: ProviderId::try_from(IMPORT_PROVIDER.to_owned()).map_err(internal)?,
            provider_version: env!("CARGO_PKG_VERSION").to_owned(),
            source_description: details.source_description,
            purpose: details.purpose,
            authorization_reference: details.authorization_reference,
            items: vec![item],
        };
        let jcs = to_canonical(&plan)?;
        let hash = Sha256::of(jcs.as_bytes());
        let view = ImportPlanView {
            plan_hash: hash.as_str().to_owned(),
            path: selection.path.clone(),
            size_bytes: selection.size_bytes,
            source_description: plan.source_description.clone(),
            purpose: plan.purpose.clone(),
            authorization_reference: plan.authorization_reference.clone(),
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
            device_ref: None,
            expires_at: Timestamp::try_from(expires_at.clone()).map_err(internal)?,
        };
        let grant_hash = Sha256::of(to_canonical(&grant)?.as_bytes());
        let mut running = Running {
            session_id: draft.plan.session_id,
            case_id,
            key_version: case.copy.key_version,
            operator_id: user_id,
            operator_name: person(operator),
            file: case.file,
        };
        self.confirm(&mut running, &draft, &grant_hash, &expires_at)?;

        let request = StartIngestRequest {
            grant,
            plan: draft.jcs,
            case_key_version: case.copy.key_version,
            wrapped_key: case.copy.wrapped_key,
        };
        let session_id = String::from(running.session_id);
        let started = ask(&*self.broker, INGEST_START, &request).map(|_: Payload| ());
        if let Err(error) = started {
            // Uma recusa é um resultado; sem resposta, não se sabe o que o broker fez.
            let status = match error {
                RequestError::Refused(_) | RequestError::Malformed => SessionStatus::Failed,
                RequestError::Unavailable | RequestError::TimedOut => SessionStatus::Interrupted,
            };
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
        if let Err(error) = self.record(&mut running, action::IMPORT_STARTED, &change, detail) {
            report("import start not recorded", &error);
        }
        work.running = Some(running);
        lock(&self.view).importing = true;
        Ok(())
    }

    fn confirm(
        &self,
        running: &mut Running,
        draft: &Draft,
        grant_hash: &Sha256,
        expires_at: &str,
    ) -> Result<(), CommandError> {
        let plan = &draft.plan;
        let items = plan
            .items
            .iter()
            .map(|item| Ok((String::from(item.plan_item_id), to_canonical(item)?)))
            .collect::<Result<Vec<_>, CommandError>>()?;
        let detail = json!({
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
        });
        self.record(running, action::IMPORT_CONFIRMED, &change, detail)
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
            INGEST_OBJECT_READY => {
                let ready: ObjectReady = parse(payload)?;
                if ready.session_id == running.session_id {
                    self.seal(running, &ready)?;
                }
            }
            INGEST_ITEM_FINISHED => {
                let item: ItemFinished = parse(payload)?;
                if item.session_id == running.session_id {
                    self.item_failed(running, &item)?;
                }
            }
            INGEST_FINISHED => {
                let IngestFinished { session_id } = parse(payload)?;
                if session_id == running.session_id
                    && let Some(mut running) = work.running.take()
                {
                    lock(&self.view).importing = false;
                    let progress = running.file.import_progress(&String::from(session_id));
                    // Sem se saber o que ficou, não se diz que acabou.
                    let status = progress
                        .map_or(SessionStatus::Interrupted, |(acquired, total)| {
                            SessionStatus::finished(acquired, total)
                        });
                    self.finish(&mut running, status);
                }
            }
            _ => return Err(CommandErrorCode::InternalError.into()),
        }
        Ok(())
    }

    fn seal(&self, running: &mut Running, ready: &ObjectReady) -> Result<(), CommandError> {
        let [session, item, object] =
            [ready.session_id, ready.plan_item_id, ready.object_id].map(String::from);
        let evidence = NewEvidence {
            object_id: &object,
            session_id: &session,
            plan_item_id: &item,
            key_version: running.key_version,
            sealed: Some((ready.sha256.as_str(), ready.size_bytes)),
        };
        let detail = json!({
            "sessionId": session,
            "planItemId": item,
            "objectId": object,
            "sha256": ready.sha256,
            "sizeBytes": ready.size_bytes,
            "keyVersion": running.key_version,
        });
        let change = ImportChange::Sealed(evidence);
        self.record(running, action::EVIDENCE_SEALED, &change, detail)?;
        self.commit(running.case_id, ready.object_id);
        Ok(())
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
        let change = ImportChange::ItemFailed {
            plan_item_id: &id,
            outcome: match item.reason_code {
                ReasonCode::PermissionDenied => "PERMISSION_DENIED",
                ReasonCode::SourceNotFound => "NOT_AVAILABLE",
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
        self.record(running, action::IMPORT_ITEM_FAILED, &change, detail)?;
        if let Some(object) = item.quarantined_object_id {
            self.commit(running.case_id, object);
        }
        Ok(())
    }

    /// Diz ao broker que o resultado já está no caso. Se falhar, o journal fica aberto e apura-se
    /// depois: o objeto já está registado.
    fn commit(&self, case_id: Id, object_id: Id) {
        let request = CommitObjectRequest { case_id, object_id };
        let done = ask(&*self.broker, OBJECT_COMMIT, &request).map(|_: Payload| ());
        if let Err(error) = done {
            report("object not committed", &error.into());
        }
    }

    /// O broker morreu ou a aplicação vai fechar: o que faltava fica por apurar.
    pub(super) fn interrupt_import(&self, work: &mut Work) {
        if let Some(mut running) = work.running.take() {
            lock(&self.view).importing = false;
            self.finish(&mut running, SessionStatus::Interrupted);
        }
    }

    fn finish(&self, running: &mut Running, status: SessionStatus) {
        let session_id = String::from(running.session_id);
        let change = ImportChange::Finished {
            session_id: &session_id,
            status: status.as_str(),
        };
        let detail = json!({"sessionId": session_id, "status": status.as_str()});
        let action = match status {
            SessionStatus::Interrupted => action::IMPORT_INTERRUPTED,
            _ => action::IMPORT_FINISHED,
        };
        if let Err(error) = self.record(running, action, &change, detail) {
            // Fica como estava, e a lista mostra-a como interrompida.
            report("import end not recorded", &error);
        }
    }

    fn record(
        &self,
        running: &mut Running,
        action: &'static str,
        change: &ImportChange<'_>,
        detail: Value,
    ) -> Result<(), CommandError> {
        let occurred_at = self.clock.now().text();
        let event = CustodyEvent {
            id: Uuid::now_v7().to_string(),
            actor_id: running.operator_id.clone(),
            actor_name: running.operator_name.clone(),
            action,
            detail,
            occurred_at: occurred_at.ok_or(CommandErrorCode::InternalError)?,
        };
        running
            .file
            .change_import(change, &event)
            .map_err(change_error)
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
        let imports = case.file.imports().map_err(change_error)?;
        let views = imports.into_iter().map(|import| {
            let is_current = current.as_ref() == Some(&import.session_id);
            view(import, is_current)
        });
        views.collect()
    }
}

fn view(import: ImportRecord, is_current: bool) -> Result<ImportView, CommandError> {
    let status = match SessionStatus::parse(&import.status) {
        // Ficou assim porque a aplicação foi morta: não está a correr.
        Some(SessionStatus::Ready | SessionStatus::Running) if !is_current => {
            SessionStatus::Interrupted
        }
        Some(status) => status,
        None => return Err(CommandErrorCode::CaseUnreadable.into()),
    };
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
        items: import.items.into_iter().map(item_view).collect(),
    })
}

fn item_view(item: ImportItemRecord) -> ImportItemView {
    ImportItemView {
        path: item.path,
        size_bytes: item.size_bytes,
        outcome: item.outcome,
        reason_code: item.reason_code,
        evidence: item.evidence.map(|evidence| EvidenceView {
            object_id: evidence.object_id,
            quarantined: evidence.state != "SEALED",
            sha256: evidence.sha256,
            acquired_at: evidence.acquired_at,
        }),
    }
}

fn internal<E>(_: E) -> CommandErrorCode {
    CommandErrorCode::InternalError
}

/// UUIDv7, como os outros identificadores da base.
fn new_id() -> Result<Id, CommandError> {
    parse_id(&Uuid::now_v7().to_string())
}

fn parse_id(text: &str) -> Result<Id, CommandError> {
    // Um identificador que não o é não é de nenhum caso.
    Ok(Id::try_from(text.to_owned()).map_err(|_| CommandErrorCode::CaseNotFound)?)
}

fn to_canonical(value: &impl Serialize) -> Result<String, CommandError> {
    let value = serde_json::to_value(value).map_err(internal)?;
    Ok(canonical(&value).map_err(internal)?)
}

fn parse<T: DeserializeOwned>(payload: Payload) -> Result<T, CommandError> {
    Ok(from_payload(payload).map_err(internal)?)
}
