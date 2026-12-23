//! Dados de uma conta.

/// Perfil de um utilizador (`docs/07-SECURITY.md`, secção 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Admin,
    LabManager,
    Operator,
    Examiner,
    Reviewer,
}

impl Role {
    const ALL: [Self; 5] = [
        Self::Admin,
        Self::LabManager,
        Self::Operator,
        Self::Examiner,
        Self::Reviewer,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "ADMIN",
            Self::LabManager => "LAB_MANAGER",
            Self::Operator => "OPERATOR",
            Self::Examiner => "EXAMINER",
            Self::Reviewer => "REVIEWER",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.as_str() == text)
    }
}

/// Nome com que se entra: 3 a 32 letras ASCII, algarismos, `.`, `-` ou `_`, em minúsculas.
///
/// Só ASCII, para que duas contas não tenham nomes que parecem iguais.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Username(String);

impl Username {
    /// Normaliza e valida. Maiúsculas e espaços à volta não distinguem contas.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let name = text.trim().to_ascii_lowercase();
        let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        ((3..=32).contains(&name.len()) && name.bytes().all(allowed)).then_some(Self(name))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Nome da pessoa, como aparece na interface e nos registos: 1 a 100 caracteres visíveis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayName(String);

impl DisplayName {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let name = text.trim();
        ((1..=100).contains(&name.chars().count()) && !name.chars().any(char::is_control))
            .then(|| Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

const MIN_PASSWORD: usize = 12;
/// Muito acima do que alguém escreve; limita o que se envia ao broker.
const MAX_PASSWORD: usize = 256;

/// Uma palavra-passe nova tem pelo menos 12 caracteres, sem regras de composição.
#[must_use]
pub fn is_acceptable_password(password: &str) -> bool {
    password.chars().count() >= MIN_PASSWORD && may_be_password(password)
}

/// Se `password` for longa de mais, não pode ser a de nenhuma conta.
#[must_use]
pub fn may_be_password(password: &str) -> bool {
    password.chars().count() <= MAX_PASSWORD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_survive_a_round_trip() {
        for role in Role::ALL {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
        assert_eq!(Role::parse("admin"), None);
    }

    #[test]
    fn usernames_are_normalised() {
        let name = Username::parse("  Ana.Maria-2_x ").unwrap();
        assert_eq!(name.as_str(), "ana.maria-2_x");
        for invalid in ["", "ab", "joão", "ana maria", "аna", &"a".repeat(33)] {
            assert_eq!(Username::parse(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn display_names_are_trimmed_and_visible() {
        assert_eq!(
            DisplayName::parse(" João Sitoe ").unwrap().as_str(),
            "João Sitoe"
        );
        for invalid in ["", "   ", "a\nb", "a\u{0}", &"a".repeat(101)] {
            assert_eq!(DisplayName::parse(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn password_length_counts_characters() {
        assert!(!is_acceptable_password("ááááááááááá"));
        assert!(is_acceptable_password("áááááááááááá"));
        assert!(is_acceptable_password(&"a".repeat(256)));
        assert!(!is_acceptable_password(&"a".repeat(257)));
        assert!(may_be_password("curta"));
    }
}
