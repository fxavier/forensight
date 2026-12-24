//! Checkpoint: a declaração assinada de até onde ia a cadeia de um caso.
//!
//! Só protege contra quem controla a máquina se uma cópia tiver saído dela.

use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    canonical::canonical,
    chain::{Chain, Link},
};

/// Separa esta assinatura de qualquer outro uso da mesma chave.
const DOMAIN: &str = "forensight/checkpoint/v1";

/// O checkpoint tal como sai da máquina, em JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Checkpoint {
    pub checkpoint_version: CheckpointVersion,
    pub case_id: String,
    /// Último evento que cobre. Como cada evento inclui o anterior, cobre todos até ele.
    pub seq: i64,
    pub event_hash: String,
    /// Ed25519, em hexadecimal. Identifica a instalação que assinou.
    pub public_key: String,
    pub signature: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckpointVersion {
    #[serde(rename = "1.0")]
    V1,
}

/// Uma cadeia comparada com um checkpoint guardado fora dela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    /// Até ao evento do checkpoint, é a mesma cadeia.
    Matches,
    /// Acaba antes: faltam os últimos eventos.
    Truncated,
    /// Tem outros eventos no lugar dos que o checkpoint cobre.
    Different,
}

impl Checkpoint {
    /// Assina a posição `seq` da cadeia de um caso. A mesma posição dá sempre a mesma assinatura.
    #[must_use]
    pub fn sign(seed: &[u8; 32], case_id: &str, seq: i64, event_hash: &str) -> Self {
        let key = SigningKey::from_bytes(seed);
        let mut checkpoint = Self {
            checkpoint_version: CheckpointVersion::V1,
            case_id: case_id.to_owned(),
            seq,
            event_hash: event_hash.to_owned(),
            public_key: hex(key.verifying_key().as_bytes()),
            signature: String::new(),
        };
        checkpoint.signature = hex(&key.sign(&checkpoint.message()).to_bytes());
        checkpoint
    }

    /// O conteúdo do ficheiro que sai da máquina.
    ///
    /// # Errors
    /// Só se faltar memória: todos os campos têm forma em JSON.
    pub fn to_file(&self) -> Result<String, serde_json::Error> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    /// Se foi mesmo assinado por `public_key` e ninguém o mudou desde então. Não diz de quem é a
    /// chave.
    #[must_use]
    pub fn is_authentic(&self) -> bool {
        let key = bytes(&self.public_key).and_then(|key| VerifyingKey::from_bytes(&key).ok());
        let signature = bytes(&self.signature).map(|bytes| Signature::from_bytes(&bytes));
        key.zip(signature)
            .is_some_and(|(key, signature)| key.verify_strict(&self.message(), &signature).is_ok())
    }

    /// `domínio || "\0" || JCS([caseId, seq, eventHash])`.
    fn message(&self) -> Vec<u8> {
        let mut message = [DOMAIN.as_bytes(), &[0]].concat();
        // Texto e um inteiro têm sempre forma canónica; sem ela, nada confere.
        if let Ok(content) = canonical(&json!([self.case_id, self.seq, self.event_hash])) {
            message.extend(content.into_bytes());
        }
        message
    }
}

impl Chain {
    /// Compara os eventos, por ordem de `seq`, com um checkpoint **autêntico** do mesmo caso. O que
    /// vier depois dele não é coberto.
    #[must_use]
    pub fn compare(&self, events: &[Link], checkpoint: &Checkpoint) -> Comparison {
        let end = events.partition_point(|event| event.seq <= checkpoint.seq);
        let covered = events.get(..end).unwrap_or_default();
        if self.verify(covered.iter().cloned()).is_err() {
            return Comparison::Different;
        }
        match covered.last() {
            Some(last) if last.seq == checkpoint.seq => {
                if last.event_hash == checkpoint.event_hash {
                    Comparison::Matches
                } else {
                    Comparison::Different
                }
            }
            // Falta um pelo meio, e não os últimos.
            _ if end < events.len() => Comparison::Different,
            _ => Comparison::Truncated,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Só hexadecimal minúsculo, e com o tamanho certo.
fn bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
        return None;
    };
    let bytes: Option<Vec<u8>> = pairs
        .iter()
        .map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?))
        .collect();
    bytes?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::GENESIS;

    const SEED: [u8; 32] = [7; 32];

    fn chain(names: &[&str]) -> Vec<Link> {
        let mut events = Vec::<Link>::new();
        for (seq, name) in (1..).zip(names) {
            let prev_hash = events
                .last()
                .map_or(GENESIS, |last| last.event_hash.as_str())
                .to_owned();
            let payload = json!({"name": name});
            events.push(Link {
                seq,
                event_hash: Chain::custody("caso")
                    .hash(seq, &payload, &prev_hash)
                    .unwrap(),
                payload,
                prev_hash,
            });
        }
        events
    }

    fn at(event: &Link) -> Checkpoint {
        Checkpoint::sign(&SEED, "caso", event.seq, &event.event_hash)
    }

    /// CUST-002.
    #[test]
    fn an_external_checkpoint_reveals_a_shorter_or_rewritten_chain() {
        let custody = Chain::custody("caso");
        let events = chain(&["a", "b", "c", "d"]);
        let checkpoint = at(&events[2]);
        let compare = |events: &[Link]| custody.compare(events, &checkpoint);
        assert_eq!(compare(&events), Comparison::Matches);
        assert_eq!(compare(&events[..3]), Comparison::Matches);
        // Sem os últimos, a cadeia continua a conferir por si: só o checkpoint o mostra.
        assert_eq!(custody.verify(events[..2].to_vec()), Ok(()));
        assert_eq!(compare(&events[..2]), Comparison::Truncated);
        assert_eq!(compare(&[]), Comparison::Truncated);
        // Reposta uma cópia antiga e continuada com outros eventos.
        let rewritten = chain(&["a", "b", "x", "y", "z"]);
        assert_eq!(custody.verify(rewritten.clone()), Ok(()));
        assert_eq!(compare(&rewritten), Comparison::Different);
        // Um evento anterior mudado, sem refazer o resto.
        let mut altered = events.clone();
        altered[0].payload = json!({"name": "x"});
        assert_eq!(compare(&altered), Comparison::Different);
        let mut missing = events.clone();
        missing.remove(2);
        assert_eq!(compare(&missing), Comparison::Different);
        // O que vem depois não é coberto.
        let mut later = events;
        later[3].payload = json!({"name": "x"});
        assert_eq!(compare(&later), Comparison::Matches);
    }

    #[test]
    fn a_signature_covers_every_field() {
        let original = Checkpoint::sign(&SEED, "caso", 3, GENESIS);
        assert!(original.is_authentic());
        assert_eq!(original, Checkpoint::sign(&SEED, "caso", 3, GENESIS));

        let other = Checkpoint::sign(&[8; 32], "caso", 3, GENESIS);
        assert!(other.is_authentic());
        let changes: [fn(&mut Checkpoint, &Checkpoint); 7] = [
            |checkpoint, _| checkpoint.case_id.push('x'),
            |checkpoint, _| checkpoint.seq += 1,
            |checkpoint, _| checkpoint.event_hash.push('0'),
            |checkpoint, other| checkpoint.public_key.clone_from(&other.public_key),
            |checkpoint, other| checkpoint.signature.clone_from(&other.signature),
            |checkpoint, _| checkpoint.signature = checkpoint.signature.to_uppercase(),
            |checkpoint, _| checkpoint.public_key.clear(),
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let mut changed = original.clone();
            change(&mut changed, &other);
            assert!(!changed.is_authentic(), "{index}");
        }
    }

    /// Calculado à parte, para que mudar o formato seja uma decisão visível.
    #[test]
    fn the_format_is_fixed() {
        let checkpoint = Checkpoint::sign(&SEED, "caso", 3, GENESIS);
        assert_eq!(
            serde_json::to_value(&checkpoint).unwrap(),
            json!({
                "checkpointVersion": "1.0",
                "caseId": "caso",
                "seq": 3,
                "eventHash": GENESIS,
                "publicKey": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
                "signature": "d0cdb42973dd0732a09e682ce5652441a811093ccce53c737b8fca703b7e262445068dc975d87e73ddda356d1023e97671d714bde6a14a7dcc64ffe951c3d00f",
            })
        );
    }
}
