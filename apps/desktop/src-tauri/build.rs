#![forbid(unsafe_code)]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Declarar os comandos faz com que só corram com permissão explícita.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "get_app_status",
        "bootstrap",
        "login",
        "logout",
        "lock",
        "reauthenticate",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
