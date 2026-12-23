#![forbid(unsafe_code)]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Declarar o comando faz com que só corra com permissão explícita.
    let manifest = tauri_build::AppManifest::new().commands(&["get_app_status"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
