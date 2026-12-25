//! Planos e máquina de estados de uma sessão (`docs/04-ERD.md`): regras puras.

#![forbid(unsafe_code)]

use std::path::is_separator;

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
    /// Alguém pediu para parar: falta o broker acabar o que tem em mãos.
    Cancelling,
    Cancelled,
    /// O processo acabou a meio: falta apurar o que ficou.
    Interrupted,
}

impl SessionStatus {
    pub const ALL: [Self; 8] = [
        Self::Ready,
        Self::Running,
        Self::Completed,
        Self::Partial,
        Self::Failed,
        Self::Cancelling,
        Self::Cancelled,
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
            Self::Cancelling => "CANCELLING",
            Self::Cancelled => "CANCELLED",
            Self::Interrupted => "INTERRUPTED",
        }
    }

    /// O inverso de [`SessionStatus::as_str`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }

    /// Como acaba uma sessão, pelo número de itens adquiridos. `cancelled` diz se um cancelamento
    /// deixou algum por fazer: um que chegou depois de se tentar tudo não cancelou nada.
    #[must_use]
    pub const fn finished(acquired: u64, total: u64, cancelled: bool) -> Self {
        match acquired {
            _ if acquired == total && total > 0 => Self::Completed,
            _ if cancelled => Self::Cancelled,
            0 => Self::Failed,
            _ => Self::Partial,
        }
    }

    /// Como fica uma sessão interrompida, depois de se apurar o que ficou no cofre. Nunca é
    /// `Completed`, mesmo com tudo selado: não correu do princípio ao fim.
    #[must_use]
    pub const fn reconciled(acquired: u64) -> Self {
        if acquired > 0 {
            Self::Partial
        } else {
            Self::Failed
        }
    }
}

/// O que se junta ao nome de uma base SQLite nos seus ficheiros auxiliares.
pub const HELPERS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// O nome da base SQLite a que este ficheiro pertence, ou o próprio nome se não for auxiliar de
/// nenhuma.
#[must_use]
pub fn database_name(name: &str) -> &str {
    HELPERS
        .into_iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        // Também recebe caminhos: um ficheiro chamado só `-wal` não é auxiliar de nada.
        .filter(|base| {
            base.chars()
                .next_back()
                .is_some_and(|last| !is_separator(last))
        })
        .unwrap_or(name)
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
        assert_eq!(finished(3, 3, false), SessionStatus::Completed);
        assert_eq!(finished(1, 3, false), SessionStatus::Partial);
        assert_eq!(finished(0, 3, false), SessionStatus::Failed);
        assert_eq!(finished(0, 0, false), SessionStatus::Failed);
        assert_eq!(finished(3, 3, true), SessionStatus::Completed);
        assert_eq!(finished(1, 3, true), SessionStatus::Cancelled);
        assert_eq!(finished(0, 3, true), SessionStatus::Cancelled);
        assert_eq!(SessionStatus::reconciled(3), SessionStatus::Partial);
        assert_eq!(SessionStatus::reconciled(0), SessionStatus::Failed);
        for status in SessionStatus::ALL {
            assert_eq!(SessionStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(SessionStatus::parse("OUTRO"), None);
    }

    #[test]
    fn a_database_and_its_helpers_share_a_name() {
        for name in ["a.db", "a.db-wal", "a.db-shm", "a.db-journal"] {
            assert_eq!(database_name(name), "a.db");
        }
        for name in ["-wal", "wal", "a.db-wal2", "a-walk", "/x/-wal", "/x/-shm"] {
            assert_eq!(database_name(name), name);
        }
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
