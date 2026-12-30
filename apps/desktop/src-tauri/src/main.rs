//! Host Tauri: expõe os casos de uso à janela principal.

#![forbid(unsafe_code)]
// Sem consola em Windows; em debug fica, para ver os erros.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod media;

use std::{
    env, io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::mpsc,
};

use app_services::{
    AddHashListInput, AnchorCheckpointInput, ArtifactsInput, BackupFilesInput, BookmarkFileInput,
    BookmarkInput, BootstrapInput, Broker, CaseInput, CheckpointInput, Command, CommandError,
    CommandErrorCode, CompareInput, ConversationInput, ConversationsInput, CreateCaseInput,
    CreateUserInput, CustodyInput, Dispatcher, DocumentInput, ExportPackageInput, FilesInput,
    ImagesInput, ImportInput, ImportItemsInput, JobInput, LinksInput, LoginInput, MediaInput,
    PrepareImportInput, PreviewExportInput, ReadImagesInput, ReauthenticateInput, RecoverCaseInput,
    ReopenCaseInput, Reply, RestoreCaseMemberInput, RowsInput, SearchInput, SelectSourceInput,
    SetCaseMemberInput, SetPasswordInput, SetUserRoleInput, SimilarInput, StartImportInput,
    StartProcessingInput, TestRecoveryKeyInput, Timeouts, UseHashListInput, UserInput,
    VerifyEvidenceInput, VerifyUserKeyInput, VoidImportInput,
};
use components::{Refusal, confirm};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewWindow};

type Answer = Result<Reply, CommandError>;

#[tauri::command]
fn get_app_status(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::GetAppStatus)
}

// Os restantes esperam pelo broker: `async` tira-os da thread que desenha a janela.

#[tauri::command(async)]
fn bootstrap(dispatcher: State<'_, Dispatcher>, input: BootstrapInput) -> Answer {
    dispatcher.dispatch(Command::Bootstrap(input))
}

#[tauri::command(async)]
fn login(dispatcher: State<'_, Dispatcher>, input: LoginInput) -> Answer {
    dispatcher.dispatch(Command::Login(input))
}

#[tauri::command(async)]
fn logout(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::Logout)
}

#[tauri::command(async)]
fn lock(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::Lock)
}

#[tauri::command(async)]
fn reauthenticate(dispatcher: State<'_, Dispatcher>, input: ReauthenticateInput) -> Answer {
    dispatcher.dispatch(Command::Reauthenticate(input))
}

#[tauri::command(async)]
fn set_password(dispatcher: State<'_, Dispatcher>, input: SetPasswordInput) -> Answer {
    dispatcher.dispatch(Command::SetPassword(input))
}

#[tauri::command(async)]
fn list_users(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::ListUsers)
}

#[tauri::command(async)]
fn create_user(dispatcher: State<'_, Dispatcher>, input: CreateUserInput) -> Answer {
    dispatcher.dispatch(Command::CreateUser(input))
}

#[tauri::command(async)]
fn set_user_role(dispatcher: State<'_, Dispatcher>, input: SetUserRoleInput) -> Answer {
    dispatcher.dispatch(Command::SetUserRole(input))
}

#[tauri::command(async)]
fn disable_user(dispatcher: State<'_, Dispatcher>, input: UserInput) -> Answer {
    dispatcher.dispatch(Command::DisableUser(input))
}

#[tauri::command(async)]
fn verify_user_key(dispatcher: State<'_, Dispatcher>, input: VerifyUserKeyInput) -> Answer {
    dispatcher.dispatch(Command::VerifyUserKey(input))
}

#[tauri::command(async)]
fn get_recovery_key(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::GetRecoveryKey)
}

#[tauri::command(async)]
fn create_recovery_key(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::CreateRecoveryKey)
}

#[tauri::command(async)]
fn test_recovery_key(dispatcher: State<'_, Dispatcher>, input: TestRecoveryKeyInput) -> Answer {
    dispatcher.dispatch(Command::TestRecoveryKey(input))
}

#[tauri::command(async)]
fn list_cases(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::ListCases)
}

#[tauri::command(async)]
fn create_case(dispatcher: State<'_, Dispatcher>, input: CreateCaseInput) -> Answer {
    dispatcher.dispatch(Command::CreateCase(input))
}

#[tauri::command(async)]
fn get_case(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::GetCase(input))
}

#[tauri::command(async)]
fn list_custody(dispatcher: State<'_, Dispatcher>, input: CustodyInput) -> Answer {
    dispatcher.dispatch(Command::ListCustody(input))
}

#[tauri::command(async)]
fn set_case_member(dispatcher: State<'_, Dispatcher>, input: SetCaseMemberInput) -> Answer {
    dispatcher.dispatch(Command::SetCaseMember(input))
}

#[tauri::command(async)]
fn close_case(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CloseCase(input))
}

#[tauri::command(async)]
fn reopen_case(dispatcher: State<'_, Dispatcher>, input: ReopenCaseInput) -> Answer {
    dispatcher.dispatch(Command::ReopenCase(input))
}

#[tauri::command(async)]
fn archive_case(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::ArchiveCase(input))
}

#[tauri::command(async)]
fn reset_user(dispatcher: State<'_, Dispatcher>, input: UserInput) -> Answer {
    dispatcher.dispatch(Command::ResetUser(input))
}

#[tauri::command(async)]
fn restore_case_member(dispatcher: State<'_, Dispatcher>, input: RestoreCaseMemberInput) -> Answer {
    dispatcher.dispatch(Command::RestoreCaseMember(input))
}

/// Abre o diálogo do sistema. `null` se a pessoa desistir. A interface nunca indica o caminho.
#[tauri::command]
async fn select_import_source(
    window: WebviewWindow,
    dispatcher: State<'_, Dispatcher>,
    input: SelectSourceInput,
) -> Result<Option<Reply>, CommandError> {
    with_path(
        &window,
        &dispatcher,
        input.folder,
        Command::SelectImportSource,
    )
    .await
}

/// Vê o que há no telefone ligado por USB. Pode esperar por quem tem de aceitar no ecrã dele.
#[tauri::command(async)]
fn select_device(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::SelectDevice)
}

/// Executa um comando com o caminho escolhido no diálogo nativo, que a interface nunca vê. `None` se a
/// pessoa o fechar sem escolher.
async fn with_path(
    window: &WebviewWindow,
    dispatcher: &Dispatcher,
    folder: bool,
    command: impl Fn(PathBuf) -> Command,
) -> Result<Option<Reply>, CommandError> {
    // Quem não o pode fazer sabe-o antes de escolher.
    dispatcher.check(&command(PathBuf::new()))?;
    let (sender, dialog) = mpsc::channel();
    let parent = window.clone();
    // Em macOS o diálogo tem de nascer na thread que desenha a janela; a espera faz-se fora dela.
    let opened = window.run_on_main_thread(move || {
        let dialog = rfd::AsyncFileDialog::new().set_parent(&parent);
        let choice: Pin<Box<dyn Future<Output = _> + Send>> = if folder {
            Box::pin(dialog.pick_folder())
        } else {
            Box::pin(dialog.pick_file())
        };
        let _ = sender.send(choice);
    });
    let dialog = opened.ok().and_then(|()| dialog.recv().ok());
    let Some(file) = dialog.ok_or(CommandErrorCode::InternalError)?.await else {
        return Ok(None);
    };
    let command = command(file.path().to_owned());
    let app = window.app_handle().clone();
    // Percorrer uma pasta grande demora: numa thread que pode esperar.
    let chosen =
        tauri::async_runtime::spawn_blocking(move || app.state::<Dispatcher>().dispatch(command));
    chosen
        .await
        .map_err(|_| CommandErrorCode::InternalError)?
        .map(Some)
}

#[tauri::command(async)]
fn prepare_import(dispatcher: State<'_, Dispatcher>, input: PrepareImportInput) -> Answer {
    dispatcher.dispatch(Command::PrepareImport(input))
}

#[tauri::command(async)]
fn start_import(dispatcher: State<'_, Dispatcher>, input: StartImportInput) -> Answer {
    dispatcher.dispatch(Command::StartImport(input))
}

#[tauri::command(async)]
fn cancel_import(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CancelImport(input))
}

#[tauri::command(async)]
fn list_import_items(dispatcher: State<'_, Dispatcher>, input: ImportItemsInput) -> Answer {
    dispatcher.dispatch(Command::ListImportItems(input))
}

#[tauri::command(async)]
fn list_files(dispatcher: State<'_, Dispatcher>, input: FilesInput) -> Answer {
    dispatcher.dispatch(Command::ListFiles(input))
}

/// O ficheiro da lista escolhe-se no diálogo.
#[tauri::command]
async fn add_hash_list(
    window: WebviewWindow,
    dispatcher: State<'_, Dispatcher>,
    input: AddHashListInput,
) -> Result<Option<Reply>, CommandError> {
    with_path(&window, &dispatcher, false, move |path| {
        Command::AddHashList(input.clone(), path)
    })
    .await
}

#[tauri::command(async)]
fn use_hash_list(dispatcher: State<'_, Dispatcher>, input: UseHashListInput) -> Answer {
    dispatcher.dispatch(Command::UseHashList(input))
}

#[tauri::command(async)]
fn list_hash_lists(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::ListHashLists(input))
}

#[tauri::command(async)]
fn list_recoverable_cases(dispatcher: State<'_, Dispatcher>) -> Answer {
    dispatcher.dispatch(Command::ListRecoverableCases)
}

#[tauri::command(async)]
fn recover_case_access(dispatcher: State<'_, Dispatcher>, input: RecoverCaseInput) -> Answer {
    dispatcher.dispatch(Command::RecoverCaseAccess(input))
}

#[tauri::command(async)]
fn void_import(dispatcher: State<'_, Dispatcher>, input: VoidImportInput) -> Answer {
    dispatcher.dispatch(Command::VoidImport(input))
}

/// Pode esperar por quem escreve o código no ecrã do iPhone.
#[tauri::command(async)]
fn remove_backup_password(dispatcher: State<'_, Dispatcher>, input: ImportInput) -> Answer {
    dispatcher.dispatch(Command::RemoveBackupPassword(input))
}

#[tauri::command(async)]
fn restore_voided_import(dispatcher: State<'_, Dispatcher>, input: ImportInput) -> Answer {
    dispatcher.dispatch(Command::RestoreVoidedImport(input))
}

#[tauri::command(async)]
fn list_evidence(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::ListEvidence(input))
}

#[tauri::command(async)]
fn verify_evidence(dispatcher: State<'_, Dispatcher>, input: VerifyEvidenceInput) -> Answer {
    dispatcher.dispatch(Command::VerifyEvidence(input))
}

#[tauri::command(async)]
fn start_processing(dispatcher: State<'_, Dispatcher>, input: StartProcessingInput) -> Answer {
    dispatcher.dispatch(Command::StartProcessing(input))
}

#[tauri::command(async)]
fn analyse_answers(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::AnalyseAnswers(input))
}

#[tauri::command(async)]
fn read_images(dispatcher: State<'_, Dispatcher>, input: ReadImagesInput) -> Answer {
    dispatcher.dispatch(Command::ReadImages(input))
}

#[tauri::command(async)]
fn identify_files(dispatcher: State<'_, Dispatcher>, input: ImportInput) -> Answer {
    dispatcher.dispatch(Command::IdentifyFiles(input))
}

#[tauri::command(async)]
fn read_documents(dispatcher: State<'_, Dispatcher>, input: ImportInput) -> Answer {
    dispatcher.dispatch(Command::ReadDocuments(input))
}

#[tauri::command(async)]
fn compare_images(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CompareImages(input))
}

#[tauri::command(async)]
fn get_document(dispatcher: State<'_, Dispatcher>, input: DocumentInput) -> Answer {
    dispatcher.dispatch(Command::GetDocument(input))
}

#[tauri::command(async)]
fn cancel_job(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CancelJob(input))
}

#[tauri::command(async)]
fn list_jobs(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::ListJobs(input))
}

#[tauri::command(async)]
fn get_job(dispatcher: State<'_, Dispatcher>, input: JobInput) -> Answer {
    dispatcher.dispatch(Command::GetJob(input))
}

#[tauri::command(async)]
fn list_job_rows(dispatcher: State<'_, Dispatcher>, input: RowsInput) -> Answer {
    dispatcher.dispatch(Command::ListJobRows(input))
}

#[tauri::command(async)]
fn list_artifacts(dispatcher: State<'_, Dispatcher>, input: ArtifactsInput) -> Answer {
    dispatcher.dispatch(Command::ListArtifacts(input))
}

#[tauri::command(async)]
fn list_conversations(dispatcher: State<'_, Dispatcher>, input: ConversationsInput) -> Answer {
    dispatcher.dispatch(Command::ListConversations(input))
}

#[tauri::command(async)]
fn bookmark(dispatcher: State<'_, Dispatcher>, input: BookmarkInput) -> Answer {
    dispatcher.dispatch(Command::Bookmark(input))
}

#[tauri::command(async)]
fn bookmark_file(dispatcher: State<'_, Dispatcher>, input: BookmarkFileInput) -> Answer {
    dispatcher.dispatch(Command::BookmarkFile(input))
}

#[tauri::command(async)]
fn search_artifacts(dispatcher: State<'_, Dispatcher>, input: SearchInput) -> Answer {
    dispatcher.dispatch(Command::SearchArtifacts(input))
}

#[tauri::command(async)]
fn list_links(dispatcher: State<'_, Dispatcher>, input: LinksInput) -> Answer {
    dispatcher.dispatch(Command::ListLinks(input))
}

#[tauri::command(async)]
fn get_conversation(dispatcher: State<'_, Dispatcher>, input: ConversationInput) -> Answer {
    dispatcher.dispatch(Command::GetConversation(input))
}

#[tauri::command(async)]
fn compare_artifacts(dispatcher: State<'_, Dispatcher>, input: CompareInput) -> Answer {
    dispatcher.dispatch(Command::CompareArtifacts(input))
}

#[tauri::command(async)]
fn list_images(dispatcher: State<'_, Dispatcher>, input: ImagesInput) -> Answer {
    dispatcher.dispatch(Command::ListImages(input))
}

#[tauri::command(async)]
fn list_similar_images(dispatcher: State<'_, Dispatcher>, input: SimilarInput) -> Answer {
    dispatcher.dispatch(Command::ListSimilarImages(input))
}

#[tauri::command(async)]
fn list_backup_files(dispatcher: State<'_, Dispatcher>, input: BackupFilesInput) -> Answer {
    dispatcher.dispatch(Command::ListBackupFiles(input))
}

#[tauri::command(async)]
fn create_checkpoint(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CreateCheckpoint(input))
}

#[tauri::command(async)]
fn anchor_checkpoint(dispatcher: State<'_, Dispatcher>, input: AnchorCheckpointInput) -> Answer {
    dispatcher.dispatch(Command::AnchorCheckpoint(input))
}

/// Guarda um checkpoint na pasta que a pessoa escolher. `None` se fechar o diálogo sem escolher.
#[tauri::command]
async fn save_checkpoint(
    window: WebviewWindow,
    dispatcher: State<'_, Dispatcher>,
    input: CheckpointInput,
) -> Result<Option<Reply>, CommandError> {
    with_path(&window, &dispatcher, true, move |path| {
        Command::SaveCheckpoint(input.clone(), path)
    })
    .await
}

/// Compara a custódia com o checkpoint do ficheiro que a pessoa escolher.
#[tauri::command]
async fn verify_custody(
    window: WebviewWindow,
    dispatcher: State<'_, Dispatcher>,
    input: CaseInput,
) -> Result<Option<Reply>, CommandError> {
    with_path(&window, &dispatcher, false, move |path| {
        Command::VerifyCustody(input.clone(), path)
    })
    .await
}

#[tauri::command(async)]
fn preview_export(dispatcher: State<'_, Dispatcher>, input: PreviewExportInput) -> Answer {
    dispatcher.dispatch(Command::PreviewExport(input))
}

#[tauri::command(async)]
fn preview_media(dispatcher: State<'_, Dispatcher>, input: MediaInput) -> Answer {
    dispatcher.dispatch(Command::PreviewMedia(input))
}

#[tauri::command(async)]
fn open_media(dispatcher: State<'_, Dispatcher>, input: MediaInput) -> Answer {
    dispatcher.dispatch(Command::OpenMedia(input))
}

/// Escreve o relatório, ou começa o pacote, na pasta que a pessoa escolher. `None` se fechar o diálogo sem escolher.
#[tauri::command]
async fn export_package(
    window: WebviewWindow,
    dispatcher: State<'_, Dispatcher>,
    input: ExportPackageInput,
) -> Result<Option<Reply>, CommandError> {
    with_path(&window, &dispatcher, true, move |path| {
        Command::ExportPackage(input.clone(), path)
    })
    .await
}

#[tauri::command(async)]
fn cancel_export(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CancelExport(input))
}

/// Guarda a licença do ficheiro que a pessoa escolher. `None` se fechar o diálogo sem escolher.
#[tauri::command]
async fn install_licence(
    window: WebviewWindow,
    dispatcher: State<'_, Dispatcher>,
) -> Result<Option<Reply>, CommandError> {
    with_path(&window, &dispatcher, false, Command::InstallLicence).await
}

#[tauri::command(async)]
fn cancel_verification(dispatcher: State<'_, Dispatcher>, input: CaseInput) -> Answer {
    dispatcher.dispatch(Command::CancelVerification(input))
}

/// Chave pública de quem publica as versões, dada ao compilar. Uma versão final sem ela nunca
/// arranca o broker; em desenvolvimento não há manifesto, e não se confirma nada.
const COMPONENT_KEY: Option<&str> = option_env!("FORENSIGHT_COMPONENT_KEY");

/// Chave pública de quem passa licenças, dada ao compilar. Sem ela, só há o período experimental.
const LICENCE_KEY: Option<&str> = option_env!("FORENSIGHT_LICENCE_KEY");

/// O broker está na pasta da aplicação, e só arranca se for o que o manifesto de componentes diz. O manifesto está nos
/// recursos: no macOS a assinatura não o deixa estar ao lado dos programas, e no Linux essa pasta é `/usr/bin`.
fn start_broker(folder: &Path, app: AppHandle) -> io::Result<Broker> {
    let name = format!("forensight-runtime{}", env::consts::EXE_SUFFIX);
    let program = env::current_exe()?.with_file_name(&name);
    let own = program.parent().unwrap_or(&program).to_owned();
    Broker::start_checked(
        program,
        folder,
        Timeouts::default(),
        move || match COMPONENT_KEY {
            None if cfg!(debug_assertions) => Ok(None),
            None => Err("this build has no component key".into()),
            // Só aqui: sem a pasta dos recursos, a aplicação abre na mesma e diz que o broker não serve.
            Some(key) => match confirm(
                &app.path().resource_dir()?,
                &own,
                &name,
                key,
                env!("CARGO_PKG_VERSION"),
            ) {
                Ok(file) => Ok(Some(file)),
                Err(Refusal::Io(error)) => Err(error.into()),
                Err(refusal) => Err(refusal.into()),
            },
        },
    )
}

fn context() -> tauri::Context {
    tauri::generate_context!()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            // Espera pelo broker: fora da thread que desenha a janela.
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(media::answer(&request, |input, offset| {
                    let command = Command::ReadMedia(input, offset);
                    match app.try_state::<Dispatcher>()?.dispatch(command) {
                        Ok(Reply::MediaPart(part)) => Some(part),
                        _ => None,
                    }
                }));
            });
        })
        .invoke_handler(tauri::generate_handler![
            get_app_status,
            bootstrap,
            login,
            logout,
            lock,
            reauthenticate,
            set_password,
            list_users,
            create_user,
            set_user_role,
            disable_user,
            verify_user_key,
            get_recovery_key,
            create_recovery_key,
            test_recovery_key,
            list_cases,
            create_case,
            get_case,
            list_custody,
            set_case_member,
            close_case,
            reopen_case,
            archive_case,
            reset_user,
            restore_case_member,
            select_import_source,
            select_device,
            prepare_import,
            start_import,
            cancel_import,
            list_evidence,
            list_import_items,
            list_files,
            add_hash_list,
            use_hash_list,
            list_hash_lists,
            verify_evidence,
            cancel_verification,
            start_processing,
            analyse_answers,
            read_images,
            identify_files,
            read_documents,
            compare_images,
            cancel_job,
            list_jobs,
            get_job,
            list_job_rows,
            list_artifacts,
            list_conversations,
            get_conversation,
            search_artifacts,
            list_links,
            bookmark,
            bookmark_file,
            compare_artifacts,
            list_images,
            get_document,
            list_similar_images,
            preview_media,
            open_media,
            list_backup_files,
            create_checkpoint,
            anchor_checkpoint,
            save_checkpoint,
            verify_custody,
            void_import,
            remove_backup_password,
            restore_voided_import,
            list_recoverable_cases,
            recover_case_access,
            preview_export,
            export_package,
            cancel_export,
            install_licence
        ])
        .setup(|app| {
            // Feita aqui, e não pela configuração, que não sabe recusar descargas.
            for window in &app.config().app.windows {
                media::window(app, window)?.build()?;
            }
            Ok(())
        })
        .build(context())?;
    // Antes de `run`, que é quem abre a janela: nenhum comando chega sem o estado.
    let folder = app.path().app_local_data_dir()?;
    let broker = start_broker(&folder, app.handle().clone())?;
    app.manage(Dispatcher::new(
        broker,
        folder,
        LICENCE_KEY.map(str::to_owned),
    )?);
    app.run(|app, event| {
        // O Tauri termina o processo sem largar o estado: um broker preso ficaria órfão.
        if matches!(event, RunEvent::Exit) {
            app.state::<Dispatcher>().shutdown();
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tauri::utils::acl::capability::CapabilityFile;

    use super::context;

    #[test]
    fn the_window_can_only_run_the_listed_commands() {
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

        assert_eq!(
            granted,
            [
                "allow-get-app-status",
                "allow-bootstrap",
                "allow-login",
                "allow-logout",
                "allow-lock",
                "allow-reauthenticate",
                "allow-set-password",
                "allow-list-users",
                "allow-create-user",
                "allow-set-user-role",
                "allow-disable-user",
                "allow-verify-user-key",
                "allow-get-recovery-key",
                "allow-create-recovery-key",
                "allow-test-recovery-key",
                "allow-list-cases",
                "allow-create-case",
                "allow-get-case",
                "allow-list-custody",
                "allow-set-case-member",
                "allow-close-case",
                "allow-reopen-case",
                "allow-archive-case",
                "allow-reset-user",
                "allow-restore-case-member",
                "allow-select-import-source",
                "allow-select-device",
                "allow-prepare-import",
                "allow-start-import",
                "allow-cancel-import",
                "allow-list-evidence",
                "allow-list-import-items",
                "allow-list-files",
                "allow-add-hash-list",
                "allow-use-hash-list",
                "allow-list-hash-lists",
                "allow-verify-evidence",
                "allow-cancel-verification",
                "allow-start-processing",
                "allow-analyse-answers",
                "allow-read-images",
                "allow-identify-files",
                "allow-read-documents",
                "allow-compare-images",
                "allow-cancel-job",
                "allow-list-jobs",
                "allow-get-job",
                "allow-list-job-rows",
                "allow-list-artifacts",
                "allow-list-conversations",
                "allow-search-artifacts",
                "allow-list-links",
                "allow-bookmark",
                "allow-bookmark-file",
                "allow-get-conversation",
                "allow-compare-artifacts",
                "allow-list-images",
                "allow-get-document",
                "allow-list-similar-images",
                "allow-preview-media",
                "allow-open-media",
                "allow-list-backup-files",
                "allow-create-checkpoint",
                "allow-anchor-checkpoint",
                "allow-save-checkpoint",
                "allow-verify-custody",
                "allow-void-import",
                "allow-remove-backup-password",
                "allow-restore-voided-import",
                "allow-list-recoverable-cases",
                "allow-recover-case-access",
                "allow-preview-export",
                "allow-export-package",
                "allow-cancel-export",
                "allow-install-licence"
            ]
        );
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
             img-src data:; media-src forensight-media: http://forensight-media.localhost; \
             connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'"
        );
        assert!(app.security.capabilities.is_empty());
        assert!(!app.with_global_tauri);

        // O WebView2 guarda em claro o que se escreve nos formulários, como o código de recuperação.
        assert!(!app.windows.is_empty());
        for window in &app.windows {
            assert!(window.incognito && !window.general_autofill_enabled);
            // Quem a cria é `media::window`, que recusa descargas.
            assert!(!window.create);
            // A exceção é o servidor de `tauri dev`, que a CSP fecha no produto.
            // Sem isto, o WebView2 liga-se à Microsoft. Substitui os argumentos do wry, por isso repete-os.
            let arguments = window
                .additional_browser_args
                .as_deref()
                .unwrap_or_default();
            assert!(
                arguments.contains(r#"--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE 127.0.0.1""#)
            );
            assert!(arguments.contains("msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
        }
    }
}
