//! Casos e membros: regras puras.

#![forbid(unsafe_code)]

use domain_identity::{Role, visible_text};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CaseStatus {
    Open,
    Closed,
    Archived,
}

impl CaseStatus {
    pub const ALL: [Self; 3] = [Self::Open, Self::Closed, Self::Archived];

    /// O inverso de [`CaseStatus::as_str`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "OPEN",
            Self::Closed => "CLOSED",
            Self::Archived => "ARCHIVED",
        }
    }

    /// Só se arquiva um caso fechado. Um arquivado também se pode reabrir, com motivo.
    #[must_use]
    pub fn can_become(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Open, Self::Closed)
                | (Self::Closed, Self::Archived)
                | (Self::Closed | Self::Archived, Self::Open)
        )
    }
}

/// O que a pessoa escreve sobre um caso. Só fica na `case.db`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseDetails {
    pub reference: String,
    pub title: String,
    pub classification: String,
    /// Número atribuído por uma entidade externa. Nunca é validado (ADR-020).
    pub process_number: Option<String>,
}

impl CaseDetails {
    /// Cada texto tem 1 a 200 caracteres visíveis; só o número de processo pode faltar.
    #[must_use]
    pub fn parse(
        reference: &str,
        title: &str,
        classification: &str,
        process_number: &str,
    ) -> Option<Self> {
        let text = |text| visible_text(text, 200);
        Some(Self {
            reference: text(reference)?,
            title: text(title)?,
            classification: text(classification)?,
            process_number: match process_number.trim() {
                "" => None,
                number => Some(text(number)?),
            },
        })
    }
}

/// Motivo para reabrir um caso: 1 a 500 caracteres visíveis.
#[must_use]
pub fn reason(text: &str) -> Option<String> {
    visible_text(text, 500)
}

/// Uma nota de quem examina: 1 a 2000 caracteres visíveis.
#[must_use]
pub fn note(text: &str) -> Option<String> {
    visible_text(text, 2000)
}

/// O nome, a versão ou a origem de uma lista de hashes: 1 a 200 caracteres visíveis.
#[must_use]
pub fn list_text(text: &str) -> Option<String> {
    visible_text(text, 200)
}

/// Onde se guardou um checkpoint: 1 a 500 caracteres visíveis.
#[must_use]
pub fn location(text: &str) -> Option<String> {
    visible_text(text, 500)
}

/// Número neutro de um caso, como `FS-2026-0042`.
#[must_use]
pub fn case_number(year: i32, number: u32) -> String {
    format!("{}{number:04}", case_number_prefix(year))
}

/// O que os números dos casos de um ano têm em comum.
#[must_use]
pub fn case_number_prefix(year: i32) -> String {
    format!("FS-{year:04}-")
}

/// Pessoa que vai receber a chave de um caso novo.
#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub user_id: &'a str,
    pub role: Role,
    pub key_verified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembersError {
    /// É a mesma pessoa, ou um administrador, que nunca abre casos.
    NotEligible,
    /// Uma das chaves está por verificar.
    KeyNotVerified,
    /// Nenhum membro é responsável de laboratório.
    NoManager,
    /// Ficaria só um membro.
    TooFew,
}

/// Se estas duas pessoas podem começar um caso (`docs/07-SECURITY.md`, secção 3).
///
/// # Errors
/// A primeira regra que falha.
pub fn check_first_members(
    creator: Candidate<'_>,
    second: Candidate<'_>,
) -> Result<(), MembersError> {
    let members = [creator, second];
    if creator.user_id == second.user_id || members.iter().any(|member| member.role == Role::Admin)
    {
        return Err(MembersError::NotEligible);
    }
    if !members.iter().all(|member| member.key_verified) {
        return Err(MembersError::KeyNotVerified);
    }
    if !members.iter().any(|member| member.role == Role::LabManager) {
        return Err(MembersError::NoManager);
    }
    Ok(())
}

/// Se esta pessoa pode ser incluída num caso que já existe.
///
/// # Errors
/// A primeira regra que falha.
pub fn check_new_member(person: Candidate<'_>) -> Result<(), MembersError> {
    if person.role == Role::Admin {
        return Err(MembersError::NotEligible);
    }
    if !person.key_verified {
        return Err(MembersError::KeyNotVerified);
    }
    Ok(())
}

/// Se um caso pode ficar só com estes membros, dados por perfil e se o conseguem abrir.
///
/// # Errors
/// [`MembersError::NoManager`] sem um responsável que o consiga abrir; [`MembersError::TooFew`] com
/// menos de dois membros.
pub fn check_remaining(members: &[(Role, bool)]) -> Result<(), MembersError> {
    if !members.contains(&(Role::LabManager, true)) {
        return Err(MembersError::NoManager);
    }
    if members.len() < 2 {
        return Err(MembersError::TooFew);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_case_is_archived_only_after_it_is_closed() {
        use CaseStatus::{Archived, Closed, Open};
        let mut allowed = Vec::new();
        for from in CaseStatus::ALL {
            for to in CaseStatus::ALL {
                if from.can_become(to) {
                    allowed.push((from, to));
                }
            }
        }
        let expected = [
            (Open, Closed),
            (Closed, Open),
            (Closed, Archived),
            (Archived, Open),
        ];
        assert_eq!(allowed, expected);
    }

    /// CASE-002.
    #[test]
    fn two_members_and_an_active_manager_always_remain() {
        let manager = (Role::LabManager, true);
        let operator = (Role::Operator, true);
        assert_eq!(check_remaining(&[manager, operator]), Ok(()));
        assert_eq!(check_remaining(&[manager]), Err(MembersError::TooFew));
        let no_manager = Err(MembersError::NoManager);
        assert_eq!(check_remaining(&[operator, operator]), no_manager);
        let disabled = (Role::LabManager, false);
        assert_eq!(check_remaining(&[disabled, operator]), no_manager);
        assert_eq!(check_remaining(&[]), no_manager);
    }

    #[test]
    fn only_verified_people_who_open_cases_can_be_added() {
        for role in Role::ALL {
            let person = |key_verified| Candidate {
                user_id: "x",
                role,
                key_verified,
            };
            let admin = role == Role::Admin;
            let expected = if admin {
                Err(MembersError::NotEligible)
            } else {
                Ok(())
            };
            assert_eq!(check_new_member(person(true)), expected);
            assert!(check_new_member(person(false)).is_err());
        }
    }

    #[test]
    fn only_the_process_number_is_optional() {
        let details = CaseDetails::parse(" Praia ", "Furto", "Interno", "  ").unwrap();
        assert_eq!(details.reference, "Praia");
        assert_eq!(details.process_number, None);
        let details = CaseDetails::parse("a", "b", "c", " 12/2026 ").unwrap();
        assert_eq!(details.process_number.as_deref(), Some("12/2026"));

        let long = "é".repeat(200);
        assert!(CaseDetails::parse(&long, &long, &long, &long).is_some());
        let longer = "é".repeat(201);
        for wrong in ["", " ", "a\nb", "\u{202e}a", &longer] {
            assert_eq!(CaseDetails::parse(wrong, "b", "c", ""), None, "{wrong:?}");
            assert_eq!(CaseDetails::parse("a", wrong, "c", ""), None, "{wrong:?}");
            assert_eq!(CaseDetails::parse("a", "b", wrong, ""), None, "{wrong:?}");
        }
        for wrong in ["a\nb", "\u{202e}a", &longer] {
            assert_eq!(CaseDetails::parse("a", "b", "c", wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn case_numbers_are_neutral_and_never_cut() {
        assert_eq!(case_number(2026, 42), "FS-2026-0042");
        assert_eq!(case_number(2026, 12345), "FS-2026-12345");
    }

    /// CASE-002.
    #[test]
    fn a_case_starts_with_two_verified_people_one_of_them_a_manager() {
        let person = |user_id, role, key_verified| Candidate {
            user_id,
            role,
            key_verified,
        };
        for one in Role::ALL {
            for other in Role::ALL {
                let expected = if one == Role::Admin || other == Role::Admin {
                    Err(MembersError::NotEligible)
                } else if one != Role::LabManager && other != Role::LabManager {
                    Err(MembersError::NoManager)
                } else {
                    Ok(())
                };
                let found = check_first_members(person("a", one, true), person("b", other, true));
                assert_eq!(found, expected, "{one:?} {other:?}");
            }
        }
        let check = |creator, second| {
            check_first_members(creator, person(second, Role::LabManager, second != "por"))
        };
        let ana = person("ana", Role::LabManager, true);
        assert_eq!(check(ana, "ana"), Err(MembersError::NotEligible));
        assert_eq!(check(ana, "por"), Err(MembersError::KeyNotVerified));
        let unverified = person("ana", Role::Operator, false);
        assert_eq!(check(unverified, "rui"), Err(MembersError::KeyNotVerified));
    }
}
