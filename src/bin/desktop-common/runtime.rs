use std::{collections::{BTreeMap, HashMap}, path::PathBuf, sync::Arc, thread, time::Duration};

use neuromita::{
    ai_runtime::{
        native_download_operation::NativeDownloadSelection,
        native_model::{NativeBackend, NativeModelSnapshot},
        native_revisions::NativeRevisionOverview,
        native_trust::NativeAuthorizedRelease,
        native_worker_package::{SavedWorkerExecution, WorkerPackagePlan},
        native_worker_weights::{WorkerModelRequest, WorkerWeightsPlan},
        native_workflow::NativeWorkflowSnapshot,
        runtime_status::RuntimeSnapshot,
    },
    app::ApplicationLifecycle,
    audio::{
        controller::SpeechSessionSnapshot, input_catalog::AudioInputDevice,
        monitor::MonitorSnapshot,
    },
    character::CharacterId,
    generation::PresetRecord,
    onboarding::GuideChange,
    presentation::{
        ChatSelection, ConversationChange, ConversationChangePreview, ConversationSnapshot,
        GuiPresenter, NativeHubApi, PresetSlot, native_download::NativeDownloadPresenter,
    },
    remote_voice::{RemoteVoiceCatalogAction, RemoteVoiceConfig, RemoteVoicePreset},
    request::{CancelResult, RequestId},
    settings::{AsrPreferences, PresetId, PresetSelection, SpeechSettings, TtsPreferences, Volume},
    telegram_admin::TelegramAdmin,
    telegram_voice::DynamicTelegramVoice,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOption {
    Enabled,
    Calculator,
    MemorySearch,
    WebSearch,
    WebReader,
}

#[path = "chat_fence.rs"]
pub mod chat_fence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatOrigin {
    pub character: CharacterId,
    pub selection_revision: u64,
}

pub enum PresetEditorAction {
    Create,
    Save(PresetId, u64, neuromita::generation::PresetConnectionEdit),
    Delete(PresetId),
    Move(PresetId, i32),
    Activate(PresetId),
}

pub struct PresetEditorOutcome {
    pub selected: Option<PresetId>,
    pub catalog: neuromita::presentation::PresetsView,
}

pub enum CharacterHistoryAction {
    Preview(neuromita::request::TimelineFence, ConversationChange),
    Apply(Box<ConversationChangePreview>),
    Export(neuromita::request::TimelineFence, PathBuf),
}

pub enum CharacterHistoryOutcome {
    Preview(Box<ConversationChangePreview>),
    Applied(Result<Box<neuromita::presentation::ConversationHistoryPage>, String>),
    Exported(neuromita::export_publication::ExportPublication),
}

pub enum MemoryMaintenanceRequest {
    Capacity(usize),
    Graph(neuromita::memory::MemoryId, neuromita::knowledge::maintenance::GraphMaintenanceMode),
}

pub enum MemoryMaintenancePlan {
    Capacity(neuromita::presentation::MemoryCapacityPreview),
    Graph(neuromita::knowledge::maintenance::GraphMaintenancePreview),
}

pub enum CharacterMemoryAction {
    Read,
    Edit(Box<neuromita::character::CharacterMemorySnapshot>, neuromita::memory::MemoryCommand),
    PreviewImport(PathBuf),
    ApplyImport(Box<neuromita::knowledge::memory_transfer::MemoryImportPreview>),
    PreviewMaintenance(Box<neuromita::character::CharacterMemorySnapshot>, MemoryMaintenanceRequest),
    ApplyMaintenance(Box<MemoryMaintenancePlan>),
    Export(PathBuf),
}

pub enum CharacterMemoryOutcome {
    Page(Box<neuromita::presentation::MemoryListPage>),
    ImportPreview(Box<neuromita::knowledge::memory_transfer::MemoryImportPreview>),
    MaintenancePreview(Box<MemoryMaintenancePlan>),
    Exported(neuromita::export_publication::ExportPublication),
}

#[cfg(feature = "rune-ui")]
pub enum InspectorAction {
    Read,
    Image(neuromita::request::TimelineFence, neuromita::presentation::character_inspector::ImageId),
    Export(PathBuf, Vec<u8>),
}
#[cfg(feature = "rune-ui")]
pub enum InspectorOutcome {
    Snapshot(Box<neuromita::presentation::character_inspector::InspectorSnapshot>),
    Image(Vec<u8>),
    Exported(neuromita::export_publication::ExportPublication),
}
pub enum Command {
    #[cfg(feature = "rune-ui")]
    CharacterInspector(uuid::Uuid, CharacterId, InspectorAction),
    CharacterMemory(uuid::Uuid, CharacterId, CharacterMemoryAction),
    CharacterHistoryAction(u64, CharacterId, CharacterHistoryAction),
    PresetEditor(u64, PresetEditorAction),
    CheckPreset(u64, PresetId, neuromita::generation::preset_probe::PresetProbe),
    CancelPresetCheck,
    SaveMcp(neuromita::settings::McpSettings),
    SaveStandard(u64, neuromita::presentation::StandardSettingsEdit),
    BeatCache(uuid::Uuid, bool),
    CancelBeatIndex(uuid::Uuid),
    CheckNativeUpdate,
    DownloadNativeUpdate,
    #[cfg(feature = "rune-ui")]
    PrepareNativeUpdate(uuid::Uuid, neuromita::updater::check::NativeDownloadResult),
    Dataset(super::dataset::Action, super::dataset::Query),
    ExportDataset(neuromita::finetune::ExportFormat, PathBuf, PathBuf, neuromita::finetune::SampleFilters),
    SelectSpeechModel(
        neuromita::ai_runtime::AiService,
        neuromita::settings::SpeechModelReference,
    ),
    SelectRvcModel(neuromita::settings::InstalledWorkerReference),
    SelectVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference),
    SetVoiceConversion(neuromita::settings::SpeechModelReference, bool),
    RefreshVoiceSets,
    ImportVoiceSet(PathBuf),
    ExportVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference, PathBuf),
    PreviewVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference),
    InstallVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference, String),
    SelectKnowledgeModel(
        neuromita::ai_runtime::AiService,
        neuromita::settings::InstalledWorkerReference,
    ),
    RefreshReleases,
    MemorySelect(CharacterId),
    MemoryEdit(
        uuid::Uuid,
        neuromita::character::CharacterMemorySnapshot,
        Vec<neuromita::memory::MemoryCommand>,
    ),
    MemoryRecall(uuid::Uuid, CharacterId, neuromita::memory::MemoryId, String),
    GraphPreview(
        uuid::Uuid,
        CharacterId,
        neuromita::memory::MemoryId,
        neuromita::knowledge::maintenance::GraphMaintenanceMode,
    ),
    GraphApply(uuid::Uuid, CharacterId),
    GraphAbort(uuid::Uuid),
    Preview(ChatOrigin, ConversationChange),
    #[cfg(feature = "rune-ui")]
    PreviewAt(ChatOrigin, neuromita::request::TimelineFence, ConversationChange),
    #[cfg(feature = "rune-ui")]
    ReadMessageImage(ChatOrigin, neuromita::request::TimelineFence, neuromita::timeline::EventId, usize, uuid::Uuid),
    Confirm(ChatOrigin),
    Abort(ChatOrigin),
    Diagnostics(ChatOrigin),
    DiagnosticView(ChatOrigin, uuid::Uuid),
    NewPreset,
    UpdatePreset(PresetId, neuromita::generation::PresetConnectionEdit),
    DeletePreset(PresetId),
    MovePreset(PresetId, i32),
    ActivePreset(PresetId),
    AssignPreset(CharacterId, PresetSlot, PresetSelection),
    AssignAllPresets(CharacterId, PresetSelection),
    SelectPromptSet(CharacterId, String),
    DebugSelect(CharacterId),
    SaveCharacterProfile(CharacterId, u64, neuromita::settings::CharacterSettings),
    RetryCharacterProfileSave(CharacterId),
    RefreshPromptCatalog,
    ReadCharacterHistory(u64, CharacterId, Option<(neuromita::timeline::ContextAnchor, neuromita::timeline::selection::TimelineSelection)>, usize),
    OpenPromptFolder(CharacterId),
    VoiceInLauncher(bool),
    VoiceInGame(bool),
    VoiceName(String),
    SaveTts(TtsPreferences),
    StartLocalTts,
    AsrWorkerEnabled(bool),
    RestartAsrWorker,
    TelegramConnect {
        api_id: String,
        api_hash: String,
        phone: String,
    },
    TelegramCode(String),
    TelegramPassword(String),
    TelegramDisconnect,
    RemoteVoice(RemoteVoiceAction),
    SaveCharacterVoice(Option<CharacterId>, String),
    SaveAsr(AsrPreferences, Option<String>),
    RefreshSpeechInventory,
    RefreshNativeModels,
    CheckWorkerUpdates { explicit: bool },
    BrowseWorkers(WorkerBrowserCommand),
    CleanupNativeRuntime,
    SelectNativeRevision {
        model_id: String,
        manifest_sha256: String,
        backend: String,
    },
    ActivateNativeModel {
        model_id: String,
        service: String,
        revision: String,
    },
    StopNativeModel {
        service: String,
        model_id: String,
        revision: String,
    },
    InstallNativePackage {
        model_id: String,
        manifest_sha256: String,
        backend: String,
    },
    PreviewNativePackage {
        model_id: String,
        manifest_sha256: String,
        backend: String,
    },
    CancelNativePackageInstall,
    CancelWorkerRecipe,
    RefreshHardware,
    SectionVisibility(neuromita::settings::SettingsArea, bool),
    HidePrivate(bool),
    StructuredDisplay(neuromita::settings::StructuredDisplayMode),
    SetInterfaceLanguage(neuromita::settings::Language),
    Chess(neuromita::presentation::ChessAction),
    #[cfg(feature = "rune-ui")]
    SeaBattle(CharacterId, Option<(Option<neuromita::games::GameKey>, neuromita::games::UserGameCommand)>),
    ChangeGuide {
        request_id: u64,
        change: GuideChange,
    },
    RetryGuideChange {
        request_id: u64,
    },
    SetToolOption(ToolOption, bool),
    SetToolDepth(u8),
    SetMemoryDedupEnabled(bool),
    SetMemoryDedupThreshold(u16),
    Select(ChatOrigin, CharacterId),
    #[cfg(feature = "rune-ui")]
    SelectRoster(ChatOrigin, neuromita::presentation::ChatRoster),
    #[cfg(feature = "rune-ui")]
    CancelGroup(ChatOrigin),
    #[cfg(feature = "rune-ui")]
    RetryGroup(ChatOrigin),
    Send(ChatOrigin, String),
    DraftChanged(ChatOrigin, String),
    #[cfg(feature = "rune-ui")]
    EditDraft(ChatOrigin, u64, String),
    #[cfg(feature = "rune-ui")]
    ResolveSpeechReview(ChatOrigin, u64, Option<String>),
    AttachFile(ChatOrigin, String, String),
    Capture(ChatOrigin, super::capture::Action),
    Cancel(ChatOrigin, RequestId),
    Retry(ChatOrigin, RequestId),
    Refresh,
    LoadOlder(
        ChatOrigin,
        u64,
        neuromita::timeline::ContextAnchor,
        neuromita::timeline::selection::TimelineSelection,
        usize,
    ),
    Volume(u8),
    SpeechSessionEnabled(bool),
    ChatSpeechToggle(ChatOrigin, bool),
    SpeechPushToTalk(bool),
    MicrophoneTest(bool, String, String),
}

pub enum WorkerBrowserCommand {
    Plan {
        id: String,
        digest: String,
    },
    Install {
        id: String,
        digest: String,
        backend: Option<NativeBackend>,
    },
    PrepareRecipe { id: String, digest: String, model: Option<String>, replace_archive: Option<String> },
    DiscoverRecipeRvc { selection: neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection, revision: String },
    PreviewRecipe(neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection),
    ConfirmRecipe {
        selection: neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection,
        revision: String,
        license_accepted: bool,
    },
    InstallRecipe {
        id: String,
        digest: String,
    },
    SaveConfiguration {
        request: WorkerModelRequest,
        execution: Option<(NativeBackend, Option<String>)>,
        edits: Vec<neuromita::settings::WorkerInferenceEdit>,
        conversions: Vec<neuromita::settings::WorkerVoiceConversionEdit>,
    },
    SaveInference {
        request: WorkerModelRequest,
        edit: neuromita::settings::WorkerInferenceEdit,
    },
    InstallRuntime(neuromita::ai_runtime::native_worker_package::WorkerBackendDependency),
    PreviewWeights {
        request: WorkerModelRequest,
        paths: BTreeMap<String, PathBuf>,
    },
    InstallWeights(WorkerModelRequest),
    SaveExecution {
        request: WorkerModelRequest,
        backend: NativeBackend,
        gpu_luid: Option<String>,
    },
    Start {
        request: WorkerModelRequest,
        backend: NativeBackend,
        gpu_luid: Option<String>,
    },
    Stop(uuid::Uuid),
    StopService(neuromita::ai_runtime::AiService, neuromita::settings::InstalledWorkerReference),
    RemoveWorker { id: String, digest: String, model: Option<String> },
}

pub enum WorkerBrowserUpdate {
    UpdatesChecked,
    Plan(Box<WorkerPackagePlan>),
    RecipePrepared {
        already_installed: bool,
        package: Box<WorkerPackagePlan>,
        selection: neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection,
        review: Result<Box<neuromita::ai_runtime::native_worker_recipe::WorkerRecipePlan>, String>,
    },
    RecipePlan(Box<neuromita::ai_runtime::native_worker_recipe::WorkerRecipePlan>),
    Installed {
        reused: bool,
        warning: Option<String>,
    },
    RuntimeInstalled(
        neuromita::ai_runtime::native_worker_package::WorkerBackendDependency,
        bool,
    ),
    WeightsPlan(WorkerWeightsPlan, Box<WorkerModelRequest>),
    WeightsRequested,
    ExecutionSaved(String, SavedWorkerExecution),
    KnowledgeSelected,
    VoiceConversionSaved,
    Started(NativeModelSnapshot),
    Stopped,
    Removed(Option<String>),
}

#[derive(Clone, Default)]
struct WorkerBrowserSelection {
    reviewed: Option<Box<WorkerModelRequest>>,
}

impl WorkerBrowserSelection {
    fn reviewed(&self, request: &WorkerModelRequest) -> Result<&WorkerModelRequest, String> {
        self.reviewed
            .as_deref()
            .filter(|reviewed| {
                reviewed.package_id == request.package_id
                    && reviewed.archive_sha256 == request.archive_sha256
                    && reviewed.model_id == request.model_id
            })
            .ok_or_else(|| "Сначала проверьте план весов этой модели".to_owned())
    }

    async fn run(
        self,
        owner: NativeHubApi,
        settings: Arc<neuromita::presentation::SettingsPresenter>,
        action: WorkerBrowserCommand,
        cancel: CancellationToken,
    ) -> Result<WorkerBrowserUpdate, String> {
        match action {
            WorkerBrowserCommand::Plan { id, digest } => owner
                .worker_package_plan(&id, &digest)
                .await
                .map(|plan| WorkerBrowserUpdate::Plan(Box::new(plan))),
            WorkerBrowserCommand::Install {
                id,
                digest,
                backend,
            } => owner
                .install_worker_package(&id, &digest, backend)
                .await
                .map(|reused| WorkerBrowserUpdate::Installed { reused, warning: None }),
            WorkerBrowserCommand::PrepareRecipe { id, digest, model, replace_archive } => {
                let mut selection = neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection {
                    model_ids: Vec::new(),
                    include_rvc: false,
                    replace_archive, package_id: id, archive_sha256: digest,
                };
                if selection.replace_archive.is_some() {
                    selection.model_ids = owner.worker_update_models(&selection).await?;
                }
                owner.prepare_worker_package(&selection.package_id, &selection.archive_sha256, &cancel).await?;
                if cancel.is_cancelled() { return Err("Installation cancelled".into()); }
                let package = owner.worker_package_plan(&selection.package_id, &selection.archive_sha256).await?;
                selection.include_rvc = selection.replace_archive.is_none()
                    && selection.package_id == "silero-tts" && !package.rvc_available;
                if selection.replace_archive.is_none() {
                    selection.model_ids = package.initial_recipe_models(model.as_deref())?;
                }
                let review = owner.preview_worker_recipe(selection.clone()).await.map(Box::new);
                let already_installed = review.as_ref().is_ok_and(|plan| plan.already_installed(&package));
                Ok(WorkerBrowserUpdate::RecipePrepared {
                    package: Box::new(package), selection, review, already_installed,
                })
            }
            WorkerBrowserCommand::DiscoverRecipeRvc { selection, revision } => owner.discover_recipe_rvc(selection, &revision, &cancel).await.map(|plan| WorkerBrowserUpdate::RecipePlan(Box::new(plan))),
            WorkerBrowserCommand::PreviewRecipe(selection) => owner.preview_worker_recipe(selection).await.map(|plan| WorkerBrowserUpdate::RecipePlan(Box::new(plan))),
            WorkerBrowserCommand::ConfirmRecipe { selection, revision, license_accepted } => settings.install_reviewed_worker_recipe(&owner, selection, &revision, license_accepted, &cancel).await.map(|outcome| WorkerBrowserUpdate::Installed { reused: outcome.reused, warning: outcome.warning }),
            WorkerBrowserCommand::InstallRecipe { id, digest } => owner
                .install_worker_recipe(&id, &digest)
                .await
                .map(|reused| WorkerBrowserUpdate::Installed { reused, warning: None }),
            WorkerBrowserCommand::SaveConfiguration { request, execution, edits, conversions } => owner
                .save_worker_configuration(&request, execution, edits, conversions).await
                .map(|plan| WorkerBrowserUpdate::Plan(Box::new(plan))),
            WorkerBrowserCommand::SaveInference { request, edit } => owner
                .save_worker_inference(&request, edit)
                .await
                .map(|plan| WorkerBrowserUpdate::Plan(Box::new(plan))),
            WorkerBrowserCommand::InstallRuntime(dependency) => {
                use neuromita::ai_runtime::native_worker_package::WorkerBackendDependency;
                let mut updates = owner.observe_download();
                let operation = match dependency {
                    WorkerBackendDependency::CudaRuntime => {
                        owner
                            .start_cuda_runtime_install(owner.cuda_runtime_plan().revision)
                            .await?
                    }
                    WorkerBackendDependency::TensorRtRtx => {
                        owner
                            .start_tensorrt_runtime_install(
                                owner.tensorrt_runtime_plan().revision,
                                true,
                            )
                            .await?
                    }
                };
                loop {
                    if let Some(status) = owner.download_operation(operation).await {
                        match status.succeeded {
                            Some(true) => {
                                return Ok(WorkerBrowserUpdate::RuntimeInstalled(
                                    dependency,
                                    status.reused.unwrap_or(false),
                                ));
                            }
                            Some(false) => {
                                return Err(format!(
                                    "Установка бэкенда завершилась ошибкой: {}",
                                    status.failure_code.unwrap_or("install_failed")
                                ));
                            }
                            None => {}
                        }
                    }
                    updates.changed().await.map_err(|error| error.to_string())?;
                }
            }
            WorkerBrowserCommand::PreviewWeights { request, paths } => {
                let (request, plan) = owner.preview_worker_weights(request, paths).await?;
                Ok(WorkerBrowserUpdate::WeightsPlan(plan, Box::new(request)))
            }
            WorkerBrowserCommand::InstallWeights(request) => {
                let mut updates = owner.observe_download();
                let operation = owner.start_worker_weights(self.reviewed(&request)?).await?;
                loop {
                    if let Some(status) = owner.download_operation(operation).await {
                        match status.succeeded {
                            Some(true) => {
                                return Ok(WorkerBrowserUpdate::Installed {
                                    reused: status.reused.unwrap_or(false),
                                    warning: None,
                                });
                            }
                            Some(false) => {
                                return Err(format!(
                                    "Weights installation failed: {}",
                                    status.failure_code.unwrap_or("install_failed")
                                ));
                            }
                            None => {}
                        }
                    }
                    updates.changed().await.map_err(|error| error.to_string())?;
                }
            }
            WorkerBrowserCommand::SaveExecution {
                request,
                backend,
                gpu_luid,
            } => {
                let choice = owner
                    .save_worker_execution(
                        &request.package_id,
                        &request.archive_sha256,
                        &request.model_id,
                        backend,
                        gpu_luid.as_deref(),
                    )
                    .await?;
                Ok(WorkerBrowserUpdate::ExecutionSaved(
                    request.model_id,
                    choice,
                ))
            }
            WorkerBrowserCommand::Start {
                request,
                backend,
                gpu_luid,
            } => {
                let mut request = self.reviewed(&request)?.clone();
                if backend == NativeBackend::Trt {
                    request.tensorrt = Some(
                        owner
                            .worker_package_plan(&request.package_id, &request.archive_sha256)
                            .await?
                            .tensorrt
                            .ok_or("Сначала установите DLL TensorRT-RTX")?,
                    );
                }
                owner
                    .start_indexed_worker(&request, backend, gpu_luid.as_deref())
                    .await
                    .map(WorkerBrowserUpdate::Started)
            }
            WorkerBrowserCommand::Stop(session) => owner
                .stop_indexed_worker(session)
                .await
                .map(|()| WorkerBrowserUpdate::Stopped),
            WorkerBrowserCommand::StopService(service, model) => owner.stop_service_worker(service, &model).await.map(|()| WorkerBrowserUpdate::Stopped),
            WorkerBrowserCommand::RemoveWorker { id, digest, model } => owner
                .remove_worker(&id, &digest, model.as_deref())
                .await
                .map(WorkerBrowserUpdate::Removed),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphPreviewReport {
    pub count: usize,
    pub relations: Vec<neuromita::memory::ProvenancedRelation>,
}

pub enum RemoteVoiceAction {
    Add,
    Delete,
    SelectWithSave(String, RemoteVoicePreset),
    Save(RemoteVoicePreset),
    Preview(String, Option<CharacterId>, RemoteVoicePreset),
    Cancel,
}

pub enum VoiceSetUpdate {
    Exported,
    Refreshed,
    Plan(neuromita::ai_runtime::voice_set_distribution::VoiceSetInstallPlan),
    Requested,
}


#[cfg(feature = "rune-ui")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeaBattleView {
    pub key: Option<neuromita::games::GameKey>,
    pub board: Option<neuromita::games::GameProjection>,
}

#[cfg(feature = "rune-ui")]
impl From<neuromita::games::GameReceipt> for SeaBattleView {
    fn from(receipt: neuromita::games::GameReceipt) -> Self {
        Self { key: receipt.key, board: receipt.view }
    }
}

pub enum Update {
    #[cfg(feature = "rune-ui")]
    CharacterInspector(uuid::Uuid, CharacterId, Result<InspectorOutcome, String>),
    BeatProgress(uuid::Uuid, neuromita::music::batch::BatchSummary),
    BeatFinished(uuid::Uuid, Option<Result<neuromita::music::batch::BatchSummary,String>>, Result<neuromita::game_link::BeatCacheView,String>),
    NativeUpdateChecked(Result<neuromita::updater::check::NativeUpdateResult, String>),
    NativeUpdateDownloaded(Result<neuromita::updater::check::NativeDownloadResult, String>),
    #[cfg(feature = "rune-ui")]
    NativeUpdatePrepared(uuid::Uuid, Result<neuromita::updater::install::PreparedNativeUpdate, String>),
    Dataset(Result<Box<super::dataset::DatasetView>, String>),
    DatasetExported(Result<neuromita::finetune::ExportReport, String>),
    Mcp(neuromita::mcp::McpStatus),
    McpConfiguration(neuromita::settings::McpSettings),
    RuntimeStatus(RuntimeSnapshot),
    RemoteVoices(RemoteVoiceConfig),
    RemoteVoiceState(String, bool),
    SpeechSessionStatus(SpeechSessionSnapshot),
    MicrophoneTestStatus(MonitorSnapshot),
    SpeechDraft(neuromita::presentation::SpeechDraftSnapshot),
    SpeechPartial(Option<neuromita::audio::transcript_bridge::RoutedPartial>),
    #[cfg(feature = "rune-ui")]
    SpeechReview(Option<neuromita::presentation::SpeechReview>),
    #[cfg(feature = "rune-ui")]
    SpeechReviewResolved(ChatOrigin, u64, Result<(), String>),
    #[cfg(feature = "rune-ui")]
    DraftEdited(ChatOrigin, u64, Result<neuromita::presentation::SpeechDraftSnapshot, String>),
    SpeechSelection(SpeechSelector, Result<Box<SpeechSettings>, String>),
    Hardware(neuromita::presentation::hardware::HardwareView),
    CharacterCatalog(Vec<neuromita::character::CharacterDefinition>),
    SpeechDevices(Vec<AudioInputDevice>),
    NativeModels(Box<NativeWorkflowSnapshot>),
    WorkerBrowser(Result<WorkerBrowserUpdate, String>),
    VoiceSet(Result<VoiceSetUpdate, String>),
    NativeReleaseCatalog(Vec<NativeAuthorizedRelease>, NativeRevisionOverview),
    IndexedCatalog(Box<neuromita::ai_runtime::native_worker_package::IndexedCatalog>),
    WorkerCatalogError(String),
    #[cfg(feature = "rune-ui")]
    VoiceSetInventory(Result<Box<neuromita::ai_runtime::voice_set::VoiceSetInventory>, String>),
    NativeError(String),
    NativeRuntimeCleaned(Result<usize, String>),
    NativeInstallPlan(Result<neuromita::ai_runtime::native_https::NativeInstallPlan, String>),
    NativeDownloadStatus {
        summary: String,
        percent: i32,
        active: bool,
    },
    Releases(Arc<neuromita::presentation::ReleasesSnapshot>),
    ReleaseError(String),
    CharacterMemory(uuid::Uuid, CharacterId, Result<CharacterMemoryOutcome, String>),
    Memory(Box<neuromita::presentation::MemoryListPage>),
    MemoryError(String),
    MemorySaved(uuid::Uuid),
    MemoryEditError(uuid::Uuid, String),
    MemoryRecallResult(uuid::Uuid, Result<Option<String>, String>),
    GraphCapability(bool),
    GraphPreviewResult(uuid::Uuid, Result<GraphPreviewReport, String>),
    GraphApplyResult(uuid::Uuid, Result<(), String>),
    Confirmation(ChatOrigin, Option<(ConversationChange, usize)>),
    Diagnostics(ChatOrigin, String),
    DiagnosticView(ChatOrigin, uuid::Uuid, Option<Arc<neuromita::request::DiagnosticView>>),
    Selection(ChatSelection),
    ConversationError(ChatOrigin, String),
    Connections(std::sync::Arc<neuromita::server::ServerSnapshot>),
    #[cfg(feature = "rune-ui")]
    GameLinkSessions(Option<usize>),
    Administration(Box<super::administration::AdministrationSnapshot>),
    CharacterDebug {
        character: CharacterId,
        fields: Vec<neuromita::presentation::CharacterDebugField>,
        error: Option<String>,
    },
    PresetCreated(PresetId, PresetRecord),
    AdminSaved,
    InterfaceLanguage(neuromita::settings::Language),
    InterfaceLanguageError(String),
    Chess(Result<Option<Box<neuromita::games::chess::ChessProjection>>, String>),
    #[cfg(feature = "rune-ui")]
    SeaBattle(CharacterId, bool, Result<(SeaBattleView, Option<String>), String>),
    GuidePersisted {
        request_id: u64,
        change: GuideChange,
    },
    GuideFailed {
        request_id: u64,
        error: String,
    },
    GuideRejected {
        request_id: u64,
        error: String,
    },
    TelegramAuth {
        phase: i32,
        status: String,
    },
    PresetSaved(PresetId),
    PresetEditor(u64, Result<Box<PresetEditorOutcome>, String>),
    PresetChecked(u64, Result<Vec<neuromita::generation::preset_probe::ProbeModel>, String>),
    AdminError(String),
    CharacterProfileError(CharacterId, String),
    CharacterHistory(u64, CharacterId, Result<Box<neuromita::presentation::ConversationHistoryPage>, String>),
    CharacterHistoryAction(u64, CharacterId, Result<CharacterHistoryOutcome, String>),
    Stopped,
    Connecting,
    Connected(String),
    Snapshot(ChatOrigin, Box<ConversationSnapshot>),
    OlderPage(
        ChatOrigin,
        u64,
        Result<neuromita::presentation::ConversationHistoryPage, String>,
    ),
    Sent(ChatOrigin, String),
    FileAttached(ChatOrigin, String, String),
    VideoCapture(super::capture::View),
    #[cfg(feature = "rune-ui")]
    MessageImage(ChatOrigin, uuid::Uuid, Result<Vec<u8>, String>),
    Error(String),
    ChatError(ChatOrigin, String),
}

#[derive(Clone, PartialEq, Eq)]
pub enum SpeechSelector {
    Model(
        neuromita::ai_runtime::AiService,
        neuromita::settings::SpeechModelReference,
    ),
    VoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference),
}

impl SpeechSelector {
    pub fn same_picker(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Model(left, _), Self::Model(right, _)) => left == right,
            (Self::VoiceSet(_), Self::VoiceSet(_)) => true,
            _ => false,
        }
    }
}

pub struct DesktopRuntime {
    pub commands: mpsc::Sender<Command>,
    stop: CancellationToken,
    thread: Option<thread::JoinHandle<()>>,
}

impl DesktopRuntime {
    #[cfg(test)]
    pub(crate) fn test_channel() -> (Self, mpsc::Receiver<Command>) {
        let (commands, receive) = mpsc::channel(32);
        (Self { commands, stop: CancellationToken::new(), thread: None }, receive)
    }

    pub fn spawn(
        directory: PathBuf,
        model: Option<String>,
        publish: impl Fn(Update) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::spawn_with_capture_source(
            directory,
            model,
            neuromita::video_capture::VideoCapture::for_desktop,
            publish,
        )
    }

    #[cfg(test)]
    pub(crate) fn spawn_with_capture(
        directory: PathBuf,
        model: Option<String>,
        capture: Option<neuromita::video_capture::VideoCapture>,
        publish: impl Fn(Update) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::spawn_with_capture_source(directory, model, move |_| capture, publish)
    }

    fn spawn_with_capture_source(
        directory: PathBuf,
        model: Option<String>,
        capture: impl FnOnce(&std::path::Path) -> Option<neuromita::video_capture::VideoCapture> + Send + 'static,
        publish: impl Fn(Update) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (commands, receive) = mpsc::channel(32);
        let stop = CancellationToken::new();
        let stopped = stop.clone();
        let thread = thread::Builder::new()
            .name("neuromita-desktop".into())
            .spawn(move || {
                tracing::info!(target: "neuromita::diagnostics::desktop", "desktop runtime thread started");
                let failure_reports: [std::sync::Mutex<(Option<std::time::Instant>, u64)>; 10] =
                    std::array::from_fn(|_| std::sync::Mutex::new((None, 0)));
                let publish = |update| {
                    let failure = match &update {
                        Update::Error(_) => Some((0, "core")),
                        Update::AdminError(_) => Some((1, "administration")),
                        Update::WorkerCatalogError(_) => Some((2, "worker_catalog")),
                        Update::NativeError(_) => Some((3, "native_model")),
                        Update::ReleaseError(_) => Some((4, "release")),
                        Update::MemoryError(_) | Update::MemoryEditError(..) => Some((5, "memory")),
                        Update::ConversationError(..) | Update::ChatError(..) => Some((6, "conversation")),
                        Update::InterfaceLanguageError(_) => Some((7, "localization")),
                        Update::CharacterProfileError(..) => Some((8, "character")),
                        Update::GuideRejected { .. } => Some((9, "guide")),
                        _ => None,
                    };
                    if let Some((index, category)) = failure
                        && let Ok(mut state) = failure_reports[index].try_lock()
                    {
                        let now = std::time::Instant::now();
                        if state.0.is_none_or(|last| now.duration_since(last).as_secs() >= 5) {
                            let suppressed = state.1;
                            *state = (Some(now), 0);
                            tracing::warn!(target: "neuromita::diagnostics::desktop", category, suppressed,
                                "desktop operation reported a failure");
                        } else {
                            state.1 = state.1.saturating_add(1);
                        }
                    }
                    publish(update);
                };
                let capture = capture(&directory);
                match tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => {
                        runtime.block_on(run(directory, model, capture, receive, stopped, publish));
                        tracing::info!(target: "neuromita::diagnostics::desktop", "desktop runtime thread finished");
                    }
                    Err(error) => publish(Update::Error(error.to_string())),
                }
            })?;
        Ok(Self {
            commands,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for DesktopRuntime {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn enable_speech_session(
    app: &ApplicationLifecycle,
    origin: ChatOrigin,
) -> Result<(), String> {
    app.presenter()
        .selection
        .start_capture_from_settings(
            ChatSelection {
                character: origin.character,
                revision: origin.selection_revision,
            },
            PathBuf::new(),
            PathBuf::new(),
        )
        .await
}

async fn run(
    directory: PathBuf,
    initial_model: Option<String>,
    capture: Option<neuromita::video_capture::VideoCapture>,
    mut receive: mpsc::Receiver<Command>,
    stop: CancellationToken,
    publish: impl Fn(Update) + Send + Sync,
) {
    tracing::debug!(directory = %directory.display(), "desktop runtime thread started");
    publish(Update::Connecting);
    let telegram_voice = Arc::new(DynamicTelegramVoice::default());
    let telegram_admin = Arc::new(TelegramAdmin::new(
        directory.clone(),
        telegram_voice.clone(),
    ));
    let app = match neuromita::app::standalone::start(
        &directory,
        initial_model.as_deref(),
        telegram_voice.clone(),
        telegram_admin.clone(),
        capture,
    )
    .await
    {
        Ok(app) => {
            tracing::debug!(server = %app.server().address(), "desktop application initialized");
            app
        }
        Err(error) => {
            publish(Update::Error(error));
            publish(Update::Stopped);
            serve_offline_guide(&directory, &mut receive, &stop, &publish).await;
            return;
        }
    };
    publish(Update::Connected(app.server().address().to_string()));
    publish(Update::GraphCapability(
        app.presenter().graph.reindex_available().unwrap_or(false),
    ));
    publish(Update::CharacterCatalog(
        app.presenter().characters.catalog(),
    ));
    if let Err(error) = observe(&app, &directory, &mut receive, &stop, &publish).await {
        publish(Update::Error(error));
    }
    if let Err(error) = app.shutdown().await {
        publish(Update::Error(error.to_string()));
    }
    publish(Update::GraphCapability(false));
    publish(Update::Stopped);
}

async fn serve_offline_guide(
    directory: &std::path::Path,
    receive: &mut mpsc::Receiver<Command>,
    stop: &CancellationToken,
    publish: &impl Fn(Update),
) {
    loop {
        let command = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            command = receive.recv() => command,
        };
        let Some(command) = command else { return };
        if let Command::ChangeGuide { request_id, change } = command {
            let directory = directory.to_owned();
            let operation = change.clone();
            let result = tokio::task::spawn_blocking(move || operation.persist_offline(&directory))
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            match result {
                Ok(()) => publish(Update::GuidePersisted { request_id, change }),
                Err(error) => publish(Update::GuideRejected { request_id, error }),
            }
        }
    }
}

pub fn native_download_configured() -> bool {
    neuromita::ai_runtime::native_service::native_download_configured()
}

fn publish_indexed_catalog(
    result: Result<neuromita::ai_runtime::native_worker_package::IndexedCatalog, String>,
    publish: &impl Fn(Update),
) {
    match result {
        Ok(catalog) => {
            tracing::debug!(
                packages = catalog.packages.len(),
                tts_choices = neuromita::presentation::ai_hub_catalog::indexed_speech_choices(
                    &catalog,
                    neuromita::ai_runtime::AiService::Tts
                )
                .len(),
                asr_choices = neuromita::presentation::ai_hub_catalog::indexed_speech_choices(
                    &catalog,
                    neuromita::ai_runtime::AiService::Asr
                )
                .len(),
                "publishing worker catalog"
            );
            publish(Update::IndexedCatalog(Box::new(catalog)));
        }
        Err(error) => {
            tracing::warn!(%error, "worker catalog refresh failed");
            publish(Update::WorkerCatalogError(error));
        }
    }
}

async fn publish_native(native: &NativeHubApi, publish: &impl Fn(Update)) {
    match native.snapshot().await {
        Ok(snapshot) => publish(Update::NativeModels(Box::new(snapshot))),
        Err(error) => publish(Update::NativeError(format!(
            "Не удалось прочитать каталог нативных ревизий: {error}"
        ))),
    }
}

pub(crate) fn native_backend(value: &str) -> Option<NativeBackend> {
    match value {
        "cpu" => Some(NativeBackend::Cpu),
        "cuda" => Some(NativeBackend::Cuda),
        "wgpu" => Some(NativeBackend::Wgpu),
        "onnx" => Some(NativeBackend::Onnx),
        "flex" => Some(NativeBackend::Flex),
        "trt" => Some(NativeBackend::Trt),
        _ => None,
    }
}

fn remote_message(phase: &str) -> &'static str {
    match phase {
        "previewing" => "Синтез и воспроизведение…",
        "completed" => "Голос воспроизведён",
        "cancelled" => "Проверка отменена",
        "saved" => "Облачный профиль сохранён",
        "failed" => "Проверка не удалась",
        _ => "",
    }
}

async fn observe(
    app: &ApplicationLifecycle,
    directory: &std::path::Path,
    receive: &mut mpsc::Receiver<Command>,
    stop: &CancellationToken,
    publish: &impl Fn(Update),
) -> Result<(), String> {
    let administration = app.presenter();
    let remote_admin = administration
        .remote_voice
        .as_ref()
        .ok_or("Remote Voice administration was not initialized")?;
    let mut remote_updates = remote_admin.observe();
    let mut remote_revision = remote_admin.snapshot().revision;
    publish(Update::RemoteVoices(remote_admin.config()));
    let telegram_admin = administration
        .telegram
        .as_ref()
        .ok_or("Telegram Presenter is not configured")?;
    let mut telegram_updates = telegram_admin.observe();
    let mut telegram_watch_closed = false;
    let mut releases = administration.releases.observe();
    let _ = administration.releases.refresh();
    let presenter = &administration.conversation;
    let mut media = super::capture::State::new(presenter.clone());
    let mut preset_checks = tokio::task::JoinSet::new();
    let mut update_tasks = tokio::task::JoinSet::<Update>::new();
    let mut dataset_tasks = tokio::task::JoinSet::<Update>::new();
    let mut beat_tasks = tokio::task::JoinSet::<Update>::new();
    let mut beat_job: Option<(uuid::Uuid, CancellationToken)> = None;
    let (beat_progress, mut beat_updates) = tokio::sync::watch::channel(None);
    publish(Update::VideoCapture(media.view()));
    let mut connections = administration.connections.observe();
    let mut memories = MemoryWatch::start(administration, CharacterId::Crazy)?;
    let (recall_updates, mut recall_results) = mpsc::unbounded_channel();
    let mut pending: Option<(ChatOrigin, ConversationChangePreview)> = None;
    let telegram_status = telegram_admin.snapshot();
    publish(Update::TelegramAuth {
        phase: i32::from(telegram_status.phase),
        status: format!("Telegram: {}", telegram_status.status),
    });
    let mut scope = administration.selection.scope();
    let current = scope.selection;
    let mut character = current.character;
    let mut chess_character = character;
    #[cfg(feature = "rune-ui")]
    let mut sea_battle: Option<(CharacterId, Option<SeaBattleView>)> = None;
    let mut selection_revision = current.revision;
    let mut selected = administration.selection.observe();
    let mut group_turns = administration.speech_chat.observe_group();
    publish(Update::Selection(current));
    let mut debug_character = CharacterId::Crazy;
    let mut requests = presenter.observe_requests();
    let mut settings = administration
        .settings
        .observe()
        .map_err(|e| e.to_string())?;
    let mut mcp_configuration = settings.borrow().values.mcp.clone();
    let catalog_preferences = |values: &neuromita::settings::AppSettings| {
        (
            values.speech.tts_model.clone(),
            values.speech.asr_model.clone(),
            values.speech.voice_set.clone(),
            values.speech.rvc_model.clone(),
            values.speech.tts_conversion.clone(),
            values.native_knowledge.clone(),
            values.native_workers.clone(),
            values.tensorrt.clone(),
        )
    };
    let mut observed_catalog_preferences = catalog_preferences(&settings.borrow().values);
    publish(Update::McpConfiguration(mcp_configuration.clone()));
    let mut presets = presenter.observe_presets();
    let mut selection = presenter.observe_selection().map_err(|e| e.to_string())?;
    let mut observed_timeline_selection = *selection.borrow();
    let mut runtime_status = administration.ai_runtime.observe();
    let mut live_speech_status = administration.ai_runtime.observe_live_speech();
    let mut speech_status = administration.speech.observe();
    let mut microphone_test = administration.audio_input.observe_test();
    let mut draft_updates = administration.speech_chat.observe();
    let mut partial_updates = app.observe_partial_transcripts();
    #[cfg(feature = "rune-ui")]
    let mut speech_reviews = administration.speech_chat.observe_review();
    publish(Update::SpeechPartial(partial_updates.borrow_and_update().clone()));
    #[cfg(feature = "rune-ui")]
    publish(Update::SpeechReview(speech_reviews.borrow_and_update().clone()));
    publish(Update::SpeechDraft(
        draft_updates.borrow_and_update().clone(),
    ));
    let mut liveness = tokio::time::interval(Duration::from_secs(5));
    let mut device_scan = tokio::task::JoinSet::new();
    let mut hardware_scan = tokio::task::JoinSet::new();
    hardware_scan.spawn(hardware_snapshot());
    let mut last_devices = None::<Vec<AudioInputDevice>>;
    let mut mcp_status = app.mcp_status();
    publish(Update::Mcp(mcp_status.borrow_and_update().clone()));
    liveness.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let native_owner = administration
        .native_hub
        .as_ref()
        .ok_or("desktop has no NativeHub Presenter")?;
    let mut installed_inventory = native_owner.observe_inventory();
    let mut native_download_updates = native_owner.observe_download();
    let mut worker_index_checks = tokio::task::JoinSet::new();
    let mut worker_index_explicit = false;
    let mut report_worker_index = false;
    let mut indexed_catalog = tokio::task::JoinSet::new();
    let mut catalog_dirty = true;
    #[cfg(feature = "rune-ui")]
    let mut voice_inventory = tokio::task::JoinSet::new();
    #[cfg(feature = "rune-ui")]
    let mut voice_inventory_dirty = true;
    let mut last_worker_index_check = None::<tokio::time::Instant>;
    let worker_index_freshness = Duration::from_secs(300);
    {
        let owner = native_owner.clone();
        worker_index_checks.spawn(async move { owner.refresh_worker_index().await });
    }
    publish_native_download(&native_download_updates.borrow().clone(), publish);
    let mut native_discovery = tokio::task::JoinSet::new();
    let native = native_owner.clone();
    native_discovery.spawn(async move { native.refresh().await });
    let mut worker_browser = tokio::task::JoinSet::new();
    let mut worker_recipe_cancel: Option<CancellationToken> = None;
    let mut voice_set_tasks = tokio::task::JoinSet::new();
    let mut speech_model_tasks = tokio::task::JoinSet::new();
    let mut speech_model_requests = HashMap::new();
    let mut worker_selection = WorkerBrowserSelection::default();
    let mut refresh_views = true;
    let publish_speech_selection = |selector, result: Result<(), String>| {
        let snapshot = result.and_then(|()| {
            administration
                .settings
                .snapshot()
                .map(|settings| Box::new(settings.values.speech.clone()))
                .map_err(|error| error.to_string())
        });
        publish(Update::SpeechSelection(selector, snapshot));
    };
    loop {
        if refresh_views {
            publish(Update::Releases(releases.borrow_and_update().clone()));
            publish(Update::Connections(connections.borrow_and_update().clone()));
            #[cfg(feature = "rune-ui")]
            publish(Update::GameLinkSessions(app.game_link().map(|link| link.connected_sessions())));
            requests.borrow_and_update();
            settings.borrow_and_update();
            presets.borrow_and_update();
            let timeline_selection = *selection.borrow_and_update();
            if timeline_selection != observed_timeline_selection {
                observed_timeline_selection = timeline_selection;
                media.clear();
                publish(Update::VideoCapture(media.view()));
            }
            match administration.settings.snapshot() {
                Ok(settings) => {
                    if media.revoke_disabled(&settings.values.capture) {
                        publish(Update::VideoCapture(media.view()));
                    }
                    let preferences = catalog_preferences(&settings.values);
                    if preferences != observed_catalog_preferences {
                        observed_catalog_preferences = preferences;
                        catalog_dirty = true;
                    }
                    let mcp = &settings.values.mcp;
                    if &mcp_configuration != mcp {
                        mcp_configuration = mcp.clone();
                        publish(Update::McpConfiguration(mcp_configuration.clone()));
                    }
                    publish(Update::Administration(Box::new(
                        super::administration::AdministrationSnapshot {
                            settings,
                            presets: administration.presets.snapshot(),
                            prompt_sets: administration.prompt_folder.inventory().sets,
                        },
                    )));
                }
                Err(error) => publish(Update::AdminError(error.to_string())),
            }
            publish(character_debug_snapshot(administration, debug_character).await);
            #[cfg(feature = "rune-ui")]
            if let Some((id, previous)) = sea_battle.as_mut() {
                if let Ok(receipt) = neuromita::games::GameApi::view(*id).await {
                    let view = SeaBattleView::from(receipt);
                    if previous.as_ref() != Some(&view) {
                        *previous = Some(view.clone());
                        publish(Update::SeaBattle(*id, false, Ok((view, None))));
                    }
                }
            }
            match {
                #[cfg(feature = "rune-ui")]
                { presenter.snapshot_scope(scope,administration.speech_chat.group_snapshot()).await }
                #[cfg(not(feature = "rune-ui"))]
                { presenter.snapshot(character).await }
            } {
                Ok(snapshot) => publish(Update::Snapshot(
                    ChatOrigin {
                        character,
                        selection_revision,
                    },
                    Box::new(snapshot),
                )),
                Err(error) => publish(Update::ChatError(
                    ChatOrigin {
                        character,
                        selection_revision,
                    },
                    error.to_string(),
                )),
            }
            publish(Update::RuntimeStatus(administration.ai_runtime.snapshot()));
            publish(Update::SpeechSessionStatus(
                administration.speech.snapshot(),
            ));
        }
        if catalog_dirty && indexed_catalog.is_empty() {
            catalog_dirty = false;
            let native = native_owner.clone();
            indexed_catalog.spawn(async move {
                #[cfg(feature = "rune-ui")]
                { native.worker_catalog().await }
                #[cfg(not(feature = "rune-ui"))]
                { native.indexed_catalog().await }
            });
        }
        #[cfg(feature = "rune-ui")]
        if voice_inventory_dirty && voice_inventory.is_empty() {
            voice_inventory_dirty = false;
            let native = native_owner.clone();
            voice_inventory.spawn(async move { native.voice_set_inventory().await });
        }
        refresh_views = true;
        tokio::select! {
            biased;
            _ = stop.cancelled() => {
                if let Some((_, cancel)) = beat_job.take() { cancel.cancel(); }
                while beat_tasks.join_next().await.is_some() {}
                return Ok(());
            },
            changed = mcp_status.changed() => {
                if changed.is_ok() { publish(Update::Mcp(mcp_status.borrow_and_update().clone())); }
            },
            changed = telegram_updates.changed(), if !telegram_watch_closed => {
                if changed.is_ok() {
                    let status = telegram_updates.borrow_and_update().clone();
                    publish(Update::TelegramAuth {
                        phase: i32::from(status.phase),
                        status: format!("Telegram: {}", status.status),
                    });
                } else {
                    telegram_watch_closed = true;
                }
            },
            changed = selected.changed() => {
                changed.map_err(|_| "Chat selection observer closed")?;
                scope = *selected.borrow_and_update();
                let value = scope.selection;
                character = value.character;
                selection_revision = value.revision;
                pending = None;
                media.clear();
                publish(Update::VideoCapture(media.view()));
                publish(Update::Selection(value));
                let draft = administration.speech_chat.snapshot();
                if draft.selection == value { publish(Update::SpeechDraft(draft)); }
                #[cfg(feature = "rune-ui")]
                publish(Update::SpeechReview(speech_reviews.borrow_and_update().clone().filter(|r| r.selection == value)));
                publish(Update::Confirmation(ChatOrigin {
                    character, selection_revision,
                }, None));
            },
            changed = group_turns.changed() => {
                changed.map_err(|_| "Group dialogue observation closed")?;
                group_turns.borrow_and_update();
            },
            completed = media.next() => {
                media.complete(completed);
                refresh_views = false;
                publish(Update::VideoCapture(media.view()));
            }
            checked = preset_checks.join_next(), if !preset_checks.is_empty() => {
                if let Some(Ok((ticket, result))) = checked { publish(Update::PresetChecked(ticket, result)); }
                refresh_views = false;
            }
            result = update_tasks.join_next(), if !update_tasks.is_empty() => {
                if let Some(Ok(update)) = result { publish(update); }
                refresh_views = false;
            }
            changed = beat_updates.changed() => {
                if changed.is_ok() {
                    if let Some((ticket,summary)) = *beat_updates.borrow_and_update() {
                        if beat_job.as_ref().is_some_and(|(active,_)| *active == ticket) {
                            publish(Update::BeatProgress(ticket,summary));
                        }
                    }
                }
                refresh_views = false;
            },
            result = beat_tasks.join_next(), if !beat_tasks.is_empty() => {
                if let Some((ticket,_)) = beat_job.take() {
                    match result {
                        Some(Ok(update)) => publish(update),
                        Some(Err(e)) => publish(Update::BeatFinished(ticket,None,Err(e.to_string()))),
                        None => publish(Update::BeatFinished(ticket,None,Err("Beat worker stopped".into()))),
                    }
                }
                refresh_views = false;
            },
            result = dataset_tasks.join_next(), if !dataset_tasks.is_empty() => {
                if let Some(Ok(update)) = result { publish(update); }
                refresh_views = false;
            }
            command = receive.recv() => match command {
                Some(Command::SaveStandard(revision, edit)) => {
                    match administration.settings.save_standard(revision, edit).await {
                        Ok(()) => publish(Update::AdminSaved),
                        Err(error) => publish(Update::AdminError(error.to_string())),
                    }
                },
                Some(Command::CheckNativeUpdate) => {
                    if update_tasks.is_empty() {
                        let repository = app.download_sources().active().application_repository.clone();
                        update_tasks.spawn(async move {
                            let result = tokio::time::timeout(Duration::from_secs(18), neuromita::updater::check::check_native_update(&repository)).await
                                .map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                            Update::NativeUpdateChecked(result)
                        });
                    }
                    refresh_views = false;
                },
                Some(Command::DownloadNativeUpdate) => {
                    if update_tasks.is_empty() {
                        let directory = directory.to_owned();
                        let repository = app.download_sources().active().application_repository.clone();
                        let cancel = stop.child_token();
                        update_tasks.spawn(async move {
                            let result = match neuromita::portable::PortableDataRoot::resolve(Some(&directory)) {
                                Ok(root) => tokio::time::timeout(Duration::from_secs(180),neuromita::updater::check::download_native_update(&repository,&root,&cancel)).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string())),
                                Err(e) => Err(e.to_string()),
                            };
                            Update::NativeUpdateDownloaded(result)
                        });
                    }
                    refresh_views = false;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::PrepareNativeUpdate(ticket, review)) => {
                    if update_tasks.is_empty() {
                        let directory = directory.to_owned();
                        let repository = app.download_sources().active().application_repository.clone();
                        let cancel = stop.child_token();
                        update_tasks.spawn(async move {
                            let result = match neuromita::portable::PortableDataRoot::resolve(Some(&directory)) {
                                Ok(root) => tokio::time::timeout(Duration::from_secs(180),neuromita::updater::install::prepare_reviewed_native_update(&repository,&root,&review,&cancel)).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string())),
                                Err(e) => Err(e.to_string()),
                            };
                            Update::NativeUpdatePrepared(ticket, result)
                        });
                    } else {
                        publish(Update::NativeUpdatePrepared(ticket,Err("Update operation already in progress".into())));
                    }
                    refresh_views = false;
                },
                Some(Command::BeatCache(ticket,index)) => {
                    if beat_job.is_some() {
                        publish(Update::BeatFinished(ticket,None,Err("Beat operation already in progress".into())));
                    } else if let Some(owner) = app.game_link().cloned() {
                        let cancel = stop.child_token();
                        beat_job = Some((ticket,cancel.clone()));
                        let progress = beat_progress.clone();
                        beat_tasks.spawn_blocking(move || {
                            let result = index.then(|| owner.index_beats(&cancel, |summary| { progress.send_replace(Some((ticket,summary))); }));
                            Update::BeatFinished(ticket,result,owner.beat_cache_view())
                        });
                    } else { publish(Update::BeatFinished(ticket,None,Err("GameLink is unavailable".into()))); }
                    refresh_views = false;
                },
                Some(Command::CancelBeatIndex(ticket)) => {
                    if let Some((active,cancel)) = &beat_job { if *active == ticket { cancel.cancel(); } }
                    refresh_views = false;
                },
                Some(Command::Dataset(action,query)) => {
                    if dataset_tasks.is_empty() {
                        let owner = app.finetune().cloned();let profile=directory.to_owned();
                        dataset_tasks.spawn(async move {
                            let result = tokio::task::spawn_blocking(move || super::dataset::execute(&profile,owner.as_ref(),action,query)).await.map_err(|e|e.to_string()).and_then(|r|r);
                            Update::Dataset(result)
                        });
                    }
                    refresh_views = false;
                },
                Some(Command::ExportDataset(format,path,directory,filters)) => {
                    if dataset_tasks.is_empty() {
                        let owner = app.finetune().cloned();
                        dataset_tasks.spawn(async move {
                            let result = tokio::task::spawn_blocking(move || {
                                let owner = owner.filter(|o|o.data_dir()==directory).ok_or("The active collector changed")?;
                                owner.store().export(&filters,format,&path).map_err(|e|e.to_string())
                            }).await.map_err(|e|e.to_string()).and_then(|r|r);
                            Update::DatasetExported(result)
                        });
                    }
                    refresh_views = false;
                },
                Some(Command::CheckPreset(ticket, id, probe)) => {
                    preset_checks.abort_all();
                    let owner = administration.presets.clone();
                    preset_checks.spawn(async move { (ticket, owner.check_connection(id, probe).await) });
                },
                Some(Command::CancelPresetCheck) => { preset_checks.abort_all(); },
                Some(command @ Command::SaveCharacterProfile(character, ..)) |
                Some(command @ Command::RetryCharacterProfileSave(character)) => {
                    match super::administration::execute(administration, command) {
                        Ok(()) => publish(Update::AdminSaved),
                        Err(error) => publish(Update::CharacterProfileError(character, error)),
                    }
                },
                Some(Command::PresetEditor(ticket, action)) => {
                    let result = super::administration::edit_preset(administration, action).await;
                    publish(Update::PresetEditor(ticket, result.map(Box::new)));
                },
                Some(command @ Command::UpdatePreset(id, _)) => {
                    match super::administration::execute(administration, command) {
                        Ok(()) => publish(Update::PresetSaved(id)),
                        Err(error) => publish(Update::AdminError(error)),
                    }
                },
                Some(Command::SaveMcp(settings)) => {
                    if let Err(error) = administration.settings.set_mcp(settings) {
                        publish(Update::AdminError(error.to_string()));
                    }
                },
                Some(Command::ChangeGuide { request_id, change }) => {
                    match administration.guide_persistence.change(change.clone()).await {
                        Ok(()) => publish(Update::GuidePersisted { request_id, change }),
                        Err(neuromita::presentation::GuideSaveError::Failed(error)) =>
                            publish(Update::GuideFailed { request_id, error }),
                        Err(neuromita::presentation::GuideSaveError::Rejected(error)) =>
                            publish(Update::GuideRejected { request_id, error }),
                    }
                },
                Some(Command::SetInterfaceLanguage(language)) => {
                    let result = administration.settings.interface.save_language(language.clone()).await;
                    match result {
                        Ok(()) => publish(Update::InterfaceLanguage(language)),
                        Err(error) => publish(Update::InterfaceLanguageError(error.to_string())),
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::SeaBattle(id, action)) => {
                    use neuromita::games::GameApi;
                    if sea_battle.as_ref().is_none_or(|(current, _)| *current != id) && action.is_some() {
                        publish(Update::SeaBattle(id, true, Err("Sea Battle selection changed".into())));
                        continue;
                    }
                    let result = match action {
                        None => GameApi::view(id).await.map(|receipt| (SeaBattleView::from(receipt), None)),
                        Some((key, command)) => GameApi::command_at(id, key, command).await.map(|outcome| {
                            let error = outcome.reaction.and_then(Result::err).map(|error| error.to_string());
                            (SeaBattleView::from(outcome.receipt), error)
                        }),
                    }.map_err(|error| error.to_string());
                    if let Ok((view, _)) = &result {
                        sea_battle = Some((id, Some(view.clone())));
                    }
                    publish(Update::SeaBattle(id, true, result));
                },
                Some(Command::Chess(action)) => {
                    if matches!(action, neuromita::presentation::ChessAction::Inspect) {
                        chess_character = character;
                    }
                    let result = administration.characters.chess_action(chess_character, action)
                        .await.map(|projection| projection.map(Box::new)).map_err(|e| e.to_string());
                    publish(Update::Chess(result));
                },
                Some(Command::RetryGuideChange { request_id }) => {
                    match administration.guide_persistence.retry().await {
                        Ok(change) => publish(Update::GuidePersisted { request_id, change }),
                        Err(neuromita::presentation::GuideSaveError::Failed(error)) =>
                            publish(Update::GuideFailed { request_id, error }),
                        Err(neuromita::presentation::GuideSaveError::Rejected(error)) =>
                            publish(Update::GuideRejected { request_id, error }),
                    }
                },
                Some(command @ (Command::DeletePreset(_) | Command::MovePreset(..) | Command::ActivePreset(_) | Command::AssignPreset(..) | Command::AssignAllPresets(..) | Command::SelectPromptSet(..) | Command::VoiceInLauncher(_) | Command::VoiceInGame(_) | Command::VoiceName(_) | Command::SectionVisibility(..) | Command::HidePrivate(_) | Command::StructuredDisplay(_) | Command::SetToolOption(..) | Command::SetToolDepth(_) | Command::SetMemoryDedupEnabled(_) | Command::SetMemoryDedupThreshold(_) | Command::SaveAsr(..) | Command::SaveCharacterVoice(..))) => {
                    match super::administration::execute(administration, command) {
                        Ok(()) => publish(Update::AdminSaved),
                        Err(error) => publish(Update::AdminError(error)),
                    }
                },
                Some(Command::SelectSpeechModel(service, model)) => {
                    let selector = SpeechSelector::Model(service, model.clone());
                    if speech_model_requests.values().any(|pending| selector.same_picker(pending)) {
                        publish_speech_selection(selector, Err("A model selection is already in progress for this service".into()));
                    } else {
                        let presenter = administration.settings.clone();
                        let native = native_owner.clone();
                        let task = speech_model_tasks.spawn(async move {
                            presenter.select_speech_model(Some(&native), service, Some(model)).await
                        });
                        speech_model_requests.insert(task.id(), selector);
                    }
                    refresh_views = false;
                },
                Some(Command::SelectRvcModel(model)) => {
                    match administration.settings.select_rvc_model(native_owner, Some(model)).await { Ok(()) => publish(Update::AdminSaved), Err(error) => publish(Update::AdminError(error)) }
                    catalog_dirty = true;
                },
                Some(Command::SelectVoiceSet(selection)) => {
                    let selector = SpeechSelector::VoiceSet(selection.clone());
                    if speech_model_requests.values().any(|pending| selector.same_picker(pending)) {
                        publish_speech_selection(selector, Err("A VoiceSet selection is already in progress".into()));
                    } else {
                        let presenter = administration.settings.clone();
                        let native = native_owner.clone();
                        let task = speech_model_tasks.spawn(async move {
                            presenter.select_voice_set(&native, Some(selection)).await
                        });
                        speech_model_requests.insert(task.id(), selector);
                    }
                    refresh_views = false;
                },
                Some(command @ (Command::RefreshVoiceSets | Command::PreviewVoiceSet(_) | Command::InstallVoiceSet(..) | Command::ImportVoiceSet(_) | Command::ExportVoiceSet(..))) => {
                    if voice_set_tasks.is_empty() {
                        let native = native_owner.clone();
                        voice_set_tasks.spawn(async move {
                            match command {
                                Command::RefreshVoiceSets => native.refresh_voice_sets().await.map(|_| VoiceSetUpdate::Refreshed),
                                Command::ImportVoiceSet(path) => native.start_voice_set_import(path).await.map(|_| VoiceSetUpdate::Requested),
                                Command::ExportVoiceSet(selection, path) => native.export_voice_set(selection, path).await.map(|_| VoiceSetUpdate::Exported),
                                Command::PreviewVoiceSet(selection) => native.voice_set_plan(&selection).await.map(VoiceSetUpdate::Plan),
                                Command::InstallVoiceSet(selection, confirmation) => native.start_voice_set_install(&selection, &confirmation).await.map(|_| VoiceSetUpdate::Requested),
                                _ => unreachable!(),
                            }
                        });
                    } else {
                        publish(Update::VoiceSet(Err("Другая операция набора озвучки уже выполняется".into())));
                    }
                    refresh_views = false;
                },
                Some(Command::SetVoiceConversion(model, enabled)) => {
                    let result = administration.settings.set_tts_voice_conversion(native_owner, &model, enabled).await.map(|_| WorkerBrowserUpdate::VoiceConversionSaved);
                    publish(Update::WorkerBrowser(result));
                    catalog_dirty = true;
                },
                Some(Command::SelectKnowledgeModel(service, model)) => {
                    if worker_browser.is_empty() {
                        let settings = administration.settings.clone();
                        let native = native_owner.clone();
                        worker_browser.spawn(async move {
                            settings.select_indexed_knowledge_model(&native, service, model).await?;
                            Ok(WorkerBrowserUpdate::KnowledgeSelected)
                        });
                    } else {
                        publish(Update::WorkerBrowser(Err("Другая операция AI Hub уже выполняется".into())));
                    }
                    refresh_views = false;
                },
                Some(Command::StartLocalTts) => {
                    match administration.ai_runtime.start_local_tts(&administration.settings) {
                        Ok(()) => publish(Update::AdminSaved),
                        Err(error) => publish(Update::AdminError(error)),
                    }
                },
                Some(Command::AsrWorkerEnabled(enabled)) => {
                    match administration.settings.set_asr_enabled(enabled) {
                        Ok(()) => publish(Update::AdminSaved),
                        Err(error) => publish(Update::AdminError(error.to_string())),
                    }
                },
                Some(Command::RestartAsrWorker) => {
                    tracing::info!(target: "neuromita::diagnostics::capture", "ASR restart requested");
                    if let Err(error) = administration.ai_runtime.restart_asr() {
                        tracing::warn!(target: "neuromita::diagnostics::capture", "ASR restart could not be scheduled");
                        publish(Update::AdminError(error));
                    }
                },
                Some(Command::SaveTts(value)) => {
                    match super::administration::execute(administration, Command::SaveTts(value)) {
                        Ok(()) => {
                            if let Err(error) = telegram_admin.refresh_voice().await {
                                publish(Update::AdminError(error));
                            }
                            let status = telegram_admin.snapshot();
                            publish(Update::TelegramAuth { phase: i32::from(status.phase), status: format!("Telegram: {}", status.status) });
                            publish(Update::AdminSaved);
                        }
                        Err(error) => publish(Update::AdminError(error)),
                    }
                },
                Some(Command::TelegramConnect { api_id, api_hash, phone }) => {
                    if let Err(error) = telegram_admin.connect(&api_id, &api_hash, &phone).await {
                        publish(Update::AdminError(error));
                    }
                    let status = telegram_admin.snapshot();
                    publish(Update::TelegramAuth { phase: i32::from(status.phase), status: format!("Telegram: {}", status.status) });
                },
                Some(Command::TelegramCode(code)) => {
                    if let Err(error) = telegram_admin.submit_code(&code).await {
                        publish(Update::AdminError(error));
                    }
                    let status = telegram_admin.snapshot();
                    publish(Update::TelegramAuth { phase: i32::from(status.phase), status: format!("Telegram: {}", status.status) });
                },
                Some(Command::TelegramPassword(password)) => {
                    if let Err(error) = telegram_admin.submit_password(&password).await {
                        publish(Update::AdminError(error));
                    }
                    let status = telegram_admin.snapshot();
                    publish(Update::TelegramAuth { phase: i32::from(status.phase), status: format!("Telegram: {}", status.status) });
                },
                Some(Command::TelegramDisconnect) => {
                    let status = telegram_admin.disconnect().await;
                    publish(Update::TelegramAuth { phase: i32::from(status.phase), status: format!("Telegram: {}", status.status) });
                },
                Some(Command::RemoteVoice(action)) => {
                    let result = match action {
                        RemoteVoiceAction::Preview(text, character, preset) => {
                            remote_admin.preview(text, character, preset, Some(remote_revision))
                                .map_err(|error| error.to_string())
                        }
                        RemoteVoiceAction::Cancel => Ok(remote_admin.cancel()),
                        action => {
                            let change = match action {
                                RemoteVoiceAction::Add => RemoteVoiceCatalogAction::Add,
                                RemoteVoiceAction::Delete => RemoteVoiceCatalogAction::Delete,
                                RemoteVoiceAction::SelectWithSave(id, preset) =>
                                    RemoteVoiceCatalogAction::SelectWithSave(id, preset),
                                RemoteVoiceAction::Save(preset) => RemoteVoiceCatalogAction::Save(preset),
                                RemoteVoiceAction::Preview(..) | RemoteVoiceAction::Cancel => unreachable!(),
                            };
                            remote_admin.change(change, Some(remote_revision)).map_err(|e| e.to_string())
                        }
                    };
                    match result {
                        Ok(state) => {
                            remote_revision = state.revision;
                            publish(Update::RemoteVoices(remote_admin.config()));
                            publish(Update::RemoteVoiceState(remote_message(&state.phase).into(), state.busy));
                        }
                        Err(error) => {
                            publish(Update::RemoteVoiceState(error, remote_admin.snapshot().busy));
                        }
                    }
                },
                Some(Command::NewPreset) => match administration.presets.create_unconfigured() {
                    Ok((id, record)) => publish(Update::PresetCreated(id, record)),
                    Err(error) => publish(Update::AdminError(error.to_string())),
                },
                Some(Command::SpeechSessionEnabled(enabled)) => {
                    let result = if enabled {
                        enable_speech_session(app, ChatOrigin {
                            character, selection_revision,
                        }).await
                    } else {
                        administration.selection.stop_capture().await;
                        Ok(())
                    };
                    if let Err(error) = result { publish(Update::AdminError(error)); }
                    publish(Update::SpeechSessionStatus(administration.speech.snapshot()));
                },
                Some(Command::ChatSpeechToggle(origin, enabled)) => {
                    if !chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        continue;
                    }
                    let result = if enabled {
                        administration.selection.start_vad_capture(ChatSelection {
                            character: origin.character,
                            revision: origin.selection_revision,
                        }).await
                    } else {
                        administration.selection.stop_capture().await;
                        Ok(())
                    };
                    if let Err(error) = result { publish(Update::ChatError(origin, error)); }
                    publish(Update::SpeechSessionStatus(administration.speech.snapshot()));
                },
                Some(Command::SpeechPushToTalk(pressed)) => {
                    if let Err(error) = administration.selection.press(pressed).await && pressed {
                        publish(Update::AdminError(error));
                    }
                },
                Some(Command::MicrophoneTest(enabled, backend, device)) => {
                    let result = if enabled {
                        administration.audio_input.start_test(&backend, &device).await
                    } else {
                        administration.audio_input.stop_test().await
                    };
                    if let Err(error) = result { publish(Update::AdminError(error.to_string())); }
                },
                Some(Command::RefreshNativeModels) => {
                    if worker_index_checks.is_empty() {
                        let native = native_owner.clone();
                        worker_index_checks.spawn(async move { native.refresh_worker_index().await });
                    }
                    if native_discovery.is_empty() {
                        let native = native_owner.clone();
                        native_discovery.spawn(async move { native.refresh().await });
                    }
                    catalog_dirty = true;
                    refresh_views = false;
                },
                Some(Command::CheckWorkerUpdates { explicit }) => {
                    worker_index_explicit |= explicit;
                    if worker_index_checks.is_empty()
                        && (explicit || last_worker_index_check.is_none_or(|last| last.elapsed() >= worker_index_freshness))
                    {
                        let owner = native_owner.clone();
                        worker_index_checks.spawn(async move { owner.refresh_worker_index().await });
                    }
                    refresh_views = false;
                },
                Some(Command::BrowseWorkers(action)) => {
                    if worker_browser.is_empty() {
                        let cancel = CancellationToken::new();
                        worker_recipe_cancel = matches!(&action, WorkerBrowserCommand::PrepareRecipe { .. } | WorkerBrowserCommand::DiscoverRecipeRvc { .. } | WorkerBrowserCommand::ConfirmRecipe { .. }).then(|| cancel.clone());
                        worker_browser.spawn(worker_selection.clone().run(native_owner.clone(), administration.settings.clone(), action, cancel));
                    } else {
                        publish(Update::WorkerBrowser(Err("Another AI Hub operation is already running".into())));
                    }
                    refresh_views = false;
                },
                Some(Command::CleanupNativeRuntime) => {
                    let result = native_owner.cleanup_runtime().await;
                    publish(Update::NativeRuntimeCleaned(result));
                    refresh_views = false;
                },
                Some(Command::SelectNativeRevision { model_id, manifest_sha256, backend }) => {
                    let result = match native_backend(&backend) {
                        Some(backend) => native_owner.select(&model_id, &manifest_sha256, backend).await,
                        None => Err("Нативная ревизия или backend недоступны".into()),
                    };
                    publish_native(native_owner, publish).await;
                    if result.is_err() {
                        publish(Update::NativeError("Выбор отклонён: требуется проверенный источник и совместимый пакет".into()));
                    }
                    refresh_views = false;
                },
                Some(Command::ActivateNativeModel { model_id, service, revision }) => {
                    let result = match service.as_str() {
                        "tts" => native_owner.activate_exact_for_service(neuromita::ai_runtime::native_speech::NativeSpeechKind::Tts, &model_id, &revision).await,
                        "asr" => native_owner.activate_exact_for_service(neuromita::ai_runtime::native_speech::NativeSpeechKind::Asr, &model_id, &revision).await,
                        "else" => native_owner.activate_generic_exact(&model_id, &revision).await,
                        _ => Err("Модель не объявляет типизированный сервис".into()),
                    };
                    publish_native(native_owner, publish).await;
                    if result.is_err() {
                        publish(Update::NativeError("Не удалось подтвердить источник, целостность пакета или готовность worker".into()));
                    }
                    refresh_views = false;
                },
                Some(Command::StopNativeModel { service, model_id, revision }) => {
                    let result = match service.as_str() {
                        "tts" => native_owner.deactivate_exact_for_service(neuromita::ai_runtime::native_speech::NativeSpeechKind::Tts, &model_id, &revision).await,
                        "asr" => native_owner.deactivate_exact_for_service(neuromita::ai_runtime::native_speech::NativeSpeechKind::Asr, &model_id, &revision).await,
                        "else" => native_owner.deactivate_generic_exact(&model_id, &revision).await,
                        _ => Err("Невозможно остановить сервис с неизвестным типом".into()),
                    };
                    publish_native(native_owner, publish).await;
                    if result.is_err() {
                        publish(Update::NativeError("Завершение нативного worker не подтверждено".into()));
                    }
                    refresh_views = false;
                },
                Some(Command::InstallNativePackage { model_id, manifest_sha256, backend }) => {
                    let result = match native_backend(&backend) {
                        Some(backend) => native_owner.start_download(
                            NativeDownloadSelection { model_id, manifest_sha256, backend }
                        ).await,
                        None => Err("Неизвестный native backend".into()),
                    };
                    if let Err(error) = result {
                        publish(Update::NativeError(error));
                    }
                    publish_native_download(&native_owner.download_snapshot(), publish);
                    refresh_views = false;
                },
                Some(Command::PreviewNativePackage { model_id, manifest_sha256, backend }) => {
                    let plan = match native_backend(&backend) {
                        Some(backend) => native_owner.preview_download(
                            &NativeDownloadSelection { model_id, manifest_sha256, backend }
                        ).await,
                        None => Err("Неизвестный native backend".into()),
                    };
                    publish(Update::NativeInstallPlan(plan));
                    refresh_views = false;
                },
                Some(Command::CancelWorkerRecipe) => {
                    if let Some(cancel) = &worker_recipe_cancel { cancel.cancel(); }
                    refresh_views = false;
                },
                Some(Command::CancelNativePackageInstall) => {
                    native_owner.cancel_download().await;
                    publish_native_download(&native_owner.download_snapshot(), publish);
                    refresh_views = false;
                },
                Some(Command::RefreshPromptCatalog) => {},
                Some(Command::CharacterHistoryAction(ticket, character, action)) => {
                    let result = super::administration::character_history_action(presenter, character, action).await;
                    publish(Update::CharacterHistoryAction(ticket, character, result));
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::CharacterInspector(ticket, character, action)) => {
                    let result = match action {
                        InspectorAction::Read => presenter.inspect_character_data(character).await.map(|s| InspectorOutcome::Snapshot(Box::new(s))).map_err(|e|e.to_string()),
                        InspectorAction::Image(fence, image) => presenter.read_character_image(character, fence, image).await.map(InspectorOutcome::Image),
                        InspectorAction::Export(path, bytes) => super::administration::publish_export(path, bytes, neuromita::presentation::character_inspector::EXPORT_LIMIT).await.map(InspectorOutcome::Exported),
                    };
                    publish(Update::CharacterInspector(ticket, character, result));
                    refresh_views = false;
                },
                Some(Command::ReadCharacterHistory(ticket, character, fence, offset)) => {
                    let page = presenter.character_history_page(character, fence, offset).await.map(Box::new).map_err(|error| error.to_string());
                    publish(Update::CharacterHistory(ticket, character, page));
                    refresh_views = false;
                },
                Some(Command::DebugSelect(id)) => { debug_character = id; },
                Some(Command::OpenPromptFolder(character)) => {
                    if let Err(error) = administration.prompt_folder.open(character) {
                        publish(Update::AdminError(error));
                    }
                },
                Some(Command::RefreshHardware) => {
                    if hardware_scan.is_empty() {
                        hardware_scan.spawn(hardware_snapshot());
                    }
                    refresh_views = false;
                },
                Some(Command::RefreshSpeechInventory) => {
                    let devices = match administration.audio_input.devices().await {
                        Ok(devices) => devices,
                        Err(error) => {
                            publish(Update::AdminError(error.to_string()));
                            Vec::new()
                        }
                    };
                    last_devices = Some(devices.clone());
                    publish(Update::SpeechDevices(devices));
                    catalog_dirty = true;
                },
                Some(Command::RefreshReleases) => { if let Err(error) = administration.releases.refresh() { publish(Update::ReleaseError(error.to_string())); } },
                None => {
                    if let Some((_, cancel)) = beat_job.take() { cancel.cancel(); }
                    while beat_tasks.join_next().await.is_some() {}
                    return Ok(());
                },
                Some(Command::CharacterMemory(ticket, character, action)) => {
                    let result = super::administration::character_memory(administration, character, action, &stop).await;
                    publish(Update::CharacterMemory(ticket, character, result));
                },
                Some(Command::MemorySelect(id)) => {
                    administration.graph.reset().await;
                    memories = MemoryWatch::start(administration, id)?;
                },
                Some(Command::GraphPreview(request_id, selected, memory_id, mode)) => {
                    let result = administration.graph.preview(request_id, selected, memory_id, mode).await;
                    match result {
                        Ok(review) => publish(Update::GraphPreviewResult(request_id, Ok(GraphPreviewReport {
                            count: review.relation_count,
                            relations: review.relations,
                        }))),
                        Err(error) => publish(Update::GraphPreviewResult(request_id, Err(error))),
                    }
                },
                Some(Command::GraphApply(request_id, selected)) => {
                    publish(Update::GraphApplyResult(request_id,
                        administration.graph.apply(request_id, selected).await));
                },
                Some(Command::GraphAbort(request_id)) => {
                    administration.graph.abort(request_id).await;
                },
                Some(Command::MemoryEdit(edit_id, expected, commands)) => {
                    match administration.characters.edit_memories(expected.character(), expected, commands).await {
                        Ok(_) => publish(Update::MemorySaved(edit_id)), Err(error) => publish(Update::MemoryEditError(edit_id, error.to_string())),
                    }
                },
                Some(Command::MemoryRecall(request_id, character, memory_id, query)) => {
                    let sender = recall_updates.clone();
                    let cancelled = stop.clone();
                    let characters = administration.characters.clone();
                    tokio::spawn(async move {
                        let result = tokio::select! {
                            _ = cancelled.cancelled() => return,
                            result = characters.recall_forgotten(character, memory_id, &query) => result,
                        };
                        let _ = sender.send(Update::MemoryRecallResult(request_id, result));
                    });
                },
                Some(Command::Preview(origin, operation)) => {
                    if administration.speech_chat.group_snapshot().is_some_and(|turn| turn.scope==administration.selection.scope() && turn.busy()) {
                        publish(Update::Confirmation(origin,None));publish(Update::ConversationError(origin,"Wait for the group turn to finish".into()));continue;
                    }
                    if chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        pending = None;
                        let result = if administration.selection.scope().roster.is_group() {
                            match presenter.current_fence() {
                                Ok(fence) => presenter.preview_scope_change(administration.selection.scope(), fence, operation).await,
                                Err(_) => Err(neuromita::presentation::ConversationError::TimelineUnavailable),
                            }
                        } else { presenter.preview_change(origin.character, operation).await };
                        match result {
                            Ok(preview) => {
                                publish(Update::Confirmation(origin, Some((preview.operation(), preview.message_count()))));
                                pending = Some((origin, preview));
                            }
                            Err(error) => {
                                publish(Update::Confirmation(origin, None));
                                publish(Update::ConversationError(origin, error.to_string()));
                            },
                        }
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::PreviewAt(origin, fence, operation)) => {
                    if administration.speech_chat.group_snapshot().is_some_and(|turn| turn.scope==administration.selection.scope() && turn.busy()) {
                        publish(Update::Confirmation(origin,None));publish(Update::ConversationError(origin,"Wait for the group turn to finish".into()));continue;
                    }
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    if administration.selection.snapshot() == expected {
                        pending = None;
                        match presenter.preview_scope_change(administration.selection.scope(), fence, operation).await {
                            Ok(preview) => {
                                publish(Update::Confirmation(origin, Some((preview.operation(), preview.message_count()))));
                                pending = Some((origin, preview));
                            }
                            Err(error) => {
                                publish(Update::Confirmation(origin, None));
                                publish(Update::ConversationError(origin, error.to_string()));
                            }
                        }
                    } else {
                        publish(Update::Confirmation(origin, None));
                        publish(Update::ConversationError(origin, "Chat selection changed before message action".into()));
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::ReadMessageImage(origin, fence, event, part, ticket)) => {
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    let result = if administration.selection.snapshot() == expected {
                        presenter.read_launcher_message_image(fence, event, part).await
                    } else { Err("Chat selection changed before image preview".into()) };
                    let result = if administration.selection.snapshot() == expected { result } else { Err("Chat selection changed during image preview".into()) };
                    publish(Update::MessageImage(origin, ticket, result));
                    refresh_views = false;
                },
                Some(Command::Confirm(origin)) => {
                    if chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) && administration.selection.snapshot() == (ChatSelection { character: origin.character, revision: origin.selection_revision })
                        && pending.as_ref().is_some_and(|(owner, _)| *owner == origin) {
                        if let Some((_, preview)) = pending.take()
                            && let Err(error) = presenter.apply_change(preview)
                        {
                            publish(Update::ConversationError(origin, error.to_string()));
                        }
                        publish(Update::Confirmation(origin, None));
                    }
                },
                Some(Command::Abort(origin)) => {
                    if pending.as_ref().is_some_and(|(owner, _)| *owner == origin) {
                        pending = None;
                        publish(Update::Confirmation(origin, None));
                    }
                },
                Some(Command::DiagnosticView(origin, ticket)) => {
                    if chat_fence::accepts(origin.character.index() as i32, origin.selection_revision,
                        character.index() as i32, selection_revision) {
                        publish(Update::DiagnosticView(origin, ticket, administration.chat.latest_diagnostic_view(origin.character).map(Arc::new)));
                    }
                },
                Some(Command::Diagnostics(origin)) => {
                    if chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        let text = match administration.chat.latest_diagnostics(origin.character) {
                            Ok(Some((_, text))) => text,
                            Ok(None) => "No retained request trace".into(),
                            Err(error) => format!("Cannot export request diagnostics: {error}"),
                        };
                        publish(Update::Diagnostics(origin, text));
                    }
                },
                Some(Command::Select(origin, new_character)) => {
                    let expected = ChatSelection {
                        character: origin.character,
                        revision: origin.selection_revision,
                    };
                    if let Err(error) = administration.selection.select(expected, new_character).await {
                        publish(Update::AdminError(error));
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::SelectRoster(origin, roster)) => {
                    let expected=ChatSelection{character:origin.character,revision:origin.selection_revision};
                    if let Err(error)=administration.selection.select_roster(expected,roster).await{publish(Update::ChatError(origin,error));}
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::CancelGroup(origin)) => {
                    let expected=ChatSelection{character:origin.character,revision:origin.selection_revision};
                    if let Err(error)=administration.speech_chat.cancel_group(expected).await{publish(Update::ChatError(origin,error));}
                },
                Some(Command::Refresh) => {},
                Some(Command::LoadOlder(origin, ticket, at, expected, offset)) => {
                    if !chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        continue;
                    }
                    let page = presenter.history_page(origin.character, at, expected, offset)
                        .await.map_err(|error| error.to_string());
                    publish(Update::OlderPage(origin, ticket, page));
                },
                Some(Command::DraftChanged(origin, text)) => {
                    if let Err(error) = administration.speech_chat.set_draft(ChatSelection {
                        character: origin.character,
                        revision: origin.selection_revision,
                    }, text).await {
                        publish(Update::ChatError(origin, error));
                    }
                    refresh_views = false;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::EditDraft(origin, ticket, text)) => {
                    let result = administration.speech_chat.set_draft(ChatSelection {
                        character: origin.character,
                        revision: origin.selection_revision,
                    }, text).await;
                    publish(Update::DraftEdited(origin, ticket, result));
                    refresh_views = false;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::ResolveSpeechReview(origin, revision, text)) => {
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    let result = administration.speech_chat.resolve_review(expected, revision, text).await;
                    publish(Update::SpeechReviewResolved(origin, revision, result));
                },
                Some(Command::Send(origin, text)) => {
                    if !chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        publish(Update::ChatError(origin, "Chat selection changed before send".into()));
                    } else {
                        let expected=ChatSelection{character:origin.character,revision:origin.selection_revision};
                        let result=administration.speech_chat.send(expected,text.clone()).await;
                        match result {
                            Ok(()) => publish(Update::Sent(origin, text)),
                            Err(error) => publish(Update::ChatError(origin, error)),
                        }
                    }
                },
                Some(Command::AttachFile(origin, text, source)) => {
                    if !chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        publish(Update::ChatError(origin, "Chat selection changed before attachment".into()));
                        continue;
                    }
                    let result = administration.speech_chat.attach_file(
                        ChatSelection { character: origin.character, revision: origin.selection_revision },
                        text.clone(),
                        std::path::Path::new(&source),
                    ).await.map(|_| ());
                    match result {
                        Ok(()) => publish(Update::FileAttached(origin, text, source)),
                        Err(error) => publish(Update::ChatError(origin, error)),
                    }
                },
                Some(Command::Capture(origin, action)) => {
                    if chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        if administration.selection.snapshot() != (ChatSelection { character: origin.character, revision: origin.selection_revision }) {
                            publish(Update::ChatError(origin, "Chat selection changed before capture".into()));
                            media.clear();
                            publish(Update::VideoCapture(media.view()));
                            continue;
                        }
                        if let Some(text) = media.action(origin, action, &administration.speech_chat).await {
                            publish(Update::Sent(origin, text));
                        } else {
                            refresh_views = false;
                        }
                        publish(Update::VideoCapture(media.view()));
                    }
                },
                Some(Command::Cancel(origin, id)) => {
                    if !chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        continue;
                    }
                    if !administration.chat.snapshot().requests.iter().any(|request| {
                        request.metadata.id == id && request.metadata.character_id == origin.character
                    }) {
                        publish(Update::ChatError(origin, "Request is not owned by the selected character".into()));
                        continue;
                    }
                    match presenter.cancel(id) {
                        Ok(CancelResult::Cancelled | CancelResult::Requested) => {},
                        Ok(CancelResult::TooLate | CancelResult::AlreadyFinished) =>
                            publish(Update::ChatError(origin, "The result has already been accepted; cancellation is too late".into())),
                        Err(error) => publish(Update::ChatError(origin, error.to_string())),
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::RetryGroup(origin)) => {
                    let expected=ChatSelection{character:origin.character,revision:origin.selection_revision};
                    if let Err(error)=administration.speech_chat.retry_group(expected).await { publish(Update::ChatError(origin,error)); }
                },
                Some(Command::Retry(origin, id)) => {
                    if administration.selection.scope().roster.is_group(){publish(Update::ChatError(origin,"Group retry is not yet available; send a new turn".into()));continue;}
                    if !chat_fence::accepts(
                        origin.character.index() as i32,
                        origin.selection_revision,
                        character.index() as i32,
                        selection_revision,
                    ) {
                        continue;
                    }
                    match presenter.retry_failed(origin.character, id).await {
                        Ok(handle) => administration.speech_chat.play_admitted_reply(
                            ChatSelection {
                                character: origin.character,
                                revision: origin.selection_revision,
                            },
                            &handle,
                        ),
                        Err(error) => publish(Update::ChatError(origin, error.to_string())),
                    }
                },
                Some(Command::Volume(value)) => match Volume::new(value).and_then(|v| presenter.set_volume(v)) {
                    Ok(()) => {},
                    Err(error) => publish(Update::AdminError(error.to_string())),
                },
            },
            result = recall_results.recv() => {
                if let Some(result) = result { publish(result); }
            },
            changed = remote_updates.changed() => {
                changed.map_err(|_| "Remote Voice observer closed")?;
                let state = remote_updates.borrow_and_update().clone();
                remote_revision = state.revision;
                publish(Update::RemoteVoices(remote_admin.config()));
                publish(Update::RemoteVoiceState(remote_message(&state.phase).into(), state.busy));
                refresh_views = false;
            },
            changed = partial_updates.changed() => {
                changed.map_err(|_| "Speech partial observation closed")?;
                publish(Update::SpeechPartial(partial_updates.borrow_and_update().clone()));
                refresh_views = false;
            },
            changed = async {
                #[cfg(feature = "rune-ui")]
                { speech_reviews.changed().await }
                #[cfg(not(feature = "rune-ui"))]
                { std::future::pending::<Result<(), tokio::sync::watch::error::RecvError>>().await }
            } => {
                changed.map_err(|_| "Speech review observation closed")?;
                #[cfg(feature = "rune-ui")]
                publish(Update::SpeechReview(speech_reviews.borrow_and_update().clone()));
                refresh_views = false;
            },
            changed = draft_updates.changed() => {
                changed.map_err(|_| "Speech draft Presenter observation closed")?;
                publish(Update::SpeechDraft(draft_updates.borrow_and_update().clone()));
                refresh_views = false;
            },
            update = memories.updates.recv(), if !memories.closed => { match update { Some(update) => publish(update), None => memories.closed = true } },
            result = speech_status.changed() => {
                result.map_err(|_| "Speech session observation closed")?;
                publish(Update::SpeechSessionStatus(speech_status.borrow_and_update().clone()));
            },
            result = microphone_test.changed() => {
                result.map_err(|_| "Microphone test observation closed")?;
                publish(Update::MicrophoneTestStatus(microphone_test.borrow_and_update().clone()));
                refresh_views = false;
            },
            result = releases.changed() => { result.map_err(|_| "Release observation closed")?; },
            result = connections.changed() => { result.map_err(|_| "Connection observation closed")?; },
            result = requests.changed() => {
                result.map_err(|_| "Request observation closed")?;
                let origin = ChatOrigin { character, selection_revision };
                match {
                #[cfg(feature = "rune-ui")]
                { presenter.snapshot_scope(scope,administration.speech_chat.group_snapshot()).await }
                #[cfg(not(feature = "rune-ui"))]
                { presenter.snapshot(character).await }
            } {
                    Ok(snapshot) => publish(Update::Snapshot(origin, Box::new(snapshot))),
                    Err(error) => publish(Update::ChatError(origin, error.to_string())),
                }
                refresh_views = false;
            },
            result = settings.changed() => {
                result.map_err(|_| "Settings observation closed")?;
            },
            result = presets.changed() => { result.map_err(|_| "Preset observation closed")?; },
            result = selection.changed() => {
                result.map_err(|_| "Timeline observation closed")?;
                let timeline_selection = *selection.borrow_and_update();
                if timeline_selection != observed_timeline_selection {
                    observed_timeline_selection = timeline_selection;
                    media.clear();
                    publish(Update::VideoCapture(media.view()));
                }
            },
            result = async {
                match runtime_status.as_mut() {
                    Some(receiver) => receiver.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if result.is_err() { runtime_status = None; }
            },
            result = async {
                match live_speech_status.as_mut() {
                    Some(receiver) => receiver.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if result.is_err() { live_speech_status = None; }
                publish(Update::RuntimeStatus(administration.ai_runtime.snapshot()));
                refresh_views = false;
            },
            Some(result) = speech_model_tasks.join_next_with_id(), if !speech_model_tasks.is_empty() => {
                let (id, result) = match result {
                    Ok((id, result)) => (id, result),
                    Err(error) => (error.id(), Err(error.to_string())),
                };
                if let Some(selector) = speech_model_requests.remove(&id) {
                    if let Ok(settings) = administration.settings.snapshot() {
                        publish(Update::Administration(Box::new(super::administration::AdministrationSnapshot {
                            settings,
                            presets: administration.presets.snapshot(),
                            prompt_sets: administration.prompt_folder.inventory().sets,
                        })));
                    }
                    publish_speech_selection(selector, result);
                }
            },
            Some(result) = voice_set_tasks.join_next(), if !voice_set_tasks.is_empty() => {
                let result = result.map_err(|error| error.to_string()).and_then(|result| result);
                let refreshed = matches!(&result, Ok(VoiceSetUpdate::Refreshed));
                publish(Update::VoiceSet(result));
                #[cfg(feature = "rune-ui")]
                { voice_inventory_dirty |= refreshed; }
                #[cfg(not(feature = "rune-ui"))]
                { catalog_dirty |= refreshed; }
                refresh_views = false;
            },
            Some(result) = async {
                #[cfg(feature = "rune-ui")]
                { voice_inventory.join_next().await }
                #[cfg(not(feature = "rune-ui"))]
                { std::future::pending::<Option<()>>().await }
            } => {
                #[cfg(feature = "rune-ui")]
                if !voice_inventory_dirty {
                    publish(Update::VoiceSetInventory(result.map_err(|error| error.to_string())
                        .and_then(|result| result).map(Box::new)));
                }
                #[cfg(not(feature = "rune-ui"))]
                let _ = result;
                refresh_views = false;
            },
            Some(result) = worker_index_checks.join_next(), if !worker_index_checks.is_empty() => {
                let result = result.map_err(|error| error.to_string()).and_then(|result| result);
                let explicit = std::mem::take(&mut worker_index_explicit);
                match result {
                    Ok(()) => {
                        last_worker_index_check = Some(tokio::time::Instant::now());
                        catalog_dirty = true;
                        report_worker_index |= explicit;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "worker release check failed");
                        if explicit { publish(Update::WorkerBrowser(Err(error))); }
                    }
                }
                refresh_views = false;
            },
            Some(result) = indexed_catalog.join_next(), if !indexed_catalog.is_empty() => {
                if !catalog_dirty {
                    publish_indexed_catalog(result.map_err(|error| error.to_string()).and_then(|result| result), publish);
                    if std::mem::take(&mut report_worker_index) {
                        publish(Update::WorkerBrowser(Ok(WorkerBrowserUpdate::UpdatesChecked)));
                    }
                }
                refresh_views = false;
            },
            Some(result) = native_discovery.join_next(), if !native_discovery.is_empty() => {
                match result.map_err(|error| error.to_string()).and_then(|result| result) {
                    Ok(snapshot) => publish(Update::NativeModels(Box::new(snapshot))),
                    Err(error) => publish(Update::NativeError(format!("Ошибка при обнаружении нативных моделей: {error}"))),
                }
                refresh_views = false;
            },
            Some(result) = hardware_scan.join_next(), if !hardware_scan.is_empty() => {
                if let Ok(update) = result {
                    publish(update);
                }
                refresh_views = false;
            },
            Some(result) = worker_browser.join_next(), if !worker_browser.is_empty() => {
                worker_recipe_cancel = None;
                let result = result.map_err(|error| error.to_string()).and_then(|result| result);
                match &result {
                    Ok(WorkerBrowserUpdate::WeightsPlan(_, request)) => worker_selection.reviewed = Some(request.clone()),
                    _ => {}
                }
                let changed = matches!(&result, Ok(update) if !matches!(update, WorkerBrowserUpdate::Plan(_) | WorkerBrowserUpdate::RecipePlan(_) | WorkerBrowserUpdate::WeightsPlan(..)));
                catalog_dirty |= changed;
                publish(Update::WorkerBrowser(result));
                refresh_views = false;
            },
            changed = native_download_updates.changed() => {
                changed.map_err(|_| "Native download observer closed")?;
                let status = native_download_updates.borrow_and_update().clone();
                publish_native_download(&status, publish);
                refresh_views = false;
            },
            changed = installed_inventory.changed() => {
                changed.map_err(|_| "Installation inventory observation closed")?;
                let revision = *installed_inventory.borrow_and_update();
                tracing::debug!(revision, "refreshing catalog after verified installation");
                publish_native(native_owner, publish).await;
                catalog_dirty = true;
                #[cfg(feature = "rune-ui")]
                { voice_inventory_dirty = true; }
                refresh_views = false;
            },
            Some(result) = device_scan.join_next(), if !device_scan.is_empty() => {
                if let Ok(Ok(devices)) = result && last_devices.as_ref() != Some(&devices) {
                    last_devices = Some(devices.clone());
                    publish(Update::SpeechDevices(devices));
                }
                refresh_views = false;
            },
            _ = liveness.tick() => {
                if device_scan.is_empty() {
                    let audio_input = administration.audio_input.clone();
                    device_scan.spawn(async move { audio_input.devices().await });
                }
                let status = administration.ai_runtime.refresh_status().await;
                publish(Update::RuntimeStatus(status));
                let lost = native_owner.refresh_worker().await.is_err();
                publish_native(native_owner, publish).await;
                if lost {
                    publish(Update::NativeError("Связь с нативным worker прервана".into()));
                }
            },
        }
    }
}

fn publish_native_download(
    state: &neuromita::ai_runtime::native_service::NativeDownloadStatus,
    publish: &impl Fn(Update),
) {
    let view = NativeDownloadPresenter::status(state);
    publish(Update::NativeDownloadStatus {
        summary: view.summary,
        percent: view.percent,
        active: view.active,
    });
}

async fn character_debug_snapshot(api: &GuiPresenter, character: CharacterId) -> Update {
    let result = neuromita::presentation::project_character_debug(
        &api.characters,
        api.settings.as_ref(),
        api.prompts.as_deref(),
        character,
    )
    .await;
    match result {
        Ok(fields) => Update::CharacterDebug {
            character,
            fields,
            error: None,
        },
        Err(error) => Update::CharacterDebug {
            character,
            fields: Vec::new(),
            error: Some(error),
        },
    }
}

struct MemoryWatch {
    updates: mpsc::Receiver<Update>,
    task: tokio::task::JoinHandle<()>,
    closed: bool,
}
impl MemoryWatch {
    fn start(api: &GuiPresenter, character: CharacterId) -> Result<Self, String> {
        let mut observer = api
            .characters
            .observe_memories(character, Default::default())
            .map_err(|e| e.to_string())?;
        let (send, updates) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            loop {
                let (update, failed) = match observer.next().await {
                    Ok(page) => (Update::Memory(Box::new(page)), false),
                    Err(error) => (Update::MemoryError(error.to_string()), true),
                };
                if send.send(update).await.is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            updates,
            task,
            closed: false,
        })
    }
}
impl Drop for MemoryWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn hardware_snapshot() -> Update {
    let inventory =
        tokio::task::spawn_blocking(neuromita::ai_runtime::system_hardware::SystemHardware::detect)
            .await
            .unwrap_or_else(
                |error| neuromita::ai_runtime::system_hardware::SystemHardware {
                    adapters: Vec::new(),
                    errors: vec![error.to_string()],
                },
            );
    Update::Hardware(neuromita::presentation::hardware::HardwarePresenter::present(inventory))
}
