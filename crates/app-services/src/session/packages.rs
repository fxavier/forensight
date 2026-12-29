//! Exportar um pacote: o relatório, a custódia e os ficheiros, que só o broker decifra.
//!
//! Ao contrário de um relatório, regista-se primeiro: o hash do manifesto entra na custódia, e é a
//! assinatura desse evento que prova o pacote inteiro. Por isso a custódia também diz quando um
//! pacote começado não chegou a sair.

use std::{
    path::{Path, PathBuf},
    sync::MutexGuard,
};

use package_format::{
    CHECKPOINT, CUSTODY, MANIFEST, MAX_TEXT, Manifest, ManifestVersion, PackagedFile, README,
    README_TEXT, REPORT, Report, ReportEvent, object_name,
};
use protocol::{
    BeginPackageRequest, BeginPackageResponse, CancelIngestRequest, ErrorCode, ExpectedObject,
    INGEST_CANCEL, Id, MAX_PLAN, PACKAGE_BEGIN, PACKAGE_PART, PACKAGE_WRITE, PackageFailure,
    PackageFile, PackageFinished, PackagePartRequest, Payload, ReasonCode, Secret, Sha256,
    Sha256Hex, WritePackageRequest,
};
use serde_json::{Value, json};
use storage_sqlite::CaseFileChange;

use super::{
    Core, Work, action,
    cases::{change_error, custody_event, person},
    checkpoints::authentic,
    imports::{Job, PLAN_PART, Running, new_id, parse_id, to_canonical},
    lock, report,
};
use crate::{
    broker::RequestError,
    command::{CommandError, CommandErrorCode, ExportPackageInput, Exported},
    keys::ask,
};

/// Um pacote a sair.
pub(super) struct Outgoing {
    file: String,
    /// Em hexadecimal minúsculo.
    manifest_sha256: String,
    /// O ficheiro, a partir do momento em que o broker o criou.
    created: Option<PathBuf>,
    /// Como acabou, se o broker já o disse.
    finished: Option<PackageFinished>,
    /// Quem o mandou parar, se alguém o fez.
    pub(super) cancelled_by: Option<String>,
}

/// Folga para o evento da exportação, que só tem identificadores de importações.
const LAST_EVENT: usize = 1024 * 1024;

/// O que vai no pacote antes dos objetos, pela ordem do formato.
type Files = [(&'static str, String); 5];

impl Core {
    /// Regista a exportação, assina-a e entrega ao broker o que ele precisa para fazer o pacote.
    /// Não espera pelo fim.
    pub(super) fn export_evidence(
        &self,
        mut work: MutexGuard<'_, Work>,
        input: &ExportPackageInput,
        folder: &Path,
    ) -> Result<Exported, CommandError> {
        if work.running.is_some() {
            return Err(CommandErrorCode::ImportRunning.into());
        }
        let user_id = self.session()?.user_id;
        let case_id = &input.case_id;
        let found = self.select_export(&mut work, case_id, &input.session_ids)?;
        let seq = found.seq();
        if seq != input.custody_seq || found.marks() != input.marks {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        // Não se podia assinar, e um pacote por assinar não prova nada.
        if found.is_broken() {
            return Err(CommandErrorCode::CustodyBroken.into());
        }
        let number = found.number().to_owned();
        let contents = self.report(case_id, found)?;
        let expected = objects(&contents)?;
        if expected.is_empty() {
            return Err(CommandErrorCode::NothingToExport.into());
        }
        let list = to_canonical(&expected)?;
        // ponytail: uma lista só, como numa verificação.
        if list.len() > MAX_PLAN {
            return Err(CommandErrorCode::TooManyObjects.into());
        }
        let internal = |_| CommandErrorCode::InternalError;
        let report_json = contents.to_json().map_err(internal)?;
        // A custódia do pacote tem menos do que o relatório, e mais o evento da exportação.
        if report_json.len() > MAX_TEXT - LAST_EVENT {
            return Err(CommandErrorCode::TooManyObjects.into());
        }
        let manifest = manifest(case_id, &report_json, &expected)?;
        let manifest = manifest.to_json().map_err(internal)?;
        let manifest_sha256 = hex(manifest.as_bytes());

        let extension = if input.clear { "zip" } else { "fsp" };
        let file = format!("pacote-{number}-{seq}.{extension}");
        let path = folder.join(&file);
        let target = path.to_str().ok_or(CommandErrorCode::FileNotSaved)?;
        let detail = json!({
            "kind": "EVIDENCE_PACKAGE",
            "fileName": file,
            "manifestSha256": manifest_sha256,
            "encrypted": !input.clear,
            "objects": expected.len(),
            "throughSeq": seq,
            "included": contents.imports.iter().map(|import| &import.session_id).collect::<Vec<_>>(),
            "excluded": contents.excluded.iter().map(|import| &import.session_id).collect::<Vec<_>>(),
        });

        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let event = self.event(None, action::PACKAGE_EXPORT_STARTED, None, Value::Null)?;
        let event = custody_event(user, &event, detail);
        let started = CaseFileChange::Exported { through: seq };
        case.file.change(&started, &event).map_err(change_error)?;

        let mut running = Running {
            session_id: new_id()?,
            case_id: parse_id(case_id)?,
            key_version: case.copy.key_version,
            operator_id: user_id.clone(),
            operator_name: person(user),
            job: Job::Export(Outgoing {
                file: file.clone(),
                manifest_sha256: manifest_sha256.clone(),
                created: None,
                finished: None,
                cancelled_by: None,
            }),
            file: case.file,
        };
        let signed = self.signed_custody(&mut running, case_id, contents);
        let (custody, checkpoint) = match signed {
            Ok(signed) => signed,
            Err(error) => {
                self.package_failed(&mut running, NOT_SIGNED, None, false);
                return Err(error);
            }
        };
        let files: Files = [
            (MANIFEST, manifest),
            (CHECKPOINT, checkpoint),
            (CUSTODY, custody),
            (REPORT, report_json),
            (README, README_TEXT.to_owned()),
        ];
        let package_id = running.session_id;
        let begin = BeginPackageRequest {
            package_id,
            case_id: running.case_id,
            case_key_version: case.copy.key_version,
            wrapped_key: case.copy.wrapped_key,
            path: target.to_owned(),
            sealed: !input.clear,
            files: files
                .iter()
                .map(|(name, content)| PackageFile {
                    name: (*name).to_owned(),
                    size_bytes: content.len() as u64,
                })
                .collect(),
        };
        self.begin(&mut work, running);

        // Uma pen lenta não pode parar o resto. Com o trabalho já marcado, nenhum outro começa.
        drop(work);
        let mut created = false;
        let sent = self.send_package(&begin, &files, &list, &mut created);
        let mut work = lock(&self.work);
        let started = self.start_package(&mut work, package_id, &user_id, sent, created, &path);
        started.map(|code| Exported {
            file,
            sha256: manifest_sha256,
            pdf: None,
            signed: true,
            code,
        })
    }

    /// Assina o evento desta exportação, que é o último, e devolve a custódia e a assinatura, como
    /// vão no pacote.
    fn signed_custody(
        &self,
        running: &mut Running,
        case_id: &str,
        contents: Report,
    ) -> Result<(String, String), CommandError> {
        self.sign(&mut running.file, case_id)?;
        let (mut events, _) = running.file.custody().map_err(change_error)?;
        let last = events.pop().ok_or(CommandErrorCode::CustodyBroken)?;
        let records = running.file.checkpoints(1).map_err(change_error)?;
        let record = records.into_iter().find(|record| record.seq == last.seq);
        let checkpoint = authentic(case_id, record.ok_or(CommandErrorCode::CaseUnreadable)?)?;
        let last = ReportEvent {
            event_hash: last.event_hash,
            payload: last.payload,
            prev_hash: last.prev_hash,
            seq: last.seq,
            withheld: false,
        };
        let mut custody = String::new();
        // Os outros, tal como o relatório os mostra.
        for event in contents.custody.events.iter().chain([&last]) {
            custody += &to_canonical(event)?;
            custody.push('\n');
        }
        let checkpoint = checkpoint.to_file();
        let checkpoint = checkpoint.map_err(|_| CommandErrorCode::InternalError)?;
        Ok((custody, checkpoint))
    }

    /// Cria o ficheiro e envia tudo menos os objetos. `created` diz se o broker o chegou a criar.
    fn send_package(
        &self,
        begin: &BeginPackageRequest,
        files: &Files,
        objects: &str,
        created: &mut bool,
    ) -> Result<Option<Secret>, RequestError> {
        let package_id = begin.package_id;
        let response: BeginPackageResponse = ask(&*self.broker, PACKAGE_BEGIN, begin)?;
        *created = true;
        // Se o broker morrer a partir daqui, quem regista a falha sabe o que há para apagar.
        if let Some(running) = &mut lock(&self.work).running
            && running.session_id == package_id
            && let Job::Export(outgoing) = &mut running.job
        {
            outgoing.created = Some(PathBuf::from(&begin.path));
        }
        for (_, content) in files {
            let mut rest = content.as_str();
            while !rest.is_empty() {
                let (text, later) = rest.split_at(rest.floor_char_boundary(PLAN_PART));
                let part = PackagePartRequest {
                    package_id,
                    text: text.to_owned(),
                };
                let _: Payload = ask(&*self.broker, PACKAGE_PART, &part)?;
                rest = later;
            }
        }
        self.send_plan(package_id, objects)?;
        Ok(response.code)
    }

    /// Manda acrescentar os objetos, se entretanto nada o impediu. Senão, não fica pacote nenhum.
    pub(super) fn start_package(
        &self,
        work: &mut Work,
        package_id: Id,
        user_id: &str,
        sent: Result<Option<Secret>, RequestError>,
        created: bool,
        path: &Path,
    ) -> Result<Option<Secret>, CommandError> {
        // Sem resposta ao pedido de o criar, não se sabe se o ficheiro é desta exportação: não se
        // apaga, mas diz-se.
        let refused = matches!(sent, Err(RequestError::Refused(_)));
        // O broker já o apagou, a menos que tenha morrido. Devolve se pode ter ficado.
        let discard = || {
            if created {
                platform_durability::remove(path).is_err()
            } else {
                !refused && path.exists()
            }
        };
        let own = work.running.as_mut();
        let own = own.filter(|running| running.session_id == package_id);
        let Some(running) = own else {
            // O broker morreu, e já ficou registado que não saiu.
            return Err(if discard() {
                CommandErrorCode::ExportLeftBehind.into()
            } else {
                CommandErrorCode::BrokerUnavailable.into()
            });
        };
        let Job::Export(outgoing) = &mut running.job else {
            return Err(CommandErrorCode::InternalError.into());
        };
        let cancelled = outgoing.cancelled_by.is_some();
        // Enquanto se enviava, podia ter entrado outra pessoa: o código não é para ela.
        let same_person = self.session().is_ok_and(|own| own.user_id == user_id);
        let started = if cancelled {
            Err((CommandErrorCode::ExportCancelled.into(), CANCELLED))
        } else if same_person {
            sent.and_then(|code| {
                let request = WritePackageRequest { package_id };
                ask(&*self.broker, PACKAGE_WRITE, &request).map(|_: Payload| code)
            })
            .map_err(|error| {
                if error == RequestError::TimedOut {
                    // Pode ter começado: só um processo novo garante que não continua às
                    // escondidas.
                    self.broker.replace();
                }
                match error {
                    RequestError::Refused(ErrorCode::StorageUnavailable) => {
                        (CommandErrorCode::FileNotSaved.into(), NOT_WRITTEN)
                    }
                    error => (error.into(), INTERRUPTED),
                }
            })
        } else {
            Err((CommandErrorCode::NotAuthenticated.into(), INTERRUPTED))
        };
        match started {
            Ok(code) => Ok(code),
            Err((error, reason)) => {
                let request = CancelIngestRequest {
                    session_id: package_id,
                };
                let _ = ask::<Payload>(&*self.broker, INGEST_CANCEL, &request);
                let left = discard();
                if let Some(mut running) = work.running.take() {
                    self.package_failed(&mut running, reason, None, left);
                }
                self.rest(work);
                if left {
                    return Err(CommandErrorCode::ExportLeftBehind.into());
                }
                Err(error)
            }
        }
    }

    /// O que o broker diz de um pacote. Regista-se quando o trabalho acabar.
    pub(super) fn package_finished(running: &mut Running, finished: PackageFinished) {
        if finished.package_id == running.session_id
            && let Job::Export(outgoing) = &mut running.job
        {
            outgoing.finished = Some(finished);
        }
    }

    /// Regista como acabou. Sem uma resposta do broker, não saiu nada.
    pub(super) fn export_ended(&self, running: &mut Running) {
        let Job::Export(outgoing) = &running.job else {
            return;
        };
        match outgoing.finished.clone() {
            Some(PackageFinished {
                failure: None,
                size_bytes,
                ..
            }) => {
                let detail = json!({
                    "fileName": outgoing.file,
                    "manifestSha256": outgoing.manifest_sha256,
                    "sizeBytes": size_bytes,
                });
                self.record_package(running, action::PACKAGE_EXPORTED, detail);
            }
            Some(finished) => {
                // Ao fechar a aplicação, o broker também pára: ninguém o cancelou.
                let stopped = finished.failure == Some(PackageFailure::Cancelled)
                    && outgoing.cancelled_by.is_none();
                let failure = finished.failure.filter(|_| !stopped);
                let reason = failure.map_or(INTERRUPTED, PackageFailure::as_str);
                self.package_failed(running, reason, finished.object_id, finished.file_left);
            }
            None => {
                let created = outgoing.created.as_deref();
                let left = created.is_some_and(|path| platform_durability::remove(path).is_err());
                self.package_failed(running, INTERRUPTED, None, left);
            }
        }
    }

    /// `left` diz se pode ter ficado no destino um ficheiro por apagar.
    fn package_failed(
        &self,
        running: &mut Running,
        reason: &str,
        object_id: Option<Id>,
        left: bool,
    ) {
        let Job::Export(outgoing) = &running.job else {
            return;
        };
        let detail = json!({
            "fileName": outgoing.file,
            "manifestSha256": outgoing.manifest_sha256,
            "reasonCode": reason,
            "objectId": object_id,
            "fileLeft": left,
            // Só se parou por causa disso.
            "cancelledBy": outgoing.cancelled_by.as_ref().filter(|_| reason == CANCELLED),
        });
        self.record_package(running, action::PACKAGE_EXPORT_FAILED, detail);
    }

    /// Falhar aqui não desfaz nada: a custódia já tem o começo, com o que o pacote leva.
    fn record_package(&self, running: &mut Running, action: &'static str, detail: Value) {
        let recorded = self
            .custody_event(running, None, action, detail)
            .and_then(|event| {
                let recorded = running.file.change(&CaseFileChange::ExportEnded, &event);
                recorded.map_err(change_error)
            });
        match recorded {
            Ok(()) => self.sign_after(&mut running.file, &String::from(running.case_id)),
            Err(error) => report("package end not recorded", &error),
        }
    }
}

const CANCELLED: &str = PackageFailure::Cancelled.as_str();
const NOT_WRITTEN: &str = PackageFailure::NotWritten.as_str();
const INTERRUPTED: &str = ReasonCode::Interrupted.as_str();
const NOT_SIGNED: &str = "NOT_SIGNED";

/// Os objetos selados do relatório. Um em quarentena não é de confiança: fica de fora, e o
/// relatório di-lo.
fn objects(contents: &Report) -> Result<Vec<ExpectedObject>, CommandError> {
    contents
        .imports
        .iter()
        .flat_map(|import| &import.items)
        .filter_map(|item| item.object.as_ref())
        .filter(|object| object.state == "SEALED")
        .map(|object| {
            let unreadable = CommandErrorCode::CaseUnreadable;
            let sha256 = object.sha256.clone().ok_or(unreadable)?;
            Ok(ExpectedObject {
                object_id: parse_id(&object.object_id)?,
                sha256: Sha256Hex::try_from(sha256).map_err(|_| unreadable)?,
                size_bytes: object.size_bytes.ok_or(unreadable)?,
            })
        })
        .collect()
}

fn manifest(
    case_id: &str,
    report: &str,
    objects: &[ExpectedObject],
) -> Result<Manifest, CommandError> {
    let small = [(REPORT, report), (README, README_TEXT)].map(|(name, content)| PackagedFile {
        name: name.to_owned(),
        sha256: hex(content.as_bytes()),
        size_bytes: content.len() as u64,
    });
    let mut files = small.to_vec();
    for object in objects {
        let name = object_name(&String::from(object.object_id));
        files.push(PackagedFile {
            name: name.ok_or(CommandErrorCode::CaseUnreadable)?,
            sha256: object.sha256.as_str().to_owned(),
            size_bytes: object.size_bytes,
        });
    }
    Ok(Manifest {
        case_id: case_id.to_owned(),
        files,
        manifest_version: ManifestVersion::V1,
    })
}

pub(super) fn hex(content: &[u8]) -> String {
    let hash = Sha256::of(content);
    hash.as_str().trim_start_matches("sha256:").to_owned()
}
