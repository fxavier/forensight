//! Checkpoints: o broker assina até onde vai a custódia, e alguém declara que guardou a assinatura
//! fora da máquina. Só a partir daí ela protege contra quem controla a máquina.
//!
//! Nada disto impede o trabalho: se não se conseguir assinar, o caso mostra o que está por ancorar.

use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

use domain_cases::location;
use domain_custody::{Chain, Checkpoint, CheckpointVersion, Comparison, Link};
use platform_durability::sync_parent;
use protocol::{
    CHECKPOINT_LAST, CHECKPOINT_SIGN, ErrorCode, LastCheckpointRequest, LastCheckpointResponse,
    Sha256, SignCheckpointRequest, SignCheckpointResponse, SignedPosition,
};
use serde_json::{Value, json};
use storage_sqlite::{CaseDb, CheckpointRecord, NewCheckpoint};
use uuid::Uuid;

use super::{
    Core, Work, action,
    cases::{change_error, custody_event},
    imports::{count, parse_id},
    report,
};
use crate::{
    broker::RequestError,
    command::{
        AnchorCheckpointInput, AnchorView, AnchoringView, CheckpointInput, CheckpointView,
        CommandError, CommandErrorCode, ComparisonResult, CustodyComparison, SignedStanding,
    },
    keys::ask,
};

/// Checkpoints que o caso mostra, além dos que ainda se podem declarar.
const SHOWN: u32 = 5;
/// Um checkpoint tem poucas centenas de bytes: um ficheiro maior é outra coisa.
const MAX_FILE: u64 = 64 * 1024;

impl Core {
    /// Assina o ponto em que está a custódia, a pedido.
    pub(super) fn create_checkpoint(
        &self,
        work: &mut Work,
        case_id: &str,
    ) -> Result<(), CommandError> {
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, case_id)?;
        self.sign(&mut case.file, case_id)
    }

    /// Assina depois de uma selagem ou de um fecho. Falhar não desfaz nada do que já aconteceu.
    pub(super) fn sign_after(&self, file: &mut CaseDb, case_id: &str) {
        if let Err(error) = self.sign(file, case_id) {
            report("checkpoint not signed", &error);
        }
    }

    pub(super) fn sign(&self, file: &mut CaseDb, case_id: &str) -> Result<(), CommandError> {
        // ponytail: lê a cadeia inteira por assinatura, como `list_custody` por página.
        let (mut events, intact) = file.custody().map_err(change_error)?;
        // Uma custódia que perdeu o que já se tinha assinado não se assina por cima, mesmo que
        // entretanto tenha crescido: era apagar o rasto.
        if let Some(last) = self.last_signed(case_id)?
            && !holds(&events, last.seq, last.event_hash.as_str())
        {
            return Err(CommandErrorCode::CustodyRegressed.into());
        }
        // Um checkpoint de uma cadeia partida nunca mais conferia, e parecia proteger.
        if intact.is_err() {
            return Err(CommandErrorCode::CustodyBroken.into());
        }
        let head = events.pop().ok_or(CommandErrorCode::CustodyBroken)?;
        let (seq, event_hash) = (head.seq, head.event_hash);
        let request = SignCheckpointRequest {
            case_id: parse_id(case_id)?,
            seq,
            event_hash: Sha256::try_from(event_hash.clone())
                .map_err(|_| CommandErrorCode::CaseUnreadable)?,
        };
        let signed: SignCheckpointResponse =
            ask(&*self.broker, CHECKPOINT_SIGN, &request).map_err(checkpoint_error)?;
        let known = file.checkpoints(1).map_err(change_error)?;
        if known.first().is_some_and(|last| last.seq == seq) {
            return Ok(());
        }
        let created_at = self.clock.now().text();
        file.record_checkpoint(&NewCheckpoint {
            id: &Uuid::now_v7().to_string(),
            seq,
            event_hash: &event_hash,
            public_key: &signed.public_key,
            signature: &signed.signature,
            created_at: &created_at.ok_or(CommandErrorCode::InternalError)?,
        })
        .map_err(change_error)
    }

    fn last_signed(&self, case_id: &str) -> Result<Option<SignedPosition>, CommandError> {
        let request = LastCheckpointRequest {
            case_id: parse_id(case_id)?,
        };
        let response: LastCheckpointResponse =
            ask(&*self.broker, CHECKPOINT_LAST, &request).map_err(checkpoint_error)?;
        Ok(response.last)
    }

    /// Regista que alguém declarou ter guardado um checkpoint fora da máquina.
    pub(super) fn anchor_checkpoint(
        &self,
        work: &mut Work,
        input: &AnchorCheckpointInput,
    ) -> Result<(), CommandError> {
        let location = location(&input.location).ok_or(CommandErrorCode::InvalidLocation)?;
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, &input.case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let checkpoint = case.file.checkpoint(&input.checkpoint_id);
        let checkpoint = checkpoint.map_err(change_error)?;
        let checkpoint = checkpoint.ok_or(CommandErrorCode::CaseChanged)?;
        let detail = json!({
            "checkpointId": checkpoint.id,
            "seq": checkpoint.seq,
            "eventHash": checkpoint.event_hash,
            "location": location,
        });
        let event = self.event(None, action::CHECKPOINT_ANCHORED, None, Value::Null)?;
        let event = custody_event(user, &event, detail);
        let anchored = case
            .file
            .anchor_checkpoint(&checkpoint.id, &location, &event);
        anchored.map_err(change_error)
    }

    /// O ficheiro de um checkpoint: nome e conteúdo.
    pub(super) fn checkpoint_file(
        &self,
        work: &mut Work,
        input: &CheckpointInput,
    ) -> Result<(String, String), CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let record = case.file.checkpoint(&input.checkpoint_id);
        let record = record.map_err(change_error)?;
        let record = record.ok_or(CommandErrorCode::CaseChanged)?;
        let name = format!("checkpoint-{}-{}.json", case.copy.case.number, record.seq);
        let content = authentic(&input.case_id, record)?.to_file();
        Ok((name, content.map_err(|_| CommandErrorCode::InternalError)?))
    }

    /// Compara a custódia com um checkpoint que se tinha guardado.
    pub(super) fn verify_custody(
        &self,
        work: &mut Work,
        case_id: &str,
        checkpoint: &Checkpoint,
    ) -> Result<CustodyComparison, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        if checkpoint.case_id != case_id {
            return Err(CommandErrorCode::CheckpointOfAnotherCase.into());
        }
        let (events, _) = case.file.custody().map_err(change_error)?;
        let result = match Chain::custody(case_id).compare(&events, checkpoint) {
            Comparison::Matches => ComparisonResult::Matches,
            Comparison::Truncated => ComparisonResult::Truncated,
            Comparison::Different => ComparisonResult::Different,
        };
        Ok(CustodyComparison {
            result,
            seq: checkpoint.seq,
            total: count(events.len()),
            known_signer: case
                .file
                .knows_signer(&checkpoint.public_key)
                .map_err(change_error)?,
        })
    }

    /// O que está por ancorar, e se a custódia ainda tem o que o broker assinou.
    pub(super) fn anchoring(
        &self,
        case_id: &str,
        file: &CaseDb,
        events: &[Link],
    ) -> Result<AnchoringView, CommandError> {
        let checkpoints = file.checkpoints(SHOWN).map_err(change_error)?;
        let anchored = checkpoints.iter().find(|item| item.anchor.is_some());
        // Um checkpoint que a custódia já não tem não cobre nada.
        let anchored = anchored
            .filter(|item| holds(events, item.seq, &item.event_hash))
            .map_or(0, |item| item.seq);
        let covered = events.partition_point(|event| event.seq <= anchored);
        let unanchored = events.get(covered..).unwrap_or_default();
        let since = unanchored
            .first()
            .and_then(|event| event.payload.get("occurredAt"))
            .and_then(Value::as_str);
        // O registo do broker guarda-se antes do do caso: só fica para trás se lho tirarem.
        let newest = checkpoints.first().map_or(0, |item| item.seq);
        let signed = match self.last_signed(case_id) {
            Ok(Some(last)) if !holds(events, last.seq, last.event_hash.as_str()) => {
                SignedStanding::Regressed
            }
            Ok(last) if last.as_ref().map_or(0, |last| last.seq) < newest => {
                SignedStanding::Damaged
            }
            Ok(_) => SignedStanding::Consistent,
            Err(error) if error.code == CommandErrorCode::CheckpointsDamaged => {
                SignedStanding::Damaged
            }
            Err(_) => SignedStanding::Unknown,
        };
        Ok(AnchoringView {
            unanchored: count(unanchored.len()),
            since: since.map(str::to_owned),
            signed,
            checkpoints: checkpoints.into_iter().map(view).collect(),
        })
    }
}

/// Um checkpoint que não confere não prova nada: a base foi mexida.
pub(super) fn authentic(
    case_id: &str,
    record: CheckpointRecord,
) -> Result<Checkpoint, CommandError> {
    let checkpoint = Checkpoint {
        checkpoint_version: CheckpointVersion::V1,
        case_id: case_id.to_owned(),
        seq: record.seq,
        event_hash: record.event_hash,
        public_key: record.public_key,
        signature: record.signature,
    };
    if checkpoint.is_authentic() {
        Ok(checkpoint)
    } else {
        Err(CommandErrorCode::CaseUnreadable.into())
    }
}

pub(super) fn holds(events: &[Link], seq: i64, event_hash: &str) -> bool {
    events
        .binary_search_by_key(&seq, |event| event.seq)
        .ok()
        .and_then(|index| events.get(index))
        .is_some_and(|event| event.event_hash == event_hash)
}

fn view(record: CheckpointRecord) -> CheckpointView {
    CheckpointView {
        id: record.id,
        seq: record.seq,
        event_hash: record.event_hash,
        created_at: record.created_at,
        anchor: record.anchor.map(|anchor| AnchorView {
            location: anchor.location,
            by: anchor.anchored_by,
            at: anchor.anchored_at,
        }),
    }
}

fn checkpoint_error(error: RequestError) -> CommandError {
    match error {
        RequestError::Refused(ErrorCode::CheckpointRegression) => {
            CommandErrorCode::CustodyRegressed.into()
        }
        RequestError::Refused(ErrorCode::IntegrityCheckFailed) => {
            CommandErrorCode::CheckpointsDamaged.into()
        }
        error => error.into(),
    }
}

/// Lê um checkpoint do ficheiro que se escolheu no diálogo.
pub(super) fn read(path: &Path) -> Result<Checkpoint, CommandError> {
    let invalid = CommandErrorCode::InvalidCheckpoint;
    let content = read_small(path, MAX_FILE).ok_or(invalid)?;
    let checkpoint: Checkpoint = serde_json::from_slice(&content).map_err(|_| invalid)?;
    if checkpoint.is_authentic() {
        Ok(checkpoint)
    } else {
        Err(invalid.into())
    }
}

/// Lê até `max` bytes de um ficheiro escolhido no diálogo.
pub(super) fn read_small(path: &Path, max: u64) -> Option<Vec<u8>> {
    // Um dispositivo ou um canal podiam nunca acabar, e um canal nem sequer abrir.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut content = Vec::new();
    File::open(path)
        .ok()?
        .take(max)
        .read_to_end(&mut content)
        .ok()?;
    Some(content)
}

/// Escreve na pasta que se escolheu no diálogo. Nunca por cima de outro ficheiro; se já lá estiver o
/// mesmo, não há nada a fazer, e devolve `false`.
pub(super) fn save(path: &Path, content: &[u8]) -> Result<bool, CommandError> {
    let written = File::create_new(path).and_then(|mut file| {
        file.write_all(content)
            .and_then(|()| file.sync_all())
            // Podem tirar a pen a seguir.
            .and_then(|()| sync_parent(path))
            .inspect_err(|_| {
                // Foi criado aqui e ficou incompleto.
                let _ = std::fs::remove_file(path);
            })
    });
    if written.is_ok() {
        return Ok(true);
    }
    // Um canal ou um dispositivo com esse nome podiam nunca acabar.
    let size = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file);
    let same = size.is_some_and(|found| found.len() == content.len() as u64)
        && std::fs::read(path).is_ok_and(|found| found == content);
    if same {
        Ok(false)
    } else {
        Err(CommandErrorCode::FileNotSaved.into())
    }
}
