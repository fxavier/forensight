//! Casos de uso, chamados pelo host e pelos testes, sem Tauri.

#![forbid(unsafe_code)]

/// Estado da aplicação, visível sem sessão iniciada.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AppStatus {
    pub version: &'static str,
}

/// Devolve o estado da aplicação.
#[must_use]
pub fn app_status() -> AppStatus {
    AppStatus {
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[cfg(test)]
mod tests {
    use super::app_status;

    #[test]
    fn version_matches_the_version_file() {
        assert_eq!(
            app_status().version,
            include_str!("../../../VERSION").trim()
        );
    }
}
