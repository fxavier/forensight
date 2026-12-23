//! Planos e máquina de estados de uma sessão (`docs/04-ERD.md`): regras puras.

#![forbid(unsafe_code)]

use domain_identity::visible_text;
use serde::Serialize;

/// Estado de uma sessão já confirmada. Antes disso, o plano só existe na memória da aplicação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SessionStatus {
    /// Confirmada, com a autorização por gastar.
    Ready,
    Running,
    Completed,
    Partial,
    Failed,
    /// O processo acabou a meio: falta apurar o que ficou.
    Interrupted,
}

impl SessionStatus {
    pub const ALL: [Self; 6] = [
        Self::Ready,
        Self::Running,
        Self::Completed,
        Self::Partial,
        Self::Failed,
        Self::Interrupted,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "READY",
            Self::Running => "RUNNING",
            Self::Completed => "COMPLETED",
            Self::Partial => "PARTIAL",
            Self::Failed => "FAILED",
            Self::Interrupted => "INTERRUPTED",
        }
    }

    /// O inverso de [`SessionStatus::as_str`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }

    /// Como acaba uma sessão que correu até ao fim, pelo número de itens adquiridos.
    #[must_use]
    pub const fn finished(acquired: u64, total: u64) -> Self {
        match acquired {
            0 => Self::Failed,
            _ if acquired == total => Self::Completed,
            _ => Self::Partial,
        }
    }
}

/// O que o operador escreve sobre uma importação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportDetails {
    pub source_description: String,
    pub purpose: Option<String>,
    pub authorization_reference: Option<String>,
}

/// Limite técnico dos textos livres: o plano tem de caber numa mensagem.
const FREE_TEXT: usize = 10_000;

impl ImportDetails {
    /// A descrição da origem tem 1 a 500 caracteres visíveis. A finalidade e a referência são livres
    /// e podem faltar: o programa não as interpreta nem valida (ADR-020).
    #[must_use]
    pub fn parse(
        source_description: &str,
        purpose: &str,
        authorization_reference: &str,
    ) -> Option<Self> {
        // `None` por fora: excede o limite. Por dentro: não foi indicada.
        let free = |text: &str| {
            (text.chars().count() <= FREE_TEXT)
                .then(|| Some(text.trim().to_owned()).filter(|text| !text.is_empty()))
        };
        Some(Self {
            source_description: visible_text(source_description, 500)?,
            purpose: free(purpose)?,
            authorization_reference: free(authorization_reference)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_complete_only_with_every_item() {
        let finished = SessionStatus::finished;
        assert_eq!(finished(3, 3), SessionStatus::Completed);
        assert_eq!(finished(1, 3), SessionStatus::Partial);
        assert_eq!(finished(0, 3), SessionStatus::Failed);
        assert_eq!(finished(0, 0), SessionStatus::Failed);
        for status in SessionStatus::ALL {
            assert_eq!(SessionStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(SessionStatus::parse("OUTRO"), None);
    }

    #[test]
    fn purpose_and_reference_are_free_and_optional() {
        let parse = ImportDetails::parse;
        let details = parse(" Telemóvel ", "", "  ").unwrap();
        assert_eq!(details.source_description, "Telemóvel");
        assert_eq!(details.purpose, None);
        assert_eq!(details.authorization_reference, None);
        let odd = "§§ qualquer coisa\n\tem duas linhas <b>";
        let details = parse("x", odd, "???").unwrap();
        assert_eq!(details.purpose.as_deref(), Some(odd));
        assert_eq!(details.authorization_reference.as_deref(), Some("???"));
        assert_eq!(parse(" ", "", ""), None);
        assert_eq!(parse("x", &"a".repeat(FREE_TEXT + 1), ""), None);
    }
}
