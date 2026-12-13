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
    remote_voice::{RemoteVoiceCatalogAction, RemoteVoicePreset},
    request::{CancelResult, RequestId},
    settings::{AsrPreferences, PresetId, PresetSelection, TtsPreferences, Volume},
    telegram_admin::TelegramAdmin,
    telegram_voice::DynamicTelegramVoice,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use super::receipt_task::{DatasetOperation, NativeUpdateOperation, ReceiptTask, LatestTask, PresetProbeOperation, WorkerOperation, VoiceSetOperation};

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
#[cfg(feature = "rune-ui")]
pub enum SettingsMutation {
    Standard(u64, neuromita::presentation::StandardSettingsEdit),
    Visibility(neuromita::settings::SettingsArea, bool),
    HidePrivate(bool),
    Structured(neuromita::settings::StructuredDisplayMode),
    Tts(TtsPreferences),
    VoiceInLauncher(bool),
    VoiceInGame(bool),
    Volume(u8),
    AsrEnabled(bool),
    Asr(AsrPreferences, Option<String>),
}

#[cfg(feature = "rune-ui")]
pub enum ChatSubmission {
    Text(String),
    File(String, String),
}

pub enum Command {
    #[cfg(feature = "rune-ui")]
    CharacterInspector(uuid::Uuid, CharacterId, InspectorAction),
    CharacterMemory(uuid::Uuid, CharacterId, CharacterMemoryAction),
    CharacterHistoryAction(u64, CharacterId, CharacterHistoryAction),
    PresetEditor(u64, PresetEditorAction),
    CheckPreset(u64, PresetId, neuromita::generation::preset_probe::PresetProbe),
    CancelPresetCheck(u64),
    SaveMcp(neuromita::settings::McpSettings),
    #[cfg(feature = "rune-ui")]
    SettingsEdit(uuid::Uuid, SettingsMutation),
    BeatCache(uuid::Uuid, bool),
    CancelBeatIndex(uuid::Uuid),
    CheckNativeUpdate(uuid::Uuid),
    DownloadNativeUpdate(uuid::Uuid),
    #[cfg(feature = "rune-ui")]
    PrepareNativeUpdate(uuid::Uuid, neuromita::updater::check::NativeDownloadResult),
    Dataset(uuid::Uuid, super::dataset::Action, super::dataset::Query),
    ExportDataset(uuid::Uuid, neuromita::finetune::ExportFormat, PathBuf, PathBuf, neuromita::finetune::SampleFilters),
    #[cfg(not(feature = "rune-ui"))]
    SelectSpeechModel(
        neuromita::ai_runtime::AiService,
        neuromita::settings::SpeechModelReference,
    ),
    #[cfg(not(feature = "rune-ui"))]
    SelectRvcModel(neuromita::settings::InstalledWorkerReference),
    #[cfg(feature = "rune-ui")]
    SelectRvcModelAt(uuid::Uuid, neuromita::settings::InstalledWorkerReference),
    #[cfg(not(feature = "rune-ui"))]
    SelectVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference),
    #[cfg(not(feature = "rune-ui"))]
    SetVoiceConversion(neuromita::settings::SpeechModelReference, bool),
    #[cfg(not(feature = "rune-ui"))]
    RefreshVoiceSets,
    #[cfg(not(feature = "rune-ui"))]
    ImportVoiceSet(PathBuf),
    #[cfg(not(feature = "rune-ui"))]
    ExportVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference, PathBuf),
    #[cfg(not(feature = "rune-ui"))]
    PreviewVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference),
    #[cfg(not(feature = "rune-ui"))]
    InstallVoiceSet(neuromita::ai_runtime::voice_set::VoiceSetReference, String),
    #[cfg(not(feature = "rune-ui"))]
    SelectKnowledgeModel(
        neuromita::ai_runtime::AiService,
        neuromita::settings::InstalledWorkerReference,
    ),
    #[cfg(feature = "rune-ui")]
    SpeechSelectAt(uuid::Uuid, SpeechSelector),
    #[cfg(feature = "rune-ui")]
    VoiceSetAt(uuid::Uuid, VoiceSetAction),
    #[cfg(feature = "rune-ui")]
    HubWorkerAt(uuid::Uuid, HubWorkerAction),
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
    PreviewAt(uuid::Uuid, ChatOrigin, neuromita::request::TimelineFence, ConversationChange),
    #[cfg(feature = "rune-ui")]
    DecideChangeAt(uuid::Uuid, ChatOrigin, bool),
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
    #[cfg(feature = "rune-ui")]
    SaveCharacterProfileAt(uuid::Uuid, CharacterId, u64, neuromita::settings::CharacterSettings),
    #[cfg(feature = "rune-ui")]
    RetryCharacterProfileSaveAt(uuid::Uuid, CharacterId, u64, neuromita::settings::CharacterSettings),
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
    #[cfg(not(feature = "rune-ui"))]
    RemoteVoice(RemoteVoiceAction),
    #[cfg(feature = "rune-ui")]
    RemoteVoiceRequest(uuid::Uuid, u64, RemoteVoiceAction),
    SaveCharacterVoice(Option<CharacterId>, String),
    SaveAsr(AsrPreferences, Option<String>),
    RefreshSpeechInventory,
    RefreshNativeModels,
    CheckWorkerUpdates(Option<uuid::Uuid>),
    #[cfg(not(feature = "rune-ui"))]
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
    CancelWorkerRecipe(uuid::Uuid),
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
    SelectRoster(uuid::Uuid, ChatOrigin, neuromita::presentation::ChatRoster),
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
    #[cfg(feature = "rune-ui")]
    SubmitChat(uuid::Uuid, ChatOrigin, ChatSubmission),
    #[cfg(feature = "rune-ui")]
    CaptureAt(uuid::Uuid, ChatOrigin, super::capture::Action),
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
    PrepareRecipe { id: String, digest: String, model: Option<String>, update: bool },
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

pub enum HubWorkerAction {
    Browse(WorkerBrowserCommand),
    SelectKnowledge(neuromita::ai_runtime::AiService, neuromita::settings::InstalledWorkerReference),
}

impl HubWorkerAction {
    fn recipe_cancellable(&self) -> bool {
        matches!(self, Self::Browse(WorkerBrowserCommand::PrepareRecipe { .. } | WorkerBrowserCommand::DiscoverRecipeRvc { .. } | WorkerBrowserCommand::ConfirmRecipe { .. }))
    }

    async fn run(self, selection: WorkerBrowserSelection, native: NativeHubApi, settings: Arc<neuromita::presentation::SettingsPresenter>, cancel: CancellationToken) -> Result<WorkerBrowserUpdate, String> {
        match self {
            Self::Browse(action) => selection.run(native, settings, action, cancel).await,
            Self::SelectKnowledge(service, model) => {
                settings.select_indexed_knowledge_model(&native, service, model).await?;
                Ok(WorkerBrowserUpdate::KnowledgeSelected)
            }
        }
    }
}

pub enum WorkerBrowserUpdate {
    UpdatesChecked,
    Plan(Box<WorkerPackagePlan>),
    RecipePrepared {
        already_installed: bool,
        package: Option<Box<WorkerPackagePlan>>,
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
            WorkerBrowserCommand::PrepareRecipe { id, digest, model, update } => {
                if update {
                    let plan = owner.prepare_worker_update(&id, &digest, &cancel).await?;
                    return Ok(WorkerBrowserUpdate::RecipePrepared {
                        package: None, selection: plan.selection.clone(), review: Ok(Box::new(plan)),
                        already_installed: false,
                    });
                }
                let mut selection = neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection {
                    model_ids: Vec::new(), include_rvc: false,
                    replace_archive: None, package_id: id, archive_sha256: digest,
                };
                owner.prepare_worker_package(&selection.package_id, &selection.archive_sha256, &cancel).await?;
                if cancel.is_cancelled() { return Err("Installation cancelled".into()); }
                let package = owner.worker_package_plan(&selection.package_id, &selection.archive_sha256).await?;
                selection.include_rvc = selection.package_id == "silero-tts" && !package.rvc_available;
                selection.model_ids = package.initial_recipe_models(model.as_deref())?;
                let review = owner.preview_worker_recipe(selection.clone()).await.map(Box::new);
                let already_installed = review.as_ref().is_ok_and(|plan| plan.already_installed(&package));
                Ok(WorkerBrowserUpdate::RecipePrepared {
                    package: Some(Box::new(package)), selection, review, already_installed,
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

pub enum VoiceSetAction {
    Refresh,
    Import(PathBuf),
    #[cfg(not(feature = "rune-ui"))]
    Export(neuromita::ai_runtime::voice_set::VoiceSetReference, PathBuf),
    Preview(neuromita::ai_runtime::voice_set::VoiceSetReference),
    Install(neuromita::ai_runtime::voice_set::VoiceSetReference, String),
}

impl VoiceSetAction {
    async fn run(self, native: NativeHubApi) -> Result<VoiceSetUpdate, String> {
        match self {
            Self::Refresh => native.refresh_voice_sets().await.map(|_| VoiceSetUpdate::Refreshed),
            Self::Import(path) => native.start_voice_set_import(path).await.map(|_| VoiceSetUpdate::Requested),
            #[cfg(not(feature = "rune-ui"))]
            Self::Export(selection, path) => native.export_voice_set(selection, path).await.map(|_| VoiceSetUpdate::Exported),
            Self::Preview(selection) => native.voice_set_plan(&selection).await.map(VoiceSetUpdate::Plan),
            Self::Install(selection, confirmation) => native.start_voice_set_install(&selection, &confirmation).await.map(|_| VoiceSetUpdate::Requested),
        }
    }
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
    NativeUpdateChecked(uuid::Uuid, Result<neuromita::updater::check::NativeUpdateResult, String>),
    NativeUpdateDownloaded(uuid::Uuid, Result<neuromita::updater::check::NativeDownloadResult, String>),
    #[cfg(feature = "rune-ui")]
    NativeUpdatePrepared(uuid::Uuid, Result<neuromita::updater::install::PreparedNativeUpdate, String>),
    Dataset(uuid::Uuid, Result<Box<super::dataset::DatasetView>, String>),
    DatasetExported(uuid::Uuid, Result<neuromita::finetune::ExportReport, String>),
    Mcp(neuromita::mcp::McpStatus),
    McpConfiguration(neuromita::settings::McpSettings),
    RuntimeStatus(RuntimeSnapshot),
    #[cfg(not(feature = "rune-ui"))]
    RemoteVoices(neuromita::remote_voice::RemoteVoiceConfig),
    #[cfg(not(feature = "rune-ui"))]
    RemoteVoiceState(String, bool),
    #[cfg(feature = "rune-ui")]
    RemoteVoiceObserved(neuromita::remote_voice::RemoteVoiceConfiguration),
    #[cfg(feature = "rune-ui")]
    RemoteVoiceReceipt(uuid::Uuid, Result<(), String>),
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
    #[cfg(not(feature = "rune-ui"))]
    SpeechSelection(SpeechSelector, Result<Box<neuromita::settings::SpeechSettings>, String>),
    #[cfg(feature = "rune-ui")]
    SpeechSelectionAt(uuid::Uuid, SpeechSelector, Result<(), String>),
    Hardware(neuromita::presentation::hardware::HardwareView),
    CharacterCatalog(Vec<neuromita::character::CharacterDefinition>),
    SpeechDevices(Vec<AudioInputDevice>),
    NativeModels(Box<NativeWorkflowSnapshot>),
    #[cfg(not(feature = "rune-ui"))]
    WorkerBrowser(Result<WorkerBrowserUpdate, String>),
    #[cfg(feature = "rune-ui")]
    WorkerBrowserAt(uuid::Uuid, Result<WorkerBrowserUpdate, String>),
    #[cfg(not(feature = "rune-ui"))]
    VoiceSet(Result<VoiceSetUpdate, String>),
    #[cfg(feature = "rune-ui")]
    VoiceSetAt(uuid::Uuid, Result<VoiceSetUpdate, String>),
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
    #[cfg(feature = "rune-ui")]
    ChangePreviewReceipt(uuid::Uuid, ChatOrigin, Result<(ConversationChange, usize), String>),
    #[cfg(feature = "rune-ui")]
    ChangeDecisionReceipt(uuid::Uuid, ChatOrigin, Result<(), String>),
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
    #[cfg(feature = "rune-ui")]
    SettingsReceipt(uuid::Uuid, Result<u64, String>),
    #[cfg(feature = "rune-ui")]
    RvcSelected(uuid::Uuid, Result<(), String>),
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
    #[cfg(feature = "rune-ui")]
    CharacterProfileReceipt(uuid::Uuid, CharacterId, Result<u64, String>),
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
    ChatReceipt(uuid::Uuid, ChatOrigin, Result<(), String>),
    #[cfg(feature = "rune-ui")]
    CaptureReceipt(uuid::Uuid, ChatOrigin, Result<(), String>),
    #[cfg(feature = "rune-ui")]
    RosterReceipt(uuid::Uuid, ChatOrigin, Result<ChatSelection, String>),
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

struct SpeechTasks {
    tasks: tokio::task::JoinSet<Result<(), String>>,
    requests: HashMap<tokio::task::Id, (uuid::Uuid, SpeechSelector)>,
}

impl SpeechTasks {
    fn new() -> Self { Self { tasks: tokio::task::JoinSet::new(), requests: HashMap::new() } }

    fn start(&mut self, ticket: uuid::Uuid, selector: SpeechSelector, settings: Arc<neuromita::presentation::SettingsPresenter>, native: NativeHubApi) -> Option<(uuid::Uuid, SpeechSelector, Result<(), String>)> {
        let requested = selector.clone();
        self.start_work(ticket, selector, async move {
            match requested {
                SpeechSelector::Model(service, model) => settings.select_speech_model(Some(&native), service, Some(model)).await,
                SpeechSelector::VoiceSet(selection) => settings.select_voice_set(&native, Some(selection)).await,
            }
        })
    }

    fn start_work(&mut self, ticket: uuid::Uuid, selector: SpeechSelector, work: impl std::future::Future<Output = Result<(), String>> + Send + 'static) -> Option<(uuid::Uuid, SpeechSelector, Result<(), String>)> {
        if self.requests.values().any(|(active, _)| *active == ticket) { return None; }
        if self.requests.values().any(|(_, pending)| selector.same_picker(pending)) {
            return Some((ticket, selector, Err("A selection is already in progress for this picker".into())));
        }
        let task = self.tasks.spawn(work);
        self.requests.insert(task.id(), (ticket, selector));
        None
    }

    fn busy(&self) -> bool { !self.tasks.is_empty() }

    async fn complete(&mut self) -> Option<(uuid::Uuid, SpeechSelector, Result<(), String>)> {
        let (id, result) = match self.tasks.join_next_with_id().await? {
            Ok((id, result)) => (id, result),
            Err(error) => (error.id(), Err(error.to_string())),
        };
        let (ticket, selector) = self.requests.remove(&id)?;
        Some((ticket, selector, result))
    }
}

fn start_worker_operation(tasks: &mut ReceiptTask<WorkerOperation>, recipe_cancel: &mut Option<CancellationToken>, ticket: uuid::Uuid, action: HubWorkerAction, selection: WorkerBrowserSelection, native: NativeHubApi, settings: Arc<neuromita::presentation::SettingsPresenter>) -> Option<Update> {
    let cancel = CancellationToken::new();
    if !tasks.busy() { *recipe_cancel = action.recipe_cancellable().then(|| cancel.clone()); }
    let operation = WorkerOperation(ticket);
    tasks.start(operation, async move { operation.finish(action.run(selection, native, settings, cancel).await) })
}

fn start_voice_operation(tasks: &mut ReceiptTask<VoiceSetOperation>, ticket: uuid::Uuid, action: VoiceSetAction, native: NativeHubApi) -> Option<Update> {
    let operation = VoiceSetOperation(ticket);
    tasks.start(operation, async move { operation.finish(action.run(native).await) })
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
                        #[cfg(feature = "rune-ui")]
                        Update::SettingsReceipt(_, Err(_)) | Update::RvcSelected(_, Err(_)) => Some((1, "administration")),
                        Update::WorkerCatalogError(_) => Some((2, "worker_catalog")),
                        Update::NativeError(_) => Some((3, "native_model")),
                        Update::ReleaseError(_) => Some((4, "release")),
                        Update::MemoryError(_) | Update::MemoryEditError(..) => Some((5, "memory")),
                        Update::ConversationError(..) | Update::ChatError(..) => Some((6, "conversation")),
                        #[cfg(feature = "rune-ui")]
                        Update::ChatReceipt(_, _, Err(_)) | Update::CaptureReceipt(_, _, Err(_))
                        | Update::RosterReceipt(_, _, Err(_)) | Update::ChangePreviewReceipt(_, _, Err(_))
                        | Update::ChangeDecisionReceipt(_, _, Err(_)) => Some((6, "conversation")),
                        Update::InterfaceLanguageError(_) => Some((7, "localization")),
                        Update::CharacterProfileError(..) => Some((8, "character")),
                        #[cfg(feature = "rune-ui")]
                        Update::CharacterProfileReceipt(_, _, Err(_)) => Some((8, "character")),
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

pub(crate) fn remote_message(phase: &str) -> &'static str {
    match phase {
        "previewing" => "Синтез и воспроизведение…",
        "completed" => "Голос воспроизведён",
        "cancelled" => "Проверка отменена",
        "saved" => "Облачный профиль сохранён",
        "failed" => "Проверка не удалась",
        _ => "",
    }
}

fn execute_remote_voice(
    owner: &neuromita::presentation::RemoteVoicePresenter,
    action: RemoteVoiceAction,
    revision: Option<u64>,
) -> Result<neuromita::remote_voice::RemoteVoiceAdminSnapshot, String> {
    let result = match action {
        RemoteVoiceAction::Preview(text, character, preset) => owner.preview(text, character, preset, revision),
        RemoteVoiceAction::Cancel => match revision {
            Some(revision) => owner.cancel_at_revision(revision),
            None => Ok(owner.cancel()),
        },
        RemoteVoiceAction::Add => owner.change(RemoteVoiceCatalogAction::Add, revision),
        RemoteVoiceAction::Delete => owner.change(RemoteVoiceCatalogAction::Delete, revision),
        RemoteVoiceAction::SelectWithSave(id, preset) => owner.change(RemoteVoiceCatalogAction::SelectWithSave(id, preset), revision),
        RemoteVoiceAction::Save(preset) => owner.change(RemoteVoiceCatalogAction::Save(preset), revision),
    };
    result.map_err(|error| error.to_string())
}

#[cfg(feature = "rune-ui")]
async fn execute_settings_mutation(
    api: &GuiPresenter,
    telegram: &neuromita::presentation::TelegramPresenter,
    mutation: SettingsMutation,
    publish: &impl Fn(Update),
) -> Result<u64, String> {
    use SettingsMutation as M;
    use super::administration::execute;
    match mutation {
        M::Standard(revision, edit) => api.settings.save_standard(revision, edit).await.map_err(|e| e.to_string())?,
        M::Visibility(area, on) => execute(api, Command::SectionVisibility(area, on))?,
        M::HidePrivate(on) => execute(api, Command::HidePrivate(on))?,
        M::Structured(mode) => execute(api, Command::StructuredDisplay(mode))?,
        M::Tts(value) => {
            execute(api, Command::SaveTts(value))?;
            // Refreshing the voice provider is a separate effect, not a settings-write receipt.
            if let Err(error) = telegram.refresh_voice().await { publish(Update::AdminError(error)); }
            let status = telegram.snapshot();
            publish(Update::TelegramAuth { phase: i32::from(status.phase), status: format!("Telegram: {}", status.status) });
        }
        M::VoiceInLauncher(on) => execute(api, Command::VoiceInLauncher(on))?,
        M::VoiceInGame(on) => execute(api, Command::VoiceInGame(on))?,
        M::Volume(value) => Volume::new(value).and_then(|v| api.conversation.set_volume(v)).map_err(|e| e.to_string())?,
        M::AsrEnabled(on) => api.settings.set_asr_enabled(on).map_err(|e| e.to_string())?,
        M::Asr(value, language) => execute(api, Command::SaveAsr(value, language))?,
    }
    // Observe at least this authoritative revision before unlocking the editor. A later external
    // write may supersede the requested value, so value equality alone is not acknowledgement.
    api.settings.snapshot().map(|snapshot| snapshot.revision).map_err(|e| e.to_string())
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
    #[cfg(not(feature = "rune-ui"))]
    let mut remote_revision = remote_admin.snapshot().revision;
    #[cfg(not(feature = "rune-ui"))]
    publish(Update::RemoteVoices(remote_admin.config()));
    #[cfg(feature = "rune-ui")]
    publish(Update::RemoteVoiceObserved(remote_admin.configuration_snapshot()));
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
    let mut preset_checks = LatestTask::new();
    let mut update_tasks = ReceiptTask::new();
    let mut dataset_tasks = ReceiptTask::new();
    let mut beat_tasks = tokio::task::JoinSet::<Update>::new();
    let mut beat_job: Option<(uuid::Uuid, bool, CancellationToken)> = None;
    let (beat_progress, mut beat_updates) = tokio::sync::watch::channel(None);
    publish(Update::VideoCapture(media.view()));
    let mut connections = administration.connections.observe();
    let mut memories = MemoryWatch::start(administration, CharacterId::Crazy)?;
    let (recall_updates, mut recall_results) = mpsc::unbounded_channel();
    let mut pending: Option<(Option<uuid::Uuid>, ChatOrigin, ConversationChangePreview)> = None;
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
    let mut worker_index_explicit = None::<uuid::Uuid>;
    let mut report_worker_index = None::<uuid::Uuid>;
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
    let mut worker_browser = ReceiptTask::new();
    let mut worker_recipe_cancel: Option<CancellationToken> = None;
    let mut voice_set_tasks = ReceiptTask::new();
    let mut speech_model_tasks = SpeechTasks::new();
    let mut worker_selection = WorkerBrowserSelection::default();
    let mut refresh_views = true;
    let publish_speech_selection = |ticket: uuid::Uuid, selector, result: Result<(), String>| {
        let snapshot = result.and_then(|()| {
            administration
                .settings
                .snapshot()
                .map(|settings| Box::new(settings.values.speech.clone()))
                .map_err(|error| error.to_string())
        });
        #[cfg(feature = "rune-ui")]
        publish(Update::SpeechSelectionAt(ticket, selector, snapshot.map(|_| ())));
        #[cfg(not(feature = "rune-ui"))]
        { let _ = ticket; publish(Update::SpeechSelection(selector, snapshot)); }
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
                if let Some((_, _, cancel)) = beat_job.take() { cancel.cancel(); }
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
            checked = preset_checks.complete(), if preset_checks.busy() => {
                if let Some(update) = checked { publish(update); }
                refresh_views = false;
            }
            result = update_tasks.complete(), if update_tasks.busy() => {
                if let Some(update) = result { publish(update); }
                refresh_views = false;
            }
            changed = beat_updates.changed() => {
                if changed.is_ok() {
                    if let Some((ticket,summary)) = *beat_updates.borrow_and_update() {
                        if beat_job.as_ref().is_some_and(|(active,_,_)| *active == ticket) {
                            publish(Update::BeatProgress(ticket,summary));
                        }
                    }
                }
                refresh_views = false;
            },
            result = beat_tasks.join_next(), if !beat_tasks.is_empty() => {
                if let Some((ticket,index,_)) = beat_job.take() {
                    let failed = |error: String| Update::BeatFinished(ticket, index.then(|| Err(error.clone())), Err(error));
                    match result {
                        Some(Ok(update)) => publish(update),
                        Some(Err(e)) => publish(failed(e.to_string())),
                        None => publish(failed("Beat worker stopped".into())),
                    }
                }
                refresh_views = false;
            },
            result = dataset_tasks.complete(), if dataset_tasks.busy() => {
                if let Some(update) = result { publish(update); }
                refresh_views = false;
            }
            command = receive.recv() => match command {
                #[cfg(feature = "rune-ui")]
                Some(Command::SettingsEdit(ticket, edit)) => {
                    let result = execute_settings_mutation(administration, telegram_admin, edit, publish).await;
                    publish(Update::SettingsReceipt(ticket, result));
                },
                Some(Command::CheckNativeUpdate(ticket)) => {
                    let repository = app.download_sources().active().application_repository.clone();
                    if let Some(rejection) = update_tasks.start(NativeUpdateOperation::Check(ticket), async move {
                        let result = tokio::time::timeout(Duration::from_secs(18), neuromita::updater::check::check_native_update(&repository)).await
                            .map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                        Update::NativeUpdateChecked(ticket, result)
                    }) { publish(rejection); }
                    refresh_views = false;
                },
                Some(Command::DownloadNativeUpdate(ticket)) => {
                    let directory = directory.to_owned();
                    let repository = app.download_sources().active().application_repository.clone();
                    let cancel = stop.child_token();
                    if let Some(rejection) = update_tasks.start(NativeUpdateOperation::Download(ticket), async move {
                        let result = match neuromita::portable::PortableDataRoot::resolve(Some(&directory)) {
                            Ok(root) => tokio::time::timeout(Duration::from_secs(180),neuromita::updater::check::download_native_update(&repository,&root,&cancel)).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string())),
                            Err(e) => Err(e.to_string()),
                        };
                        Update::NativeUpdateDownloaded(ticket, result)
                    }) { publish(rejection); }
                    refresh_views = false;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::PrepareNativeUpdate(ticket, review)) => {
                    let directory = directory.to_owned();
                    let repository = app.download_sources().active().application_repository.clone();
                    let cancel = stop.child_token();
                    if let Some(rejection) = update_tasks.start(NativeUpdateOperation::Prepare(ticket), async move {
                        let result = match neuromita::portable::PortableDataRoot::resolve(Some(&directory)) {
                            Ok(root) => tokio::time::timeout(Duration::from_secs(180),neuromita::updater::install::prepare_reviewed_native_update(&repository,&root,&review,&cancel)).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string())),
                            Err(e) => Err(e.to_string()),
                        };
                        Update::NativeUpdatePrepared(ticket, result)
                    }) { publish(rejection); }
                    refresh_views = false;
                },
                Some(Command::BeatCache(ticket,index)) => {
                    let failed = |error: String| Update::BeatFinished(ticket, index.then(|| Err(error.clone())), Err(error));
                    if let Some((active,_,_)) = &beat_job {
                        if *active != ticket { publish(failed("Beat operation already in progress".into())); }
                    } else if let Some(owner) = app.game_link().cloned() {
                        let cancel = stop.child_token();
                        beat_job = Some((ticket,index,cancel.clone()));
                        let progress = beat_progress.clone();
                        beat_tasks.spawn_blocking(move || {
                            let result = index.then(|| owner.index_beats(&cancel, |summary| { progress.send_replace(Some((ticket,summary))); }));
                            Update::BeatFinished(ticket,result,owner.beat_cache_view())
                        });
                    } else { publish(failed("GameLink is unavailable".into())); }
                    refresh_views = false;
                },
                Some(Command::CancelBeatIndex(ticket)) => {
                    if let Some((active,_,cancel)) = &beat_job { if *active == ticket { cancel.cancel(); } }
                    refresh_views = false;
                },
                Some(Command::Dataset(ticket, action,query)) => {
                    let owner = app.finetune().cloned();let profile=directory.to_owned();
                    if let Some(rejection) = dataset_tasks.start(DatasetOperation::Query(ticket), async move {
                        let result = tokio::task::spawn_blocking(move || super::dataset::execute(&profile,owner.as_ref(),action,query)).await.map_err(|e|e.to_string()).and_then(|r|r);
                        Update::Dataset(ticket, result)
                    }) { publish(rejection); }
                    refresh_views = false;
                },
                Some(Command::ExportDataset(ticket,format,path,directory,filters)) => {
                    let owner = app.finetune().cloned();
                    if let Some(rejection) = dataset_tasks.start(DatasetOperation::Export(ticket), async move {
                        let result = tokio::task::spawn_blocking(move || {
                            let owner = owner.filter(|o|o.data_dir()==directory).ok_or("The active collector changed")?;
                            owner.store().export(&filters,format,&path).map_err(|e|e.to_string())
                        }).await.map_err(|e|e.to_string()).and_then(|r|r);
                        Update::DatasetExported(ticket, result)
                    }) { publish(rejection); }
                    refresh_views = false;
                },
                Some(Command::CheckPreset(ticket, id, probe)) => {
                    let owner = administration.presets.clone();
                    preset_checks.start(PresetProbeOperation(ticket), async move { Update::PresetChecked(ticket, owner.check_connection(id, probe).await) });
                    refresh_views = false;
                },
                Some(Command::CancelPresetCheck(ticket)) => { preset_checks.cancel(PresetProbeOperation(ticket)); refresh_views = false; },
                #[cfg(feature = "rune-ui")]
                Some(Command::SaveCharacterProfileAt(ticket, character, revision, edited)) => {
                    let result = super::administration::save_character_profile(administration, character, revision, edited);
                    publish(Update::CharacterProfileReceipt(ticket, character, result));
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::RetryCharacterProfileSaveAt(ticket, character, revision, expected)) => {
                    let result = administration.settings.snapshot().map_err(|e| e.to_string()).and_then(|snapshot| {
                        if snapshot.values.characters.for_character(character) != &expected
                            || snapshot.revision < revision {
                            return Err("Character profile changed before retry".into());
                        }
                        if snapshot.persisted_revision.is_some_and(|r| r >= revision) {
                            return Ok(revision);
                        }
                        administration.settings.retry_failed_save().map_err(|e| e.to_string())?;
                        Ok(revision)
                    });
                    publish(Update::CharacterProfileReceipt(ticket, character, result));
                },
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
                #[cfg(feature = "rune-ui")]
                Some(Command::SpeechSelectAt(ticket, selector)) => {
                    if let Some((ticket, selector, result)) = speech_model_tasks.start(ticket, selector, administration.settings.clone(), native_owner.clone()) { publish_speech_selection(ticket, selector, result); }
                    refresh_views = false;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::SelectSpeechModel(service, model)) => {
                    if let Some((ticket, selector, result)) = speech_model_tasks.start(uuid::Uuid::new_v4(), SpeechSelector::Model(service, model), administration.settings.clone(), native_owner.clone()) { publish_speech_selection(ticket, selector, result); }
                    refresh_views = false;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::SelectRvcModel(model)) => {
                    match administration.settings.select_rvc_model(native_owner, Some(model)).await { Ok(()) => publish(Update::AdminSaved), Err(error) => publish(Update::AdminError(error)) }
                    catalog_dirty = true;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::SelectRvcModelAt(ticket, model)) => {
                    let result = administration.settings.select_rvc_model(native_owner, Some(model)).await;
                    publish(Update::RvcSelected(ticket, result));
                    catalog_dirty = true;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::SelectVoiceSet(selection)) => {
                    if let Some((ticket, selector, result)) = speech_model_tasks.start(uuid::Uuid::new_v4(), SpeechSelector::VoiceSet(selection), administration.settings.clone(), native_owner.clone()) { publish_speech_selection(ticket, selector, result); }
                    refresh_views = false;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::VoiceSetAt(ticket, action)) => {
                    if let Some(update) = start_voice_operation(&mut voice_set_tasks, ticket, action, native_owner.clone()) { publish(update); }
                    refresh_views = false;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(command @ (Command::RefreshVoiceSets | Command::PreviewVoiceSet(_) | Command::InstallVoiceSet(..) | Command::ImportVoiceSet(_) | Command::ExportVoiceSet(..))) => {
                    let action = match command {
                        Command::RefreshVoiceSets => VoiceSetAction::Refresh,
                        Command::ImportVoiceSet(path) => VoiceSetAction::Import(path),
                        Command::ExportVoiceSet(selection, path) => VoiceSetAction::Export(selection, path),
                        Command::PreviewVoiceSet(selection) => VoiceSetAction::Preview(selection),
                        Command::InstallVoiceSet(selection, confirmation) => VoiceSetAction::Install(selection, confirmation),
                        _ => unreachable!(),
                    };
                    if let Some(update) = start_voice_operation(&mut voice_set_tasks, uuid::Uuid::new_v4(), action, native_owner.clone()) { publish(update); }
                    refresh_views = false;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::SetVoiceConversion(model, enabled)) => {
                    let result = administration.settings.set_tts_voice_conversion(native_owner, &model, enabled).await.map(|_| WorkerBrowserUpdate::VoiceConversionSaved);
                    publish(Update::WorkerBrowser(result));
                    catalog_dirty = true;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::SelectKnowledgeModel(service, model)) => {
                    if let Some(update) = start_worker_operation(&mut worker_browser, &mut worker_recipe_cancel, uuid::Uuid::new_v4(), HubWorkerAction::SelectKnowledge(service, model), worker_selection.clone(), native_owner.clone(), administration.settings.clone()) { publish(update); }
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
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::RemoteVoice(action)) => {
                    let expected = (!matches!(&action, RemoteVoiceAction::Cancel)).then_some(remote_revision);
                    match execute_remote_voice(remote_admin, action, expected) {
                        Ok(state) => {
                            remote_revision = state.revision;
                            publish(Update::RemoteVoices(remote_admin.config()));
                            publish(Update::RemoteVoiceState(remote_message(&state.phase).into(), state.busy));
                        }
                        Err(error) => publish(Update::RemoteVoiceState(error, remote_admin.snapshot().busy)),
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::RemoteVoiceRequest(ticket, revision, action)) => {
                    let result = execute_remote_voice(remote_admin, action, Some(revision)).map(|_| ());
                    publish(Update::RemoteVoiceObserved(remote_admin.configuration_snapshot()));
                    publish(Update::RemoteVoiceReceipt(ticket, result));
                    refresh_views = false;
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
                    if report_worker_index.is_none() && worker_index_checks.is_empty() {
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
                Some(Command::CheckWorkerUpdates(explicit)) => {
                    let active = worker_index_explicit.or(report_worker_index);
                    if let Some(ticket) = explicit {
                        if let Some(active) = active {
                            if active != ticket { publish(WorkerOperation(ticket).finish(Err("Worker update check already in progress".into()))); }
                        } else { worker_index_explicit = Some(ticket); }
                    }
                    if report_worker_index.is_none() && worker_index_checks.is_empty()
                        && (worker_index_explicit.is_some() || last_worker_index_check.is_none_or(|last| last.elapsed() >= worker_index_freshness))
                    {
                        let owner = native_owner.clone();
                        worker_index_checks.spawn(async move { owner.refresh_worker_index().await });
                    }
                    refresh_views = false;
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::HubWorkerAt(ticket, action)) => {
                    if let Some(update) = start_worker_operation(&mut worker_browser, &mut worker_recipe_cancel, ticket, action, worker_selection.clone(), native_owner.clone(), administration.settings.clone()) { publish(update); }
                    refresh_views = false;
                },
                #[cfg(not(feature = "rune-ui"))]
                Some(Command::BrowseWorkers(action)) => {
                    if let Some(update) = start_worker_operation(&mut worker_browser, &mut worker_recipe_cancel, uuid::Uuid::new_v4(), HubWorkerAction::Browse(action), worker_selection.clone(), native_owner.clone(), administration.settings.clone()) { publish(update); }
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
                Some(Command::CancelWorkerRecipe(ticket)) => {
                    if worker_browser.active() == Some(WorkerOperation(ticket)) && let Some(cancel) = &worker_recipe_cancel { cancel.cancel(); }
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
                    if let Some((_, _, cancel)) = beat_job.take() { cancel.cancel(); }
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
                                pending = Some((None, origin, preview));
                            }
                            Err(error) => {
                                publish(Update::Confirmation(origin, None));
                                publish(Update::ConversationError(origin, error.to_string()));
                            },
                        }
                    }
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::PreviewAt(ticket, origin, fence, operation)) => {
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    let result = if administration.selection.snapshot() != expected {
                        Err("Chat selection changed before message action".into())
                    } else if administration.speech_chat.group_snapshot().is_some_and(|turn| turn.scope==administration.selection.scope() && turn.busy()) {
                        Err("Wait for the group turn to finish".into())
                    } else if pending.is_some() {
                        Err("A conversation preview is already pending".into())
                    } else {
                        match presenter.preview_scope_change(administration.selection.scope(), fence, operation).await {
                            Ok(preview) if administration.selection.snapshot() == expected => {
                                let summary = (preview.operation(), preview.message_count());
                                pending = Some((Some(ticket), origin, preview));
                                Ok(summary)
                            }
                            Ok(_) => Err("Chat selection changed during message action".into()),
                            Err(error) => Err(error.to_string()),
                        }
                    };
                    publish(Update::ChangePreviewReceipt(ticket, origin, result));
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::DecideChangeAt(ticket, origin, confirm)) => {
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    let result = if pending.as_ref().is_some_and(|(id, owner, _)| *id == Some(ticket) && *owner == origin) {
                        let (_, _, preview) = pending.take().expect("matching preview");
                        if !confirm { Ok(()) }
                        else if administration.selection.snapshot() != expected { Err("Chat selection changed before confirmation".into()) }
                        else { presenter.apply_change(preview).map_err(|error| error.to_string()).map(|_| ()) }
                    } else if !confirm { Ok(()) }
                    else { Err("Conversation preview is no longer available".into()) };
                    publish(Update::ChangeDecisionReceipt(ticket, origin, result));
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
                        && pending.as_ref().is_some_and(|(ticket, owner, _)| ticket.is_none() && *owner == origin) {
                        if let Some((_, _, preview)) = pending.take()
                            && let Err(error) = presenter.apply_change(preview)
                        {
                            publish(Update::ConversationError(origin, error.to_string()));
                        }
                        publish(Update::Confirmation(origin, None));
                    }
                },
                Some(Command::Abort(origin)) => {
                    if pending.as_ref().is_some_and(|(ticket, owner, _)| ticket.is_none() && *owner == origin) {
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
                Some(Command::SelectRoster(ticket, origin, roster)) => {
                    let expected=ChatSelection{character:origin.character,revision:origin.selection_revision};
                    let result=administration.selection.select_roster(expected,roster).await.map(|scope|scope.selection);
                    publish(Update::RosterReceipt(ticket,origin,result));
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
                #[cfg(feature = "rune-ui")]
                Some(Command::SubmitChat(ticket, origin, submission)) => {
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    let result = if !chat_fence::accepts(origin.character.index() as i32, origin.selection_revision, character.index() as i32, selection_revision) {
                        Err("Chat selection changed before submission".into())
                    } else {
                        match submission {
                            ChatSubmission::Text(text) => administration.speech_chat.send(expected, text).await,
                            ChatSubmission::File(text, source) => administration.speech_chat.attach_file(expected, text, std::path::Path::new(&source)).await.map(|_| ()),
                        }
                    };
                    publish(Update::ChatReceipt(ticket, origin, result));
                },
                #[cfg(feature = "rune-ui")]
                Some(Command::CaptureAt(ticket, origin, action)) => {
                    let expected = ChatSelection { character: origin.character, revision: origin.selection_revision };
                    let result = if !chat_fence::accepts(origin.character.index() as i32, origin.selection_revision, character.index() as i32, selection_revision)
                        || administration.selection.snapshot() != expected {
                        refresh_views = false;
                        Err("Chat selection changed before capture".into())
                    } else {
                        let committing = matches!(action, super::capture::Action::Commit(..));
                        let sent = media.action(origin, action, &administration.speech_chat).await;
                        let view = media.view();
                        let result = if !view.status.is_empty() {
                            Err(view.status.clone())
                        } else if committing && sent.is_none() {
                            Err("Capture commit did not complete".into())
                        } else { Ok(()) };
                        if sent.is_none() { refresh_views = false; }
                        publish(Update::VideoCapture(view));
                        result
                    };
                    publish(Update::CaptureReceipt(ticket, origin, result));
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
                #[cfg(not(feature = "rune-ui"))]
                {
                    let state = remote_updates.borrow_and_update().clone();
                    remote_revision = state.revision;
                    publish(Update::RemoteVoices(remote_admin.config()));
                    publish(Update::RemoteVoiceState(remote_message(&state.phase).into(), state.busy));
                }
                #[cfg(feature = "rune-ui")]
                {
                    drop(remote_updates.borrow_and_update());
                    publish(Update::RemoteVoiceObserved(remote_admin.configuration_snapshot()));
                }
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
            Some((ticket, selector, result)) = speech_model_tasks.complete(), if speech_model_tasks.busy() => {
                if let Ok(settings) = administration.settings.snapshot() {
                    publish(Update::Administration(Box::new(super::administration::AdministrationSnapshot {
                        settings,
                        presets: administration.presets.snapshot(),
                        prompt_sets: administration.prompt_folder.inventory().sets,
                    })));
                }
                publish_speech_selection(ticket, selector, result);
            },
            Some(update) = voice_set_tasks.complete(), if voice_set_tasks.busy() => {
                let refreshed = match &update {
                    #[cfg(feature = "rune-ui")]
                    Update::VoiceSetAt(_, result) => matches!(result, Ok(VoiceSetUpdate::Refreshed)),
                    #[cfg(not(feature = "rune-ui"))]
                    Update::VoiceSet(result) => matches!(result, Ok(VoiceSetUpdate::Refreshed)),
                    _ => false,
                };
                publish(update);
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
                        if let Some(ticket) = explicit { report_worker_index = Some(ticket); }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "worker release check failed");
                        if let Some(ticket) = explicit { publish(WorkerOperation(ticket).finish(Err(error))); }
                    }
                }
                refresh_views = false;
            },
            Some(result) = indexed_catalog.join_next(), if !indexed_catalog.is_empty() => {
                if !catalog_dirty {
                    let result = result.map_err(|error| error.to_string()).and_then(|result| result);
                    let outcome = result.as_ref().map(|_| WorkerBrowserUpdate::UpdatesChecked).map_err(Clone::clone);
                    publish_indexed_catalog(result, publish);
                    if let Some(ticket) = report_worker_index.take() {
                        publish(WorkerOperation(ticket).finish(outcome));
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
            Some(update) = worker_browser.complete(), if worker_browser.busy() => {
                worker_recipe_cancel = None;
                let result = match &update {
                    #[cfg(feature = "rune-ui")]
                    Update::WorkerBrowserAt(_, result) => result,
                    #[cfg(not(feature = "rune-ui"))]
                    Update::WorkerBrowser(result) => result,
                    _ => unreachable!("worker receipt type"),
                };
                match &result {
                    Ok(WorkerBrowserUpdate::WeightsPlan(_, request)) => worker_selection.reviewed = Some(request.clone()),
                    _ => {}
                }
                let changed = matches!(&result, Ok(update) if !matches!(update, WorkerBrowserUpdate::Plan(_) | WorkerBrowserUpdate::RecipePlan(_) | WorkerBrowserUpdate::WeightsPlan(..)));
                catalog_dirty |= changed;
                publish(update);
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

#[cfg(test)]
mod speech_task_tests {
    use super::*;
    use neuromita::{ai_runtime::AiService, settings::SpeechModelReference};

    #[tokio::test]
    async fn speech_picker_tasks_keep_identity_across_duplicates_conflicts_and_panic() {
        let mut tasks = SpeechTasks::new();
        let asr = SpeechSelector::Model(AiService::Asr, SpeechModelReference::rust("asr", "pkg"));
        let other_asr = SpeechSelector::Model(AiService::Asr, SpeechModelReference::rust("other", "pkg"));
        let tts = SpeechSelector::Model(AiService::Tts, SpeechModelReference::rust("tts", "pkg"));
        let a = uuid::Uuid::new_v4();
        let b = uuid::Uuid::new_v4();
        let c = uuid::Uuid::new_v4();
        let (send, receive) = tokio::sync::oneshot::channel();
        assert!(tasks.start_work(a, asr.clone(), async move { receive.await.unwrap(); Ok(()) }).is_none());
        assert!(tasks.start_work(a, asr.clone(), async { panic!("duplicate must not run") }).is_none());
        let (ticket, selector, result) = tasks.start_work(b, other_asr.clone(), async { panic!("conflict must not run") }).unwrap();
        assert_eq!(ticket, b);
        assert!(selector == other_asr && result.is_err());
        assert!(tasks.start_work(c, tts.clone(), async { panic!("fixture worker failure") }).is_none());
        let (ticket, selector, result) = tasks.complete().await.unwrap();
        assert_eq!(ticket, c);
        assert!(selector == tts && result.is_err());
        send.send(()).unwrap();
        let (ticket, selector, result) = tasks.complete().await.unwrap();
        assert_eq!(ticket, a);
        assert!(selector == asr && result.is_ok());
        assert!(!tasks.busy());
        assert!(tasks.requests.is_empty());
    }
}
