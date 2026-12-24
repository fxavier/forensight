//! Eventos encadeados: cada um inclui o hash do anterior.

use std::{borrow::Borrow, fmt};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::canonical::{NotCanonical, canonical};

/// `prevHash` do primeiro evento.
pub const GENESIS: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// Identifica uma cadeia, para que um evento de uma não sirva noutra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    /// Separa os domínios de uso do SHA-256.
    domain: &'static str,
    /// Separa as cadeias do mesmo domínio.
    scope: String,
}

/// Evento tal como está guardado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub seq: i64,
    pub payload: Value,
    pub prev_hash: String,
    pub event_hash: String,
}

/// Primeiro ponto em que a cadeia deixa de bater certo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Break {
    pub seq: i64,
    pub kind: BreakKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakKind {
    /// Falta o evento com este número.
    Missing,
    /// Há um evento a mais, com um número já usado.
    Inserted,
    /// O conteúdo não corresponde ao hash do evento.
    Altered,
    /// O evento é coerente, mas não continua o anterior: um dos dois foi trocado.
    Unlinked,
}

impl fmt::Display for Break {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "chain broken at event {}: {:?}", self.seq, self.kind)
    }
}

impl std::error::Error for Break {}

impl Chain {
    /// Auditoria administrativa, na `app.db`.
    #[must_use]
    pub fn audit() -> Self {
        Self {
            domain: "forensight/audit/v1",
            scope: "app.db".to_owned(),
        }
    }

    /// Custódia de um caso, na sua `case.db`.
    #[must_use]
    pub fn custody(case_id: &str) -> Self {
        Self {
            domain: "forensight/custody/v1",
            scope: case_id.to_owned(),
        }
    }

    /// Hash do evento `seq`: `SHA-256(domínio || "\0" || JCS([scope, seq, payload, prevHash]))`.
    ///
    /// # Errors
    /// Se `payload` tiver um número sem forma canónica.
    pub fn hash(&self, seq: i64, payload: &Value, prev_hash: &str) -> Result<String, NotCanonical> {
        // Parte a parte, para não copiar o conteúdo: um caso pode ter centenas de milhares de eventos.
        let content = format!(
            "[{},{},{},{}]",
            canonical(&json!(self.scope))?,
            canonical(&json!(seq))?,
            canonical(payload)?,
            canonical(&json!(prev_hash))?,
        );
        let digest = Sha256::new()
            .chain_update(self.domain)
            .chain_update([0])
            .chain_update(content)
            .finalize();
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(format!("sha256:{hex}"))
    }

    /// Confirma os eventos, dados por ordem de `seq`. Não deteta a falta dos últimos: isso exige
    /// um checkpoint externo.
    ///
    /// # Errors
    /// O primeiro evento alterado, retirado ou inserido.
    pub fn verify<E: Borrow<Link>>(
        &self,
        events: impl IntoIterator<Item = E>,
    ) -> Result<(), Break> {
        let mut last: Option<E> = None;
        for item in events {
            let event: &Link = item.borrow();
            let (last_seq, last_hash) = match &last {
                Some(last) => (last.borrow().seq, last.borrow().event_hash.as_str()),
                None => (0, GENESIS),
            };
            let expected = last_seq + 1;
            let broken = |seq, kind| Err(Break { seq, kind });
            if event.seq > expected {
                return broken(expected, BreakKind::Missing);
            }
            if event.seq < expected {
                return broken(event.seq, BreakKind::Inserted);
            }
            let hash = self.hash(event.seq, &event.payload, &event.prev_hash);
            if hash.as_ref() != Ok(&event.event_hash) {
                return broken(event.seq, BreakKind::Altered);
            }
            if event.prev_hash != last_hash {
                return broken(event.seq, BreakKind::Unlinked);
            }
            last = Some(item);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: i64, name: &str, prev_hash: &str) -> Link {
        let payload = json!({"name": name});
        Link {
            seq,
            event_hash: Chain::audit().hash(seq, &payload, prev_hash).unwrap(),
            payload,
            prev_hash: prev_hash.to_owned(),
        }
    }

    fn events() -> Vec<Link> {
        let mut events = Vec::<Link>::new();
        for (seq, name) in (1..).zip(["a", "b", "c", "d"]) {
            let prev = events
                .last()
                .map_or(GENESIS, |last| last.event_hash.as_str());
            events.push(event(seq, name, prev));
        }
        events
    }

    fn verify(events: Vec<Link>) -> Result<(), (i64, BreakKind)> {
        Chain::audit()
            .verify(events)
            .map_err(|found| (found.seq, found.kind))
    }

    /// Calculado à parte, para que mudar o formato seja uma decisão visível.
    #[test]
    fn the_hash_format_is_fixed() {
        let hash = Chain::audit().hash(1, &json!({"b": 1, "a": "é"}), GENESIS);
        assert_eq!(
            hash.unwrap(),
            "sha256:832bb06f3934243ddd7a15192bbefee67192798551ee5493d995219ed15810ee"
        );
        let hash = Chain::custody("caso").hash(1, &json!({"b": 1, "a": "é"}), GENESIS);
        assert_eq!(
            hash.unwrap(),
            "sha256:8a6c09f28f07d35044ce78ac35e5c25c093dbe19b24851009de33f891abff8b9"
        );
    }

    #[test]
    fn domain_and_scope_separate_chains() {
        let hash = |domain, scope: &str| {
            let scope = scope.to_owned();
            Chain { domain, scope }.hash(1, &json!({}), GENESIS)
        };
        assert_ne!(hash("a", "x"), hash("b", "x"));
        assert_ne!(hash("a", "x"), hash("a", "y"));
    }

    #[test]
    fn an_intact_chain_is_accepted() {
        assert_eq!(verify(vec![]), Ok(()));
        assert_eq!(verify(events()), Ok(()));
    }

    #[test]
    fn an_altered_event_is_located() {
        let mut altered = events();
        altered[1].payload = json!({"name": "x"});
        assert_eq!(verify(altered), Err((2, BreakKind::Altered)));

        // Com o hash refeito, é o evento seguinte que o denuncia.
        let mut rehashed = events();
        rehashed[1] = event(2, "x", &rehashed[0].event_hash);
        assert_eq!(verify(rehashed), Err((3, BreakKind::Unlinked)));
    }

    #[test]
    fn a_removed_event_is_located() {
        for index in 0..3 {
            let mut removed = events();
            removed.remove(index);
            let seq = i64::try_from(index).unwrap() + 1;
            assert_eq!(verify(removed), Err((seq, BreakKind::Missing)));
        }

        // Retirado e com o seguinte renumerado para tapar a falha.
        let mut renumbered = events();
        renumbered.remove(1);
        renumbered[1].seq = 2;
        assert_eq!(verify(renumbered), Err((2, BreakKind::Altered)));
    }

    #[test]
    fn an_inserted_event_is_located() {
        let mut repeated = events();
        repeated.insert(2, event(2, "x", GENESIS));
        assert_eq!(verify(repeated), Err((2, BreakKind::Inserted)));

        let mut foreign = events();
        foreign.push(event(5, "x", GENESIS));
        assert_eq!(verify(foreign), Err((5, BreakKind::Unlinked)));
    }
}
