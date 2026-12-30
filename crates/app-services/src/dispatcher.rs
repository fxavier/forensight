//! Entrada única de todos os comandos da interface.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::{
    broker::Broker,
    clock::SystemClock,
    command::{Command, CommandError, Reply},
    session::Core,
};

/// Intervalo do trabalho periódico. É a demora máxima a notar a inatividade.
const TICK: Duration = Duration::from_millis(250);

/// O mesmo enquanto se faz o índice da pesquisa: um intervalo para os comandos que estiverem à espera.
const INDEXING: Duration = Duration::from_millis(25);

/// Executa os comandos, sempre pela mesma verificação de sessão.
pub struct Dispatcher {
    broker: Arc<Broker>,
    core: Arc<Core>,
    /// Largar o canal termina a thread.
    timer: Mutex<Option<(Sender<()>, JoinHandle<()>)>>,
}

impl Dispatcher {
    /// `folder` é a pasta de dados da aplicação, escolhida pelo host, e `licence_key` a chave pública
    /// de quem passa licenças. Sem ela, nenhuma licença serve, e só há o período experimental.
    ///
    /// # Errors
    /// Se `folder` não for um caminho absoluto ou se não for possível criar a thread.
    pub fn new(broker: Broker, folder: PathBuf, licence_key: Option<String>) -> io::Result<Self> {
        if !folder.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "data folder path is not absolute",
            ));
        }
        let broker = Arc::new(broker);
        let core = Arc::new(Core::new(
            Arc::clone(&broker) as _,
            Box::new(SystemClock::start()),
            folder,
            licence_key,
        ));
        // `Weak`: o broker não pode manter vivo quem o mantém vivo.
        let recorder = Arc::downgrade(&core);
        broker.on_lost(move |detail| {
            recorder
                .upgrade()
                .is_some_and(|core| core.broker_lost(detail))
        });
        // Numa thread própria: registar um resultado espera pelo comando em curso, e esse pode
        // estar à espera de uma resposta do broker. Acaba quando o broker for largado.
        let events = broker.events();
        let (listener, receiver) = (Arc::downgrade(&core), Arc::downgrade(&broker));
        thread::Builder::new()
            .name("broker-events".to_owned())
            .spawn(move || {
                for (pid, event) in events {
                    let (Some(core), Some(broker)) = (listener.upgrade(), receiver.upgrade())
                    else {
                        return;
                    };
                    let (correlation, sequence) = (event.correlation_id, event.sequence);
                    core.ingest_event(event);
                    broker.acknowledge(pid, correlation, sequence);
                }
            })?;
        let (stop, stopped) = mpsc::channel();
        let timer = {
            let core = Arc::clone(&core);
            thread::Builder::new()
                .name("session-timer".to_owned())
                .spawn(move || {
                    let mut wait = TICK;
                    while stopped.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                        wait = if core.tick() { INDEXING } else { TICK };
                    }
                })?
        };
        Ok(Self {
            broker,
            core,
            timer: Mutex::new(Some((stop, timer))),
        })
    }

    /// Broker que serve os comandos, para diagnóstico.
    #[must_use]
    pub fn broker(&self) -> &Broker {
        &self.broker
    }

    /// Termina o broker e a sessão. A chamar ao fechar a aplicação.
    pub fn shutdown(&self) {
        // Primeiro o broker: assim falha qualquer pedido de que a thread esteja à espera.
        self.broker.shutdown();
        let mut timer = self.timer.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((stop, thread)) = timer.take() {
            drop(stop);
            let _ = thread.join();
        }
        self.core.close();
    }

    /// Executa um comando. Pode esperar pelo broker, exceto em `GetAppStatus`.
    ///
    /// # Errors
    /// Se o comando não puder correr no estado atual da sessão ou se falhar.
    pub fn dispatch(&self, command: Command) -> Result<Reply, CommandError> {
        self.core.dispatch(command)
    }

    /// Se `command` podia correr agora. Para o que o host tem de fazer antes, como abrir um diálogo.
    ///
    /// # Errors
    /// O mesmo que [`Dispatcher::dispatch`] daria pela sessão ou pelo perfil.
    pub fn check(&self, command: &Command) -> Result<(), CommandError> {
        self.core.check(command)
    }

    /// Condição das ações sensíveis: palavra-passe confirmada nos últimos 5 minutos.
    ///
    /// # Errors
    /// Se não houver sessão ativa ou se for preciso reautenticar.
    pub fn require_recent_authentication(&self) -> Result<(), CommandError> {
        self.core.require_recent_authentication()
    }
}

impl Drop for Dispatcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use domain_cases::CaseStatus;
    use domain_identity::Role;
    use ts_rs::{Config, TS};

    use crate::{
        broker::BrokerState,
        command::{
            Activity, ActivityKind, AddHashListInput, AnchorCheckpointInput, AnchorView,
            AnchoringView, AppStatus, ArchiveEntryView, ArtifactCounts, ArtifactKind,
            ArtifactNoteView, ArtifactView, ArtifactsInput, BackupFileView, BackupFilesInput,
            BackupFilesView, BackupPasswordState, BackupPasswordView, BackupSource, BackupView,
            BareFoldersView, BesideState, BookmarkFileInput, BookmarkInput, BookmarkView,
            BootstrapInput, BreakKind, CaseCreated, CaseHeader, CaseInput, CaseMember, CaseSummary,
            CaseView, CellKind, CellView, CheckpointInput, CheckpointView, CommandError,
            CommandErrorCode, CompareInput, ComparisonResult, ComparisonView, ConversationInput,
            ConversationView, ConversationsInput, ConversationsView, CountsView, Coverage,
            CreateCaseInput, CreateUserInput, CustodyBreak, CustodyComparison, CustodyEntry,
            CustodyInput, CustodyView, DayView, DeviceAreaView, DeviceView, DocumentInput,
            DocumentMetadataView, DocumentState, DocumentTotalsView, DocumentView, EvidenceView,
            ExclusionReason, ExportImport, ExportKind, ExportPackageInput, ExportPreview, Exported,
            ExportedPdf, FileCategoryView, FileIdentityView, FileTotalsView, FileView, FilesInput,
            FilesView, FoundRecordView, FoundView, HashListView, ImageCountsView, ImageView,
            ImagesInput, ImportInput, ImportItemView, ImportItemsInput, ImportPlanView,
            ImportSource, ImportStatus, ImportView, IncidentView, Included, Incomparable,
            IphoneView, JobInput, JobStatus, JobView, KeyStatus, KeyVerification, KnownName,
            LicenceStatus, LinkRef, LinkView, LinksInput, LinksView, ListedInView, LoginInput,
            MediaInput, MediaState, MediaView, MemberAccess, NotComparedView, OpenedMedia,
            ParsedView, PasswordIssued, PlaceView, PrepareImportInput, PreviewExportInput,
            PreviewPicture, PreviewView, ProblemView, ReadImagesInput, ReauthenticateInput,
            RecoverCaseInput, RecoverableCase, RecoverableCases, RecoveryKeyCreated,
            RecoveryKeyStatus, RejectedItem, ReopenCaseInput, RestoreCaseMemberInput, RowView,
            RowsInput, SavedCheckpoint, SearchInput, SearchView, SearchedFilesView,
            SelectSourceInput, SessionStatus, SetCaseMemberInput, SetPasswordInput,
            SetUserRoleInput, SignedStanding, SimilarImageView, SimilarInput, SimilarView,
            StartImportInput, StartProcessingInput, StorageState, TableView, TestRecoveryKeyInput,
            TextPieceView, TextPlaceView, TimePrecision, UseHashListInput, UserDisabled, UserInput,
            UserSummary, VerificationResult, VerificationView, VerifyEvidenceInput,
            VerifyUserKeyInput, VersionView, VoidImportInput, VoidView, WarningView,
        },
    };

    #[test]
    fn version_matches_the_version_file() {
        assert_eq!(
            env!("CARGO_PKG_VERSION"),
            include_str!("../../../VERSION").trim()
        );
        // Vão no SBOM da interface.
        for package in [
            include_str!("../../../package.json"),
            include_str!("../../../apps/desktop/package.json"),
        ] {
            let package: serde_json::Value = serde_json::from_str(package).unwrap();
            assert_eq!(package["version"], env!("CARGO_PKG_VERSION"));
        }
    }

    /// Para regenerar: `UPDATE_CONTRACTS=1 cargo test -p app-services typescript`.
    #[test]
    fn typescript_matches_the_rust_types() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/generated.ts");
        let config = Config::default();
        // `Role` e `CaseStatus` são do domínio, que não conhece o TypeScript.
        let roles = Role::ALL.map(|role| serde_json::to_string(&role).unwrap());
        let statuses = CaseStatus::ALL.map(|status| serde_json::to_string(&status).unwrap());
        let areas = protocol::DeviceArea::ALL.map(|area| serde_json::to_string(&area).unwrap());
        let types = [
            format!("type Role = {};", roles.join(" | ")),
            BrokerState::decl(&config),
            StorageState::decl(&config),
            KeyStatus::decl(&config),
            KeyVerification::decl(&config),
            SessionStatus::decl(&config),
            ActivityKind::decl(&config),
            LicenceStatus::decl(&config),
            Activity::decl(&config),
            AppStatus::decl(&config),
            CommandErrorCode::decl(&config),
            CommandError::decl(&config),
            BootstrapInput::decl(&config),
            LoginInput::decl(&config),
            ReauthenticateInput::decl(&config),
            SetPasswordInput::decl(&config),
            UserSummary::decl(&config),
            CreateUserInput::decl(&config),
            PasswordIssued::decl(&config),
            SetUserRoleInput::decl(&config),
            UserInput::decl(&config),
            VerifyUserKeyInput::decl(&config),
            RecoveryKeyStatus::decl(&config),
            RecoveryKeyCreated::decl(&config),
            TestRecoveryKeyInput::decl(&config),
            format!("type CaseStatus = {};", statuses.join(" | ")),
            CaseHeader::decl(&config),
            CaseSummary::decl(&config),
            CreateCaseInput::decl(&config),
            CaseCreated::decl(&config),
            CaseInput::decl(&config),
            MemberAccess::decl(&config),
            CaseMember::decl(&config),
            VerificationResult::decl(&config),
            VerificationView::decl(&config),
            CaseView::decl(&config),
            CustodyInput::decl(&config),
            Coverage::decl(&config),
            CustodyEntry::decl(&config),
            BreakKind::decl(&config),
            CustodyBreak::decl(&config),
            SignedStanding::decl(&config),
            AnchorView::decl(&config),
            CheckpointView::decl(&config),
            AnchoringView::decl(&config),
            CustodyView::decl(&config),
            CheckpointInput::decl(&config),
            AnchorCheckpointInput::decl(&config),
            SavedCheckpoint::decl(&config),
            ComparisonResult::decl(&config),
            CustodyComparison::decl(&config),
            ExportKind::decl(&config),
            PreviewExportInput::decl(&config),
            ExportPackageInput::decl(&config),
            ExclusionReason::decl(&config),
            ExportImport::decl(&config),
            ExportPreview::decl(&config),
            Exported::decl(&config),
            ExportedPdf::decl(&config),
            SetCaseMemberInput::decl(&config),
            ReopenCaseInput::decl(&config),
            RecoverableCase::decl(&config),
            RecoverableCases::decl(&config),
            RecoverCaseInput::decl(&config),
            RestoreCaseMemberInput::decl(&config),
            UserDisabled::decl(&config),
            SelectSourceInput::decl(&config),
            format!("type DeviceArea = {};", areas.join(" | ")),
            DeviceAreaView::decl(&config),
            BareFoldersView::decl(&config),
            IphoneView::decl(&config),
            DeviceView::decl(&config),
            ImportSource::decl(&config),
            PrepareImportInput::decl(&config),
            RejectedItem::decl(&config),
            ImportPlanView::decl(&config),
            StartImportInput::decl(&config),
            ImportStatus::decl(&config),
            IncidentView::decl(&config),
            FileIdentityView::decl(&config),
            EvidenceView::decl(&config),
            ImportItemView::decl(&config),
            VoidView::decl(&config),
            BackupSource::decl(&config),
            BackupPasswordView::decl(&config),
            BackupPasswordState::decl(&config),
            ProblemView::decl(&config),
            FileCategoryView::decl(&config),
            FileTotalsView::decl(&config),
            DocumentTotalsView::decl(&config),
            DocumentInput::decl(&config),
            DocumentState::decl(&config),
            DocumentMetadataView::decl(&config),
            TextPieceView::decl(&config),
            ArchiveEntryView::decl(&config),
            DocumentView::decl(&config),
            ImportView::decl(&config),
            ImportInput::decl(&config),
            VoidImportInput::decl(&config),
            ImportItemsInput::decl(&config),
            FilesInput::decl(&config),
            Incomparable::decl(&config),
            ListedInView::decl(&config),
            FileView::decl(&config),
            FilesView::decl(&config),
            AddHashListInput::decl(&config),
            UseHashListInput::decl(&config),
            HashListView::decl(&config),
            VerifyEvidenceInput::decl(&config),
            StartProcessingInput::decl(&config),
            ReadImagesInput::decl(&config),
            JobInput::decl(&config),
            RowsInput::decl(&config),
            JobStatus::decl(&config),
            BesideState::decl(&config),
            JobView::decl(&config),
            TableView::decl(&config),
            WarningView::decl(&config),
            ParsedView::decl(&config),
            CellKind::decl(&config),
            CellView::decl(&config),
            RowView::decl(&config),
            ArtifactsInput::decl(&config),
            CompareInput::decl(&config),
            ComparisonView::decl(&config),
            ConversationsInput::decl(&config),
            ConversationInput::decl(&config),
            ConversationsView::decl(&config),
            Included::decl(&config),
            SearchInput::decl(&config),
            BookmarkInput::decl(&config),
            BookmarkFileInput::decl(&config),
            BookmarkView::decl(&config),
            TimePrecision::decl(&config),
            FoundRecordView::decl(&config),
            TextPlaceView::decl(&config),
            FoundView::decl(&config),
            SearchedFilesView::decl(&config),
            SearchView::decl(&config),
            LinkRef::decl(&config),
            LinksInput::decl(&config),
            CountsView::decl(&config),
            DayView::decl(&config),
            LinkView::decl(&config),
            LinksView::decl(&config),
            ConversationView::decl(&config),
            VersionView::decl(&config),
            ArtifactKind::decl(&config),
            KnownName::decl(&config),
            ArtifactCounts::decl(&config),
            ArtifactNoteView::decl(&config),
            MediaState::decl(&config),
            MediaView::decl(&config),
            ArtifactView::decl(&config),
            BackupView::decl(&config),
            BackupFilesInput::decl(&config),
            BackupFilesView::decl(&config),
            BackupFileView::decl(&config),
            ImageCountsView::decl(&config),
            ImagesInput::decl(&config),
            SimilarInput::decl(&config),
            NotComparedView::decl(&config),
            SimilarImageView::decl(&config),
            SimilarView::decl(&config),
            MediaInput::decl(&config),
            PreviewPicture::decl(&config),
            PreviewView::decl(&config),
            OpenedMedia::decl(&config),
            ImageView::decl(&config),
            PlaceView::decl(&config),
        ];
        let mut generated = "// Gerado a partir de crates/app-services. Não editar.\n".to_owned();
        for declaration in types {
            generated += &format!("\nexport {declaration}\n");
        }
        if std::env::var_os("UPDATE_CONTRACTS").is_some() {
            fs::write(&path, &generated).unwrap();
        }
        assert!(
            fs::read_to_string(&path).unwrap_or_default() == generated,
            "generated.ts is out of date; run UPDATE_CONTRACTS=1 cargo test -p app-services typescript"
        );
    }
}
