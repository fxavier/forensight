//! Verificar a evidência selada: o broker relê cada objeto, e aqui compara-se e regista-se.
//!
//! Corre como uma importação: uma de cada vez, sem esperar pelo fim, e com a sessão bloqueada ou
//! terminada. Pode ser de um caso fechado, porque não lhe acrescenta evidência.

use std::collections::VecDeque;

use protocol::{
    CancelIngestRequest, ExpectedObject, INGEST_CANCEL, Id, MAX_PLAN, OBJECT_VERIFY,
    ObjectVerified, Payload, Sha256Hex, VerifyFailure, VerifyRequest,
};
use serde_json::json;
use storage_sqlite::{IncidentRecord, NewVerification, VerificationChange, VerificationRecord};
use uuid::Uuid;

use super::{
    Core, Work, action,
    cases::{change_error, person},
    imports::{Job, Running, count, new_id, parse_id, to_canonical},
};
use crate::{
    broker::RequestError,
    command::{
        CommandError, CommandErrorCode, IncidentView, VerificationResult, VerificationView,
        VerifyEvidenceInput,
    },
    keys::ask,
};

/// Verificações que o caso mostra. Todas ficam na custódia.
pub(super) const SHOWN: u32 = 5;

/// O que uma verificação em curso já viu.
pub(super) struct Check {
    object_id: Option<String>,
    started_at: String,
    total: u32,
    checked: u32,
    failed: u32,
    quarantined: u32,
    /// Objetos que não passaram e que ainda não se conseguiu registar.
    unrecorded: VecDeque<(Id, VerifyFailure)>,
    /// Quem a mandou parar, se alguém o fez.
    cancelled_by: Option<String>,
}

impl Core {
    /// Começa a verificar um objeto selado, ou todos os do caso. Não espera pelo fim.
    pub(super) fn verify_evidence(
        &self,
        work: &mut Work,
        input: &VerifyEvidenceInput,
    ) -> Result<(), CommandError> {
        if work.running.is_some() {
            return Err(CommandErrorCode::ImportRunning.into());
        }
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let users = db.users()?;
        let operator = users.iter().find(|user| user.id == user_id);
        let operator = operator.ok_or(CommandErrorCode::AccountChanged)?;

        let sealed = case.file.sealed_objects(input.object_id.as_deref());
        let sealed = sealed.map_err(change_error)?;
        if sealed.is_empty() {
            return Err(CommandErrorCode::NothingToVerify.into());
        }
        let quarantined = match input.object_id {
            Some(_) => 0,
            None => case.file.quarantined().map_err(change_error)?,
        };
        let started_at = self.clock.now().text();
        let check = Check {
            object_id: input.object_id.clone(),
            started_at: started_at.ok_or(CommandErrorCode::InternalError)?,
            total: count(sealed.len()),
            checked: 0,
            failed: 0,
            quarantined,
            unrecorded: VecDeque::new(),
            cancelled_by: None,
        };
        // Uma linha que não se consegue ler foi alterada na base: não há com que comparar.
        let expected = sealed.into_iter().map(|object| {
            Ok(ExpectedObject {
                object_id: Id::try_from(object.object_id)?,
                sha256: Sha256Hex::try_from(object.sha256)?,
                size_bytes: object.size_bytes,
            })
        });
        let expected = expected.collect::<Result<Vec<_>, protocol::InvalidValue>>();
        let expected = to_canonical(&expected.map_err(|_| CommandErrorCode::CaseUnreadable)?)?;
        // ponytail: uma lista só. Verificar por importação se algum caso chegar às centenas de
        // milhares de objetos; até lá, verificam-se um a um.
        if expected.len() > MAX_PLAN {
            return Err(CommandErrorCode::TooManyObjects.into());
        }

        let running = Running {
            session_id: new_id()?,
            case_id: parse_id(&input.case_id)?,
            key_version: case.copy.key_version,
            operator_id: user_id,
            operator_name: person(operator),
            job: Job::Verification(check),
            file: case.file,
        };
        let request = VerifyRequest {
            verify_id: running.session_id,
            case_id: running.case_id,
            case_key_version: case.copy.key_version,
            wrapped_key: case.copy.wrapped_key,
        };
        let started = self
            .send_plan(running.session_id, &expected)
            .and_then(|()| ask(&*self.broker, OBJECT_VERIFY, &request).map(|_: Payload| ()));
        if started == Err(RequestError::TimedOut) {
            // Pode ter começado: só um processo novo garante que não continua às escondidas.
            self.broker.replace();
        }
        started?;
        self.begin(work, running);
        Ok(())
    }

    /// Manda parar a verificação deste caso. O que ela já encontrou fica registado. Se já acabou,
    /// não há nada a fazer.
    pub(super) fn cancel_verification(
        &self,
        work: &mut Work,
        case_id: &str,
    ) -> Result<(), CommandError> {
        self.stop(work, case_id, |job| match job {
            Job::Verification(check) => Some(&mut check.cancelled_by),
            _ => None,
        })
    }

    /// Manda parar o pacote que está a sair deste caso. O ficheiro começado apaga-se.
    pub(super) fn cancel_export(&self, work: &mut Work, case_id: &str) -> Result<(), CommandError> {
        self.stop(work, case_id, |job| match job {
            Job::Export(outgoing) => Some(&mut outgoing.cancelled_by),
            _ => None,
        })
    }

    /// Manda parar a análise que corre neste caso. O que ela já leu fica, dito incompleto.
    pub(super) fn cancel_job(&self, work: &mut Work, case_id: &str) -> Result<(), CommandError> {
        self.stop(work, case_id, |job| match job {
            Job::Analysis(analysis) => Some(&mut analysis.cancelled_by),
            _ => None,
        })?;
        // Quem cancela uma não quer que comece a seguinte.
        work.follow.retain(|follow| !follow.is_for(case_id));
        self.rest(work);
        Ok(())
    }

    /// `cancelled_by` diz onde se guarda quem parou o trabalho, se é um dos que se quer parar.
    fn stop(
        &self,
        work: &mut Work,
        case_id: &str,
        cancelled_by: fn(&mut Job) -> Option<&mut Option<String>>,
    ) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        // Confirma que é membro.
        self.open_case(db, case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let running = work.running.as_mut();
        let Some(running) = running.filter(|running| running.is_for(case_id)) else {
            return Ok(());
        };
        let Some(cancelled_by) = cancelled_by(&mut running.job) else {
            return Ok(());
        };
        // Fica quem pediu primeiro.
        cancelled_by.get_or_insert_with(|| person(user));
        let session_id = running.session_id;
        let request = CancelIngestRequest { session_id };
        let _: Payload = ask(&*self.broker, INGEST_CANCEL, &request)?;
        Ok(())
    }

    /// Conta um objeto já relido. Se não estava como foi selado, regista o incidente.
    pub(super) fn object_verified(
        &self,
        running: &mut Running,
        object: &ObjectVerified,
    ) -> Result<(), CommandError> {
        let verification_id = running.session_id;
        let Job::Verification(check) = &mut running.job else {
            return Ok(());
        };
        if object.verify_id != verification_id {
            return Ok(());
        }
        check.checked = check.checked.saturating_add(1);
        let Some(failure) = object.failure else {
            return Ok(());
        };
        // Conta mesmo que não se consiga registar: o resultado nunca diz que correu bem.
        check.failed = check.failed.saturating_add(1);
        check.unrecorded.push_back((object.object_id, failure));
        self.record_incidents(running)
    }

    /// Regista os incidentes em falta. O que não se conseguir fica para a próxima vez.
    fn record_incidents(&self, running: &mut Running) -> Result<(), CommandError> {
        let verification_id = String::from(running.session_id);
        while let Job::Verification(check) = &running.job
            && let Some((object_id, failure)) = check.unrecorded.front()
        {
            let object_id = String::from(*object_id);
            let reason_code = failure.as_str();
            let detail = json!({
                "verificationId": verification_id,
                "objectId": object_id,
                "reasonCode": reason_code,
            });
            let event = self.custody_event(running, None, action::INTEGRITY_INCIDENT, detail)?;
            let change = VerificationChange::Incident {
                id: &Uuid::now_v7().to_string(),
                verification_id: &verification_id,
                object_id: &object_id,
                reason_code,
            };
            let recorded = running.file.record_verification(&change, &event);
            recorded.map_err(change_error)?;
            if let Job::Verification(check) = &mut running.job {
                check.unrecorded.pop_front();
            }
        }
        Ok(())
    }

    /// Regista como acabou. Se não se conseguir, o caso avisa: a verificação anterior não pode
    /// passar por esta.
    pub(super) fn verification_ended(
        &self,
        work: &mut Work,
        running: &mut Running,
    ) -> Result<(), CommandError> {
        // Sem todos os incidentes, não se regista um fim: diria que faltam objetos sem dizer quais.
        let recorded = self
            .record_incidents(running)
            .and_then(|()| self.record_end(running));
        if let Job::Verification(check) = &running.job {
            if recorded.is_err() {
                let failed = work.unrecorded.entry(running.case_id).or_default();
                *failed = check.failed.max(*failed);
            } else if check.object_id.is_none() && check.checked == check.total {
                work.unrecorded.remove(&running.case_id);
            }
        }
        recorded
    }

    /// Só está completa se chegou a todos os objetos.
    fn record_end(&self, running: &mut Running) -> Result<(), CommandError> {
        let Job::Verification(check) = &running.job else {
            return Ok(());
        };
        let (result, action) = if check.checked == check.total {
            let action = match check.failed {
                0 => action::VERIFICATION_PASSED,
                _ => action::VERIFICATION_FAILED,
            };
            (VerificationResult::Completed, action)
        } else if check.cancelled_by.is_some() {
            (
                VerificationResult::Cancelled,
                action::VERIFICATION_CANCELLED,
            )
        } else {
            (
                VerificationResult::Interrupted,
                action::VERIFICATION_INTERRUPTED,
            )
        };
        let id = String::from(running.session_id);
        let detail = json!({
            "verificationId": id,
            "objectId": check.object_id,
            "result": result.as_str(),
            "total": check.total,
            "checked": check.checked,
            "failed": check.failed,
            "quarantined": check.quarantined,
            "startedAt": check.started_at,
            // Só se parou por causa disso.
            "cancelledBy": check.cancelled_by.as_ref()
                .filter(|_| result == VerificationResult::Cancelled),
        });
        let event = self.custody_event(running, None, action, detail)?;
        let change = VerificationChange::Ended(NewVerification {
            id: &id,
            object_id: check.object_id.as_deref(),
            result: result.as_str(),
            total: check.total,
            checked: check.checked,
            failed: check.failed,
            quarantined: check.quarantined,
            started_at: &check.started_at,
        });
        let recorded = running.file.record_verification(&change, &event);
        recorded.map_err(change_error)
    }
}

pub(super) fn verification_view(
    record: VerificationRecord,
) -> Result<VerificationView, CommandError> {
    Ok(VerificationView {
        path: record.path,
        result: VerificationResult::parse(&record.result)
            .ok_or(CommandErrorCode::CaseUnreadable)?,
        total: record.total,
        checked: record.checked,
        failed: record.failed,
        quarantined: record.quarantined,
        verified_by: record.verified_by,
        started_at: record.started_at,
        finished_at: record.finished_at,
    })
}

pub(super) fn incident_view(record: IncidentRecord) -> IncidentView {
    IncidentView {
        reason_code: record.reason_code,
        detected_by: record.detected_by,
        detected_at: record.detected_at,
    }
}
