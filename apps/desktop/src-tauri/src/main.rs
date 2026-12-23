//! Host Tauri: expõe os casos de uso à janela principal.

#![forbid(unsafe_code)]
// Sem consola em Windows; em debug fica, para ver os erros.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use app_services::AppStatus;

#[tauri::command]
fn get_app_status() -> AppStatus {
    app_services::app_status()
}

fn context() -> tauri::Context {
    tauri::generate_context!()
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_app_status])
        .run(context())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tauri::utils::acl::capability::CapabilityFile;

    use super::context;

    #[test]
    fn the_window_can_only_read_the_app_status() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        let [file] = files.as_slice() else {
            panic!("expected exactly one capability file, found {files:?}");
        };
        let CapabilityFile::Capability(capability) = CapabilityFile::load(file).unwrap() else {
            panic!("expected a single capability in {file:?}");
        };
        let granted: Vec<_> = capability
            .permissions
            .iter()
            .map(|permission| permission.identifier().get())
            .collect();

        assert_eq!(granted, ["allow-get-app-status"]);
        assert_eq!(capability.windows, ["main"]);
        assert!(capability.webviews.is_empty());
        assert!(capability.remote.is_none());
    }

    #[test]
    fn the_embedded_config_is_closed_by_default() {
        let context = context();
        let app = &context.config().app;
        let csp = app.security.csp.as_ref().expect("CSP is set").to_string();

        // Texto completo: abrir a CSP tem de ser uma decisão visível aqui.
        assert_eq!(
            csp,
            "default-src 'none'; script-src 'self'; style-src 'self'; \
             connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'"
        );
        assert!(app.security.capabilities.is_empty());
        assert!(!app.with_global_tauri);
    }
}
