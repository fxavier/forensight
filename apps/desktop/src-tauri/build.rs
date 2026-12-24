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
        "set_password",
        "list_users",
        "create_user",
        "set_user_role",
        "disable_user",
        "verify_user_key",
        "get_recovery_key",
        "create_recovery_key",
        "test_recovery_key",
        "list_cases",
        "create_case",
        "get_case",
        "list_custody",
        "set_case_member",
        "close_case",
        "reopen_case",
        "archive_case",
        "reset_user",
        "restore_case_member",
        "select_import_source",
        "prepare_import",
        "start_import",
        "cancel_import",
        "list_evidence",
        "list_import_items",
        "verify_evidence",
        "cancel_verification",
        "create_checkpoint",
        "anchor_checkpoint",
        "save_checkpoint",
        "verify_custody",
        "void_import",
        "restore_voided_import",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
