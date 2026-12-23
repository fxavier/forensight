//! Entrada única de todos os comandos da interface.

use serde::Serialize;

use crate::broker::{Broker, BrokerState};

/// Comando pedido pela interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    GetAppStatus,
}

/// Resposta a um comando, serializada sem invólucro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Reply {
    AppStatus(AppStatus),
}

/// Estado da aplicação, visível sem sessão iniciada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AppStatus {
    pub version: &'static str,
    pub broker: BrokerState,
}

/// Executa os comandos. A verificação de sessão e de permissão entra aqui, com a DF-005.
#[derive(Debug)]
pub struct Dispatcher {
    broker: Broker,
}

impl Dispatcher {
    #[must_use]
    pub fn new(broker: Broker) -> Self {
        Self { broker }
    }

    /// Broker que serve os comandos, para diagnóstico.
    #[must_use]
    pub fn broker(&self) -> &Broker {
        &self.broker
    }

    /// Termina o broker. A chamar ao fechar a aplicação.
    pub fn shutdown(&self) {
        self.broker.shutdown();
    }

    #[must_use]
    pub fn dispatch(&self, command: Command) -> Reply {
        match command {
            Command::GetAppStatus => Reply::AppStatus(AppStatus {
                version: env!("CARGO_PKG_VERSION"),
                broker: self.broker.state(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use ts_rs::{Config, TS};

    use super::{AppStatus, BrokerState};

    #[test]
    fn version_matches_the_version_file() {
        assert_eq!(
            env!("CARGO_PKG_VERSION"),
            include_str!("../../../VERSION").trim()
        );
    }

    /// Para regenerar: `UPDATE_CONTRACTS=1 cargo test -p app-services typescript`.
    #[test]
    fn typescript_matches_the_rust_types() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/generated.ts");
        let config = Config::default();
        let generated = format!(
            "// Gerado a partir de crates/app-services. Não editar.\n\nexport {}\n\nexport {}\n",
            BrokerState::decl(&config),
            AppStatus::decl(&config),
        );
        if std::env::var_os("UPDATE_CONTRACTS").is_some() {
            fs::write(&path, &generated).unwrap();
        }
        assert!(
            fs::read_to_string(&path).unwrap_or_default() == generated,
            "generated.ts is out of date; run UPDATE_CONTRACTS=1 cargo test -p app-services typescript"
        );
    }
}
