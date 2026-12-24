//! Assinar checkpoints: só para a frente (CUST-003).

use domain_custody::Checkpoint;
use platform_keystore::Secret;
use protocol::{ErrorCode, Id, SignCheckpointRequest};
use vault::Vault;

use crate::ingest::report;

/// O último checkpoint que se assinou de um caso. Um ficheiro estragado não é a falta dele.
pub(crate) fn last(vault: &Vault, case_id: Id) -> Result<Option<Checkpoint>, ErrorCode> {
    let stored = vault.last_checkpoint(case_id).map_err(|error| {
        report(&error);
        ErrorCode::StorageUnavailable
    })?;
    let Some((seq, content)) = stored else {
        return Ok(None);
    };
    // A chave pode ser a de outra instalação, se os dados vieram de lá.
    serde_json::from_slice::<Checkpoint>(&content)
        .ok()
        .filter(|checkpoint| {
            checkpoint.seq == seq
                && checkpoint.case_id == String::from(case_id)
                && checkpoint.is_authentic()
        })
        .map(Some)
        .ok_or(ErrorCode::IntegrityCheckFailed)
}

/// Assina a posição pedida, se não recuar. Fica guardada antes de se responder.
pub(crate) fn sign(
    vault: &Vault,
    seed: &Secret,
    request: &SignCheckpointRequest,
) -> Result<Checkpoint, ErrorCode> {
    let SignCheckpointRequest {
        case_id,
        seq,
        event_hash,
    } = request;
    if *seq < 1 {
        return Err(ErrorCode::ProtocolViolation);
    }
    if let Some(last) = last(vault, *case_id)? {
        if last.seq == *seq && last.event_hash == event_hash.as_str() {
            return Ok(last);
        }
        if last.seq >= *seq {
            return Err(ErrorCode::CheckpointRegression);
        }
    }
    let checkpoint = Checkpoint::sign(seed, &String::from(*case_id), *seq, event_hash.as_str());
    let content = serde_json::to_vec(&checkpoint).map_err(|_| ErrorCode::InternalError)?;
    vault
        .store_checkpoint(*case_id, *seq, &content)
        .map_err(|error| {
            report(&error);
            ErrorCode::StorageUnavailable
        })?;
    Ok(checkpoint)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use protocol::Sha256;

    use super::*;

    fn position(case_id: Id, seq: i64, event: &str) -> SignCheckpointRequest {
        SignCheckpointRequest {
            case_id,
            seq,
            event_hash: Sha256::of(event.as_bytes()),
        }
    }

    /// CUST-003.
    #[test]
    fn a_checkpoint_never_goes_back() {
        let folder = tempfile::tempdir().unwrap();
        let vault = Vault::new(folder.path().join("cases"));
        let (case, other) = (Id::random(), Id::random());
        let seed = Secret::new([7; 32]);
        let sign = |request: &SignCheckpointRequest| sign(&vault, &seed, request);
        assert_eq!(last(&vault, case), Ok(None));
        for invalid in [0, -1] {
            let refused = sign(&position(case, invalid, "a"));
            assert_eq!(refused, Err(ErrorCode::ProtocolViolation));
        }

        // Nove e dez: a ordem é a dos números, e não a dos nomes.
        sign(&position(case, 9, "a")).unwrap();
        let ten = sign(&position(case, 10, "b")).unwrap();
        assert!(ten.is_authentic());
        assert_eq!(last(&vault, case), Ok(Some(ten.clone())));
        assert_eq!(sign(&position(case, 10, "b")), Ok(ten.clone()));
        for refused in [position(case, 9, "a"), position(case, 10, "c")] {
            assert_eq!(sign(&refused), Err(ErrorCode::CheckpointRegression));
        }
        // Uma recusa não muda nada, e cada caso tem a sua posição.
        assert_eq!(last(&vault, case), Ok(Some(ten)));
        sign(&position(other, 1, "a")).unwrap();
        sign(&position(case, 11, "c")).unwrap();
    }

    #[test]
    fn a_damaged_checkpoint_is_not_a_missing_one() {
        let folder = tempfile::tempdir().unwrap();
        let vault = Vault::new(folder.path().join("cases"));
        let (case, other) = (Id::random(), Id::random());
        let seed = Secret::new([7; 32]);
        sign(&vault, &seed, &position(case, 2, "a")).unwrap();
        let checkpoints = folder.path().join("cases").join(String::from(case));
        let checkpoints = checkpoints.join("checkpoints");
        let good = fs::read(checkpoints.join("2")).unwrap();
        // O que o sistema operativo lá deixe, e uma escrita interrompida, não contam.
        for ignored in [".DS_Store", "tmp"] {
            fs::write(checkpoints.join(ignored), "x").unwrap();
        }
        assert_eq!(last(&vault, case).unwrap().unwrap().seq, 2);

        let changed = String::from_utf8(good.clone()).unwrap();
        // Só a assinatura mostra que o hash não é o que se assinou.
        let [from, to] = ["a", "b"].map(|event| position(case, 2, event).event_hash);
        let changed = changed.replace(from.as_str(), to.as_str());
        let foreign = sign(&vault, &seed, &position(other, 2, "a")).unwrap();
        let foreign = serde_json::to_vec(&foreign).unwrap();
        for content in [&good[..good.len() / 2], changed.as_bytes(), &foreign] {
            fs::write(checkpoints.join("2"), content).unwrap();
            assert_eq!(last(&vault, case), Err(ErrorCode::IntegrityCheckFailed));
            let refused = sign(&vault, &seed, &position(case, 3, "b"));
            assert_eq!(refused, Err(ErrorCode::IntegrityCheckFailed));
        }
        fs::remove_file(checkpoints.join("2")).unwrap();
        fs::write(checkpoints.join("3"), &good).unwrap();
        assert_eq!(last(&vault, case), Err(ErrorCode::IntegrityCheckFailed));
        fs::remove_file(checkpoints.join("3")).unwrap();
        sign(&vault, &seed, &position(case, 3, "b")).unwrap();
    }
}
