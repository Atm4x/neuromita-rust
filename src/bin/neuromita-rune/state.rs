use super::{assets::Assets, options::Options, strings};
use crate::desktop_common::runtime::{ChatOrigin, Command, DesktopRuntime, Update};
use neuromita::{
    ai_runtime::{native_worker_package::IndexedCatalog, runtime_status::RuntimeSnapshot},
    launcher::{LauncherCommand, LauncherController, LauncherUpdate, OwnedProcessState},
    localization::{FallbackPolicy, LocaleId, LocalizedText, Localizer},
    onboarding::{self, GuideChange, StartupState},
    presentation::{ChatSelection, ConversationSnapshot, ReleasesSnapshot, SpeechDraftSnapshot},
    settings::{Language, SettingsSnapshot},
};
use rune::{AppHandle, TextEdit};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Settings,
    Sandbox,
    AiHub,
    Releases,
    Gallery,
    Wiki,
    Logs,
    About,
}
impl Page {
    pub const ALL: [Self; 9] = [
        Self::Home,
        Self::Settings,
        Self::Sandbox,
        Self::AiHub,
        Self::Releases,
        Self::Gallery,
        Self::Wiki,
        Self::Logs,
        Self::About,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Settings => "settings",
            Self::Sandbox => "sandbox",
            Self::AiHub => "hub",
            Self::Releases => "releases",
            Self::Gallery => "gallery",
            Self::Wiki => "wiki",
            Self::Logs => "logs",
            Self::About => "about",
        }
    }
    pub fn icon(self) -> &'static str {
        if self == Self::About {
            "wiki"
        } else {
            self.key()
        }
    }
    pub fn title(self) -> LocalizedText {
        match self {
            Self::Home => strings::page_home_title(),
            Self::Settings => strings::page_settings_title(),
            Self::Sandbox => strings::page_sandbox_title(),
            Self::AiHub => strings::page_ai_hub_title(),
            Self::Releases => strings::page_releases_title(),
            Self::Gallery => strings::page_gallery_title(),
            Self::Wiki => strings::page_wiki_title(),
            Self::Logs => strings::page_logs_title(),
            Self::About => strings::page_about_title(),
        }
    }
    pub fn nav_title(self) -> LocalizedText {
        match self {
            Self::Sandbox => strings::nav_sandbox(),
            Self::AiHub => strings::nav_hub(),
            Self::Releases => strings::nav_releases(),
            Self::Logs => strings::nav_logs(),
            _ => self.title(),
        }
    }
}

#[derive(Default)]
pub enum Connection {
    #[default]
    Connecting,
    Connected(String),
    Stopped,
    Failed(String),
}

/// The UI only owns projections and input state; the owners remain in DesktopRuntime and LauncherController.
pub struct State {
    pub page: Page,
    pub assets: Assets,
    pub menu: bool,
    pub preview: bool,
    pub locale: LocaleId,
    pub catalog: Localizer,
    pub pending_language: Option<LocaleId>,
    pub launcher: Option<LauncherUpdate>,
    pub connection: Connection,
    pub releases: Arc<ReleasesSnapshot>,
    pub(super) resources: super::resource_state::Resources,
    pub settings: Option<Arc<SettingsSnapshot>>,
    // Rune's startup passes State by value through several frames on the main thread.
    pub settings_ui: Box<super::settings_state::SettingsUi>,
    pub(super) standard_ui: Box<super::standard_state::StandardUi>,
    pub(super) game_windows: Option<super::game_windows::Windows>,
    pub voice_ui: Box<super::voice_state::VoiceUi>,
    pub asr_ui: Box<super::asr_state::AsrUi>,
    pub api_ui: Box<super::api_state::ApiUi>,
    pub characters_ui: Box<super::characters_state::CharactersUi>,
    pub engine_ui: super::engine_state::EngineUi,
    pub inventory: Option<Box<IndexedCatalog>>,
    pub worker_catalog_error: Option<String>,
    pub voice_inventory: Option<Result<Box<neuromita::ai_runtime::voice_set::VoiceSetInventory>, String>>,
    pub hub: super::hub_state::Hub,
    pub runtime_status: RuntimeSnapshot,
    pub game_sessions: Option<usize>,
    pub selection: Option<ChatSelection>,
    pub conversation: Option<Box<ConversationSnapshot>>,
    pub draft: TextEdit,
    pub(super) sandbox_ui: super::sandbox_state::SandboxUi,
    pub notice: Option<LocalizedText>,
    pub error: Option<String>,
    pub onboarding: StartupState,
    pub guide_pending: bool,
    manual_guide_page: Option<u8>,
    manual_guide_generation: u64,
    pub(super) guide_window: Option<AppHandle<super::guide_window::GuideWindow>>,
    guide_language: Option<bool>,
    guide_request: u64,
    explicit_language: bool,
    config: Option<LiveConfig>,
    handle: Option<AppHandle<State>>,
    runtime: Option<DesktopRuntime>,
    launcher_owner: Option<LauncherController>,
}
struct LiveConfig {
    data: std::path::PathBuf,
    launcher: neuromita::launcher::LauncherConfig,
    model: Option<String>,
}

// Reduce high-frequency Core updates before scheduling Rune work. No Slint types or second Core.
pub enum UiUpdate {
    Connecting,
    Connected(String),
    Stopped,
    Failed(String),
    Settings(Box<crate::desktop_common::administration::AdministrationSnapshot>),
    PresetEditor(u64, Result<Box<crate::desktop_common::runtime::PresetEditorOutcome>, String>),
    PresetChecked(u64, Result<Vec<neuromita::generation::preset_probe::ProbeModel>, String>),
    CharacterProfileError(neuromita::character::CharacterId, String),
    CharacterDebug(neuromita::character::CharacterId, Vec<neuromita::presentation::CharacterDebugField>, Option<String>),
    CharacterMemory(uuid::Uuid, neuromita::character::CharacterId, Result<crate::desktop_common::runtime::CharacterMemoryOutcome,String>),
    CharacterInspector(uuid::Uuid, neuromita::character::CharacterId, Result<crate::desktop_common::runtime::InspectorOutcome,String>),
    MemoryRecall(uuid::Uuid, Result<Option<String>,String>),
    GraphCapability(bool),
    CharacterHistoryAction(u64, neuromita::character::CharacterId, Result<crate::desktop_common::runtime::CharacterHistoryOutcome,String>),
    CharacterHistory(u64, neuromita::character::CharacterId, Result<Box<neuromita::presentation::ConversationHistoryPage>,String>),
    Mcp(neuromita::mcp::McpStatus),
    Chess(Result<Option<Box<neuromita::games::chess::ChessProjection>>,String>),
    SeaBattle(neuromita::character::CharacterId, bool, Result<(crate::desktop_common::runtime::SeaBattleView, Option<String>),String>),
    BeatProgress(uuid::Uuid,neuromita::music::batch::BatchSummary),
    BeatFinished(uuid::Uuid,Option<Result<neuromita::music::batch::BatchSummary,String>>,Result<neuromita::game_link::BeatCacheView,String>),
    NativeUpdateChecked(Result<neuromita::updater::check::NativeUpdateResult,String>),
    NativeUpdateDownloaded(Result<neuromita::updater::check::NativeDownloadResult,String>),
    NativeUpdatePrepared(uuid::Uuid,Result<neuromita::updater::install::PreparedNativeUpdate,String>),
    Dataset(Result<Box<crate::desktop_common::dataset::DatasetView>,String>),
    DatasetExported(Result<neuromita::finetune::ExportReport,String>),
    Language(Language),
    Releases(Arc<ReleasesSnapshot>),
    Error(String),
    LanguageError(String),
    Inventory(Box<IndexedCatalog>),
    WorkerCatalogError(String),
    VoiceInventory(Result<Box<neuromita::ai_runtime::voice_set::VoiceSetInventory>, String>),
    HubWorker(Result<crate::desktop_common::runtime::WorkerBrowserUpdate, String>),
    VoiceSet(Result<crate::desktop_common::runtime::VoiceSetUpdate, String>),
    HubDownload(String, i32, bool),
    HubSpeech(
        crate::desktop_common::runtime::SpeechSelector,
        Result<(), String>,
    ),
    HubError(String),
    AdminSaved,
    AdminError(String),
    RuntimeStatus(RuntimeSnapshot),
    GameLinkSessions(Option<usize>),
    Hardware(neuromita::presentation::hardware::HardwareView),
    RuntimeCleaned(Result<usize, String>),
    SpeechDevices(Vec<neuromita::audio::input_catalog::AudioInputDevice>),
    SpeechSession(neuromita::audio::controller::SpeechSessionSnapshot),
    Microphone(neuromita::audio::monitor::MonitorSnapshot),
    TelegramAuth(i32, String),
    RemoteVoices(neuromita::remote_voice::RemoteVoiceConfig),
    RemoteVoiceState(String, bool),
    Selection(ChatSelection),
    Conversation(ChatOrigin, Box<ConversationSnapshot>),
    Draft(SpeechDraftSnapshot),
    SpeechPartial(Option<neuromita::audio::transcript_bridge::RoutedPartial>),
    SpeechReview(Option<neuromita::presentation::SpeechReview>),
    SpeechReviewResolved(ChatOrigin, u64, Result<(), String>),
    DraftEdited(ChatOrigin, u64, Result<SpeechDraftSnapshot, String>),
    Sent(ChatOrigin, String),
    FileAttached(ChatOrigin, String, String),
    ConversationError(ChatOrigin, String),
    ConversationConfirmation(ChatOrigin, Option<(neuromita::presentation::ConversationChange, usize)>),
    ConversationDiagnostics(ChatOrigin, uuid::Uuid, Option<Arc<neuromita::request::DiagnosticView>>),
    Capture(crate::desktop_common::capture::View),
    MessageImage(ChatOrigin, uuid::Uuid, Result<Vec<u8>, String>),
    ChatError(ChatOrigin, String),
    GuideSaved(u64, GuideChange),
    GuideError(u64, String),
}
impl UiUpdate {
    fn project(update: Update) -> Option<Self> {
        Some(match update {
            Update::Mcp(v) => Self::Mcp(v),
            Update::Chess(v) => Self::Chess(v),
            Update::SeaBattle(id, explicit, result) => Self::SeaBattle(id, explicit, result),
            Update::NativeUpdateChecked(v) => Self::NativeUpdateChecked(v),
            Update::NativeUpdateDownloaded(v) => Self::NativeUpdateDownloaded(v),
            Update::NativeUpdatePrepared(ticket,v) => Self::NativeUpdatePrepared(ticket,v),
            Update::Dataset(v) => Self::Dataset(v),
            Update::DatasetExported(v) => Self::DatasetExported(v),
            Update::Connecting => Self::Connecting,
            Update::Connected(addr) => Self::Connected(addr),
            Update::Stopped => Self::Stopped,
            Update::Error(error) => Self::Failed(error),
            Update::Administration(v) => Self::Settings(v),
            Update::PresetEditor(ticket, result) => Self::PresetEditor(ticket, result),
            Update::PresetChecked(ticket, result) => Self::PresetChecked(ticket, result),
            Update::CharacterProfileError(character,error) => Self::CharacterProfileError(character,error),
            Update::CharacterDebug { character,fields,error } => Self::CharacterDebug(character,fields,error),
            Update::CharacterMemory(ticket,character,result) => Self::CharacterMemory(ticket,character,result),
            Update::CharacterInspector(ticket,character,result) => Self::CharacterInspector(ticket,character,result),
            Update::BeatProgress(ticket,summary) => Self::BeatProgress(ticket,summary),
            Update::BeatFinished(ticket,result,view) => Self::BeatFinished(ticket,result,view),
            Update::MemoryRecallResult(ticket,result) => Self::MemoryRecall(ticket,result),
            Update::GraphCapability(available) => Self::GraphCapability(available),
            Update::CharacterHistoryAction(ticket,character,result) => Self::CharacterHistoryAction(ticket,character,result),
            Update::CharacterHistory(ticket,character,result) => Self::CharacterHistory(ticket,character,result),
            Update::InterfaceLanguage(v) => Self::Language(v),
            Update::InterfaceLanguageError(e) => Self::LanguageError(e),
            Update::Releases(v) => Self::Releases(v),
            Update::ReleaseError(e) => Self::Error(e),
            Update::NativeError(e) => Self::HubError(e),
            Update::AdminSaved => Self::AdminSaved,
            Update::AdminError(e) => Self::AdminError(e),
            Update::WorkerBrowser(v) => Self::HubWorker(v),
            Update::VoiceSet(v) => Self::VoiceSet(v),
            Update::NativeDownloadStatus {
                summary,
                percent,
                active,
            } => Self::HubDownload(summary, percent, active),
            Update::SpeechSelection(selector, result) => {
                Self::HubSpeech(selector, result.map(|_| ()))
            }
            Update::IndexedCatalog(v) => Self::Inventory(v),
            Update::WorkerCatalogError(error) => Self::WorkerCatalogError(error),
            Update::VoiceSetInventory(result) => Self::VoiceInventory(result),
            Update::RuntimeStatus(v) => Self::RuntimeStatus(v),
            Update::GameLinkSessions(v) => Self::GameLinkSessions(v),
            Update::Hardware(v) => Self::Hardware(v),
            Update::NativeRuntimeCleaned(v) => Self::RuntimeCleaned(v),
            Update::SpeechDevices(v) => Self::SpeechDevices(v),
            Update::SpeechSessionStatus(v) => Self::SpeechSession(v),
            Update::MicrophoneTestStatus(v) => Self::Microphone(v),
            Update::TelegramAuth { phase, status } => Self::TelegramAuth(phase, status),
            Update::RemoteVoices(v) => Self::RemoteVoices(v),
            Update::RemoteVoiceState(status, busy) => Self::RemoteVoiceState(status, busy),
            Update::Selection(v) => Self::Selection(v),
            Update::Snapshot(o, v) => Self::Conversation(o, v),
            Update::SpeechDraft(v) => Self::Draft(v),
            Update::SpeechPartial(v) => Self::SpeechPartial(v),
            Update::SpeechReview(v) => Self::SpeechReview(v),
            Update::SpeechReviewResolved(o, revision, result) => Self::SpeechReviewResolved(o, revision, result),
            Update::DraftEdited(o, ticket, v) => Self::DraftEdited(o, ticket, v),
            Update::Sent(o, v) => Self::Sent(o, v),
            Update::FileAttached(o, text, path) => Self::FileAttached(o, text, path),
            Update::VideoCapture(v) => Self::Capture(v),
            Update::MessageImage(o,ticket,result) => Self::MessageImage(o,ticket,result),
            Update::ChatError(o, e) => Self::ChatError(o, e),
            Update::ConversationError(o, e) => Self::ConversationError(o, e),
            Update::Confirmation(o, value) => Self::ConversationConfirmation(o, value),
            Update::DiagnosticView(o, ticket, view) => Self::ConversationDiagnostics(o, ticket, view),
            Update::GuidePersisted { request_id, change } => Self::GuideSaved(request_id, change),
            Update::GuideFailed { request_id, error }
            | Update::GuideRejected { request_id, error } => Self::GuideError(request_id, error),
            _ => return None,
        })
    }
}
impl State {
    #[cfg(test)]
    pub(super) fn fixture_with_command_channel() -> (Self, tokio::sync::mpsc::Receiver<Command>) {
        let mut state = Self::fixture();
        let (runtime, commands) = DesktopRuntime::test_channel();
        state.preview = false;
        state.runtime = Some(runtime);
        (state, commands)
    }

    /// Placeholder initializer is never used by the host; App::init injects the actual profile.
    pub fn fixture() -> Self {
        Self::base(
            Assets::load(),
            Localizer::bundled(FallbackPolicy::EnglishThenSource).expect("bundled localization"),
            LocaleId::russian(),
            Page::Home,
            true,
            StartupState {
                requires_consent: false,
                requires_guide: false,
                guide_level: Default::default(),
                guide_page: 0,
            },
        )
    }
    fn base(
        assets: Assets,
        catalog: Localizer,
        locale: LocaleId,
        page: Page,
        preview: bool,
        onboarding: StartupState,
    ) -> Self {
        Self {
            page,
            assets,
            menu: false,
            preview,
            locale,
            catalog,
            pending_language: None,
            launcher: None,
            connection: Connection::Connecting,
            releases: Arc::default(),
            resources: Default::default(),
            settings: None,
            settings_ui: Default::default(),
            standard_ui: Default::default(),
            game_windows: None,
            voice_ui: Default::default(),
            asr_ui: Default::default(),
            api_ui: Default::default(),
            characters_ui: Default::default(),
            engine_ui: Default::default(),
            inventory: None,
            worker_catalog_error: None,
            voice_inventory: None,
            hub: super::hub_state::Hub::new(),
            runtime_status: RuntimeSnapshot::default(),
            game_sessions: None,
            selection: None,
            conversation: None,
            draft: TextEdit::new(""),
            sandbox_ui: Default::default(),
            notice: None,
            error: None,
            onboarding,
            guide_pending: false,
            manual_guide_page: None,
            manual_guide_generation: 0,
            guide_window: None,
            guide_language: None,
            guide_request: 0,
            explicit_language: false,
            config: None,
            handle: None,
            runtime: None,
            launcher_owner: None,
        }
    }
    pub fn from_options(
        options: Options,
        onboarding: StartupState,
        handle: AppHandle<Self>,
    ) -> Self {
        let assets = if options.preview {
            Assets::load()
        } else {
            let handle = handle.clone();
            Assets::queue(Arc::new(move || handle.wake()))
        };
        let mut state = Self::base(
            assets,
            options.catalog,
            options.locale,
            options.initial_page,
            options.preview,
            onboarding,
        );
        state.explicit_language = options.explicit_language;
        if let (Some(root), Some(launcher)) = (options.data, options.launcher) {
            state.config = Some(LiveConfig {
                data: root.path().to_owned(),
                launcher,
                model: options.model,
            });
        }
        state.sandbox_ui.install_waker(handle.clone());
        state.handle = Some(handle);
        if state.preview {
            state.hub = super::hub_fixture::fixture();
            state.engine_ui.observe_hardware(super::engine_state::preview_hardware());
            state.engine_ui.runtime_observed = true;
            state.settings = Some(super::settings_state::fixture());
            state.standard_ui.observe(&state.settings.as_ref().unwrap().values);
            let catalog=neuromita::prompts::PromptCatalog::new(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Prompts"));
            let sets=neuromita::character::CharacterId::ALL.into_iter().flat_map(|id|catalog.list(id).unwrap_or_default()).collect();
            state.characters_ui.observe(state.settings.as_ref().unwrap(),sets);
            state.api_ui.observe(super::api_state::fixture(), state.settings.as_ref().map(|settings| settings.values.presets.active));
            state
                .asr_ui
                .observe(&state.settings.as_ref().unwrap().values.speech.asr);
            state.asr_ui.devices = vec![neuromita::audio::input_catalog::AudioInputDevice {
                id: "preview-mic".into(),
                name: "Microphone (Preview)".into(),
                backend: "native".into(),
            }];
            state
                .voice_ui
                .observe(&state.settings.as_ref().unwrap().values.speech.tts);
            state
                .voice_ui
                .observe_remote(neuromita::remote_voice::RemoteVoiceConfig::default());
            use neuromita::ai_runtime::{
                AiService,
                runtime_status::{LoadedModel, RuntimePhase, ServiceRuntimeStatus},
            };
            state.runtime_status.services.insert(
                AiService::Tts,
                ServiceRuntimeStatus {
                    phase: RuntimePhase::ModelReady,
                    active_model: Some(LoadedModel {
                        plugin_id: "f5_tts_ru".into(),
                        asset_revision: Some("f5-tts".into()),
                    }),
                    ..Default::default()
                },
            );
            state.launcher = Some(LauncherUpdate {
                state: OwnedProcessState::Idle,
                installed: true,
                installed_version: Some("v2026.10.15 · demo".into()),
                external_running: false,
                error: None,
                busy: false,
            });
            state.releases = Arc::new(ReleasesSnapshot {
                closed: false,
                state: neuromita::presentation::ReleaseLoadState::Ready,
                records: ["2026.11.01", "2026.10.22", "2026.10.15"]
                    .into_iter()
                    .map(|v| neuromita::releases::ReleaseRecord {
                        id: v.into(),
                        title: format!("NeuroMita v{v}"),
                        date: v.replace(".", "-"),
                        summary: "Preview data".into(),
                        details: String::new(),
                        url: "https://github.com/Atm4x/NeuroMita/releases".into(),
                        prerelease: false,
                    })
                    .collect::<Vec<_>>()
                    .into(),
            });
        }
        state
    }
    pub(super) fn preview_asr_streaming(&mut self, sandbox: bool) {
        assert!(self.preview);
        use neuromita::{ai_runtime::{AiService, runtime_status::{LoadedModel, RuntimePhase, ServiceRuntimeStatus}, speech::{AsrCapabilities, AsrStreamingCapability}}, settings::{AsrRecognitionMode, SpeechModelReference}};
        let model = SpeechModelReference::rust("gigaam_v4_rnnt", "gigaam-v3");
        self.edit_settings(super::settings_state::Edit::Model(AiService::Asr, model.clone()));
        self.edit_settings(super::settings_state::Edit::AsrDevice("native".into(), "preview-mic".into()));
        self.edit_settings(super::settings_state::Edit::AsrEnabled(true));
        self.edit_settings(super::settings_state::Edit::RecognitionMode(AsrRecognitionMode::Streaming));
        self.runtime_status.services.insert(AiService::Asr, ServiceRuntimeStatus {
            phase: RuntimePhase::ModelReady,
            active_model: Some(LoadedModel { plugin_id: model.model_id.clone(), asset_revision: model.source_key().map(str::to_owned) }),
            asr_capabilities: Some(AsrCapabilities { streaming: Some(AsrStreamingCapability { sample_rate_hz: 16000, max_packet_samples: 160000, max_utterance_samples: 4800000 }) }),
            ..Default::default()
        });
        if sandbox {
            let selection = ChatSelection { character: neuromita::character::CharacterId::Crazy, revision: 1 };
            self.selection = Some(selection);
            self.asr_ui.session.phase = neuromita::audio::controller::SpeechSessionPhase::Listening;
            self.asr_ui.partial = Some(neuromita::audio::transcript_bridge::RoutedPartial { ticket: uuid::Uuid::new_v4(), character: selection.character, selection_revision: selection.revision, text: "Привет, Мита! Сегодня я хотел рассказать тебе…".into() });
            self.navigate(Page::Sandbox);
        } else {
            self.navigate(Page::Settings);
            self.select_settings_tab(super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Asr));
        }
    }

    pub(super) fn start_services(&mut self) {
        if self.runtime.is_some() || self.preview || self.onboarding.requires_consent {
            return;
        }
        let (Some(config), Some(handle)) = (&self.config, &self.handle) else {
            return;
        };
        let h = handle.clone();
        match DesktopRuntime::spawn(config.data.clone(), config.model.clone(), move |event| {
            if let Some(event) = UiUpdate::project(event) {
                h.update_if(move |s, tx| s.apply_rendered(event,tx));
            }
        }) {
            Ok(owner) => self.runtime = Some(owner),
            Err(e) => self.connection = Connection::Failed(e.to_string()),
        }
        let h = handle.clone();
        match LauncherController::start(config.launcher.clone(), move |event| {
            h.update(move |s, _| s.launcher = Some(event))
        }) {
            Ok(owner) => self.launcher_owner = Some(owner),
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(super) fn resource_handle(&self)->Option<AppHandle<State>>{self.handle.clone()}
    pub(super) fn bind_resources(&mut self,log:std::path::PathBuf){
        if let (Some(config),Some(handle))=(&self.config,self.handle.clone()){
            self.resources.bind(config.launcher.install_root.join("Gallery"),log,handle);
            self.refresh_resource(self.page);
        }
    }
    pub fn t(&self, text: LocalizedText) -> String {
        self.catalog
            .resolve(&self.locale, &text)
            .unwrap_or_else(|e| {
                tracing::warn!(id=text.id(),error=%e,"Rune localization fallback");
                text.source().to_owned()
            })
    }
    fn close_settings_popups(&mut self) {
        self.standard_ui.update_review=None;
        self.standard_ui.dataset_clear=false;
        self.standard_ui.dataset_browser=None;
        self.standard_ui.camera_combo.close();
        self.standard_ui.embedding_combo.close();
        self.standard_ui.reranker_combo.close();
        self.engine_ui.close_confirmation();
        self.api_cancel_check();
        self.asr_ui.close_popups();
        self.api_ui.close_popups();
        self.characters_ui.close_popups();
        self.voice_ui.profile_combo.close();
        self.voice_ui.model_combo.close();
        self.voice_ui.character_hover = None;
    }
    pub fn select_settings_tab(&mut self, tab: super::settings_state::Tab) {
        self.close_settings_popups();
        self.settings_ui.navigate(tab);
        if tab==super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Characters) {self.characters_enter();}
        if tab==super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Datasets) {self.refresh_dataset();}
        if tab==super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Games) {self.beat_cache(false);}
    }
    pub fn navigate(&mut self, page: Page) {
        if self.page == Page::AiHub && page != Page::AiHub {
            self.hub.detail_menu = None;
            self.hub.confirmation = None;
            if let Some(recipe) = &mut self.hub.recipe { recipe.review_auto_open = false; }
            self.hub_finish_recipe_models();
        }
        if self.page == Page::Sandbox && page != Page::Sandbox {
            self.sandbox_ui.attach_menu_open = false;
            self.sandbox_ui.character_menu = false;
            self.sandbox_ui.inspector_open = false;
            self.sandbox_ui.messages.menu = None;
            self.sandbox_ui.messages.edit = None;
            self.sandbox_ui.messages.image = None;
            self.sandbox_ui.messages.thumbnails = Default::default();
            self.sandbox_decide_change(false);
            self.sandbox_ui.diagnostics = Default::default();
        }
        if self.page == Page::Settings && page != Page::Settings {
            self.close_settings_popups();
            self.settings_ui.navigate(self.settings_ui.tab);
        }
        if self.page != Page::AiHub && page == Page::AiHub && !self.preview
            && let Some(runtime) = &self.runtime
            && let Err(error) = runtime.commands.try_send(Command::CheckWorkerUpdates { explicit: false })
        {
            tracing::warn!(%error, "could not queue worker release check");
        }
        let enter = self.page != Page::Settings && page == Page::Settings;
        self.page = page;
        self.menu = false;
        self.refresh_resource(page);
        if enter && self.settings_ui.tab == super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Datasets) {self.refresh_dataset();}
        if enter && self.settings_ui.tab == super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Games) {self.beat_cache(false);}
        if enter && self.settings_ui.tab == super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Characters) {
            self.characters_enter();
        }
    }
    pub fn dispatch(&mut self, command: Command) -> bool {
        self.error = None;
        match self
            .runtime
            .as_ref()
            .map(|owner| owner.commands.try_send(command))
        {
            Some(Ok(())) => true,
            Some(Err(e)) => {
                self.error = Some(e.to_string());
                false
            }
            None => {
                self.error = Some(self.t(strings::core_unavailable()));
                false
            }
        }
    }
    pub(super) fn queue_thumbnail(&mut self) {
        if self.page != Page::Sandbox || !self.sandbox_live() { return; }
        let Some(snapshot) = &self.conversation else { return; };
        let fence = neuromita::request::TimelineFence { at:snapshot.at, selection:snapshot.selection };
        let origin = self.origin().expect("live sandbox");
        let Some(key) = self.sandbox_ui.messages.thumbnails.next() else { return; };
        let ticket = uuid::Uuid::new_v4();
        let command = Command::ReadMessageImage(origin,fence,key.event,key.part,ticket);
        if self.runtime.as_ref().is_some_and(|owner| owner.commands.try_send(command).is_ok()) {
            self.sandbox_ui.messages.thumbnails.begin(ticket,fence,key);
        }
    }

    pub fn change_language(&mut self, locale: LocaleId) {
        if self.locale == locale
            || self.pending_language.is_some()
            || self.settings_ui.pending.is_some()
            || !self.catalog.contains_locale(&locale)
        {
            return;
        }
        if self.preview || self.onboarding.requires_consent {
            self.locale = locale;
            return;
        }
        if self.dispatch(Command::SetInterfaceLanguage(Language::from_locale(
            locale.clone(),
        ))) {
            self.pending_language = Some(locale);
        }
    }
    pub fn accept_consent(&mut self) {
        let Some(config) = &self.config else {
            return;
        };
        let code = if self.locale.as_str() == "ru" {
            "ru"
        } else {
            "en"
        };
        match onboarding::accept(&config.data, code) {
            Ok(()) => match onboarding::startup_state(&config.data) {
                Ok(v) => {
                    self.onboarding = v;
                    self.start_services();
                }
                Err(e) => self.error = Some(e.to_string()),
            },
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(super) fn guide_index(&self) -> usize {
        usize::from(self.manual_guide_page.unwrap_or(self.onboarding.guide_page))
    }
    pub(super) fn guide_code(&self) -> &'static str {
        if self.guide_language.unwrap_or(self.locale.as_str() == "ru") { "ru" } else { "en" }
    }
    pub(super) fn guide_select_language(&mut self, russian: bool) {
        self.guide_language = Some(russian);
    }
    pub(super) fn open_guide(&mut self) {
        if self.onboarding.requires_consent || self.onboarding.requires_guide || self.guide_pending || self.guide_window.is_none() { return; }
        if let Some(window) = &self.guide_window {
            if self.manual_guide_page.is_some() && window.is_visible() { window.focus(); return; }
        }
        if let Some(settings) = &self.settings {
            self.onboarding.guide_level = settings.values.onboarding.guide_level;
        }
        self.manual_guide_generation = self.manual_guide_generation.wrapping_add(1);
        self.manual_guide_page = Some(0);
        self.guide_language = None;
        self.sync_guide_window();
        if let Some(window) = &self.guide_window { window.open(); }
    }
    pub(super) fn guide_select_page(&mut self, page: usize) {
        if self.guide_pending || page >= onboarding::guide::count(self.onboarding.guide_level) { return; }
        if self.manual_guide_page.is_some() {
            self.manual_guide_page = Some(page as u8);
        } else {
            self.guide_change(GuideChange::Page(page as u8));
        }
    }
    pub(super) fn guide_close(&mut self) {
        if self.manual_guide_page.take().is_some() {
            self.guide_language = None;
            if let Some(window) = &self.guide_window { window.hide(); }
        } else if self.onboarding.requires_guide && !self.guide_pending {
            self.guide_change(GuideChange::Complete);
        }
    }
    pub(super) fn guide_action(&mut self, action: super::pages::onboarding::GuideAction) {
        use super::pages::onboarding::GuideAction;
        match action {
            GuideAction::Page(page) => self.guide_select_page(page),
            GuideAction::Level(level) if level != self.onboarding.guide_level => self.guide_change(GuideChange::Level(level)),
            GuideAction::Level(_) => {},
            GuideAction::Language(russian) => self.guide_select_language(russian),
            GuideAction::Close => self.guide_close(),
            GuideAction::Open(target) => {
                if self.manual_guide_page.is_some() && !self.guide_pending && target.available(self) {
                    let (page, tab) = target.destination();
                    self.navigate(page);
                    if self.page == page {
                        if let Some(tab) = tab { self.select_settings_tab(tab); }
                        if let Some(main) = &self.handle { main.focus(); }
                    }
                }
            }
        }
        self.sync_guide_window();
    }
    pub(super) fn guide_window_action(&mut self, generation: u64, action: super::pages::onboarding::GuideAction) {
        if self.manual_guide_generation == generation && self.manual_guide_page.is_some() {
            self.guide_action(action);
        }
    }
    fn sync_guide_window(&self) {
        let Some(window) = &self.guide_window else { return; };
        if self.manual_guide_page.is_none() { return; }
        let snapshot = super::pages::onboarding::GuideSnapshot::from_state(self, true);
        let generation = self.manual_guide_generation;
        let logo = self.assets.logo.clone();
        window.update_if(move |window, _| window.project(generation, snapshot, logo));
    }
    pub fn guide_change(&mut self, change: GuideChange) {
        if self.guide_pending {
            return;
        }
        self.guide_request = self.guide_request.wrapping_add(1);
        if self.dispatch(Command::ChangeGuide {
            request_id: self.guide_request,
            change,
        }) {
            self.guide_pending = true;
        }
    }
    pub fn play_enabled(&self) -> bool {
        self.preview
            || self.launcher.as_ref().is_some_and(|l| {
                !l.busy
                    && !l.external_running
                    && (l.installed || matches!(l.state, OwnedProcessState::Running { .. }))
            })
    }
    pub fn running(&self) -> bool {
        self.launcher
            .as_ref()
            .is_some_and(|l| matches!(l.state, OwnedProcessState::Running { .. }))
    }
    pub fn launcher_command(&mut self, command: LauncherCommand) {
        self.menu = false;
        if self.preview {
            self.notice = Some(strings::preview_no_action());
            return;
        }
        if let Some(owner) = &self.launcher_owner {
            if let Err(e) = owner.submit(command) {
                self.error = Some(e);
            } else {
                self.notice = Some(strings::launcher_game_queued());
            }
        }
    }
    pub fn origin(&self) -> Option<ChatOrigin> {
        self.selection.map(|s| ChatOrigin {
            character: s.character,
            selection_revision: s.revision,
        })
    }
    fn accepts(&self, o: ChatOrigin) -> bool {
        self.origin() == Some(o)
    }
    pub fn send_draft(&mut self) {
        self.submit_message();
    }
    pub fn draft_changed(&mut self) {
        if let Some(o) = self.origin() {
            let ticket = self.sandbox_ui.draft_sync.begin();
            if !self.dispatch(Command::EditDraft(o, ticket, self.draft.text.clone())) {
                self.sandbox_ui.draft_sync.reject(ticket);
            }
        }
    }
    fn apply_rendered(&mut self, event: UiUpdate, tx: &mut rune::Tx) -> bool {
        let event=match event {
            UiUpdate::NativeUpdatePrepared(ticket,result) => {
                if self.standard_ui.update_ticket!=Some(ticket){return false;}
                self.standard_ui.update_ticket=None;
                match result {
                    Ok(prepared) if self.engine_live() => match prepared.schedule(){
                        Ok(_) => tx.quit(),
                        Err(error) => self.standard_ui.update_error=Some(error.to_string()),
                    },
                    Ok(_) => self.standard_ui.update_error=Some("Core is no longer available".into()),
                    Err(error) => self.standard_ui.update_error=Some(error),
                }
                return true;
            },
            event=>event,
        };
        let animate=match &event {
            UiUpdate::Conversation(o,next) if self.page==Page::Sandbox && self.accepts(*o) => self.conversation.as_ref().is_some_and(|old| {
                let before = super::pages::sandbox::streaming_content(old);
                let after = super::pages::sandbox::streaming_content(next);
                let roster_changed = old.character != next.character
                    || old.group.as_ref().map(|group| group.roster) != next.group.as_ref().map(|group| group.roster);
                let same_history = old.selection.branch_id == next.selection.branch_id
                    && old.selection.generation == next.selection.generation;
                (roster_changed && same_history && !old.messages.is_empty()) || (old.selection==next.selection && ((after.is_some() && before != after) || old.messages.last().map(|m|m.event_id)!=next.messages.last().map(|m|m.event_id) ||
                    old.requests.requests.iter().rev().find(|r|r.metadata.character_id==old.character).map(|r|(r.metadata.id,r.snapshot.is_resolved()))!=next.requests.requests.iter().rev().find(|r|r.metadata.character_id==next.character).map(|r|(r.metadata.id,r.snapshot.is_resolved()))))
            }),
            _=>false,
        };
        let refresh_guide = matches!(&event, UiUpdate::Settings(_) | UiUpdate::GuideSaved(..) | UiUpdate::GuideError(..));
        let changed=self.apply(event);
        if changed { self.sync_game_windows(); }
        if changed && refresh_guide { self.sync_guide_window(); }
        if changed&&animate {tx.animated();}
        changed
    }

    fn apply(&mut self, update: UiUpdate) -> bool {
        match update {
            UiUpdate::Connecting => self.connection = Connection::Connecting,
            UiUpdate::Connected(addr) => self.connection = Connection::Connected(addr),
            UiUpdate::GameLinkSessions(v) => { if self.game_sessions==v {return false;} self.game_sessions=v; },
            UiUpdate::Stopped => {
                self.game_sessions=None;
                let error = self.t(strings::core_stopped());
                self.standard_ui.interrupted(&error);
                self.settings_ui.interrupted();
                self.engine_ui.interrupted(&error);
                self.api_ui.interrupted();
                self.characters_ui.interrupted();
                self.sandbox_ui.interrupted();
                if !matches!(self.connection, Connection::Failed(_)) {
                    self.connection = Connection::Stopped;
                }
            }
            UiUpdate::Failed(e) => {
                self.game_sessions=None;
                self.standard_ui.interrupted(&e);
                self.engine_ui.interrupted(&e);
                self.api_ui.interrupted();
                self.characters_ui.interrupted();
                self.sandbox_ui.interrupted();
                self.settings_ui.interrupted();
                self.connection = Connection::Failed(e);
            }
            UiUpdate::Error(e) => self.error = Some(e),
            UiUpdate::LanguageError(e) => {
                self.error = Some(e);
                self.pending_language = None;
            }
            UiUpdate::Language(v) => {
                self.locale = v.locale();
                self.explicit_language = false;
                self.pending_language = None;
            }
            UiUpdate::PresetChecked(ticket, result) => self.api_ui.finish_check(ticket, result),
            UiUpdate::CharacterProfileError(character,error)=>self.characters_ui.failed(character,error),
            UiUpdate::CharacterDebug(character,fields,error)=>return self.characters_ui.debug_result(character,fields,error),
            UiUpdate::CharacterMemory(ticket,character,result)=>return self.character_memory_result(ticket,character,result),
            UiUpdate::CharacterInspector(ticket,character,result)=>return self.inspector_result(ticket,character,result),
            UiUpdate::BeatProgress(ticket,summary)=>{
                if self.standard_ui.beat_ticket!=Some(ticket)||!self.standard_ui.beat_indexing{return false;}
                self.standard_ui.beat_progress=Some(summary);
            },
            UiUpdate::BeatFinished(ticket,result,view)=>{
                if self.standard_ui.beat_ticket!=Some(ticket){return false;}
                let ui=&mut self.standard_ui;
                ui.beat_ticket=None;ui.beat_indexing=false;ui.beat_cancelling=false;
                if let Some(result)=result {if let Ok(summary)=&result{ui.beat_progress=Some(*summary);}ui.beat_result=Some(result);}
                ui.beat_view=Some(view);
            },
            UiUpdate::MemoryRecall(ticket,result)=>return self.character_memory_recall_result(ticket,result),
            UiUpdate::GraphCapability(available)=>self.characters_ui.graph_reindex=available,
            UiUpdate::CharacterHistoryAction(ticket,character,result)=>return self.character_history_action_result(ticket,character,result),
            UiUpdate::CharacterHistory(ticket,character,result)=>return self.characters_ui.history_result(ticket,character,result),
            UiUpdate::PresetEditor(ticket, result) => {
                let next = self.api_ui.complete(ticket, result);
                if let Some(target) = next { self.api_request_target(target); }
            }
            UiUpdate::Settings(update) => {
                let crate::desktop_common::administration::AdministrationSnapshot { settings: v, presets, prompt_sets } = *update;
                let characters_changed = self.characters_ui.observe(&v,prompt_sets);
                let preset_changed = self.api_ui.observe(presets, Some(v.values.presets.active));
                if !self.explicit_language && self.pending_language.is_none() {
                    let locale = v.values.interface.language.locale();
                    if self.catalog.contains_locale(&locale) {
                        self.locale = locale;
                    }
                }
                if self.settings.as_ref().is_some_and(|s| {
                    s.revision == v.revision
                        && s.persisted_revision == v.persisted_revision
                        && s.closed == v.closed
                        && s.persistence == v.persistence
                }) {
                    return preset_changed || characters_changed;
                }
                let old_tab = self.settings_ui.tab;
                let durable = v.persisted_revision.is_some_and(|r|r>=v.revision);
                self.settings_ui.observe(&v.values,durable);
                self.standard_ui.observe(&v.values);
                if old_tab != self.settings_ui.tab {
                    self.close_settings_popups();
                }
                self.voice_ui.observe(&v.values.speech.tts);
                self.asr_ui.observe(&v.values.speech.asr);
                self.settings = Some(v);
            }
            UiUpdate::Mcp(v)=>self.standard_ui.mcp_status=Some(v),
            UiUpdate::SeaBattle(id, explicit, result) => {
                let ui = &mut self.standard_ui.sea_battle;
                if ui.character != Some(id) { return false; }
                if explicit { ui.pending = false; }
                match result {
                    Ok((view, warning)) => {
                        if !explicit && ui.view.as_ref() == Some(&view) { return false; }
                        ui.view = Some(view);
                        if explicit { ui.error = warning; }
                    }
                    Err(error) => { if explicit { ui.error = Some(error); } else { return false; } }
                }
            },
            UiUpdate::Chess(v)=>{let ui=&mut self.standard_ui.chess;ui.pending=false;ui.selected=None;match v{Ok(game)=>{ui.game=game;ui.error=None;},Err(e)=>ui.error=Some(e)}},
            UiUpdate::NativeUpdateChecked(v)=>{self.standard_ui.checking_update=false;self.standard_ui.update=Some(v);},
            UiUpdate::NativeUpdateDownloaded(v)=>{self.standard_ui.downloading_update=false;self.standard_ui.update_review=None;self.standard_ui.download=Some(v);},
            UiUpdate::NativeUpdatePrepared(..)=>return false,
            UiUpdate::Dataset(v)=>{self.standard_ui.dataset_busy=false;self.standard_ui.dataset_clear=false;if let Ok(view)=&v{self.standard_ui.dataset_draft.observe(view);}self.standard_ui.dataset=Some(v);},
            UiUpdate::DatasetExported(v)=>{self.standard_ui.dataset_busy=false;self.standard_ui.dataset_export=Some(v);},
            UiUpdate::Releases(v) => {
                if Arc::ptr_eq(&self.releases, &v) {
                    return false;
                }
                self.releases = v;
            }
            UiUpdate::Inventory(v) => {
                self.hub.replace_catalog(&v);
                self.inventory = Some(v);
                self.worker_catalog_error = None;
            }
            UiUpdate::WorkerCatalogError(error) => {
                self.worker_catalog_error = Some(error.clone());
                self.hub.error = Some(error);
            }
            UiUpdate::VoiceInventory(result) => {
                self.voice_inventory = Some(result);
            }
            UiUpdate::HubWorker(v) => self.hub_worker_result(v),
            UiUpdate::VoiceSet(v) => self.hub.voice_set_result(v),
            UiUpdate::HubDownload(summary, percent, active) => {
                self.hub.download = Some((summary, percent, active))
            }
            UiUpdate::HubSpeech(selector, result) => {
                self.settings_ui.finish_speech_selection(&selector);
                if let Err(e) = &result {
                    self.error = Some(e.clone());
                }
                self.hub.speech_result(&selector, result);
            }
            UiUpdate::HubError(e) => {
                self.hub.error = Some(e);
            }
            UiUpdate::AdminSaved => {
                if self.hub.pending == Some(super::hub_state::Pending::RvcSelection) {
                    self.hub.pending = None;
                    self.hub.notice = Some(strings::hub_saved());
                }
            }
            UiUpdate::AdminError(e) => {
                self.settings_ui.failed();
                if let Some(v)=&self.settings {self.standard_ui.reload_numbers(&v.values);}
                if self.hub.pending == Some(super::hub_state::Pending::RvcSelection) {
                    self.hub.pending = None;
                    self.hub.error = Some(e.clone());
                }
                self.error = Some(e);
            }
            UiUpdate::TelegramAuth(phase, status) => {
                self.voice_ui.telegram_phase = phase;
                self.voice_ui.telegram_status = status;
            }
            UiUpdate::RemoteVoices(v) => self.voice_ui.observe_remote(v),
            UiUpdate::RemoteVoiceState(status, busy) => {
                self.voice_ui.remote_status = status;
                self.voice_ui.remote_busy = busy;
                self.voice_ui.remote_pending = false;
            }
            UiUpdate::SpeechDevices(v) => {
                if self.asr_ui.devices == v {
                    return false;
                }
                self.asr_ui.devices = v;
            }
            UiUpdate::SpeechSession(v) => {
                if self.asr_ui.session == v {
                    return false;
                }
                if v.phase != neuromita::audio::controller::SpeechSessionPhase::Listening { self.asr_ui.partial = None; }
                self.asr_ui.session = v;
            }
            UiUpdate::Microphone(v) => {
                if self.asr_ui.monitor == v {
                    return false;
                }
                self.asr_ui.monitor = v;
            }
            UiUpdate::RuntimeStatus(v) => {
                if v == self.runtime_status && self.engine_ui.runtime_observed {
                    return false;
                }
                self.engine_ui.runtime_observed = true;
                self.runtime_status = v;
            }
            UiUpdate::Hardware(v) => self.engine_ui.observe_hardware(v),
            UiUpdate::RuntimeCleaned(v) => {
                if !matches!(self.engine_ui.maintenance, super::engine_state::Maintenance::Running) { return false; }
                self.engine_ui.maintenance = super::engine_state::Maintenance::Finished(v);
            }
            UiUpdate::Selection(v) => {
                if self.selection == Some(v) {
                    return false;
                }
                self.sandbox_ui.selection_changed();
                self.asr_ui.partial = None;
                self.asr_ui.review = None;
                self.selection = Some(v);
                self.draft.replace_text("");
            }
            UiUpdate::Conversation(o, v) => {
                if !self.accepts(o) {
                    return false;
                }
                let ui = &mut self.sandbox_ui;
                ui.scope_pending=false;
                let reset = ui.history.observe(v.selection,v.messages.len(),ui.chat_at_bottom);
                if reset { ui.chat_at_bottom = true; }
                ui.messages.observe(&v.messages, reset, neuromita::request::TimelineFence{at:v.at,selection:v.selection});
                self.conversation = Some(v);
            }
            UiUpdate::SpeechPartial(v) => {
                let v = v.filter(|p| self.origin() == Some(ChatOrigin { character: p.character, selection_revision: p.selection_revision }));
                if self.asr_ui.partial == v { return false; }
                self.asr_ui.partial = v;
            }
            UiUpdate::SpeechReview(value) => {
                if value.as_ref().is_some_and(|r| self.selection != Some(r.selection)) {
                    return false;
                }
                if self.asr_ui.review.as_ref().map(|r| r.revision) == value.as_ref().map(|r| r.revision) {
                    return false;
                }
                self.asr_ui.review = value.map(|r| super::asr_state::ReviewEdit {
                    revision: r.revision, text: rune::TextEdit::new(r.text), pending: false,
                });
            }
            UiUpdate::SpeechReviewResolved(origin, revision, result) => {
                if !self.accepts(origin) { return false; }
                let Some(review) = self.asr_ui.review.as_mut().filter(|r| r.revision == revision) else { return false; };
                match result {
                    Ok(()) => self.asr_ui.review = None,
                    Err(error) => {
                        review.pending = false;
                        self.error = Some(error);
                    }
                }
            }
            UiUpdate::Draft(v) => {
                if Some(v.selection) != self.selection { return false; }
                let Some(text) = self.sandbox_ui.draft_sync.observe(v) else { return false; };
                if self.draft.text == text { return false; }
                self.draft.replace_text(text);
            }
            UiUpdate::DraftEdited(o, ticket, result) => {
                if !self.accepts(o) || !self.sandbox_ui.draft_sync.awaiting(ticket) { return false; }
                match result {
                    Ok(v) if Some(v.selection) == self.selection => {
                        if let Some(text) = self.sandbox_ui.draft_sync.acknowledge(ticket,v) {
                            if self.draft.text != text { self.draft.replace_text(text); }
                        }
                    }
                    Ok(_) => {
                        self.sandbox_ui.draft_sync.reject(ticket);
                        self.error = Some("Draft acknowledgement belongs to another selection".into());
                    }
                    Err(error) => {
                        self.sandbox_ui.draft_sync.reject(ticket);
                        self.error = Some(error);
                    }
                }
            }
            UiUpdate::Sent(o, v) => {
                if !self.accepts(o) || !self.sandbox_ui.ack_sent(o, &v) {
                    return false;
                }
                if self.draft.text == v { self.draft.replace_text(""); }
            }
            UiUpdate::FileAttached(o, text, path) => {
                if !self.accepts(o) || !self.sandbox_ui.ack_file(o, &text, &path) {
                    return false;
                }
                if self.draft.text == text { self.draft.replace_text(""); }
            }
            UiUpdate::MessageImage(o,ticket,result) => {
                if !self.accepts(o) || !self.sandbox_image_result(ticket,result) { return false; }
            }
            UiUpdate::Capture(v) => {
                let origin = self.origin();
                self.sandbox_ui.observe_capture(v, origin);
            }
            UiUpdate::ChatError(o, e) => {
                if !self.accepts(o) { return false; }
                self.sandbox_ui.roster_pending=None;
                self.sandbox_ui.message_failed(o);
                self.error = Some(e);
            }
            UiUpdate::ConversationConfirmation(o, value) => {
                if !self.accepts(o) { return false; }
                self.sandbox_ui.observe_confirmation(o, value);
            }
            UiUpdate::ConversationDiagnostics(o, ticket, view) => {
                if !self.accepts(o) || self.page != Page::Sandbox { return false; }
                return self.sandbox_ui.diagnostics.observe(ticket, view);
            }
            UiUpdate::ConversationError(o, e) => {
                if !self.accepts(o) { return false; }
                self.sandbox_ui.observe_change_error(o);
                self.error = Some(e);
            }
            UiUpdate::GuideSaved(id, change) => {
                if id != self.guide_request {
                    return false;
                }
                self.guide_pending = false;
                match change {
                    GuideChange::Page(p) => self.onboarding.guide_page = p,
                    GuideChange::Level(l) => {
                        if let Some(page) = self.manual_guide_page.as_mut() {
                            *page = onboarding::guide::remap_index(self.onboarding.guide_level, usize::from(*page), l) as u8;
                        }
                        self.onboarding.guide_level = l;
                        self.onboarding.guide_page = 0;
                    }
                    GuideChange::Complete => {
                        self.onboarding.requires_guide = false;
                        self.guide_language = None;
                    }
                    GuideChange::MarkIncomplete => {
                        self.manual_guide_page = None;
                        if let Some(window) = &self.guide_window { window.hide(); }
                        self.onboarding.requires_guide = true;
                    }
                    GuideChange::Language(l) => self.locale = l.locale(),
                }
            }
            UiUpdate::GuideError(id, e) => {
                if id != self.guide_request {
                    return false;
                }
                self.guide_pending = false;
                self.error = Some(e);
            }
        }
        self.queue_thumbnail();
        true
    }
}
impl Drop for State {
    fn drop(&mut self) {
        if let Some(mut owner) = self.launcher_owner.take() {
            if let Err(e) = owner.shutdown() {
                tracing::warn!(error=%e,"launcher shutdown failed");
            }
        }
        drop(self.runtime.take());
    }
}

#[cfg(test)]
mod api_acceptance {
    use super::*;
    use crate::desktop_common::runtime::DesktopRuntime;
    use std::{io::{Read, Write}, net::TcpListener, sync::mpsc, time::{Duration, Instant}};
    use rune::{Env, Runtime};

    static DESKTOP_ACCEPTANCE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct Profile(std::path::PathBuf);
    impl Drop for Profile { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[track_caller]
    fn wait_for(rt: &mut Runtime<State>, rx: &mpsc::Receiver<Update>, ready: impl Fn(&State) -> bool) {
        let caller=std::panic::Location::caller();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ready(&rt.state) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let update = rx.recv_timeout(remaining).unwrap_or_else(|e| panic!("desktop acceptance at {caller}: {e}; state error {:?}", rt.state.error));
            if let Some(update) = UiUpdate::project(update) { rt.update_if(|s, tx| s.apply_rendered(update,tx)); }
            if let Connection::Failed(e) = &rt.state.connection { panic!("desktop startup failed: {e}"); }
        }
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
    }

    fn tap(rt: &mut Runtime<State>, key: &str) {
        let (x,y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x,y); rt.pointer_up(x,y);
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
    }

    #[test]
    fn desktop_publishes_settings_before_worker_catalog() {
        let _exclusive = DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e| e.into_inner());
        let profile = Profile(std::env::temp_dir().join(format!(
            "neuromita-settings-before-catalog-{}", uuid::Uuid::new_v4()
        )));
        let (send, receive) = mpsc::channel();
        let _runtime = DesktopRuntime::spawn(profile.0.clone(), None, move |update| {
            let _ = send.send(update);
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut settings_received = false;
        loop {
            match receive.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap() {
                Update::Administration(_) => settings_received = true,
                Update::IndexedCatalog(_) => {
                    assert!(settings_received, "worker verification delayed the first settings snapshot");
                    break;
                }
                Update::Error(error) => panic!("desktop startup failed: {error}"),
                _ => {}
            }
        }
    }

    #[test]
    fn model_and_voice_pickers_load_independently() {
        use super::super::settings_state::Tab;
        use neuromita::settings::SettingsArea;

        let mut state = State::fixture();
        let settings = super::super::settings_state::fixture();
        state.preview = false;
        state.connection = Connection::Connected("fixture".into());
        state.standard_ui.observe(&settings.values);
        state.settings = Some(settings);
        state.page = Page::Settings;
        state.select_settings_tab(Tab::Section(SettingsArea::Voice));
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.016);
        assert!(rt.find("settings-tts-model-value-trigger-loader").is_some());
        assert!(rt.find("settings-voice-set-value-trigger-loader").is_some());

        rt.update_if(|state, _| state.apply(UiUpdate::VoiceInventory(Ok(Box::default()))));
        rt.frame(0.016);
        assert!(rt.find("settings-voice-set-value-trigger-loader").is_none());
        assert!(rt.find("settings-tts-model-value-trigger-loader").is_some());

        rt.update_if(|state, _| {
            state.select_settings_tab(Tab::Section(SettingsArea::Asr));
            true
        });
        rt.frame(0.016);
        assert!(rt.find("settings-asr-model-value-trigger-loader").is_some());

        rt.update_if(|state, _| {
            state.select_settings_tab(Tab::Section(SettingsArea::Models));
            true
        });
        rt.frame(0.016);
        assert!(rt.find("settings-rag-embedding-value-trigger-loader").is_some());
        assert!(rt.find("settings-rag-reranker-value-trigger-loader").is_some());
        rt.update_if(|state, _| state.apply(UiUpdate::Inventory(Box::default())));
        rt.frame(0.016);
        assert!(rt.find("settings-rag-embedding-value-trigger-loader").is_none());
        assert!(rt.find("settings-rag-reranker-value-trigger-loader").is_none());
    }

    #[test]
    fn navigation_dissolves_while_the_settings_header_stays_opaque() {
        let mut rt = Runtime::new(State::fixture(), super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
        let (x, y) = rt.find("nav-settings").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        rt.frame(0.080);
        let incoming = rt.presented("active-page-settings").unwrap().1;
        let outgoing = rt.presented("active-page-home").unwrap().1;
        assert!(incoming > 0.0 && incoming < 1.0);
        assert!((incoming + outgoing - 1.0).abs() < 0.01);
        for _ in 0..15 {
            rt.frame(0.016);
        }
        let (x, y) = rt.find("settings-tab-language").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        rt.frame(0.080);
        let incoming = rt.presented("settings-section-language").unwrap().1;
        let outgoing = rt.presented("settings-section-general").unwrap().1;
        assert!(incoming > 0.0 && incoming < 1.0);
        assert!((incoming + outgoing - 1.0).abs() < 0.01);
        assert_eq!(rt.presented("settings-section-heading").unwrap().1, 1.0);
        for _ in 0..15 {
            rt.frame(0.016);
        }

        let (x, y) = rt.find("nav-sandbox").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        rt.frame(0.080);
        let incoming = rt.presented("active-page-sandbox").unwrap().1;
        let outgoing = rt.presented("active-page-settings").unwrap().1;
        assert!(incoming > 0.0 && incoming < 1.0);
        assert!((incoming + outgoing - 1.0).abs() < 0.01);
        assert_eq!(rt.presented("nav-home").unwrap().1, 1.0);
    }

    #[test]
    fn scrolling_cloud_voice_reuses_the_view_until_capacity_changes() {
        use std::cell::Cell;
        thread_local! { static VIEWS: Cell<usize> = const { Cell::new(0) }; }
        let mut state = State::fixture();
        let mut settings = super::super::settings_state::fixture();
        Arc::make_mut(&mut settings).values.speech.tts.backend = neuromita::settings::TtsBackend::Api;
        state.settings = Some(settings);
        state.navigate(Page::Settings);
        state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Voice));
        let mut rt = Runtime::new(state, |state, cx| {
            VIEWS.set(VIEWS.get() + 1);
            super::super::view(state, cx)
        }, (1120.0, 680.0), Env::new(true, 1.0));
        rt.check_live_only(false);
        for _ in 0..10 { rt.frame(1.0 / 120.0); }
        let viewport = rt.presented("settings-scroll-voice").unwrap().0;
        let initial_y = rt.presented("settings-cloud-characters").unwrap().0[1];
        let views = VIEWS.get();
        for _ in 0..16 {
            rt.wheel(viewport[0] + 30.0, viewport[1] + 20.0, -5.0);
            rt.frame(1.0 / 120.0);
        }
        assert!(rt.presented("settings-cloud-characters").unwrap().0[1] < initial_y);
        assert_eq!(VIEWS.get(), views, "scrolling vertically must reuse the view");
        let previous_slots = rt.state.voice_ui.character_slots;
        rt.set_viewport((1920.0, 680.0), 1.0);
        for _ in 0..10 { rt.frame(1.0 / 120.0); }
        assert_ne!(rt.state.voice_ui.character_slots, previous_slots);
    }

    #[test]
    fn settings_tabs_center_when_they_fit_and_scroll_with_a_mouse_wheel() {
        let mut state = State::fixture();
        state.navigate(Page::Settings);
        let mut rt = Runtime::new(state, super::super::view, (1800.0, 900.0), Env::new(true, 1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
        let viewport = rt.presented("settings-tab-viewport").unwrap().0;
        let first = rt.presented("settings-tab-general").unwrap().0;
        let last = rt.presented("settings-tab-mcp").unwrap().0;
        assert!((first[0] + last[0] + last[2] - 2.0 * viewport[0] - viewport[2]).abs() < 2.0);

        rt.set_viewport((920.0, 680.0), 1.0);
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
        let (x, y) = rt.find("settings-tab-viewport").unwrap();
        assert!(rt.state.settings_ui.tab_scroll.get().max[0] > 0.0);
        rt.wheel_event(rune::WheelEvent::new(0.0, 120.0).at(x, y));
        rt.frame(0.016);
        rt.frame(0.016);
        assert!(rt.state.settings_ui.tab_scroll.get().offset[0] > 0.0);
        let mut values=neuromita::settings::AppSettings::initial_profile();
        values.interface.visibility.set_visible(neuromita::settings::SettingsArea::Datasets,false);
        assert!(super::super::settings_state::Tab::Mcp.visible(Some(&values)));
    }

    fn open(profile: &Profile) -> (Runtime<State>, mpsc::Receiver<Update>) {
        open_with_capture(profile, neuromita::video_capture::VideoCapture::for_desktop(&profile.0))
    }

    fn open_with_capture(profile: &Profile, capture: Option<neuromita::video_capture::VideoCapture>) -> (Runtime<State>, mpsc::Receiver<Update>) {
        let (tx,rx) = mpsc::channel();
        let mut state = State::fixture();
        state.preview = false;
        state.runtime = Some(DesktopRuntime::spawn_with_capture(profile.0.clone(),None,capture,move |u| { let _ = tx.send(u); }).unwrap());
        state.navigate(Page::Settings);
        state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Api));
        let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        wait_for(&mut rt,&rx,|s| matches!(s.connection,Connection::Connected(_)) && s.api_ui.catalog.is_some());
        (rt,rx)
    }

    struct Screenshots {
        target: Option<(std::path::PathBuf, rune::render::Gpu, rune::render::Renderer)>,
    }

    impl Screenshots {
        fn new() -> Self {
            Self { target: std::env::var_os("NEUROMITA_TEST_CAPTURE_DIR").map(|dir| {
                use rune::render::{Gpu, Renderer, OFFSCREEN_FORMAT};
                let gpu = Gpu::headless();
                let renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
                (std::path::PathBuf::from(dir), gpu, renderer)
            }) }
        }
        fn capture<S: 'static>(&mut self, rt: &mut Runtime<S>, name: &str) {
            self.capture_at(rt,name,None);
        }
        fn capture_at<S: 'static>(&mut self, rt: &mut Runtime<S>, name: &str, focus: Option<&str>) {
            let Some((dir,gpu,renderer)) = &mut self.target else { return; };
            use rune::render::{Offscreen,write_png};
            for (w,h) in [(1440,900),(1120,680)] {
                rt.set_viewport((w as f32,h as f32),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
                if let Some(key)=focus { let key=key.to_owned(); rt.update_if(move|_,tx|{tx.scroll_into_view(&key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016); }
                for _ in 0..24 { rt.frame(0.05); }
                for key in ["memory-close","characters-history-close","inspector-close"] {
                    if let Some((r,_))=rt.presented(key) { assert!(r[1]>=0.0 && r[1]+r[3]<=h as f32, "footer {key} clipped: {r:?}"); }
                }
                let target=Offscreen::new(&gpu.device,w,h);
                renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,&target,rt);
                write_png(&dir.join(format!("rune-{name}-{w}x{h}.png")),w,h,&target.read(&gpu.device)).unwrap();
            }
            rt.set_viewport((1440.0,900.0),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        }
    }

    #[test]
    fn manual_guide_is_nonmodal_and_never_changes_onboarding_completion() {
        use super::super::{guide_window::GuideWindow, pages::onboarding::{GuideAction, GuideTarget, GuideSnapshot}, settings_state::Tab};
        use neuromita::settings::{GuideLevel, SettingsArea};
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-guide-native-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        onboarding::accept(&profile.0,"ru").unwrap();
        GuideChange::Complete.persist_offline(&profile.0).unwrap();
        let (mut rt, rx)=open(&profile);
        let mut host=rune::App::new(rune::AppSpec::new("Guide test host",(1440.0,900.0),State::fixture,super::super::view));
        let main=host.handle();
        let fonts:&'static [&'static [u8]]=&[include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf")];
        let window=GuideWindow::register(&mut host,main,fonts);
        rt.update_if(|s,_|{s.guide_window=Some(window);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"settings-guide");
        assert_eq!(rt.state.manual_guide_page,Some(0));
        assert!(!rt.state.onboarding.requires_guide);
        assert!(rt.find("guide-page").is_none());
        let ticket=rt.state.manual_guide_generation;
        let (sink,intents)=mpsc::channel();
        let mut guide=Runtime::new(GuideWindow::fixture(&rt.state,ticket,move|generation,action|{let _=sink.send((generation,action));}),super::super::guide_window::view,(1440.0,900.0),Env::new(true,1.0));
        guide.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        guide.frame(0.016);guide.settle_all();guide.frame(0.016);
        fn click(guide:&mut Runtime<GuideWindow>,key:&str){let(x,y)=guide.find(key).unwrap_or_else(||panic!("missing {key}"));guide.pointer_down(x,y);guide.pointer_up(x,y);guide.frame(0.016);guide.settle_all();guide.frame(0.016);}
        fn action(rt:&mut Runtime<State>,guide:&mut Runtime<GuideWindow>,generation:u64,action:GuideAction){
            rt.update_if(|s,_|{s.guide_window_action(generation,action);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            let snapshot=GuideSnapshot::from_state(&rt.state,true);let logo=rt.state.assets.logo.clone();
            guide.update_if(move|s,_|s.project(generation,snapshot,logo));guide.frame(0.016);guide.settle_all();guide.frame(0.016);
        }
        click(&mut guide,"guide-content-preset");
        let (generation,event)=intents.try_recv().unwrap();assert_eq!(event,GuideAction::Page(1));action(&mut rt,&mut guide,generation,event);
        click(&mut guide,"guide-level-2");let(generation,event)=intents.try_recv().unwrap();assert_eq!(event,GuideAction::Level(GuideLevel::Full));action(&mut rt,&mut guide,generation,event);
        wait_for(&mut rt,&rx,|s|!s.guide_pending&&s.onboarding.guide_level==GuideLevel::Full);
        let snapshot=GuideSnapshot::from_state(&rt.state,true);let logo=rt.state.assets.logo.clone();guide.update_if(move|s,_|s.project(ticket,snapshot,logo));guide.frame(0.016);guide.settle_all();guide.frame(0.016);
        assert_eq!(rt.state.manual_guide_page,Some(1));
        let mut screenshots=Screenshots::new();screenshots.capture(&mut guide,"guide-corrected-preset");
        click(&mut guide,"guide-open-0");let(generation,event)=intents.try_recv().unwrap();assert_eq!(event,GuideAction::Open(GuideTarget::Api));action(&mut rt,&mut guide,generation,event);
        assert_eq!(rt.state.page,Page::Settings);assert_eq!(rt.state.settings_ui.tab,Tab::Section(SettingsArea::Api));
        assert_eq!(rt.state.manual_guide_page,Some(1));assert!(!rt.state.onboarding.requires_guide);assert!(rt.find("guide-page").is_none());
        let locale=rt.state.locale.clone();click(&mut guide,"guide-language-en");let(generation,event)=intents.try_recv().unwrap();action(&mut rt,&mut guide,generation,event);
        assert_eq!(rt.state.guide_code(),"en");assert_eq!(rt.state.locale,locale);
        screenshots.capture(&mut guide,"guide-corrected-english");
        click(&mut guide,"guide-close");let(generation,event)=intents.try_recv().unwrap();action(&mut rt,&mut guide,generation,event);
        assert!(rt.state.manual_guide_page.is_none());assert!(!rt.state.onboarding.requires_guide);
        tap(&mut rt,"settings-guide");assert_eq!(rt.state.manual_guide_page,Some(0));assert_ne!(rt.state.manual_guide_generation,ticket);
        rt.update_if(|s,_|{s.guide_window_action(ticket,GuideAction::Close);true});assert_eq!(rt.state.manual_guide_page,Some(0));
        drop(guide);drop(rt);drop(rx);drop(host);
        let persisted=onboarding::startup_state(&profile.0).unwrap();assert!(!persisted.requires_guide);assert_eq!(persisted.guide_level,GuideLevel::Full);assert_eq!(persisted.guide_page,0);
    }

    #[test]
    fn sandbox_asr_review_layout_and_edited_button_dispatch() {
        let _exclusive = DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e| e.into_inner());
        use neuromita::audio::{controller::{SpeechSessionPhase, SpeechSessionSnapshot}, transcript_bridge::RoutedPartial};
        use neuromita::presentation::SpeechReview;

        let mut state = State::fixture();
        state.settings = Some(super::super::settings_state::fixture());
        assert!(!state.settings.as_ref().unwrap().values.speech.asr.confirm_streamed_text);
        state.preview_asr_streaming(false);
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        let mut shots = Screenshots::new();
        let scroll = |rt: &mut Runtime<State>| {
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            rt.update_if(|_, tx| { tx.scroll_into_view("settings-asr-confirm-streamed"); true });
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        };
        scroll(&mut rt);
        shots.capture_at(&mut rt, "asr-review-setting-off", Some("settings-asr-confirm-streamed"));
        scroll(&mut rt);
        tap(&mut rt, "settings-asr-confirm-streamed");
        assert!(rt.state.settings.as_ref().unwrap().values.speech.asr.confirm_streamed_text);
        let (owner, mut commands) = DesktopRuntime::test_channel();
        let selection = ChatSelection { character: neuromita::character::CharacterId::Crazy, revision: 1 };
        let origin = ChatOrigin { character: selection.character, selection_revision: selection.revision };
        rt.update_if(move |s, _| {
            s.preview = false;
            s.connection = Connection::Connected("127.0.0.1:12345".into());
            s.runtime = Some(owner);
            s.selection = Some(selection);
            s.navigate(Page::Sandbox);
            s.apply(UiUpdate::SpeechSession(SpeechSessionSnapshot { phase: SpeechSessionPhase::Listening, ..Default::default() }));
            s.apply(UiUpdate::SpeechPartial(Some(RoutedPartial {
                ticket: uuid::Uuid::new_v4(), character: origin.character, selection_revision: origin.selection_revision,
                text: "Привет, Мита! Сегодня я хотел рассказать тебе…".into(),
            })));
            true
        });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(rt.find("sandbox-asr-confirm").is_none());
        let outer = rt.presented("sandbox-asr-partial").unwrap().0;
        let composer = rt.presented("chat-composer").unwrap().0;
        assert!(outer[1] + outer[3] < composer[1] && (outer[2] - composer[2]).abs() < 1.0);
        shots.capture(&mut rt, "sandbox-asr-listening");
        rt.update_if(move |s, _| {
            s.apply(UiUpdate::SpeechPartial(None));
            s.apply(UiUpdate::SpeechReview(Some(SpeechReview {
                selection, revision: 23, text: "Привет, Мита! Сегодня я хотел рассказать тебе одну историю.".into(),
            })));
            s.apply(UiUpdate::SpeechSession(SpeechSessionSnapshot::default()));
            true
        });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(rt.find("sandbox-asr-partial").is_none());
        let input = "sandbox-asr-review-23";
        let input_rect = rt.presented(input).unwrap().0;
        let button_rect = rt.presented("sandbox-asr-confirm").unwrap().0;
        assert!(input_rect[0] + input_rect[2] <= button_rect[0]);
        shots.capture(&mut rt, "sandbox-asr-review-ready");
        tap(&mut rt, input);
        rt.key(rune::KeyEvent { key:rune::Key::Command('a'), mods:rune::Mods { cmd:true,..Default::default() } });
        rt.paste("Исправленный текст".to_owned());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt, "sandbox-asr-confirm");
        let confirm = std::iter::from_fn(|| commands.try_recv().ok()).find(|cmd| matches!(cmd, Command::ResolveSpeechReview(..)));
        assert!(matches!(confirm, Some(Command::ResolveSpeechReview(o, 23, Some(text))) if o == origin && text == "Исправленный текст"));
        rt.update_if(move |s, _| s.apply(UiUpdate::SpeechReviewResolved(origin, 23, Err("fixture rejection".into()))));
        assert_eq!(rt.state.asr_ui.review.as_ref().unwrap().text.text, "Исправленный текст");
        assert!(!rt.state.asr_ui.review.as_ref().unwrap().pending);
        rt.update_if(move |s, _| s.apply(UiUpdate::SpeechReviewResolved(origin, 23, Ok(()))));
        assert!(rt.state.asr_ui.review.is_none());
    }

    #[test]
    fn sandbox_shows_live_transcript_in_message_input_without_review() {
        use neuromita::audio::{controller::{SpeechSessionPhase, SpeechSessionSnapshot}, transcript_bridge::RoutedPartial};

        let (mut state, mut commands) = State::fixture_with_command_channel();
        let selection = ChatSelection { character: neuromita::character::CharacterId::Crazy, revision: 1 };
        state.settings = Some(super::super::settings_state::fixture());
        state.connection = Connection::Connected("fixture".into());
        state.selection = Some(selection);
        state.navigate(Page::Sandbox);
        state.draft.replace_text("Черновик");
        state.apply(UiUpdate::SpeechSession(SpeechSessionSnapshot { phase: SpeechSessionPhase::Listening, ..Default::default() }));
        let ticket = uuid::Uuid::new_v4();
        let partial = |text: &str| RoutedPartial {
            ticket, character: selection.character, selection_revision: selection.revision, text: text.into(),
        };
        state.apply(UiUpdate::SpeechPartial(Some(partial("привет"))));
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        let input = |rt: &Runtime<State>| {
            rt.elements().into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("chat-input"))
                .and_then(|e| e.text).unwrap()
        };
        rt.frame(0.016);
        assert_eq!(input(&rt), "Черновик привет");
        assert!(rt.find("sandbox-asr-strip").is_none());
        rt.update_if(|s, _| s.apply(UiUpdate::SpeechPartial(Some(partial("привет, Мита")))));
        rt.frame(0.016);
        assert_eq!(input(&rt), "Черновик привет, Мита");
        assert_eq!(rt.state.draft.text, "Черновик");
        rt.update_if(|s, _| { s.send_draft(); false });
        assert!(commands.try_recv().is_err());

        rt.update_if(|s, _| {
            s.apply(UiUpdate::SpeechPartial(None));
            s.apply(UiUpdate::Draft(SpeechDraftSnapshot {
                selection, revision: 1, draft: "Черновик Привет, Мита!".into(),
            }))
        });
        rt.frame(0.016);
        assert_eq!(input(&rt), "Черновик Привет, Мита!");
        assert!(commands.try_recv().is_err());
        tap(&mut rt, "chat-send");
        assert!(matches!(commands.try_recv().unwrap(), Command::Send(_, text) if text == "Черновик Привет, Мита!"));
    }

    #[test]
    fn sandbox_live_streaming_uses_native_provider_and_timeline() { run_stream_scenario(false,false,false); }

    #[test]
    fn sandbox_failed_turn_is_superseded_and_cancelled_turn_can_retry() { run_stream_scenario(true,false,false); }

    #[test]
    fn sandbox_group_dialogue_shares_one_input_and_preserves_launcher_history(){run_stream_scenario(false,true,false);}

    #[test]
    fn sandbox_group_image_and_retry_deliver_one_asset_to_both_speakers(){run_stream_scenario(false,true,true);}

    #[test]
    fn sandbox_single_image_reaches_provider_on_send() { run_stream_scenario(false,false,true); }

    fn run_stream_scenario(fail_first: bool, group:bool, image:bool) {
        let media_retry = group && image;
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use super::super::api_state::Field;
        use neuromita::{request::{ProcessingStage,RequestOutcome,RequestState},timeline::domain::MessageRole};
        use std::{io::{BufRead,BufReader,BufWriter},sync::Arc};
        let profile=Profile(std::env::temp_dir().join(format!("rune-stream-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let address=listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let (advance,gate)=mpsc::channel::<()>();
        let server=std::thread::spawn(move||{
            for step in 0..if fail_first || media_retry {3}else if group{2}else{1} {
            let deadline=Instant::now()+Duration::from_secs(180);
            let mut socket=loop {match listener.accept(){Ok((socket,_))=>break socket,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock&&Instant::now()<deadline=>std::thread::sleep(Duration::from_millis(10)),Err(e)=>panic!("stream fixture accept: {e}")}};
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let request={let mut reader=BufReader::new(&mut socket);let mut len=0;loop{let mut line=String::new();assert!(reader.read_line(&mut line).unwrap()>0);if line=="\r\n"{break;}if let Some(value)=line.to_ascii_lowercase().strip_prefix("content-length:"){len=value.trim().parse::<usize>().unwrap();}}let mut bytes=vec![0;len];reader.read_exact(&mut bytes).unwrap();serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()};
            assert_eq!(request["model"],"stream-fixture");assert_eq!(request["stream"],true);
            if group {
                let prompt=request.to_string();
                assert!(!prompt.contains(if step==0{"Только для доброй Миты"}else{"Личный диалог"}),"another character's private message reached the prompt");
            }
            if image {
                use base64::Engine;
                let expected=format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../../assets/avatars/crazy.png")));
                assert!(request["messages"].as_array().unwrap().iter().any(|m|m["content"].as_array().is_some_and(|parts|parts.iter().any(|p|p["image_url"]["url"].as_str()==Some(expected.as_str())))),"provider did not receive the exact attached PNG");
            }
            if (fail_first && step==0) || (media_retry && step==1) {
                gate.recv_timeout(Duration::from_secs(180)).unwrap();
                socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                socket.flush().unwrap();continue;
            }
            if fail_first && step==1 {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();socket.flush().unwrap();
                gate.recv_timeout(Duration::from_secs(180)).unwrap();continue;
            }
            let chunks=[r#"{"segments":[{"text":"Привет!"#, " Я рада тебя видеть.", r#" Расскажи, как прошёл твой день?"}]}"#];
            let frames:Vec<_>=chunks.into_iter().map(|text|format!("data: {}\r\n\r\n",serde_json::json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":null}]}))).chain(std::iter::once(format!("data: {}\r\n\r\ndata: [DONE]\r\n\r\n",serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})))).collect();
            let len:usize=frames.iter().map(String::len).sum();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n").unwrap();socket.flush().unwrap();
            for frame in frames{gate.recv_timeout(Duration::from_secs(180)).unwrap();socket.write_all(frame.as_bytes()).unwrap();socket.flush().unwrap();}
            }
        });
        let (mut rt,rx)=open(&profile);
        wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.conversation.is_some());
        tap(&mut rt,"api-add");wait_for(&mut rt,&rx,|s|s.api_ui.selected.is_some()&&!s.api_ui.busy());
        let preset=rt.state.api_ui.selected.unwrap();let who=rt.state.selection.unwrap().character;
        rt.update_if(|s,_|{s.api_ui.choose_template("ollama");s.api_ui.field_mut(Field::Endpoint).replace_text(&address);s.api_ui.field_mut(Field::Model).replace_text("stream-fixture");s.api_ui.model_changed();s.api_ui.field_mut(Field::Timeout).replace_text("240000");s.api_ui.field_mut(Field::Retries).replace_text("0");s.api_ui.stream=true;s.api_save();true});
        wait_for(&mut rt,&rx,|s|!s.api_ui.busy());assert!(rt.state.api_ui.record().is_some_and(|r|r.configured&&r.stream),"{:?}",rt.state.api_ui.error);
        rt.update_if(|s,_|{s.dispatch(Command::ActivePreset(preset));s.dispatch(Command::AssignAllPresets(who,neuromita::settings::PresetSelection::Specific(preset)));if group{s.dispatch(Command::AssignAllPresets(neuromita::character::CharacterId::Kind,neuromita::settings::PresetSelection::Specific(preset)));}s.dispatch(Command::VoiceInLauncher(false));true});
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.model.as_ref().is_ok_and(|m|m=="stream-fixture"))&&s.settings.as_ref().is_some_and(|v|!v.values.voice.in_launcher));
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);true});rt.set_viewport((1120.0,680.0),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let mut video=std::env::var_os(if group{"NEUROMITA_TEST_GROUP_RGBA"}else if fail_first {"NEUROMITA_TEST_ERROR_RGBA"} else {"NEUROMITA_TEST_STREAM_RGBA"}).map(|path|{
            use rune::render::{Gpu,Renderer,Offscreen,OFFSCREEN_FORMAT};
            let gpu=Gpu::headless();let renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);let target=Offscreen::new(&gpu.device,1120,680);
            (gpu,renderer,target,BufWriter::new(std::fs::File::create(path).unwrap()))
        });
        type Video = (rune::render::Gpu,rune::render::Renderer,rune::render::Offscreen,BufWriter<std::fs::File>);
        let frame_index=std::cell::Cell::new(0usize);
        let frame=|rt:&mut Runtime<State>,video:&mut Option<Video>|{
            rt.frame(1.0/20.0);
            if let (Some((outer,_)),Some((inner,_)))=(rt.presented("sandbox-streamed-text"),rt.presented("sandbox-streamed-label")) {
                assert!(inner[0]>=outer[0]-1.0 && inner[1]>=outer[1]-1.0 && inner[0]+inner[2]<=outer[0]+outer[2]+1.0 && inner[1]+inner[3]<=outer[1]+outer[3]+1.0,"stream text escaped its bubble: {inner:?}, {outer:?}");
            }
            let index=frame_index.get();frame_index.set(index+1);
            if group && index%4!=0 {return;}
            if let Some((gpu,renderer,target,out))=video {renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,target,rt);out.write_all(&target.read(&gpu.device)).unwrap();}
        };
        let mut screenshots=Screenshots::new();
        let private=if group {
            let event=neuromita::api::ChatApi::publish_message(who,neuromita::request::UserInput::new("Личный диалог".into()).unwrap()).unwrap();
            let other=neuromita::api::ChatApi::publish_message(neuromita::character::CharacterId::Kind,neuromita::request::UserInput::new("Только для доброй Миты".into()).unwrap()).unwrap();
            rt.update_if(|s,_|{s.dispatch(Command::Refresh);true});
            wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==event)&&v.messages.iter().any(|m|m.event_id==other)));
            assert!(rt.state.conversation.as_ref().unwrap().actionable_messages.contains(&event));
            assert!(!rt.state.conversation.as_ref().unwrap().actionable_messages.contains(&other));
            for _ in 0..8{frame(&mut rt,&mut video);}
            tap(&mut rt,"sandbox-character-trigger");for _ in 0..12{frame(&mut rt,&mut video);}
            assert!(rt.presented("sandbox-character-check-Kind").is_none());
            screenshots.capture(&mut rt,"sandbox-single-selector");
            tap(&mut rt,"sandbox-group-toggle");for _ in 0..8{frame(&mut rt,&mut video);}
            assert!(rt.presented("sandbox-character-check-Kind").is_some());
            tap(&mut rt,"sandbox-character-Kind");for _ in 0..8{frame(&mut rt,&mut video);}
            assert_eq!(rt.state.sandbox_ui.roster_edit.as_ref().unwrap().len(),2);
            tap(&mut rt,"sandbox-character-Cappie");for _ in 0..8{frame(&mut rt,&mut video);}
            assert_eq!(rt.state.sandbox_ui.roster_edit.as_ref().unwrap().len(),3);
            tap(&mut rt,"sandbox-character-Cappie");
            assert!(rt.presented("sandbox-group-apply").is_none());
            screenshots.capture(&mut rt,"sandbox-group-selector");
            rt.pointer_down(1000.0,590.0);rt.pointer_up(1000.0,590.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            assert!(!rt.state.sandbox_ui.character_menu);
            wait_for(&mut rt,&rx,|s|s.conversation.as_ref().and_then(|v|v.group.as_ref()).is_some_and(|g|g.roster.len()==2));
            assert_eq!(rt.state.conversation.as_ref().unwrap().messages.iter().map(|m|m.event_id).collect::<Vec<_>>(),vec![event,other]);
            assert!(rt.presented("sandbox-participants-current").is_none());
            Some((event,other))
        }else{None};
        // Request updates come from the loopback SSE provider.
        for _ in 0..10 {frame(&mut rt,&mut video);}
        let (x,y)=rt.find("chat-input").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);
        rt.paste("Привет, Мита! Как ты сегодня?".to_owned());
        if image {
            let path=profile.0.join("player-image.png");
            std::fs::write(&path,include_bytes!("../../../assets/avatars/crazy.png")).unwrap();
            let origin=rt.state.origin().unwrap();
            rt.update_if(|s,_|{s.stage_file(origin,path);true});
            rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            assert!(rt.presented("sandbox-file-staged").is_some());
            assert!(rt.state.sandbox_ui.file.is_some());
            screenshots.capture(&mut rt,"sandbox-group-image-staged");
        }
        for _ in 0..14 {frame(&mut rt,&mut video);}
        if group {
            let (x,y)=rt.find("chat-send").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);
        } else {
            rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: Default::default() });
        }
        let pump=|rt:&mut Runtime<State>,video:&mut Option<Video>,ready:&dyn Fn(&State)->bool|{
            let deadline=Instant::now()+Duration::from_secs(90);
            while !ready(&rt.state){
                assert!(Instant::now()<deadline,"stream fixture timed out: {:?}; {:?}",rt.state.error,rt.state.conversation.as_ref().map(|v|&v.requests));
                if let Ok(update)=rx.recv_timeout(Duration::from_millis(15)) {
                    for update in std::iter::once(update).chain(rx.try_iter().take(512)) {
                        if let Some(event)=UiUpdate::project(update){rt.update_if(|s,tx|s.apply_rendered(event,tx));}
                    }
                }
                frame(rt,video);
            }
        };
        let latest=|s:&State|->Option<Arc<neuromita::request::RequestSnapshot>>{s.conversation.as_ref()?.requests.requests.last().map(|r|r.snapshot.clone())};
        pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|matches!(r.state,RequestState::Processing(ProcessingStage::GeneratingText))&&(!group||s.conversation.as_ref().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|t.request==Some(r.metadata.id)))));
        assert!(rt.presented("chat-progress").is_some());assert!(rt.presented("sandbox-streamed-text").is_none());
        for _ in 0..24 {frame(&mut rt,&mut video);}
        if fail_first {
            let first=latest(&rt.state).unwrap().metadata.id;
            advance.send(()).unwrap();
            pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|matches!(r.state,RequestState::Finished(RequestOutcome::TextGenerationFailed(_)))));
            assert!(rt.presented("sandbox-request-error").is_some());
            assert!(rt.presented("sandbox-streamed-text").is_none());
            assert_eq!(rt.state.conversation.as_ref().unwrap().messages.len(),1);
            for _ in 0..28 {frame(&mut rt,&mut video);}
            let (x,y)=rt.find("chat-input").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);
            rt.paste("Ничего страшного, попробуем ещё раз.".to_owned());
            for _ in 0..12 {frame(&mut rt,&mut video);}
            let (x,y)=rt.find("chat-send").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);
            pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|r.metadata.id!=first&&matches!(r.state,RequestState::Processing(ProcessingStage::GeneratingText))));
            let second=latest(&rt.state).unwrap().metadata.id;
            for _ in 0..20 {frame(&mut rt,&mut video);}
            assert!(rt.presented("sandbox-request-error").is_none());
            assert_eq!(rt.state.conversation.as_ref().unwrap().messages.len(),2);
            let (x,y)=rt.find("chat-send").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);
            pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|matches!(r.state,RequestState::Cancelled)));
            advance.send(()).unwrap();
            assert!(rt.presented("sandbox-request-stopped").is_some());
            assert!(rt.presented("chat-retry").is_some());
            for _ in 0..24 {frame(&mut rt,&mut video);}
            let (x,y)=rt.find("chat-retry").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);
            pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|r.metadata.id!=second&&matches!(r.state,RequestState::Processing(ProcessingStage::GeneratingText))));
            for _ in 0..20 {frame(&mut rt,&mut video);}
            assert!(rt.presented("sandbox-request-stopped").is_none());
            assert_eq!(rt.state.conversation.as_ref().unwrap().messages.len(),2);
        }
        let rounds=if group{2}else{1};
        for round in 0..rounds {
        let current=latest(&rt.state).unwrap().metadata.id;
        for text in ["Привет!","рада тебя видеть","прошёл твой день"] {
            advance.send(()).unwrap();pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|r.streamed_text.as_deref().is_some_and(|v|v.contains(text))));
            assert!(rt.presented("sandbox-streamed-text").is_some());
            let revealing = |rt: &Runtime<State>| rt.elements().iter().any(|e| e.key.as_deref()==Some("sandbox-streamed-label") && e.revealing);
            assert!(revealing(&rt), "new provider chunk should have a live word fade");
            for _ in 0..12{frame(&mut rt,&mut video);}
            assert!(!revealing(&rt), "word fade should settle between provider chunks");
        }
        advance.send(()).unwrap();
        pump(&mut rt,&mut video,&|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.role==MessageRole::Assistant&&m.request_id==Some(current)&&m.content.contains("прошёл твой день"))));
        if group && round+1<rounds {
            pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|r.metadata.id!=current&&matches!(r.state,RequestState::Processing(ProcessingStage::GeneratingText)))&&s.conversation.as_ref().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|t.request.is_some_and(|id|id!=current)));
            for _ in 0..18{frame(&mut rt,&mut video);}
            if media_retry {
                let failed_id=latest(&rt.state).unwrap().metadata.id;
                advance.send(()).unwrap();
                pump(&mut rt,&mut video,&|s|s.conversation.as_ref().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|t.retryable && !t.busy()));
                assert!(rt.presented("chat-group-retry").is_some());
                assert_eq!(rt.state.conversation.as_ref().unwrap().messages.iter().filter(|m|m.role==MessageRole::Assistant).count(),1);
                tap(&mut rt,"chat-group-retry");
                pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|r.metadata.id!=failed_id&&matches!(r.state,RequestState::Processing(ProcessingStage::GeneratingText)))&&s.conversation.as_ref().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|t.request.is_some_and(|id|id!=failed_id)));
            }
        }
        }
        pump(&mut rt,&mut video,&|s|latest(s).is_some_and(|r|matches!(r.state,RequestState::Finished(RequestOutcome::Success(_))))&&(!group||s.conversation.as_ref().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|matches!(t.phase,neuromita::presentation::GroupPhase::Completed))));
        for _ in 0..30 {frame(&mut rt,&mut video);}
        assert!(rt.presented("chat-progress").is_none());
        assert!(rt.presented("sandbox-streamed-text").is_none());
        let messages=&rt.state.conversation.as_ref().unwrap().messages;
        assert_eq!(messages.iter().filter(|m|m.role==MessageRole::Assistant).count(),if group{2}else{1});
        assert_eq!(messages.iter().filter(|m|m.role==MessageRole::User).count(),if group{3}else if fail_first{2}else{1});
        if image {
            let visual:Vec<_>=messages.iter().filter(|m|m.fields.get("provenance").is_some()).collect();
            assert_eq!(visual.len(),1);
            assert_eq!(visual[0].fields["provenance"],serde_json::json!({"source":"file","perspective":"player","representation":"frame","trigger":"explicit_send"}));
        }
        let opened_image = if image && !group {
            let item = messages.iter().find(|m| m.role == MessageRole::User).unwrap();
            let parts = neuromita::timeline::domain::parse_message_content(&item.fields["content"]).unwrap();
            assert_eq!(parts.iter().filter(|part| part.asset().is_some()).count(), 1);
            assert!(rt.state.sandbox_ui.file.is_none());
            let index = parts.iter().position(|part| matches!(part, neuromita::timeline::domain::TimelineMessagePart::Image { .. })).unwrap();
            Some((item.event_id, index))
        } else { None };
        if let Some((first,other))=private {
            let roster=rt.state.chat_roster().unwrap();
            assert!(messages.iter().skip(2).all(|m|roster.matches_message(m)));
            assert_eq!(messages.iter().filter_map(|m|m.speaker.as_deref().and_then(neuromita::character::CharacterId::parse)).collect::<std::collections::BTreeSet<_>>().len(),2);
            assert_eq!(messages[0].event_id,first);assert_eq!(messages[1].event_id,other);
            if media_retry {
                let shared=messages.iter().skip(2).find(|m|m.role==MessageRole::User).unwrap();
                let parts=neuromita::timeline::domain::parse_message_content(&shared.fields["content"]).unwrap();
                assert_eq!(parts.iter().filter(|p|p.asset().is_some()).count(),1);
            }
            let ids=messages.iter().map(|m|m.event_id).collect::<Vec<_>>();
            assert!(rt.presented(&format!("sandbox-participants-{}",first.0)).is_some());
            assert!(rt.presented("sandbox-participants-current").is_some());
            assert!(rt.presented(&format!("sandbox-participants-{}",messages[2].event_id.0)).is_some());
            for message in messages.iter().skip(3) {
                assert!(rt.presented(&format!("sandbox-participants-{}",message.event_id.0)).is_none());
            }
            screenshots.capture(&mut rt,"sandbox-unified-history");
            tap(&mut rt,"sandbox-character-trigger");tap(&mut rt,"sandbox-group-toggle");tap(&mut rt,"sandbox-character-Kind");
            wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.group.is_none()&&v.character==neuromita::character::CharacterId::Kind));
            assert_eq!(rt.state.conversation.as_ref().unwrap().messages.iter().map(|m|m.event_id).collect::<Vec<_>>(),ids);
            assert!(!rt.state.conversation.as_ref().unwrap().actionable_messages.contains(&first));
            assert!(rt.state.conversation.as_ref().unwrap().actionable_messages.contains(&other));
            screenshots.capture(&mut rt,"sandbox-switched-history");
        }
        if let Some((event, part)) = opened_image {
            rt.update_if(|s, _| { s.sandbox_open_image(event, part); true });
            wait_for(&mut rt, &rx, |s| s.sandbox_ui.messages.image.as_ref().is_some_and(|v| v.result.is_some()));
            let image = rt.state.sandbox_ui.messages.image.as_ref().unwrap().result.as_ref().unwrap().as_ref().unwrap().clone();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !image.is_ready() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(image.is_ready() && image.error().is_none());
            rt.update_if(|_, _| true);
            screenshots.capture(&mut rt, "sandbox-image-viewer");
            rt.update_if(|s, _| { s.sandbox_ui.messages.image = None; true });
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        }
        assert!(rt.state.draft.text.is_empty());
        if !group && !fail_first && !image {
            tap(&mut rt,"sandbox-inspector-toggle");tap(&mut rt,"sandbox-inspector-debug");tap(&mut rt,"sandbox-debug-request");
            wait_for(&mut rt,&rx,|s|s.sandbox_ui.diagnostics.ready());
            let trace=rt.state.sandbox_ui.diagnostics.view().expect("actual native request trace");
            assert!(trace.complete && trace.prompt.is_some());
            assert_eq!(trace.provider_request.as_ref().unwrap().model.text,"stream-fixture");
            assert!(trace.provider_response.as_ref().unwrap().complete);
            assert!(rt.find("sandbox-diagnostics-dialog").is_some());
            screenshots.capture(&mut rt,"diagnostic-context");
            tap(&mut rt,"diagnostic-tab-request");tap(&mut rt,"diagnostic-block-1");
            let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
            tap(&mut rt,"diagnostic-copy-block");
            assert!(clipboard.text().unwrap().contains("stream-fixture"));
            screenshots.capture(&mut rt,"diagnostic-request");
            tap(&mut rt,"diagnostic-tab-response");tap(&mut rt,"diagnostic-block-1");
            screenshots.capture(&mut rt,"diagnostic-response");
            tap(&mut rt,"diagnostic-tab-usage");screenshots.capture(&mut rt,"diagnostic-usage");
            tap(&mut rt,"diagnostic-copy-all");
            let full:serde_json::Value=serde_json::from_str(&clipboard.text().unwrap()).unwrap();
            assert_eq!(full["provider_request"]["model"]["text"],"stream-fixture");
            rt.key(rune::KeyEvent {key:rune::Key::Escape,mods:Default::default()});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            assert!(!rt.state.sandbox_ui.diagnostics.open);
        }
        if let Some((_,_,_,out))=&mut video{out.flush().unwrap();}
        server.join().unwrap();
    }

    #[test]
    fn sandbox_message_design_and_native_mutations() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{api::ChatApi, request::UserInput, character::CharacterId, settings::StructuredDisplayMode, timeline::domain::MessageRole, turn::ResponseSegment};
        use super::super::{sandbox_state::ChangePhase,settings_state::Edit};
        let profile=Profile(std::env::temp_dir().join(format!("rune-message-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        let mut screenshots=Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.conversation.is_some()&&s.settings.is_some());
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::General);s.settings_ui.expanded.insert("chat",true);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        rt.update_if(|_,tx|{tx.scroll_into_view("chat-font-up");true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let old_font=rt.state.settings.as_ref().unwrap().values.interface.font_size;
        tap(&mut rt,"chat-font-up");
        wait_for(&mut rt,&rx,|s|s.settings.as_ref().is_some_and(|v|v.values.interface.font_size==old_font+1&&v.persisted_revision==Some(v.revision))&&!s.settings_locked());
        screenshots.capture_at(&mut rt,"chat-font-settings",Some("chat-font-up"));
        rt.update_if(|s,_|{s.edit_settings(Edit::Structured(StructuredDisplayMode::Brief));true});
        wait_for(&mut rt,&rx,|s|s.settings.as_ref().is_some_and(|v|v.values.interface.structured_display==StructuredDisplayMode::Brief)&&!s.settings_locked());
        let who=rt.state.selection.unwrap().character;
        let event=ChatApi::publish_message(who,UserInput::new("Проверка оформления сообщения".into()).unwrap()).unwrap();
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);s.dispatch(Command::Refresh);true});
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==event)));
        let key=format!("sandbox-bubble-{}-0",event.0);
        assert!(rt.presented(&key).unwrap().0[2]<=600.1);
        let (x,y)=rt.find(&key).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.find("sandbox-message-copy").is_some());
        let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
        tap(&mut rt,"sandbox-message-copy");
        assert_eq!(clipboard.text().as_ref().map(|text|text.as_str()),Some("Проверка оформления сообщения"));
        let (x,y)=rt.find(&key).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"sandbox-message-edit");
        rt.update_if(|s,_|{s.sandbox_ui.messages.edit.as_mut().unwrap().text.replace_text("Исправленное сообщение");true});
        tap(&mut rt,"sandbox-message-edit-save");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_some_and(|c|matches!(c.phase,ChangePhase::Confirm(_))));
        tap(&mut rt,"sandbox-change-abort");wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_none());
        assert_eq!(rt.state.sandbox_ui.messages.edit.as_ref().unwrap().text.text,"Исправленное сообщение");
        tap(&mut rt,"sandbox-message-edit-save");wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_some_and(|c|matches!(c.phase,ChangePhase::Confirm(_))));
        let concurrent=ChatApi::publish_message(who,UserInput::new("Параллельное сообщение".into()).unwrap()).unwrap();
        tap(&mut rt,"sandbox-change-confirm");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_none()&&s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==concurrent)));
        assert_eq!(rt.state.sandbox_ui.messages.edit.as_ref().unwrap().text.text,"Исправленное сообщение");
        assert!(rt.state.error.is_some());
        tap(&mut rt,"sandbox-message-edit-save");wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_some_and(|c|matches!(c.phase,ChangePhase::Confirm(_))));
        tap(&mut rt,"sandbox-change-confirm");wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_none()&&s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.content=="Исправленное сообщение")));
        assert!(rt.state.sandbox_ui.messages.edit.is_none());
        let saved=rt.state.conversation.as_ref().unwrap().messages.clone();
        let mut reply=saved[0].clone();reply.event_id=neuromita::timeline::EventId(uuid::Uuid::new_v4());reply.role=MessageRole::Assistant;reply.speaker=Some(CharacterId::Crazy.as_str().into());
        let segments=vec![ResponseSegment{text:"Привет! Как твои дела?".into(),emotions:vec!["joy".into()],..Default::default()},ResponseSegment{text:"И тебе привет, Мила!".into(),target:Some("Mila".into()),..Default::default()}];
        reply.content=segments.iter().map(|s|s.text.as_str()).collect::<Vec<_>>().join(" ");reply.fields.insert("content".into(),serde_json::to_value(segments).unwrap());let reply_id=reply.event_id;
        rt.update_if(move|s,tx|{let snapshot=s.conversation.as_mut().unwrap();snapshot.messages.push(reply);
            snapshot.accepted_replies.insert(reply_id,neuromita::character::AcceptedReplyDetails {
                state_change: Some(neuromita::character::state::CharacterStateDelta{attitude:2.5,boredom:-1.0,stress:0.0}),
                effects: vec![
                    neuromita::character::AcceptedReplyEffect::Memory(neuromita::memory::MemoryChange::Upsert(neuromita::memory::MemoryRecord::fact(neuromita::memory::MemoryId::new(),neuromita::memory::MemoryPriority::Normal,"Принятая запись памяти"))),
                    neuromita::character::AcceptedReplyEffect::Memory(neuromita::memory::MemoryChange::UpsertRelation(neuromita::memory::MemoryRelation{subject:"Мита".into(),predicate:"помнит".into(),object:"Игрок".into()})),
                    neuromita::character::AcceptedReplyEffect::ReminderToolResult("Напоминание создано".into()),
                    neuromita::character::AcceptedReplyEffect::ReminderDeleted(neuromita::reminders::ReminderDeletion{reminder_id:neuromita::reminders::ReminderId(uuid::Uuid::new_v4()),number:3}),
                ],
            });
            tx.scroll_to_bottom_instant("chat-scroll");true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let disclosure=format!("sandbox-structured-{}",reply_id.0);let body=format!("sandbox-structured-body-{}",reply_id.0);
        assert!(rt.presented(&format!("sandbox-bubble-{}-1",reply_id.0)).is_some());assert!(rt.presented(&body).is_none());
        tap(&mut rt,&disclosure);assert!(rt.state.sandbox_ui.messages.expanded(reply_id));assert!(rt.presented(&body).is_some());
        for kind in ["memory","graph","reminder tool result","schedule"] { let key=format!("sandbox-effect-{}-{kind}",reply_id.0); assert!(rt.presented(&key).is_some(),"missing {key}"); }
        screenshots.capture_at(&mut rt,"sandbox-messages-brief",Some(&disclosure));
        rt.update_if(|s,_|{std::sync::Arc::make_mut(s.settings.as_mut().unwrap()).values.interface.structured_display=StructuredDisplayMode::Json;true});
        screenshots.capture_at(&mut rt,"sandbox-messages-json",Some(&disclosure));
        rt.update_if(move|s,_|{let snapshot=s.conversation.as_mut().unwrap();snapshot.messages=saved;snapshot.accepted_replies.remove(&reply_id);true});
    }

    fn wait_thumbnail(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>,key:&super::super::sandbox_thumbnails::ThumbnailKey) {
        let deadline=Instant::now()+Duration::from_secs(30);
        loop {
            if let Some(result)=rt.state.sandbox_ui.messages.thumbnails.get(key) {
                let image=result.as_ref().expect("native thumbnail read");
                if image.is_ready() { assert!(image.error().is_none());break; }
            }
            assert!(Instant::now()<deadline,"thumbnail never became ready: {key:?}");
            if let Ok(update)=rx.recv_timeout(Duration::from_millis(50)) && let Some(update)=UiUpdate::project(update) {
                rt.update_if(|s,_|s.apply(update));
            }
            rt.frame(0.016);
        }
        rt.update_if(|_,_|true);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires FFmpeg in PATH; synthetic DirectShow and screen inputs"]
    fn capture_settings_select_stable_device_and_apply_independent_encoding() {
        use std::os::unix::fs::PermissionsExt;
        use neuromita::{settings::SettingsArea,video_capture::VideoCapture};
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-capture-settings-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let executable=profile.0.join("capture-fixture.sh");
        std::fs::write(&executable,r#"#!/bin/sh
[ "$1" = -hide_banner ] && [ "$2" = -nostdin ] || exit 91
shift 2
if [ "$1" = -f ] && [ "$2" = dshow ] && [ "$3" = -list_devices ]; then
  if [ -f "$0.missing" ]; then
    printf '[dshow @ 00] "USB Camera" (video)\n[dshow @ 00]   Alternative name "@device_pnp_first"\n' >&2
  elif [ -f "$0.reversed" ]; then
    printf '[dshow @ 00] "USB Camera" (video)\n[dshow @ 00]   Alternative name "@device_pnp_second"\n[dshow @ 00] "USB Camera" (video)\n[dshow @ 00]   Alternative name "@device_pnp_first"\n' >&2
  else
    printf '[dshow @ 00] "USB Camera" (video)\n[dshow @ 00]   Alternative name "@device_pnp_first"\n[dshow @ 00] "USB Camera" (video)\n[dshow @ 00]   Alternative name "@device_pnp_second"\n' >&2
  fi
  exit 1
elif [ "$1" = -f ] && [ "$2" = dshow ] && [ "$3" = -i ] && [ "$4" = video=@device_pnp_second ]; then
  shift 4
  expected_quality=11
elif [ "$1" = -f ] && [ "$2" = gdigrab ] && [ "$3" = -draw_mouse ] && [ "$4" = 0 ] && [ "$5" = -i ] && [ "$6" = desktop ]; then
  shift 6
  expected_quality=8
else
  exit 92
fi
# Verify the chosen source's encoding quality without requiring physical hardware.
previous=
for arg in "$@"; do
  if [ "$previous" = -q:v ] && [ "$arg" != "$expected_quality" ]; then exit 93; fi
  previous="$arg"
done
exec ffmpeg -hide_banner -nostdin -f lavfi -i color=red:s=64x48 "$@"
"#).unwrap();
        std::fs::set_permissions(&executable,std::fs::Permissions::from_mode(0o700)).unwrap();
        let capture=VideoCapture::from_binary(executable.clone()).unwrap();
        let (mut rt,rx)=open_with_capture(&profile,Some(capture.clone()));
        wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.settings.is_some()&&s.conversation.is_some()&&s.sandbox_ui.capture.as_ref().is_some_and(|v|v.available));
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(SettingsArea::Images));true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        fn click(rt:&mut Runtime<State>,key:&str){let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);}
        assert!(rt.state.sandbox_live()&&rt.state.sandbox_ui.media_idle());
        click(&mut rt,"images-refresh-cameras");
        assert!(rt.state.sandbox_ui.capture_busy(), "refresh click did not dispatch: {:?}, {:?}",rt.presented("images-refresh-cameras"),rt.state.error);
        wait_for(&mut rt,&rx,|s|{if !s.sandbox_ui.capture_busy(){let v=s.sandbox_ui.capture.as_ref().unwrap();assert_eq!(v.camera_ids.len(),2,"camera enumeration: {}",v.status);true}else{false}});
        let mut screenshots=Screenshots::new();
        click(&mut rt,"capture-camera-value");
        screenshots.capture_at(&mut rt,"capture-camera-list",Some("capture-camera-value"));
        tap(&mut rt,"capture-camera-option-1");
        wait_for(&mut rt,&rx,|s|!s.settings_locked()&&s.settings.as_ref().is_some_and(|v|v.values.capture.camera.device_id.as_deref()==Some("@device_pnp_second")&&v.persisted_revision==Some(v.revision)));
        assert!(rt.find("capture-quality-up").is_none());
        assert!(rt.find("images-auto-attach").is_none());
        rt.update_if(|s,_|{
            let mut cfg=s.settings.as_ref().unwrap().values.capture.clone();
            cfg.screen_size=neuromita::settings::CaptureSize{width:48,height:36};
            cfg.camera.size=neuromita::settings::CaptureSize{width:32,height:24};
            cfg.camera.jpeg_quality=70;
            cfg.camera.interval_ms=100;
            s.save_standard(neuromita::presentation::StandardSettingsEdit::Capture(cfg));true
        });
        wait_for(&mut rt,&rx,|s|!s.settings_locked()&&s.settings.as_ref().is_some_and(|v|v.persisted_revision==Some(v.revision)));
        assert!(rt.state.error.is_none(),"capture settings: {:?}",rt.state.error);
        screenshots.capture_at(&mut rt,"capture-camera-settings",Some("capture-camera-value"));
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"sandbox-toggle-capture");
        assert!(rt.find("sandbox-camera-grab").is_some());
        assert!(rt.find("sandbox-list-cameras").is_none());
        screenshots.capture(&mut rt,"sandbox-attach-menu-webcam");
        tap(&mut rt,"sandbox-camera-grab");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview()&&s.sandbox_ui.decoded());
        assert_eq!(rt.state.sandbox_ui.images[0].intrinsic_size(),Some([32.0,24.0]));
        tap(&mut rt,"sandbox-capture-discard");wait_for(&mut rt,&rx,|s|s.sandbox_ui.media_idle());
        tap(&mut rt,"sandbox-toggle-capture");tap(&mut rt,"sandbox-screen-grab");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview()&&s.sandbox_ui.decoded());
        assert_eq!(rt.state.sandbox_ui.images[0].intrinsic_size(),Some([48.0,36.0]));
        tap(&mut rt,"sandbox-capture-discard");wait_for(&mut rt,&rx,|s|s.sandbox_ui.media_idle());
        std::fs::write(executable.with_extension("sh.reversed"),b"").unwrap();
        tap(&mut rt,"sandbox-toggle-capture");tap(&mut rt,"sandbox-camera-grab");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview()&&s.sandbox_ui.decoded());
        assert_eq!(rt.state.sandbox_ui.images[0].intrinsic_size(),Some([32.0,24.0]));
        tap(&mut rt,"sandbox-capture-discard");wait_for(&mut rt,&rx,|s|s.sandbox_ui.media_idle());
        std::fs::write(executable.with_extension("sh.missing"),b"").unwrap();
        tap(&mut rt,"sandbox-toggle-capture");tap(&mut rt,"sandbox-camera-grab");
        wait_for(&mut rt,&rx,|s|!s.sandbox_ui.capture_busy()&&s.sandbox_ui.capture.as_ref().is_some_and(|v|v.status.contains("Selected webcam is unavailable")));
        assert!(!rt.state.sandbox_ui.has_preview());
        assert!(rt.state.settings.as_ref().unwrap().values.capture.camera.device_id.is_some());
        drop(rt);drop(rx);
        let (rt,rx)=open_with_capture(&profile,Some(capture));
        let c=&rt.state.settings.as_ref().unwrap().values.capture;
        assert_eq!(c.camera.device_id.as_deref(),Some("@device_pnp_second"));
        assert_eq!((c.screen_size.width,c.screen_size.height,c.camera.size.width,c.camera.size.height,c.camera.jpeg_quality,c.camera.interval_ms),(48,36,32,24,70,100));
        drop(rt);drop(rx);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires FFmpeg in PATH; synthetic screen input"]
    fn sandbox_capture_uses_real_native_owner_from_preview_through_persistent_history() {
        run_sandbox_capture_scenario(false);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires FFmpeg in PATH; synthetic DirectShow input"]
    fn sandbox_webcam_uses_real_native_owner_from_preview_through_persistent_history() {
        run_sandbox_capture_scenario(true);
    }

    #[cfg(unix)]
    fn run_sandbox_capture_scenario(webcam: bool) {
        use std::os::unix::fs::PermissionsExt;
        use neuromita::{api::ChatApi, character::CharacterId, request::{RequestOutcome,RequestState,UserInput}, timeline::domain::{MessageRole,parse_message_content}, video_capture::VideoCapture};
        use super::super::api_state::Field;
        use std::io::{BufRead,BufReader};
        use base64::Engine;
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-capture-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let executable=profile.0.join("capture-fixture.sh");
        std::fs::write(&executable,r#"#!/bin/sh
[ "$1" = -hide_banner ] && [ "$2" = -nostdin ] || exit 91
shift 2
if [ "$1" = -f ] && [ "$2" = dshow ] && [ "$3" = -list_devices ]; then
  printf '[dshow @ 00] "Fixture webcam" (video)\n[dshow @ 00]   Alternative name "@device_pnp_fixture"\n' >&2
  exit 1
elif [ "$1" = -f ] && [ "$2" = dshow ] && [ "$3" = -i ] && [ "$4" = video=@device_pnp_fixture ]; then
  shift 4
elif [ "$1" = -f ] && [ "$2" = gdigrab ] && [ "$3" = -draw_mouse ] && [ "$4" = 0 ] && [ "$5" = -i ] && [ "$6" = desktop ]; then
  shift 6
else
  exit 91
fi
[ ! -f "$0.fail" ] || exit 92
exec ffmpeg -hide_banner -nostdin -f lavfi -i color=red:s=64x48 "$@"
"#).unwrap();
        std::fs::set_permissions(&executable,std::fs::Permissions::from_mode(0o700)).unwrap();
        let capture=VideoCapture::from_binary(executable.clone()).unwrap();
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let address=listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let (wire,requests)=mpsc::channel();
        let server=std::thread::spawn(move||{
            for _ in 0..2 {
                let deadline=Instant::now()+Duration::from_secs(60);
                let mut socket=loop{match listener.accept(){Ok((socket,_))=>break socket,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock&&Instant::now()<deadline=>std::thread::sleep(Duration::from_millis(10)),Err(e)=>panic!("capture provider: {e}")}};
                socket.set_nonblocking(false).unwrap();socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                let body={let mut reader=BufReader::new(&mut socket);let mut len=0;loop{let mut line=String::new();assert!(reader.read_line(&mut line).unwrap()>0);if line=="\r\n"{break;}if let Some(value)=line.to_ascii_lowercase().strip_prefix("content-length:"){len=value.trim().parse::<usize>().unwrap();}}let mut bytes=vec![0;len];reader.read_exact(&mut bytes).unwrap();serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()};
                wire.send(body).unwrap();
                let frames=format!("data: {}\r\n\r\ndata: {}\r\n\r\ndata: [DONE]\r\n\r\n",serde_json::json!({"choices":[{"index":0,"delta":{"content":"{\"segments\":[{\"text\":\"Кадр получен\"}]}"},"finish_reason":null}]}),serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}));
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",frames.len(),frames).unwrap();socket.flush().unwrap();
            }
        });
        fn assert_wire(body:serde_json::Value,text:&str,parts:&[neuromita::timeline::domain::TimelineMessagePart]){
            assert_eq!(body["model"],"capture-fixture");
            let message=body["messages"].as_array().unwrap().iter().find(|m|m["role"]=="user"&&m["content"].as_array().is_some_and(|p|p.iter().any(|v|v["text"].as_str().is_some_and(|t|t.contains(text))))).expect("capture input reached provider");
            let actual:Vec<_>=message["content"].as_array().unwrap().iter().filter_map(|p|p["image_url"]["url"].as_str()).map(|url|{
                let bytes=base64::engine::general_purpose::STANDARD.decode(url.strip_prefix("data:image/jpeg;base64,").unwrap()).unwrap();
                let mut hash=ring::digest::Context::new(&ring::digest::SHA256);hash.update(b"image/jpeg\0");hash.update(&bytes);hash.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>()
            }).collect();
            let expected:Vec<_>=parts.iter().filter_map(|p|p.asset()).map(|a|a.digest.clone()).collect();
            assert!(!expected.is_empty());assert_eq!(actual,expected);
        }
        let (mut rt,rx)=open_with_capture(&profile,Some(capture.clone()));
        let mut screenshots=Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.selection.is_some() && s.settings.is_some() && s.conversation.is_some() && s.sandbox_ui.capture.as_ref().is_some_and(|v|v.available));
        if webcam {
            rt.update_if(|s,_|{
                let mut cfg=s.settings.as_ref().unwrap().values.capture.clone();
                cfg.camera.device_id=Some("@device_pnp_fixture".into());
                s.save_standard(neuromita::presentation::StandardSettingsEdit::Capture(cfg));true
            });
            wait_for(&mut rt,&rx,|s|!s.settings_locked()&&s.settings.as_ref().is_some_and(|v|v.values.capture.camera.device_id.as_deref()==Some("@device_pnp_fixture")&&v.persisted_revision==Some(v.revision)));
        }
        tap(&mut rt,"api-add");wait_for(&mut rt,&rx,|s|s.api_ui.selected.is_some()&&!s.api_ui.busy());
        let preset=rt.state.api_ui.selected.unwrap();let who=rt.state.selection.unwrap().character;
        rt.update_if(|s,_|{s.api_ui.choose_template("ollama");s.api_ui.field_mut(Field::Endpoint).replace_text(&address);s.api_ui.field_mut(Field::Model).replace_text("capture-fixture");s.api_ui.model_changed();s.api_ui.field_mut(Field::Timeout).replace_text("30000");s.api_ui.field_mut(Field::Retries).replace_text("0");s.api_ui.stream=true;s.api_save();true});
        wait_for(&mut rt,&rx,|s|!s.api_ui.busy());assert!(rt.state.api_ui.record().is_some_and(|r|r.configured&&r.stream),"{:?}",rt.state.api_ui.error);
        rt.update_if(|s,_|{s.dispatch(Command::ActivePreset(preset));s.dispatch(Command::AssignAllPresets(who,neuromita::settings::PresetSelection::Specific(preset)));s.dispatch(Command::VoiceInLauncher(false));true});
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.model.as_ref().is_ok_and(|m|m=="capture-fixture"))&&s.settings.as_ref().is_some_and(|v|!v.values.voice.in_launcher));
        let grab=if webcam{"sandbox-camera-grab"}else{"sandbox-screen-grab"};
        let expected_source=if webcam{"webcam"}else{"screen"};
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let origin=rt.state.origin().unwrap();
        let count=rt.state.conversation.as_ref().unwrap().messages.len();
        let before_menu=rt.presented("chat-composer").unwrap().0;
        screenshots.capture(&mut rt,"sandbox-composer-clean");
        tap(&mut rt,"sandbox-toggle-capture");
        assert_eq!(rt.presented("chat-composer").unwrap().0,before_menu);
        assert!(rt.find("sandbox-attachment-menu").is_some());
        assert!(rt.find("sandbox-file-picker").is_some());
        assert!(rt.find("sandbox-camera-grab").is_some());
        assert!(rt.find("sandbox-capture-settings").is_none());
        assert!(rt.find("sandbox-media-scroll").is_none());
        screenshots.capture(&mut rt,"sandbox-attachment-popover");
        rt.key(rune::KeyEvent { key:rune::Key::Escape, mods:Default::default() });
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.state.sandbox_ui.attach_menu_open);
        assert_eq!(rt.presented("chat-composer").unwrap().0,before_menu);
        tap(&mut rt,"sandbox-toggle-capture");
        let (host,_)=rt.presented("sandbox-chat-host").unwrap();
        rt.pointer_down(host[0]+4.0,host[1]+4.0);rt.pointer_up(host[0]+4.0,host[1]+4.0);
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.state.sandbox_ui.attach_menu_open);
        tap(&mut rt,"sandbox-toggle-capture");
        tap(&mut rt,grab);
        assert!(!rt.state.sandbox_ui.attach_menu_open);
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview() && s.sandbox_ui.decoded());
        assert_eq!(rt.state.sandbox_ui.images.len(),1);
        assert_eq!(rt.state.conversation.as_ref().unwrap().messages.len(),count);
        assert!(rt.presented("sandbox-capture-preview-0").is_none());
        screenshots.capture(&mut rt,"sandbox-native-capture-collapsed");
        tap(&mut rt,"sandbox-capture-preview-toggle");assert!(rt.presented("sandbox-capture-preview-0").is_some());
        screenshots.capture(&mut rt,"sandbox-native-capture-preview");
        tap(&mut rt,"sandbox-capture-preview-toggle");assert!(rt.presented("sandbox-capture-preview-0").is_none());
        tap(&mut rt,"sandbox-capture-discard");
        wait_for(&mut rt,&rx,|s|!s.sandbox_ui.has_preview() && !s.sandbox_ui.capture_busy());
        assert_eq!(rt.state.conversation.as_ref().unwrap().messages.len(),count);
        tap(&mut rt,"sandbox-toggle-capture");
        tap(&mut rt,grab);
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview() && s.sandbox_ui.decoded());
        let stale=rt.state.sandbox_ui.capture.as_ref().unwrap().preview_id.unwrap();
        let other=ChatApi::publish_message(origin.character,UserInput::new("Concurrent fixture".into()).unwrap()).unwrap();
        rt.update_if(|s,_|{s.dispatch(Command::Refresh);s.draft.replace_text("Не терять черновик");s.draft_changed();true});
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==other)));
        tap(&mut rt,"chat-send");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.capture.as_ref().is_some_and(|v|!v.status.is_empty()) && !s.sandbox_ui.message_pending());
        assert_eq!(rt.state.sandbox_ui.capture.as_ref().unwrap().preview_id,Some(stale));
        assert_eq!(rt.state.draft.text,"Не терять черновик");
        tap(&mut rt,"sandbox-capture-discard");
        wait_for(&mut rt,&rx,|s|!s.sandbox_ui.has_preview() && !s.sandbox_ui.capture_busy());
        tap(&mut rt,"sandbox-toggle-capture");
        tap(&mut rt,grab);
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview() && s.sandbox_ui.decoded());
        rt.update_if(|s,_|{s.dispatch(Command::Select(origin,CharacterId::Kind));true});
        wait_for(&mut rt,&rx,|s|s.selection.is_some_and(|v|v.character==CharacterId::Kind) && s.conversation.as_ref().is_some_and(|v|v.character==CharacterId::Kind) && !s.sandbox_ui.has_preview());
        rt.update_if(|s,_|{let o=s.origin().unwrap();s.dispatch(Command::Select(o,origin.character));true});
        wait_for(&mut rt,&rx,|s|s.selection.is_some_and(|v|v.character==origin.character) && s.conversation.as_ref().is_some_and(|v|v.character==origin.character));
        if !rt.state.sandbox_ui.attach_menu_open { tap(&mut rt,"sandbox-toggle-capture"); }
        tap(&mut rt,grab);
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.has_preview() && s.sandbox_ui.decoded());
        rt.update_if(|s,_|{s.draft.replace_text("Кадры для проверки");s.draft_changed();true});
        tap(&mut rt,"chat-send");
        wait_for(&mut rt,&rx,|s|!s.sandbox_ui.has_preview()&&!s.sandbox_ui.message_pending()&&s.conversation.as_ref().is_some_and(|v|v.requests.requests.iter().any(|r|matches!(r.snapshot.state,RequestState::Finished(RequestOutcome::Success(_))))));
        let message=rt.state.conversation.as_ref().unwrap().messages.iter().find(|m|m.role==MessageRole::User&&m.content=="Кадры для проверки").unwrap();
        assert_eq!(message.fields["provenance"],serde_json::json!({"source":expected_source,"perspective":"player","representation":"frame","trigger":"explicit_send"}));
        let id=message.event_id;let parts=parse_message_content(&message.fields["content"]).unwrap();
        assert_eq!(parts.iter().filter(|part|part.asset().is_some()).count(),1);
        assert_wire(requests.recv_timeout(Duration::from_secs(3)).unwrap(),"Кадры для проверки",&parts);
        assert!(rt.state.draft.text.is_empty());
        assert!(rt.find("sandbox-buffer-screen-start").is_none());
        assert!(rt.find("sandbox-auto-attach-indicator").is_none());
        std::fs::write(executable.with_extension("sh.fail"), b"").unwrap();
        rt.update_if(|s,_|{s.draft.replace_text("Только текст");s.draft_changed();true});
        tap(&mut rt,"chat-send");
        let text_wire = requests.recv_timeout(Duration::from_secs(8)).expect("text send must not use capture");
        let text = text_wire["messages"].as_array().unwrap().iter().find(|m|m["role"]=="user"&&m["content"].as_str().is_some_and(|v|v.contains("Только текст")));
        assert!(text.is_some(), "text should be sent without a new image");
        wait_for(&mut rt,&rx,|s|!s.sandbox_ui.message_pending());
        assert!(!rt.state.sandbox_ui.capture_busy());
        server.join().unwrap();
        drop(rt);drop(rx);
        let (mut rt,rx)=open_with_capture(&profile,Some(capture));
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==id)));
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);true});
        let snapshot=rt.state.conversation.as_ref().unwrap();
        let message=snapshot.messages.iter().find(|m|m.event_id==id).unwrap();
        assert_eq!(parse_message_content(&message.fields["content"]).unwrap(),parts);
        assert_eq!(message.fields["provenance"]["source"],expected_source);
        assert!(!rt.state.sandbox_ui.has_preview());
        rt.update_if(|s,_|{s.sandbox_open_image(id,1);true});
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.messages.image.as_ref().is_some_and(|v|v.result.as_ref().is_some_and(|r|r.as_ref().is_ok_and(|i|i.is_ready()&&i.error().is_none()))));
        screenshots.capture(&mut rt,"sandbox-native-capture-reopened");
    }

    #[test]
    fn sandbox_image_series_loads_visible_parts_and_fences_hidden_or_foreign_receipts() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{api::ChatApi,character::CharacterId,timeline::{conversation::{ConversationAudience,ConversationMessage,ConversationSpeaker},domain::TimelineMessagePart,storage::assets::TimelineAssetStore}};
        use super::super::{sandbox_state::ChangePhase,sandbox_thumbnails::ThumbnailKey};
        let profile=Profile(std::env::temp_dir().join(format!("rune-series-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);let mut screenshots=Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.conversation.is_some());
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);true});
        let origin=rt.state.origin().unwrap();let who=origin.character;
        let store=TimelineAssetStore::new(profile.0.join("TimelineAssets"),8*1024*1024).unwrap();
        let source=[include_bytes!("../../../assets/avatars/crazy.png").as_slice(),include_bytes!("../../../assets/avatars/kind.png").as_slice(),include_bytes!("../../../assets/avatars/mila.png").as_slice()];
        let assets:Vec<_>=source.iter().map(|bytes|store.import("image/png",*bytes).unwrap()).collect();
        let single=neuromita::timeline::file_attachments::compose_local_file_message(who,String::new(),TimelineMessagePart::Image{asset:assets[0].clone()}).unwrap();
        let single_id=ChatApi::publish_conversation_message(single).unwrap();
        rt.update_if(|s,_|{s.dispatch(Command::Refresh);true});
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==single_id)));
        let single_key=ThumbnailKey{event:single_id,part:0,asset:assets[0].clone()};
        wait_thumbnail(&mut rt,&rx,&single_key);
        let single_widget=format!("sandbox-attachment-{}-0",single_id.0);
        screenshots.capture_at(&mut rt,"sandbox-single-thumbnail",Some(&single_widget));
        let parts:Vec<_>=(0..6).map(|i|TimelineMessagePart::Image{asset:assets[i%3].clone()}).collect();
        let mut message=ConversationMessage::new("series-fixture",ConversationSpeaker::Player,serde_json::to_value(parts).unwrap(),[who]);
        message.audience=ConversationAudience::player_to(who);
        let event=ChatApi::publish_conversation_message(message).unwrap();
        rt.update_if(|s,_|{s.dispatch(Command::Refresh);true});
        wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==event)));
        let toggle=format!("sandbox-image-series-toggle-{}",event.0);
        let strip=format!("sandbox-image-series-strip-{}",event.0);
        let tile=|i|format!("sandbox-attachment-{}-{i}",event.0);
        let first_key=ThumbnailKey{event,part:0,asset:assets[0].clone()};
        assert!(!rt.state.sandbox_ui.messages.series_expanded(event));
        assert!(rt.presented(&strip).is_none());
        screenshots.capture_at(&mut rt,"sandbox-image-series-collapsed",Some(&toggle));
        tap(&mut rt,&toggle);
        for part in 0..4 {
            wait_thumbnail(&mut rt,&rx,&ThumbnailKey{event,part,asset:assets[part%3].clone()});
        }
        let rect=rt.presented(&tile(0)).unwrap().0;
        assert!((rect[2]-128.0).abs()<1.0&&(rect[3]-80.0).abs()<1.0,"filmstrip tile: {rect:?}");
        screenshots.capture_at(&mut rt,"sandbox-image-series",Some(&strip));
        tap(&mut rt,&toggle);assert!(!rt.state.sandbox_ui.messages.series_expanded(event));assert!(rt.presented(&strip).is_none());
        screenshots.capture_at(&mut rt,"sandbox-image-series-collapsed",Some(&toggle));
        tap(&mut rt,&toggle);assert!(rt.presented(&strip).is_some());
        let last=tile(5);rt.update_if(|_,tx|{tx.scroll_into_view(&last);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let last_key=ThumbnailKey{event,part:5,asset:assets[2].clone()};
        wait_thumbnail(&mut rt,&rx,&last_key);
        tap(&mut rt,&tile(5));
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.messages.image.as_ref().is_some_and(|v|v.result.is_some()));
        let ticket=rt.state.sandbox_ui.messages.image.as_ref().unwrap().ticket;
        rt.update_if(|s,_|{s.dispatch(Command::Select(origin,CharacterId::Kind));true});
        wait_for(&mut rt,&rx,|s|s.selection.is_some_and(|v|v.character==CharacterId::Kind)&&s.conversation.as_ref().is_some_and(|v|v.character==CharacterId::Kind));
        assert!(rt.state.sandbox_ui.messages.image.is_none());assert!(rt.state.sandbox_ui.messages.thumbnails.get(&last_key).is_some());
        assert!(rt.state.conversation.as_ref().unwrap().messages.iter().any(|m|m.event_id==event));
        assert!(!rt.state.apply(UiUpdate::MessageImage(origin,ticket,Ok(source[2].to_vec()))));
        rt.update_if(|s,_|{s.sandbox_open_image(event,5);true});
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.messages.image.as_ref().is_some_and(|v|v.result.as_ref().is_some_and(Result::is_ok)));
        rt.update_if(|s,_|{s.sandbox_ui.messages.image=None;true});
        let kind_origin=rt.state.origin().unwrap();rt.update_if(|s,_|{s.dispatch(Command::Select(kind_origin,who));true});
        wait_for(&mut rt,&rx,|s|s.selection.is_some_and(|v|v.character==who)&&s.conversation.as_ref().is_some_and(|v|v.character==who));
        let bubble=format!("sandbox-bubble-{}-0",event.0);
        rt.update_if(|_,tx|{tx.scroll_into_view(&bubble);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let (x,y)=rt.find(&bubble).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"sandbox-message-delete");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_some_and(|v|matches!(v.phase,ChangePhase::Confirm(_))));
        tap(&mut rt,"sandbox-change-confirm");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_none()&&s.conversation.as_ref().is_some_and(|v|!v.messages.iter().any(|m|m.event_id==event)));
        assert!(rt.presented(&strip).is_none());assert!(rt.state.sandbox_ui.messages.thumbnails.get(&first_key).is_none());
        rt.update_if(|s,_|{s.sandbox_open_image(event,0);true});assert!(rt.state.sandbox_ui.messages.image.is_none());
    }

    #[test]
    fn sandbox_inspector_layout_and_dispatch_use_projected_state() {
        use super::super::sandbox_state::InspectorTab;
        use neuromita::{
            audio::controller::{SpeechSessionPhase, SpeechSessionSnapshot},
            presentation::StandardSettingsEdit,
            settings::SettingsArea,
        };
        let (mut state, mut commands) = State::fixture_with_command_channel();
        state.settings = Some(super::super::settings_state::fixture());
        let values = &mut std::sync::Arc::make_mut(state.settings.as_mut().unwrap()).values;
        values.speech.asr.enabled = true;
        values.speech.asr.instant_send = false;
        values.game_link.ignore_requests = false;
        state.connection = Connection::Connected("fixture".into());
        state.selection = Some(ChatSelection { character: neuromita::character::CharacterId::Crazy, revision: 1 });
        state.game_sessions = Some(0);
        state.sandbox_ui.capture = Some(crate::desktop_common::capture::View {
            available: true, cameras: Vec::new(), camera_ids: Vec::new(),
            camera_inventory: uuid::Uuid::nil(), busy: false, frames: std::sync::Arc::from([]),
            preview_id: None, preview_origin: None, status: String::new(),
        });
        state.navigate(Page::Sandbox);
        state.sandbox_ui.inspector_open = true;
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        let rect = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("missing {key}")).0;
        let settle = |rt: &mut Runtime<State>| { rt.frame(0.016); rt.settle_all(); rt.frame(0.016); };
        settle(&mut rt);
        for (w, h) in [(1440.0, 900.0), (1120.0, 680.0)] {
            rt.set_viewport((w,h), 1.0);
            for (tab, key) in [
                (InspectorTab::Session, "sandbox-inspector-session"),
                (InspectorTab::State, "sandbox-inspector-state"),
                (InspectorTab::Debug, "sandbox-inspector-debug"),
                (InspectorTab::Actions, "sandbox-inspector-actions"),
            ] {
                settle(&mut rt);
                tap(&mut rt, key);
                assert_eq!(rt.state.sandbox_ui.inspector, tab);
                let popup = rect(&rt, "sandbox-inspector");
                assert!(popup[0] >= 0.0 && popup[1] >= 0.0 && popup[0] + popup[2] <= w + 1.0 && popup[1] + popup[3] <= h + 1.0);
                if tab == InspectorTab::Session {
                    let rows = ["game", "voice", "mic", "rag", "screen", "webcam"];
                    let switches = ["game", "voice", "mic", "rag", "screen", "webcam"];
                    let x = rect(&rt, "sandbox-mic-toggle")[0];
                    let mut y = 0.0;
                    for (row, switch) in rows.into_iter().zip(switches) {
                        let top = rect(&rt, &format!("sandbox-status-{row}"))[1];
                        assert!(top > y, "row order {row}");
                        y = top;
                        assert!((rect(&rt, &format!("sandbox-{switch}-toggle"))[0]-x).abs() <= 0.6);
                        assert!(rt.find(&format!("sandbox-status-{row}-settings")).is_none());
                    }
                    assert!(rt.find("sandbox-status-game-action").is_some());
                    assert!(rt.find("sandbox-status-mic-action").is_some());
                    assert!(rt.find("sandbox-status-screen-ready").is_some());
                    assert!(rt.find("sandbox-status-webcam-action").is_some());
                    assert!(rt.find("sandbox-mic-instant-row").is_none());
                    assert!(rt.find("sandbox-capability-observations-divider").is_none());
                }
                assert!(rt.find("sandbox-game-requests-toggle").is_none());
                assert!(!rt.a11y_json().contains("Запросы из игры"));
                if tab == InspectorTab::State {
                    assert!(rect(&rt,"sandbox-state-actions-divider")[1] < rect(&rt,"sandbox-open-memory")[1]);
                }
                if tab == InspectorTab::Debug {
                    assert!(rect(&rt,"sandbox-debug-actions-divider")[1] < rect(&rt,"sandbox-debug-request")[1]);
                }
                if tab == InspectorTab::Actions {
                    assert!(rt.find("sandbox-history").is_some() && rt.find("sandbox-clear").is_some());
                }
            }
        }
        rt.pointer_move(1.0, 1.0);
        let mut images = Screenshots::new();
        for (tab, name) in [(InspectorTab::Session,"inspector-session"),(InspectorTab::State,"inspector-state"),(InspectorTab::Debug,"inspector-debug"),(InspectorTab::Actions,"inspector-more")] {
            rt.update(move |s, _| s.sandbox_ui.inspector = tab);
            settle(&mut rt);
            images.capture(&mut rt, name);
        }
        rt.update(|s, _| {
            s.sandbox_ui.inspector = InspectorTab::Session;
            s.game_sessions = Some(2);
            s.asr_ui.session = SpeechSessionSnapshot { phase: SpeechSessionPhase::Listening, ..Default::default() };
        });
        settle(&mut rt);
        assert!(rt.find("sandbox-status-game-ready").is_some() && rt.find("sandbox-status-mic-ready").is_some());
        rt.update(|s, _| s.asr_ui.session.phase = SpeechSessionPhase::Failed);
        settle(&mut rt);
        assert!(rt.find("sandbox-status-mic-off").is_some());
        assert!(rt.a11y_json().contains("Ошибка микрофона") || rt.a11y_json().contains("Не удалось открыть микрофон"));
        while commands.try_recv().is_ok() {}
        tap(&mut rt,"sandbox-game-toggle");
        assert!(matches!(commands.try_recv().unwrap(), Command::SaveStandard(_, StandardSettingsEdit::GameLink(v)) if !v.enabled && !v.ignore_requests));
        tap(&mut rt,"sandbox-mic-toggle");
        assert!(commands.try_recv().is_err(), "pending save should lock other toggles");
        rt.update(|s,_| { s.apply(UiUpdate::AdminError("rejected".into())); });
        settle(&mut rt);
        assert!(rt.find("sandbox-status-game-ready").is_some(), "rejection changed the observed permission");
        tap(&mut rt,"sandbox-screen-toggle");
        assert!(matches!(commands.try_recv().unwrap(), Command::SaveStandard(_, StandardSettingsEdit::Capture(v)) if !v.screen_allowed && v.webcam_allowed));
        rt.update(|s,_| {
            let snapshot = std::sync::Arc::make_mut(s.settings.as_mut().unwrap());
            snapshot.values.capture.screen_allowed = false;
            s.settings_ui.observe(&snapshot.values,true);
        });
        settle(&mut rt);
        assert!(rt.find("sandbox-status-screen-off").is_some());
        rt.update(|_,tx| tx.focus("sandbox-webcam-toggle",true));
        settle(&mut rt);
        assert_eq!(rt.presented_focus_key(),Some("sandbox-webcam-toggle"));
        rt.key(rune::KeyEvent { key:rune::Key::Text(" ".into()), mods:Default::default() });
        settle(&mut rt);
        assert!(matches!(commands.try_recv().unwrap(), Command::SaveStandard(_, StandardSettingsEdit::Capture(v)) if !v.screen_allowed && !v.webcam_allowed));
        rt.update(|s,_| s.settings_ui.failed());
        settle(&mut rt);
        tap(&mut rt,"sandbox-mic-toggle");
        assert!(matches!(commands.try_recv().unwrap(), Command::AsrWorkerEnabled(false)));
        assert!(commands.try_recv().is_err());
        rt.update(|_,tx| tx.focus("sandbox-open-character-settings",true));
        settle(&mut rt);
        assert_eq!(rt.presented_focus_key(),Some("sandbox-open-character-settings"));
        rt.key(rune::KeyEvent { key:rune::Key::Tab, mods:Default::default() });
        settle(&mut rt);
        assert_ne!(rt.presented_focus_key(),Some("sandbox-open-character-settings"));
        rt.update(|_,tx| tx.focus("sandbox-open-character-settings",true));
        settle(&mut rt);
        rt.key(rune::KeyEvent { key:rune::Key::Text(" ".into()), mods:Default::default() });
        settle(&mut rt);
        assert_eq!(rt.state.page,Page::Settings);
        assert!(matches!(rt.state.settings_ui.tab,super::super::settings_state::Tab::Section(SettingsArea::Characters)));
        assert_eq!(rt.state.characters_ui.selected,neuromita::character::CharacterId::Crazy);
        assert!(!rt.state.sandbox_ui.inspector_open);
        rt.update(|s,_| {
            s.settings_ui.failed();
            s.select_settings_tab(super::super::settings_state::Tab::Section(SettingsArea::Games));
        });
        settle(&mut rt);
        rt.update(|_, tx| tx.scroll_into_view("game-ignore-requests"));
        settle(&mut rt);
        while commands.try_recv().is_ok() {}
        tap(&mut rt,"game-ignore-requests");
        assert!(matches!(commands.try_recv().unwrap(), Command::SaveStandard(_, StandardSettingsEdit::GameLink(v)) if v.enabled && v.ignore_requests));
        rt.update(|s,_| {
            s.settings_ui.failed();
            s.select_settings_tab(super::super::settings_state::Tab::Section(SettingsArea::Asr));
        });
        settle(&mut rt);
        assert!(rt.find("settings-instant").is_some());
    }

    #[test]
    fn sandbox_workspace_layout_selection_attachment_and_confirmation_use_native_owner() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use super::super::sandbox_state::{InspectorTab, ChangeKind, ChangePhase};
        use neuromita::{character::CharacterId, timeline::domain::parse_message_content};
        let profile=Profile(std::env::temp_dir().join(format!("rune-sandbox-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        let mut screenshots = Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.selection.is_some() && s.conversation.is_some());
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.sandbox_ui.inspector,InspectorTab::Session);
        let first=rt.state.origin().unwrap();
        screenshots.capture(&mut rt,"sandbox-empty");
        for (w,h) in [(1440.0,900.0),(1120.0,680.0)] {
            rt.set_viewport((w,h),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            let chat=rt.presented("sandbox-chat-host").unwrap().0;
            let header=rt.presented("sandbox-header").unwrap().0;
            let character=rt.presented("sandbox-character-trigger").unwrap().0;
            let model=rt.presented("sandbox-active-model").unwrap().0;
            let settings=rt.presented("sandbox-inspector-toggle").unwrap().0;
            assert!((header[0]+header[2]/2.0-character[0]-character[2]/2.0).abs()<1.0,"character not centered: {header:?}, {character:?}");
            assert!(character[0]+character[2]<=model[0] && model[0]+model[2]<=settings[0],"header overlaps: {character:?}, {model:?}, {settings:?}");
            assert!(rt.presented("sandbox-clear").is_none() && rt.presented("sandbox-history").is_none() && rt.presented("sandbox-refresh").is_none());
            assert!(rt.presented("sandbox-inspector").is_none());
            assert!(rt.presented("sandbox-empty-state").is_some());
            let composer=rt.presented("chat-composer").unwrap().0;
            assert!(composer[2] <= 780.1,"composer width: {composer:?}");
            assert!(composer[1]+composer[3] < h-60.0,"empty composer should sit near the greeting: {composer:?}");
            tap(&mut rt,"sandbox-inspector-toggle");
            let inspector=rt.presented("sandbox-inspector").unwrap().0;
            let trigger=rt.presented("sandbox-inspector-toggle").unwrap().0;
            assert!((inspector[2]-320.0).abs()<1.0,"inspector width: {inspector:?}");
            assert!(inspector[0]>=0.0 && inspector[1]>=0.0 && inspector[0]+inspector[2]<=trigger[0]+1.0 && inspector[1]+inspector[3]<=h+1.0,"popup placement: {inspector:?}, {trigger:?}");
            assert_eq!(rt.presented("sandbox-chat-host").unwrap().0,chat,"popup resized conversation");
            tap(&mut rt,"sandbox-inspector-close");
            assert!(!rt.state.sandbox_ui.inspector_open);
            tap(&mut rt,"sandbox-inspector-toggle");
            rt.key(rune::KeyEvent { key:rune::Key::Escape, mods:Default::default() });
            rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            assert!(!rt.state.sandbox_ui.inspector_open,"Escape must dismiss context popup");
            tap(&mut rt,"sandbox-inspector-toggle");
            rt.pointer_down(chat[0]+4.0,chat[1]+4.0);rt.pointer_up(chat[0]+4.0,chat[1]+4.0);
            rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            assert!(!rt.state.sandbox_ui.inspector_open,"outside click must dismiss context popup");
            for key in ["nav-home","chat-input","sandbox-toggle-capture","sandbox-microphone","chat-send","sandbox-character-trigger"] {
                let (r,_)=rt.presented(key).unwrap_or_else(||panic!("missing {key}"));
                assert!(r[2]>0.0 && r[3]>0.0 && r[0]>=0.0 && r[1]>=0.0 && r[0]+r[2]<=w+1.0 && r[1]+r[3]<=h+1.0,"{key} clipped: {r:?}");
            }
        }
        tap(&mut rt,"sandbox-inspector-toggle");
        screenshots.capture(&mut rt,"sandbox-context-session");
        tap(&mut rt,"sandbox-inspector-state");
        assert_eq!(rt.state.sandbox_ui.inspector,InspectorTab::State);
        assert!(rt.state.sandbox_ui.inspector_open);
        assert!(rt.find("sandbox-character-state").is_some());
        screenshots.capture(&mut rt,"sandbox-state");
        tap(&mut rt,"sandbox-inspector-debug");
        assert!(rt.find("sandbox-debug-session").is_some());
        tap(&mut rt,"sandbox-debug-request");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.diagnostics.ready());
        assert!(rt.find("sandbox-diagnostics-dialog").is_some());
        screenshots.capture(&mut rt,"sandbox-debug");
        rt.key(rune::KeyEvent { key:rune::Key::Escape, mods:Default::default() });
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.state.sandbox_ui.diagnostics.open);
        tap(&mut rt,"sandbox-inspector-toggle");
        tap(&mut rt,"sandbox-inspector-session");
        tap(&mut rt,"sandbox-inspector-close");
        tap(&mut rt,"sandbox-character-trigger");
        tap(&mut rt,"sandbox-character-Kind");
        wait_for(&mut rt,&rx,|s|s.selection.is_some_and(|v|v.character==CharacterId::Kind) && s.conversation.as_ref().is_some_and(|v|v.character==CharacterId::Kind));
        assert!(!rt.state.sandbox_ui.diagnostics.open);
        tap(&mut rt,"sandbox-character-trigger");tap(&mut rt,"sandbox-character-Crazy");
        wait_for(&mut rt,&rx,|s|s.origin().is_some_and(|o|o.character==CharacterId::Crazy && o.selection_revision!=first.selection_revision) && s.conversation.as_ref().is_some_and(|v|v.character==CharacterId::Crazy));
        let origin=rt.state.origin().unwrap();
        let path=profile.0.join("sandbox-attachment.txt");
        let count=rt.state.conversation.as_ref().unwrap().messages.len();
        rt.update_if(|s,_|{s.stage_file(first,path.clone());true});
        assert!(rt.state.sandbox_ui.file.is_none());
        rt.update_if(|s,_|{s.draft.replace_text("Проверка вложения");s.draft_changed();s.stage_file(origin,path.clone());s.commit_file();true});
        wait_for(&mut rt,&rx,|s|!s.sandbox_ui.message_pending());
        assert!(rt.state.sandbox_ui.file.is_some());
        assert_eq!(rt.state.draft.text,"Проверка вложения");
        assert!(rt.state.error.is_some());
        screenshots.capture(&mut rt,"sandbox-staged");
        rt.set_viewport((1120.0,680.0),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        for key in ["chat-input","chat-send","sandbox-file-discard","chat-scroll"] {
            let (r,_)=rt.presented(key).unwrap_or_else(||panic!("missing {key}"));
            assert!(r[2]>0.0 && r[3]>0.0 && r[1]>=0.0 && r[1]+r[3]<=681.0,"{key} clipped with staged media: {r:?}");
        }
        rt.set_viewport((1440.0,900.0),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        std::fs::write(&path,b"sandbox fixture").unwrap();
        rt.update_if(|s,_|{s.commit_file();true});
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.file.is_none() && s.conversation.as_ref().is_some_and(|v|v.messages.len()==count+1));
        let message=rt.state.conversation.as_ref().unwrap().messages.last().unwrap();
        assert_eq!(message.content,"Проверка вложения");
        assert_eq!(parse_message_content(&message.fields["content"]).unwrap().iter().filter(|part|part.asset().is_some()).count(),1);
        assert!(rt.state.draft.text.is_empty());
        let asset_key = format!("sandbox-attachment-{}-1",message.event_id.0);
        assert!(rt.find(&asset_key).is_some(), "committed attachment missing from history");
        assert!(rt.presented("sandbox-empty-state").is_none());
        let composer=rt.presented("chat-composer").unwrap().0;
        assert!(composer[1]+composer[3] > 860.0,"nonempty composer should be near the bottom: {composer:?}");
        screenshots.capture(&mut rt,"sandbox-session");
        check_history_navigation(&mut rt,&mut screenshots);
        tap(&mut rt,"sandbox-inspector-toggle");
        tap(&mut rt,"sandbox-inspector-actions");
        assert_eq!(rt.state.sandbox_ui.inspector,InspectorTab::Actions);
        for key in ["sandbox-history","sandbox-refresh","sandbox-clear","sandbox-reset-character","sandbox-header-guide"] { assert!(rt.find(key).is_some(),"missing {key}"); }
        screenshots.capture(&mut rt,"sandbox-actions");
        tap(&mut rt,"sandbox-clear");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_some_and(|v|v.kind==ChangeKind::Clear && matches!(v.phase,ChangePhase::Confirm(_))));
        tap(&mut rt,"sandbox-change-abort");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_none());
        assert_eq!(rt.state.conversation.as_ref().unwrap().messages.len(),count+1);
        tap(&mut rt,"sandbox-inspector-toggle");
        tap(&mut rt,"sandbox-clear");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_some_and(|v|matches!(v.phase,ChangePhase::Confirm(_))));
        tap(&mut rt,"sandbox-change-confirm");
        wait_for(&mut rt,&rx,|s|s.sandbox_ui.change.is_none() && s.conversation.as_ref().is_some_and(|v|v.messages.is_empty()));
        tap(&mut rt,"nav-home");
        assert_eq!(rt.state.page,Page::Home);
    }

    fn check_history_navigation(rt: &mut Runtime<State>, screenshots: &mut Screenshots) {
        let snapshot = rt.state.conversation.as_ref().unwrap();
        let saved = snapshot.messages.clone();
        let sample = saved.last().unwrap().clone();
        let rows: Vec<_> = (0..250).map(|i| {
            let mut row = sample.clone();
            row.event_id = neuromita::timeline::EventId(uuid::Uuid::new_v4());
            row.sequence = i;
            row.content = format!("UI history fixture {i}");
            row
        }).collect();
        let hidden = rows[100].event_id.0.to_string();
        let first = rows[200].event_id.0.to_string();
        let newest = rows[249].event_id.0.to_string();
        rt.update_if(move |s,tx| {
            let snapshot = s.conversation.as_mut().unwrap();
            snapshot.messages = rows;
            s.sandbox_ui.history.observe(snapshot.selection,snapshot.messages.len(),true);
            tx.scroll_to_bottom_instant("chat-scroll");
            true
        });
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.sandbox_ui.history.start(250),200);
        assert!(rt.presented(&newest).is_some());
        assert!(rt.presented(&hidden).is_none());
        rt.update_if(|_,tx| {tx.scroll_to_y("chat-scroll",0.0);true});
        rt.frame(0.016);rt.frame(0.016);
        assert!(!rt.state.sandbox_ui.chat_at_bottom);
        let before = rt.presented(&first).unwrap().0[1];
        let (x,y) = rt.find("sandbox-older").unwrap();
        rt.pointer_down(x,y);rt.pointer_up(x,y);
        rt.frame(0.016);rt.frame(0.016);
        assert_eq!(rt.state.sandbox_ui.history.start(250),150);
        assert!((rt.presented(&first).unwrap().0[1]-before).abs()<2.0,"prepend moved the reader anchor");
        assert!(rt.find("sandbox-jump-latest").is_some());
        tap(rt,"sandbox-jump-latest");
        for _ in 0..120 {
            if rt.state.sandbox_ui.chat_at_bottom { break; }
            rt.frame(0.016);
        }
        assert!(rt.state.sandbox_ui.chat_at_bottom);
        screenshots.capture(rt,"sandbox-scroll-fade");
        rt.update_if(move |s,tx| {
            let snapshot = s.conversation.as_mut().unwrap();
            snapshot.messages = saved;
            s.sandbox_ui.history = Default::default();
            s.sandbox_ui.history.observe(snapshot.selection,snapshot.messages.len(),true);
            tx.scroll_to_bottom_instant("chat-scroll");
            true
        });
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
    }

    #[test]
    fn native_update_review_fences_receipt_and_reports_preflight_failure() {
        use neuromita::updater::check::{NativeDownloadResult as D, NativeUpdateResult as U};
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-update-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        wait_for(&mut rt,&rx,|s|s.standard_editable());
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Updates));true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        fn click(rt:&mut Runtime<State>,key:&str){let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);}
        assert!(!rt.state.can_install_update());
        click(&mut rt,"updates-install");assert!(rt.state.standard_ui.update_review.is_none());
        let name=neuromita::updater::check::native_asset_name(std::env::consts::OS,std::env::consts::ARCH).unwrap().to_owned();
        let receipt=D::Verified{tag:"v9.0.0".into(),asset_name:name.clone(),size:1234,sha256:"a".repeat(64),reused:true};
        rt.update_if(|s,_|{s.apply(UiUpdate::NativeUpdateChecked(Ok(U::Available{tag:"v9.0.0".into(),asset_name:name})));s.apply(UiUpdate::NativeUpdateDownloaded(Ok(receipt.clone())))});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.state.can_install_update());
        click(&mut rt,"updates-install");assert_eq!(rt.state.standard_ui.update_review.as_ref(),Some(&receipt));
        let mut screenshots=Screenshots::new();screenshots.capture_at(&mut rt,"native-update-review",Some("updates-install-confirm"));
        click(&mut rt,"updates-install-cancel");assert!(rt.state.standard_ui.update_review.is_none());assert!(!rt.state.update_busy());
        click(&mut rt,"updates-install");rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::General);true});
        assert!(rt.state.standard_ui.update_review.is_none());
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Updates));true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"updates-install");
        rt.update_if(|s,tx|{assert!(!s.apply_rendered(UiUpdate::NativeUpdatePrepared(uuid::Uuid::new_v4(),Err("stale".into())),tx));false});
        assert!(rt.state.standard_ui.update_error.is_none());
        rt.update_if(|s,_|{s.apply(UiUpdate::NativeUpdateDownloaded(Ok(D::NotEligible(U::NotPublished))));true});
        assert!(rt.state.standard_ui.update_review.is_none());assert!(!rt.state.can_install_update());
        rt.update_if(|s,_|s.apply(UiUpdate::NativeUpdateDownloaded(Ok(receipt))));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"updates-install");click(&mut rt,"updates-install-confirm");
        assert!(rt.state.standard_ui.update_ticket.is_some());assert!(rt.state.update_busy());
        wait_for(&mut rt,&rx,|s|s.standard_ui.update_ticket.is_none());
        assert!(rt.state.standard_ui.update_error.as_ref().is_some_and(|e|e.contains("installed GUI executable")));
        assert!(rt.state.engine_live());
        assert!(!profile.0.join("updates/staged").exists());
    }

    #[test]
    fn beat_settings_index_shared_profile_cache_and_persist() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-beats-{}",uuid::Uuid::new_v4())));
        let music=profile.0.join("music");std::fs::create_dir_all(&music).unwrap();
        let sr=16000u32;let frames=sr*2;let mut wav=Vec::new();
        wav.extend_from_slice(b"RIFF");wav.extend_from_slice(&(36+frames*2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());wav.extend_from_slice(&(sr*2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");wav.extend_from_slice(&(frames*2).to_le_bytes());
        for n in 0..frames {let value:i16=if n%(sr/2)<sr/100&&n>0{20000}else{0};wav.extend_from_slice(&value.to_le_bytes());}
        std::fs::write(music.join("a.wav"),&wav).unwrap();std::fs::write(music.join("b.wav"),&wav).unwrap();
        fn click(rt:&mut Runtime<State>,key:&str){let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);}
        fn enter(rt:&mut Runtime<State>){rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Games));s.settings_ui.expanded.insert("game-beat",true);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        let (mut rt,rx)=open(&profile);wait_for(&mut rt,&rx,|s|s.standard_editable());enter(&mut rt);
        wait_for(&mut rt,&rx,|s|s.standard_ui.beat_ticket.is_none()&&s.standard_ui.beat_view.is_some());
        assert!(!rt.state.standard_ui.beat_view.as_ref().unwrap().as_ref().unwrap().ready);
        click(&mut rt,"beats-folder");assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Folder);
        rt.resolve_file_dialog(Some(music.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.beats.media_root.as_ref()==Some(&music));
        click(&mut rt,"beats-enable");wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.beats.enabled);
        click(&mut rt,"beats-index");assert!(rt.state.standard_ui.beat_indexing);
        wait_for(&mut rt,&rx,|s|s.standard_ui.beat_ticket.is_none());
        let summary=rt.state.standard_ui.beat_result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!((summary.scanned,summary.generated,summary.cache_hits,summary.failed),(2,1,1,0));
        assert_eq!(rt.state.standard_ui.beat_view.as_ref().unwrap().as_ref().unwrap().stats.entries,1);
        click(&mut rt,"beats-index");wait_for(&mut rt,&rx,|s|s.standard_ui.beat_ticket.is_none());
        assert_eq!(rt.state.standard_ui.beat_result.as_ref().unwrap().as_ref().unwrap().cache_hits,2);
        assert!(!rt.state.apply(UiUpdate::BeatProgress(uuid::Uuid::new_v4(),Default::default())));
        let mut screenshots=Screenshots::new();screenshots.capture_at(&mut rt,"beat-cache",Some("beats-index"));
        drop(rt);drop(rx);
        let (mut rt,rx)=open(&profile);wait_for(&mut rt,&rx,|s|s.standard_editable());enter(&mut rt);
        assert_eq!(rt.state.settings.as_ref().unwrap().values.beats,neuromita::settings::BeatSettings{enabled:true,media_root:Some(music.clone())});
        wait_for(&mut rt,&rx,|s|s.standard_ui.beat_ticket.is_none()&&s.standard_ui.beat_view.is_some());
        assert_eq!(rt.state.standard_ui.beat_view.as_ref().unwrap().as_ref().unwrap().stats.entries,1);
        click(&mut rt,"beats-clear");wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.beats==Default::default());
        click(&mut rt,"beats-refresh");wait_for(&mut rt,&rx,|s|s.standard_ui.beat_ticket.is_none());
        let view=rt.state.standard_ui.beat_view.as_ref().unwrap().as_ref().unwrap();assert!(!view.ready);assert_eq!(view.stats.entries,1);
    }

    #[test]
    fn standard_games_and_reminders_use_durable_core_owners() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{games::{UserGameCommand,seabattle::Phase}, reminders::{AmbiguousPolicy,NonexistentPolicy}};
        let profile=Profile(std::env::temp_dir().join(format!("rune-standard-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        wait_for(&mut rt,&rx,|s|s.selection.is_some() && s.standard_editable());
        let mut screenshots=Screenshots::new();
        fn click(rt:&mut Runtime<State>,key:&str){
            let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);
        }
        use super::super::game_windows::{self, GameWindow, Kind, Intent, Snapshot};
        fn game_runtime(s:&State,kind:Kind)->(Runtime<GameWindow>,mpsc::Receiver<(Kind,Intent)>) {
            let (send,recv)=mpsc::channel();
            let mut game=Runtime::new(GameWindow::test(kind,s,move|kind,_,intent|{let _=send.send((kind,intent));}),game_windows::view,(800.0,730.0),Env::new(true,1.0));
            game.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
            game.frame(0.016);game.settle_all();game.frame(0.016);
            (game,recv)
        }
        fn game_click(rt:&mut Runtime<State>,game:&mut Runtime<GameWindow>,recv:&mpsc::Receiver<(Kind,Intent)>,key:&str){
            let snapshot=Snapshot::from_state(&rt.state);
            game.update_if(move|s,tx|{s.observe(snapshot);tx.scroll_into_view(key);true});game.frame(0.016);game.settle_all();game.frame(0.016);
            let (x,y)=game.find(key).unwrap_or_else(||panic!("missing game window control {key}"));
            game.pointer_down(x,y);game.pointer_up(x,y);game.frame(0.016);game.settle_all();game.frame(0.016);
            let (kind,intent)=recv.try_recv().unwrap_or_else(|e|panic!("game window control {key} must submit intent: {e}"));
            rt.update_if(move|s,_|{s.game_intent(kind,intent);true});
        }
        fn game_capture(rt:&Runtime<State>,game:&mut Runtime<GameWindow>,screenshots:&mut Screenshots,name:&str,size:(u32,u32)) {
            let snapshot=Snapshot::from_state(&rt.state);
            game.update_if(move|s,_|{s.observe(snapshot);true});game.set_viewport((size.0 as f32,size.1 as f32),1.0);game.frame(0.016);game.settle_all();game.frame(0.016);
            if let Some((dir,gpu,renderer))=&mut screenshots.target {
                let target=rune::render::Offscreen::new(&gpu.device,size.0,size.1);
                renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,&target,game);
                rune::render::write_png(&dir.join(format!("rune-{name}.png")),size.0,size.1,&target.read(&gpu.device)).unwrap();
            }
        }
        fn settled(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>){wait_for(rt,rx,|s|!s.standard_ui.sea_battle.pending);}
        fn board(rt:&Runtime<State>)->&neuromita::games::GameProjection{rt.state.standard_ui.sea_battle.view.as_ref().unwrap().board.as_ref().unwrap()}
        tap(&mut rt,"settings-tab-home");click(&mut rt,"sea-open");settled(&mut rt,&rx);
        assert!(rt.state.standard_ui.sea_battle.view.as_ref().unwrap().key.is_none());
        assert!(rt.find("sea-start").is_none());
        let (mut game,game_rx)=game_runtime(&rt.state,Kind::SeaBattle);
        game_click(&mut rt,&mut game,&game_rx,"sea-auto");assert!(!rt.state.standard_ui.sea_battle.auto_reactions);
        game_click(&mut rt,&mut game,&game_rx,"sea-start");settled(&mut rt,&rx);assert_eq!(board(&rt).phase,Phase::Placement);
        assert!(board(&rt).opponent_board.iter().all(|r|r==".........."));
        let initial=rt.state.standard_ui.sea_battle.view.as_ref().unwrap().key;
        game_click(&mut rt,&mut game,&game_rx,"sea-own-A1");settled(&mut rt,&rx);
        assert!(board(&rt).own_board[0].starts_with("SSSS"));
        let current=rt.state.standard_ui.sea_battle.view.as_ref().unwrap().clone();
        assert_ne!(current.key,initial);
        let character=rt.state.standard_ui.sea_battle.character.unwrap();
        rt.update_if(|s,_|s.dispatch(Command::SeaBattle(character,Some((initial,UserGameCommand::Close)))));
        wait_for(&mut rt,&rx,|s|s.standard_ui.sea_battle.error.is_some());
        assert_eq!(rt.state.standard_ui.sea_battle.view.as_ref(),Some(&current));
        game_click(&mut rt,&mut game,&game_rx,"sea-length-3");game_click(&mut rt,&mut game,&game_rx,"sea-own-J10");settled(&mut rt,&rx);
        assert!(rt.state.standard_ui.sea_battle.error.is_some());
        assert_eq!(rt.state.standard_ui.sea_battle.view.as_ref(),Some(&current));
        game_click(&mut rt,&mut game,&game_rx,"sea-random");settled(&mut rt,&rx);
        assert!(board(&rt).remaining.is_empty(),"{:?}",rt.state.standard_ui.sea_battle.error);
        assert_eq!(board(&rt).own_board.iter().map(|r|r.bytes().filter(|b|*b==b'S').count()).sum::<usize>(),20);
        let saved=rt.state.standard_ui.sea_battle.view.as_ref().unwrap().clone();
        game_capture(&rt,&mut game,&mut screenshots,"sea-battle-window",(800,650));
        assert!(rt.find("sea-board-own").is_none());
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Games));true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"minigames-sea");
        wait_for(&mut rt,&rx,|s|s.standard_editable()&&!s.settings.as_ref().unwrap().values.minigames.sea_battle);
        assert!(!rt.state.permits_game_start(neuromita::games::GameId::SeaBattle));
        assert!(rt.state.permits_game_start(neuromita::games::GameId::Chess));
        assert_eq!(rt.state.standard_ui.sea_battle.view.as_ref(),Some(&saved));
        screenshots.capture_at(&mut rt,"game-permissions",Some("minigames-sea"));
        drop(game);drop(game_rx);
        tap(&mut rt,"settings-tab-models");click(&mut rt,"settings-section-models-reminders");
        rt.update_if(|s,_|{s.standard_ui.reminder_zone.replace_text("Europe/Berlin");true});rt.frame(0.016);rt.settle_all();
        click(&mut rt,"reminders-zone-save");wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.reminders.timezone.as_str()=="Europe/Berlin");
        click(&mut rt,"reminders-ambiguous-late");wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.reminders.policy.ambiguous==AmbiguousPolicy::Latest);
        click(&mut rt,"reminders-nonexistent-reject");wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.reminders.policy.nonexistent==NonexistentPolicy::Reject);
        let expected=rt.state.settings.as_ref().unwrap().values.reminders.clone();
        screenshots.capture_at(&mut rt,"standard-reminders",Some("reminders-zone"));
        click(&mut rt,"settings-section-models-web");
        rt.update_if(|s,_|{s.standard_ui.web.endpoint.replace_text("https://search.example.org/search");s.standard_ui.web.hosts.replace_text("docs.example.org");true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"web-config-save");wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.tools.web.search_endpoint.is_some());
        let web=rt.state.settings.as_ref().unwrap().values.tools.web.clone();
        screenshots.capture_at(&mut rt,"standard-web-tools",Some("web-search-endpoint"));
        drop(rt);drop(rx);
        let (mut rt,rx)=open(&profile);
        wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.standard_editable());
        assert_eq!(rt.state.settings.as_ref().unwrap().values.reminders,expected);
        assert_eq!(rt.state.settings.as_ref().unwrap().values.tools.web,web);
        assert!(!rt.state.settings.as_ref().unwrap().values.minigames.sea_battle);
        tap(&mut rt,"settings-tab-home");click(&mut rt,"sea-open");settled(&mut rt,&rx);
        assert_eq!(rt.state.standard_ui.sea_battle.view.as_ref(),Some(&saved));
        let (mut game,game_rx)=game_runtime(&rt.state,Kind::SeaBattle);
        game_click(&mut rt,&mut game,&game_rx,"sea-close");settled(&mut rt,&rx);
        assert!(rt.state.standard_ui.sea_battle.view.as_ref().unwrap().board.is_none());
        let snapshot=Snapshot::from_state(&rt.state);
        game.update_if(move|s,tx|{s.observe(snapshot);tx.scroll_into_view("sea-start");true});game.frame(0.016);game.settle_all();game.frame(0.016);
        let (x,y)=game.find("sea-start").unwrap();game.pointer_down(x,y);game.pointer_up(x,y);game.frame(0.016);
        assert!(game_rx.try_recv().is_err(),"disabled match start dispatched");
        drop(game);drop(game_rx);
        click(&mut rt,"game-chess-open");wait_for(&mut rt,&rx,|s|!s.standard_ui.chess.pending);
        let (mut game,game_rx)=game_runtime(&rt.state,Kind::Chess);
        game_click(&mut rt,&mut game,&game_rx,"game-chess-new");wait_for(&mut rt,&rx,|s|!s.standard_ui.chess.pending);
        assert!(rt.state.standard_ui.chess.game.as_ref().is_some_and(|g|g.player_turn()));
        game_click(&mut rt,&mut game,&game_rx,"game-square-e2");game_click(&mut rt,&mut game,&game_rx,"game-square-e4");wait_for(&mut rt,&rx,|s|!s.standard_ui.chess.pending);
        assert!(rt.state.standard_ui.chess.game.as_ref().is_some_and(|g|g.moves.first().is_some_and(|m|m=="e2e4")&&g.moves.len()==2));
        game_capture(&rt,&mut game,&mut screenshots,"chess-window",(620,730));
        assert!(rt.find("game-square-a8").is_none());
        game_click(&mut rt,&mut game,&game_rx,"game-chess-close");wait_for(&mut rt,&rx,|s|!s.standard_ui.chess.pending);
        assert!(rt.state.standard_ui.chess.game.is_none());
    }

    #[test]
    fn dataset_browser_pages_filters_exports_and_deletes_native_records() {
        use neuromita::finetune::{FineTuneSettings,FineTuneStore,FineTuneSample,UtcTimestamp,Retention,Rating,RatingFilter,SampleMessage,MessageRole};
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-data-browser-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&profile.0).unwrap();let directory=profile.0.join("datasets");
        FineTuneSettings::create_new(&profile.0.join("finetune.json"),&FineTuneSettings::new(directory.clone(),false,Retention::Unlimited).unwrap()).unwrap();
        let store=FineTuneStore::open(directory).unwrap();let mut ids=Vec::new();
        for i in 0..45 {let mut sample=FineTuneSample::new(UtcTimestamp::parse("2026-11-30T23:59:59.999999999Z").unwrap(),if i%2==0{"Crazy"}else{"Kind"},Some("fixture".into()),vec![SampleMessage::text(MessageRole::User,"input")],"output");sample.rating=Some(if i%2==0{Rating::Positive}else{Rating::Negative});store.append_sample(&sample,Retention::Unlimited).unwrap();if i%2==0{ids.push(sample.id);}}
        let (mut rt,rx)=open(&profile);
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Datasets));true});
        wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy&&s.dataset_active().is_some());
        fn click(rt:&mut Runtime<State>,key:&str){let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);}
        click(&mut rt,"dataset-browser-open");assert!(rt.state.standard_ui.dataset_browser.is_some());
        assert_eq!(rt.state.dataset_active().unwrap().samples.matched,45);
        click(&mut rt,"dataset-rating-value");tap(&mut rt,"dataset-rating-option-positive");
        rt.update_if(|s,_|{let b=s.standard_ui.dataset_browser.as_mut().unwrap();b.start.replace_text("2026-11-30");b.end.replace_text("2026-11-30");true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"dataset-filter-apply");wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy&&s.dataset_active().is_some_and(|v|v.query.filters.rating==RatingFilter::PositiveOnly));
        assert_eq!(rt.state.dataset_active().unwrap().samples.matched,23);
        let mut screenshots=Screenshots::new();screenshots.capture(&mut rt,"dataset-browser");
        click(&mut rt,"dataset-page-next");wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy&&s.dataset_active().is_some_and(|v|v.query.offset==20));
        assert_eq!(rt.state.dataset_active().unwrap().samples.rows.iter().map(|r|r.id).collect::<Vec<_>>(),ids[20..]);
        click(&mut rt,"dataset-export");assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Save);
        let output=profile.0.join("filtered.jsonl");rt.resolve_file_dialog(Some(output.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy&&s.standard_ui.dataset_export.is_some());assert_eq!(rt.state.standard_ui.dataset_export.as_ref().unwrap().as_ref().unwrap().written,23);
        assert!(std::fs::read_to_string(&output).unwrap().lines().all(|line|serde_json::from_str::<serde_json::Value>(line).unwrap()["character_id"]=="Crazy"));
        let id=ids[20];click(&mut rt,&format!("dataset-inspect-{id}"));wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy&&s.dataset_active().is_some_and(|v|v.preview.as_ref().is_some_and(|p|p.id==id)));
        let preview=rt.state.dataset_active().unwrap().preview.as_ref().unwrap();assert!(preview.text.contains("[user]\ninput")&&preview.text.contains("[response]\noutput"));
        screenshots.capture(&mut rt,"dataset-preview");click(&mut rt,"dataset-preview-back");
        let key=format!("dataset-delete-{id}");click(&mut rt,&key);assert_eq!(rt.state.standard_ui.dataset_browser.as_ref().unwrap().delete,Some(id));
        click(&mut rt,"dataset-delete-cancel");assert_eq!(store.stats().unwrap().total,45);
        click(&mut rt,&key);screenshots.capture(&mut rt,"dataset-delete");click(&mut rt,"dataset-delete-confirm");
        wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy&&s.dataset_active().is_some_and(|v|v.samples.matched==22));
        assert_eq!(store.list(&Default::default(),100).unwrap().matched,44);assert!(!rt.state.dataset_active().unwrap().samples.rows.iter().any(|r|r.id==id));
        click(&mut rt,"dataset-browser-close");assert!(rt.state.standard_ui.dataset_browser.is_none());
    }

    #[test]
    fn chat_presentation_settings_apply_to_sandbox_and_persist() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{api::ChatApi, request::UserInput,timeline::domain::MessageRole};
        let profile=Profile(std::env::temp_dir().join(format!("rune-chat-presentation-{}",uuid::Uuid::new_v4())));std::fs::create_dir_all(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.settings.is_some());
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::General);s.settings_ui.expanded.insert("chat",true);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        fn click(rt:&mut Runtime<State>,key:&str){let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);}
        click(&mut rt,"chat-bubble-width-down");wait_for(&mut rt,&rx,|s|s.settings.as_ref().is_some_and(|v|v.values.interface.chat_presentation.max_bubble_width==550&&v.persisted_revision==Some(v.revision))&&!s.settings_locked());
        click(&mut rt,"settings-chat-timestamps");wait_for(&mut rt,&rx,|s|s.settings.as_ref().is_some_and(|v|!v.values.interface.chat_presentation.show_timestamps&&v.persisted_revision==Some(v.revision))&&!s.settings_locked());
        click(&mut rt,"settings-chat-system");wait_for(&mut rt,&rx,|s|s.settings.as_ref().is_some_and(|v|!v.values.interface.chat_presentation.show_system_messages&&v.persisted_revision==Some(v.revision))&&!s.settings_locked());
        let mut screenshots=Screenshots::new();screenshots.capture_at(&mut rt,"chat-presentation-settings",Some("settings-structured-off"));
        let who=rt.state.selection.unwrap().character;let event=ChatApi::publish_message(who,UserInput::new("A sufficiently long message to test bubble width. ".repeat(12)).unwrap()).unwrap();
        rt.update_if(|s,_|{s.navigate(Page::Sandbox);s.dispatch(Command::Refresh);true});wait_for(&mut rt,&rx,|s|s.conversation.as_ref().is_some_and(|v|v.messages.iter().any(|m|m.event_id==event)));
        let key=format!("sandbox-bubble-{}-0",event.0);let timestamp=format!("sandbox-message-timestamp-{}-0",event.0);
        assert!(rt.presented(&key).unwrap().0[2]<=550.1);assert!(rt.find(&timestamp).is_none());
        let system=neuromita::timeline::EventId(uuid::Uuid::new_v4());
        rt.update_if(|s,tx|{let v=s.conversation.as_mut().unwrap();let mut message=v.messages.iter().find(|m|m.event_id==event).unwrap().clone();message.event_id=system;message.role=MessageRole::System;message.content="System fixture".into();v.messages.push(message);tx.scroll_to_bottom_instant("chat-scroll");true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let system_key=format!("sandbox-bubble-{}-0",system.0);assert!(rt.find(&system_key).is_none());
        rt.update_if(|s,_|{std::sync::Arc::make_mut(s.settings.as_mut().unwrap()).values.interface.chat_presentation.show_system_messages=true;true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);assert!(rt.find(&system_key).is_some());
        rt.update_if(|s,_|{let p=&mut std::sync::Arc::make_mut(s.settings.as_mut().unwrap()).values.interface.chat_presentation;p.show_timestamps=true;p.max_bubble_width=0;true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);assert!(rt.find(&timestamp).is_some());assert!(rt.presented(&key).unwrap().0[2]>550.0);
        drop(rt);drop(rx);let (rt,rx)=open(&profile);assert_eq!(rt.state.settings.as_ref().unwrap().values.interface.chat_presentation,neuromita::settings::ChatPresentationSettings{max_bubble_width:550,show_timestamps:false,show_system_messages:false});drop(rt);drop(rx);
    }

    #[test]
    fn data_and_mcp_settings_use_native_owners() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        let profile=Profile(std::env::temp_dir().join(format!("rune-data-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        wait_for(&mut rt,&rx,|s|s.standard_editable());
        let mut screenshots=Screenshots::new();
        fn click(rt:&mut Runtime<State>,key:&str){let target=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&target);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);tap(rt,key);}
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Datasets));true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy);
        assert!(rt.state.standard_ui.dataset.as_ref().is_some_and(|v|v.is_ok()),"dataset refresh: {:?}",rt.state.standard_ui.dataset.as_ref().and_then(|v|v.as_ref().err()));
        click(&mut rt,"dataset-config-save");
        assert!(rt.state.standard_ui.dataset_busy,"dataset save not dispatched: dirty={}, valid={:?}, conflict={}, error={:?}",rt.state.standard_ui.dataset_draft.dirty(),rt.state.standard_ui.dataset_draft.value(),rt.state.standard_ui.dataset_draft.conflict,rt.state.error);
        wait_for(&mut rt,&rx,|s|!s.standard_ui.dataset_busy);
        assert!(rt.state.standard_ui.dataset.as_ref().is_some_and(|v|v.as_ref().is_ok_and(|d|d.config.is_some())),"dataset save: {:?}",rt.state.standard_ui.dataset.as_ref().and_then(|v|v.as_ref().err()));
        assert!(!neuromita::finetune::FineTuneSettings::load(&profile.0.join("finetune.json")).unwrap().enabled);
        screenshots.capture_at(&mut rt,"data-config",Some("dataset-config-save"));
        assert!(rt.find("mcp-enable").is_none());
        rt.update_if(|s,tx|{tx.scroll_to_x("settings-tab-viewport",s.settings_ui.tab_scroll.get().max[0]);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"settings-tab-mcp");
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.settings_ui.tab,super::super::settings_state::Tab::Mcp);
        assert!(rt.find("dataset-config-save").is_none());
        assert!(rt.find("mcp-enable").is_some());
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();drop(listener);
        rt.update_if(|s,_|{s.standard_ui.mcp.endpoint.replace_text(format!("http://{address}/mcp"));s.standard_ui.mcp.enabled=true;s.standard_ui.mcp.write=false;s.standard_ui.mcp.content=false;true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"mcp-apply");
        wait_for(&mut rt,&rx,|s|s.standard_ui.mcp_status.as_ref().is_some_and(|v|v.endpoint==format!("http://{address}/mcp")));
        assert!(rt.state.standard_ui.mcp_status.as_ref().unwrap().active,"MCP: {:?}",rt.state.standard_ui.mcp_status);
        let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            use serde_json::{json,Value};
            async fn decode(response:reqwest::Response)->Value{let body=response.text().await.unwrap();let data=body.lines().filter_map(|line|line.strip_prefix("data:").map(str::trim)).find(|v|!v.is_empty()).unwrap_or(&body);serde_json::from_str(data).unwrap_or_else(|e|panic!("{e}: {body}"))}
            let request=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(8)).build().unwrap().post(format!("http://{address}/mcp")).header("Accept","application/json, text/event-stream");
            let initial=request.try_clone().unwrap().json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"rune-test","version":"1"}}})).send().await.unwrap().error_for_status().unwrap();
            let session=initial.headers().get("mcp-session-id").unwrap().clone();let body=decode(initial).await;let protocol=body["result"]["protocolVersion"].as_str().unwrap();
            let request=request.header("mcp-session-id",session).header("mcp-protocol-version",protocol);
            request.try_clone().unwrap().json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).send().await.unwrap().error_for_status().unwrap();
            for (id,name,args,expected) in [(2,"presenter_memory_recall",json!({}),"--allow-content"),(3,"presenter_graph",json!({"action":"apply"}),"--allow-write")] {
                let result=decode(request.try_clone().unwrap().json(&json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})).send().await.unwrap().error_for_status().unwrap()).await;
                assert!(result["error"].to_string().contains(expected),"{result}");
            }
        });
        wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().is_some_and(|v|v.values.mcp.enabled));
        screenshots.capture_at(&mut rt,"mcp-active",Some("mcp-apply"));
        click(&mut rt,"mcp-enable");click(&mut rt,"mcp-apply");
        wait_for(&mut rt,&rx,|s|s.standard_ui.mcp_status.as_ref().is_some_and(|v|!v.active));
        assert!(std::net::TcpStream::connect_timeout(&address,Duration::from_secs(1)).is_err());
        wait_for(&mut rt,&rx,|s|s.standard_editable()&&!s.settings.as_ref().unwrap().values.mcp.enabled);
        rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Games));true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.state.settings.as_ref().unwrap().values.game_link.ignore_requests);
        click(&mut rt,"game-ignore-requests");
        wait_for(&mut rt,&rx,|s|s.standard_editable()&&s.settings.as_ref().unwrap().values.game_link.ignore_requests);
        drop(rt);drop(rx);
        let (mut rt,rx)=open(&profile);rt.update_if(|s,_|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Datasets));true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        wait_for(&mut rt,&rx,|s|s.standard_ui.dataset.as_ref().is_some_and(|v|v.as_ref().is_ok_and(|d|d.active.is_some())));
        screenshots.capture_at(&mut rt,"data-active",Some("dataset-clear"));
        assert!(rt.state.settings.as_ref().unwrap().values.game_link.ignore_requests);
        tap(&mut rt,"nav-sandbox");
        wait_for(&mut rt,&rx,|s|s.sandbox_live()&&s.standard_editable());
        tap(&mut rt,"sandbox-inspector-toggle");
        let connections=rt.state.game_sessions;
        click(&mut rt,"sandbox-game-requests-toggle");
        wait_for(&mut rt,&rx,|s|s.standard_editable()&&!s.settings.as_ref().unwrap().values.game_link.ignore_requests);
        assert_eq!(rt.state.game_sessions,connections);
        screenshots.capture_at(&mut rt,"sandbox-game-requests",Some("sandbox-game-requests-toggle"));
    }

    #[test]
    fn engine_hardware_refresh_and_managed_cleanup_use_real_desktop_owner() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use super::super::engine_state::Maintenance;
        let profile=Profile(std::env::temp_dir().join(format!("rune-engine-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        let mut screenshots = Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.engine_ui.hardware.is_some() && s.engine_ui.runtime_observed);
        tap(&mut rt,"settings-tab-engine");
        assert!(rt.find("engine-workspace").is_some());
        #[cfg(not(windows))]
        {
            let inventory=rt.state.engine_ui.hardware.as_ref().unwrap();
            assert!(inventory.devices.is_empty());
            assert!(inventory.errors.iter().any(|e|e.contains("not implemented")));
        }
        tap(&mut rt,"engine-refresh");
        assert!(rt.state.engine_ui.refreshing);
        rt.update_if(|s,_|{s.engine_refresh();true});
        wait_for(&mut rt,&rx,|s|!s.engine_ui.refreshing);
        assert!(rt.state.engine_ui.hardware_error.is_none());
        assert!(rt.state.engine_ui.hardware.is_some());
        tap(&mut rt,"engine-open-hub");
        assert_eq!(rt.state.page,Page::AiHub);
        rt.update_if(|s,_|{s.navigate(Page::Settings);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let runtime=profile.0.join("AIData/NativeRuntime");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::create_dir_all(profile.0.join("AIData/NativeModels/revisions")).unwrap();
        let user_file=runtime.join("user-file.txt");
        std::fs::write(&user_file,b"not owned by native installer").unwrap();
        let orphan=profile.0.join("AIData/.NativeRuntime.native-staging").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::write(orphan.join("interrupted.tmp"),b"fixture interrupted install").unwrap();
        fn scroll(rt:&mut Runtime<State>,key:&'static str) {
            rt.update_if(|_,tx|{tx.scroll_into_view(key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        }
        scroll(&mut rt,"engine-clean");tap(&mut rt,"engine-clean");
        assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Confirm));
        assert!(orphan.exists());
        scroll(&mut rt,"engine-clean-cancel");tap(&mut rt,"engine-clean-cancel");
        assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Idle));
        assert!(orphan.exists());
        scroll(&mut rt,"engine-clean");tap(&mut rt,"engine-clean");
        scroll(&mut rt,"engine-clean-confirm");tap(&mut rt,"engine-clean-confirm");
        assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Running));
        wait_for(&mut rt,&rx,|s|matches!(s.engine_ui.maintenance,Maintenance::Finished(_)));
        assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Finished(Ok(1))));
        assert!(!orphan.exists());
        assert_eq!(std::fs::read(&user_file).unwrap(),b"not owned by native installer");
        scroll(&mut rt,"engine-clean");tap(&mut rt,"engine-clean");
        scroll(&mut rt,"engine-clean-confirm");tap(&mut rt,"engine-clean-confirm");
        wait_for(&mut rt,&rx,|s|matches!(s.engine_ui.maintenance,Maintenance::Finished(_)));
        assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Finished(Ok(0))));
        screenshots.capture_at(&mut rt,"engine-maintenance",Some("engine-clean"));
    }

    #[test]
    fn engine_status_distinguishes_unobserved_failure_and_disconnection() {
        use super::super::engine_state::Maintenance;
        use neuromita::ai_runtime::{AiService,runtime_status::{RuntimePhase, ServiceRuntimeStatus}};
        let mut s=State::fixture();
        assert!(!s.engine_ui.runtime_observed);
        assert!(s.apply(UiUpdate::RuntimeStatus(RuntimeSnapshot::default())));
        assert!(s.engine_ui.runtime_observed);
        assert!(!s.apply(UiUpdate::RuntimeStatus(RuntimeSnapshot::default())));
        let mut snapshot=RuntimeSnapshot::default();
        snapshot.services.insert(AiService::Embedding,ServiceRuntimeStatus{phase:RuntimePhase::Failed,last_error:Some("fixture worker failure".into()),..Default::default()});
        assert!(s.apply(UiUpdate::RuntimeStatus(snapshot)));
        assert_eq!(s.runtime_status.service(AiService::Embedding).phase,RuntimePhase::Failed);
        s.engine_ui.refreshing=true;
        s.engine_ui.maintenance=Maintenance::Running;
        s.apply(UiUpdate::Failed("fixture disconnect".into()));
        assert!(!s.engine_ui.runtime_observed && !s.engine_ui.refreshing);
        assert_eq!(s.engine_ui.hardware_error.as_deref(),Some("fixture disconnect"));
        assert!(matches!(s.engine_ui.maintenance,Maintenance::Finished(Err(ref e)) if e=="fixture disconnect"));
        assert!(!s.apply(UiUpdate::RuntimeCleaned(Ok(1))));
        s.engine_review_cleanup();
        assert!(!s.engine_can_clean());
    }

    #[test]
    fn character_workspace_saves_independent_profile_and_refreshes_prompt_inventory() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{character::CharacterId,settings::PresetSelection};
        let profile=Profile(std::env::temp_dir().join(format!("rune-character-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        wait_for(&mut rt,&rx,|s|s.selection.is_some() && s.characters_ui.ready());
        let active=rt.state.selection.unwrap();
        assert_eq!(active.character,CharacterId::Crazy);
        tap(&mut rt,"api-add");
        wait_for(&mut rt,&rx,|s|s.api_ui.selected.is_some()&&!s.api_ui.busy());
        let preset=rt.state.api_ui.selected.unwrap();
        tap(&mut rt,"api-provider-value");tap(&mut rt,"api-provider-ollama");tap(&mut rt,"api-save");
        wait_for(&mut rt,&rx,|s|!s.api_ui.busy()&&s.api_ui.record().is_some_and(|r|r.configured));
        tap(&mut rt,"settings-tab-characters");
        tap(&mut rt,"characters-select-Kind");
        assert_eq!(rt.state.characters_ui.selected,CharacterId::Kind);
        assert_eq!(rt.state.selection,Some(active));
        wait_for(&mut rt,&rx,|s|s.characters_ui.debug.as_ref().is_some_and(|(id,_,_)|*id==CharacterId::Kind));
        let fixture_set=profile.0.join("Prompts/Kind/FixturePack");
        std::fs::create_dir_all(&fixture_set).unwrap();
        std::fs::write(fixture_set.join("main_template.txt"),"fixture prompt").unwrap();
        std::fs::write(fixture_set.join("info.json"),r#"{"author":"Fixture Author","version":"7","description":"Fixture description"}"#).unwrap();
        tap(&mut rt,"characters-reload");
        wait_for(&mut rt,&rx,|s|s.characters_ui.available_sets().any(|set|set.name=="FixturePack"));
        let index=rt.state.characters_ui.available_sets().position(|set|set.name=="FixturePack").unwrap();
        tap(&mut rt,"characters-prompt-value");tap(&mut rt,&format!("characters-prompt-option-{index}"));
        assert_eq!(rt.state.characters_ui.effective_prompt().unwrap().author,"Fixture Author");
        assert!(rt.state.characters_ui.dirty());
        tap(&mut rt,"characters-select-Crazy");assert_eq!(rt.state.characters_ui.selected,CharacterId::Kind);
        assert_eq!(rt.state.settings.as_ref().unwrap().values.characters.kind.prompt_set,None);
        fn scroll(rt:&mut Runtime<State>,key:&'static str){rt.update_if(|_,tx|{tx.scroll_into_view(key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        scroll(&mut rt,"settings-section-characters-provider");tap(&mut rt,"settings-section-characters-provider");
        scroll(&mut rt,"characters-common-value");tap(&mut rt,"characters-common-value");tap(&mut rt,&format!("characters-common-{}",preset.0));
        assert_eq!(rt.state.characters_ui.draft.presets.reply,PresetSelection::Specific(preset));
        assert_eq!(rt.state.characters_ui.draft.presets.initiate,PresetSelection::Specific(preset));
        scroll(&mut rt,"characters-split");tap(&mut rt,"characters-split");
        scroll(&mut rt,"characters-react-value");tap(&mut rt,"characters-react-value");tap(&mut rt,"characters-react-active");
        let expected=rt.state.characters_ui.draft.clone();
        assert_eq!(expected.presets.react,PresetSelection::Active);
        tap(&mut rt,"characters-save");assert!(rt.state.characters_ui.pending());
        wait_for(&mut rt,&rx,|s|!s.characters_ui.pending());
        assert!(!rt.state.characters_ui.dirty(),"{:?}",rt.state.characters_ui.error);
        assert_eq!(rt.state.settings.as_ref().unwrap().values.characters.kind,expected);
        assert_eq!(rt.state.selection,Some(active));
        scroll(&mut rt,"settings-section-characters-history");tap(&mut rt,"settings-section-characters-history");
        scroll(&mut rt,"characters-history-open");tap(&mut rt,"characters-history-open");
        wait_for(&mut rt,&rx,|s|s.characters_ui.history.as_ref().is_some_and(|h|h.pending.is_none()));
        let history=rt.state.characters_ui.history.as_ref().unwrap();
        assert!(history.error.is_none(),"{:?}",history.error);
        assert_eq!(history.page.as_ref().unwrap().character,CharacterId::Kind);
        assert_eq!(rt.state.selection,Some(active));
        tap(&mut rt,"characters-history-close");assert!(rt.state.characters_ui.history.is_none());
        drop(rt);drop(rx);
        let (rt,_rx)=open(&profile);
        let settings=&rt.state.settings.as_ref().unwrap().values;
        assert_eq!(settings.characters.kind,expected);assert_eq!(settings.characters.crazy,Default::default());
    }

    #[test]
    fn character_memory_editor_commits_and_transfers_without_switching_chat() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{character::CharacterId,memory::MemoryState};
        let profile=Profile(std::env::temp_dir().join(format!("rune-memory-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        let mut screenshots = Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.selection.is_some() && s.characters_ui.ready());
        let active=rt.state.selection.unwrap();
        tap(&mut rt,"settings-tab-characters");tap(&mut rt,"characters-select-Kind");
        fn scroll(rt:&mut Runtime<State>,key:&'static str){rt.update_if(|_,tx|{tx.scroll_into_view(key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        fn ready(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>){
            wait_for(rt,rx,|s|s.characters_ui.memory.as_ref().is_some_and(|d|d.pending.is_none()));
            let d=rt.state.characters_ui.memory.as_ref().unwrap();assert!(d.error.is_none(),"{:?}",d.error);assert!(d.page.is_some());
        }
        scroll(&mut rt,"settings-section-characters-history");tap(&mut rt,"settings-section-characters-history");
        scroll(&mut rt,"characters-memory-open");tap(&mut rt,"characters-memory-open");ready(&mut rt,&rx);
        assert_eq!(rt.state.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().character(),CharacterId::Kind);
        tap(&mut rt,"memory-add");tap(&mut rt,"memory-content");rt.paste("fixture memory A".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"memory-save");assert!(rt.state.characters_ui.memory.as_ref().unwrap().pending.is_some());ready(&mut rt,&rx);
        let id=rt.state.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().records().iter().find(|r|r.content=="fixture memory A").unwrap().id;
        let key=format!("memory-record-{}",id.0);
        let current=|s:&State|s.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().records().iter().find(|r|r.id==id).unwrap().clone();
        tap(&mut rt,&key);tap(&mut rt,"memory-content");rt.key(rune::KeyEvent {key:rune::Key::Command('a'),mods:rune::Mods{cmd:true,..Default::default()}});rt.paste("fixture memory B".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"memory-save");ready(&mut rt,&rx);assert_eq!(current(&rt.state).content,"fixture memory B");
        tap(&mut rt,&key);screenshots.capture(&mut rt,"character-memory");tap(&mut rt,"memory-protect");ready(&mut rt,&rx);assert!(current(&rt.state).protected);
        tap(&mut rt,&key);tap(&mut rt,"memory-delete");assert!(rt.state.characters_ui.memory.as_ref().unwrap().pending.is_none());assert!(rt.find("memory-delete-confirm").is_none());
        tap(&mut rt,"memory-protect");ready(&mut rt,&rx);assert!(!current(&rt.state).protected);
        tap(&mut rt,&key);tap(&mut rt,"memory-forget");ready(&mut rt,&rx);assert_eq!(current(&rt.state).state,MemoryState::Forgotten);
        tap(&mut rt,&key);tap(&mut rt,"memory-restore");ready(&mut rt,&rx);assert_eq!(current(&rt.state).state,MemoryState::Active);
        tap(&mut rt,"memory-export");assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Save);
        let archive=profile.0.join("memory-export.json");rt.resolve_file_dialog(Some(archive.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);ready(&mut rt,&rx);
        let json:serde_json::Value=serde_json::from_slice(&std::fs::read(&archive).unwrap()).unwrap();assert_eq!(json["source_character"],"Kind");assert_eq!(json["scope"],"retained_memory_records");
        tap(&mut rt,&key);tap(&mut rt,"memory-delete");assert_eq!(current(&rt.state).state,MemoryState::Active);
        tap(&mut rt,"memory-delete-confirm");ready(&mut rt,&rx);assert_eq!(current(&rt.state).state,MemoryState::Deleted);
        tap(&mut rt,"memory-close");tap(&mut rt,"characters-select-Cappie");scroll(&mut rt,"characters-memory-open");tap(&mut rt,"characters-memory-open");ready(&mut rt,&rx);
        assert!(!rt.state.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().records().iter().any(|r|r.id==id));
        tap(&mut rt,"memory-import");assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Open);
        rt.resolve_file_dialog(Some(archive.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);ready(&mut rt,&rx);
        assert!(!rt.state.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().records().iter().any(|r|r.id==id));
        screenshots.capture(&mut rt,"character-memory-import");
        tap(&mut rt,"memory-import-cancel");assert!(rt.find("memory-import-confirm").is_none());
        assert!(!rt.state.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().records().iter().any(|r|r.id==id));
        tap(&mut rt,"memory-import");rt.resolve_file_dialog(Some(archive.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);ready(&mut rt,&rx);
        tap(&mut rt,"memory-import-confirm");ready(&mut rt,&rx);assert_eq!(current(&rt.state).content,"fixture memory B");assert_eq!(current(&rt.state).state,MemoryState::Active);assert_eq!(rt.state.selection,Some(active));
        drop(rt);drop(rx);
        let (mut rt,rx)=open(&profile);wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.characters_ui.ready());
        tap(&mut rt,"settings-tab-characters");tap(&mut rt,"characters-select-Kind");scroll(&mut rt,"settings-section-characters-history");tap(&mut rt,"settings-section-characters-history");scroll(&mut rt,"characters-memory-open");tap(&mut rt,"characters-memory-open");ready(&mut rt,&rx);assert_eq!(current(&rt.state).state,MemoryState::Deleted);
        tap(&mut rt,"memory-close");tap(&mut rt,"characters-select-Cappie");scroll(&mut rt,"characters-memory-open");tap(&mut rt,"characters-memory-open");ready(&mut rt,&rx);assert_eq!(current(&rt.state).state,MemoryState::Active);
    }

    #[test]
    fn character_inspector_reads_filters_exports_and_previews_scoped_data() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{character::CharacterId,api::{ChatApi,VariableTransferApi},timeline::domain::TimelineMessagePart,presentation::character_inspector::InspectorKind};
        use neuromita::timeline::storage::assets::TimelineAssetStore;
        let profile=Profile(std::env::temp_dir().join(format!("rune-inspector-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);let mut screenshots=Screenshots::new();
        wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.characters_ui.ready());
        let active=rt.state.selection.unwrap();
        let vars=std::collections::BTreeMap::from([("alpha",serde_json::json!("fixture text")),("beta",serde_json::json!(7)),("gamma",serde_json::json!("another text"))]);
        let format="neuromita-user-character-variables";let scope="user_variables_only";
        let bytes=serde_json::to_vec(&(format,1u32,scope,CharacterId::Kind,&vars)).unwrap();
        let checksum=ring::digest::digest(&ring::digest::SHA256,&bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
        let archive=serde_json::to_vec(&serde_json::json!({"format":format,"version":1,"scope":scope,"source_character":CharacterId::Kind,"variables":vars,"checksum_sha256":checksum})).unwrap();
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let preview=VariableTransferApi::preview_import(CharacterId::Kind,&archive).await.unwrap();
            VariableTransferApi::apply_confirmed(CharacterId::Kind,preview,true,&tokio_util::sync::CancellationToken::new()).await.unwrap();
        });
        let store=TimelineAssetStore::new(profile.0.join("TimelineAssets"),8*1024*1024).unwrap();
        let bytes=include_bytes!("../../../assets/avatars/kind.png");let asset=store.import("image/png",bytes.as_slice()).unwrap();
        let message=neuromita::timeline::file_attachments::compose_local_file_message(CharacterId::Kind,String::new(),TimelineMessagePart::Image{asset:asset.clone()}).unwrap();
        let event=ChatApi::publish_conversation_message(message).unwrap();
        let other=neuromita::timeline::file_attachments::compose_local_file_message(CharacterId::Crazy,String::new(),TimelineMessagePart::Image{asset}).unwrap();
        ChatApi::publish_conversation_message(other).unwrap();
        fn scroll(rt:&mut Runtime<State>,key:&str){let key=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        fn click(rt:&mut Runtime<State>,key:&str){scroll(rt,key);tap(rt,key);}
        fn ready(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>){wait_for(rt,rx,|s|s.characters_ui.inspector.as_ref().is_some_and(|i|i.ready()));assert!(rt.state.characters_ui.inspector.as_ref().unwrap().error.is_none(),"{:?}",rt.state.characters_ui.inspector.as_ref().unwrap().error);}
        tap(&mut rt,"settings-tab-characters");tap(&mut rt,"characters-select-Kind");click(&mut rt,"settings-section-characters-history");click(&mut rt,"characters-data-open");ready(&mut rt,&rx);
        let snapshot=rt.state.characters_ui.inspector.as_ref().unwrap().snapshot.as_ref().unwrap();
        assert_eq!(snapshot.rows(InspectorKind::Variables).len(),3);
        assert_eq!(snapshot.rows(InspectorKind::Images).len(),1);assert_eq!(snapshot.rows(InspectorKind::Images)[0].image.unwrap().event,event);
        click(&mut rt,"inspector-extended");click(&mut rt,"inspector-row-0");screenshots.capture(&mut rt,"character-inspector-variables");
        click(&mut rt,"inspector-search");rt.paste("fixture".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.characters_ui.inspector.as_ref().unwrap().match_count(),1);
        click(&mut rt,"inspector-export");let file=profile.0.join("filtered.json");rt.resolve_file_dialog(Some(file.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);ready(&mut rt,&rx);
        let report:serde_json::Value=serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();assert_eq!(report["rows"].as_array().unwrap().len(),1);assert_eq!(report["rows"][0]["name"],"alpha");
        click(&mut rt,"inspector-tab-images");click(&mut rt,"inspector-row-0");ready(&mut rt,&rx);
        for _ in 0..100 {if rt.state.characters_ui.inspector.as_ref().unwrap().preview_ready(){break;}std::thread::sleep(Duration::from_millis(10));rt.frame(0.016);}
        assert!(rt.state.characters_ui.inspector.as_ref().unwrap().preview_ready());screenshots.capture(&mut rt,"character-inspector-images");
        click(&mut rt,"inspector-tab-embeddings");screenshots.capture(&mut rt,"character-inspector-embeddings");
        click(&mut rt,"inspector-tab-history");wait_for(&mut rt,&rx,|s|s.characters_ui.history.as_ref().is_some_and(|h|h.pending.is_none()));assert!(rt.state.characters_ui.inspector.is_none());
        click(&mut rt,"inspector-tab-variables");ready(&mut rt,&rx);assert_eq!(rt.state.selection,Some(active));
        click(&mut rt,"inspector-close");assert!(rt.state.characters_ui.inspector.is_none());assert!(!rt.state.inspector_result(uuid::Uuid::new_v4(),CharacterId::Kind,Err("stale".into())));
    }

    #[test]
    fn character_history_editor_exports_and_commits_scoped_changes() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{character::CharacterId,api::ChatApi,request::UserInput};
        let profile=Profile(std::env::temp_dir().join(format!("rune-history-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        let mut screenshots = Screenshots::new();wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.characters_ui.ready());
        let active=rt.state.selection.unwrap();
        let target=ChatApi::publish_message(CharacterId::Kind,UserInput::new("history-original".into()).unwrap()).unwrap();
        ChatApi::publish_message(CharacterId::Crazy,UserInput::new("history-private".into()).unwrap()).unwrap();
        tap(&mut rt,"settings-tab-characters");tap(&mut rt,"characters-select-Kind");
        fn scroll(rt:&mut Runtime<State>,key:&str){let key=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        fn ready(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>){wait_for(rt,rx,|s|s.characters_ui.history.as_ref().is_some_and(|h|h.pending.is_none()));let h=rt.state.characters_ui.history.as_ref().unwrap();assert!(h.error.is_none(),"{:?}",h.error);}
        scroll(&mut rt,"settings-section-characters-history");tap(&mut rt,"settings-section-characters-history");scroll(&mut rt,"characters-history-open");tap(&mut rt,"characters-history-open");ready(&mut rt,&rx);
        let key=format!("characters-history-message-{}",target.0);
        let page=|s:&State|s.characters_ui.history.as_ref().unwrap().page.as_ref().unwrap().messages.iter().map(|m|m.content.clone()).collect::<Vec<_>>();
        assert_eq!(page(&rt.state),["history-original"]);
        tap(&mut rt,&key);scroll(&mut rt,"history-edit-content");tap(&mut rt,"history-edit-content");rt.key(rune::KeyEvent{key:rune::Key::Command('a'),mods:rune::Mods{cmd:true,..Default::default()}});rt.paste("history-revised".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        scroll(&mut rt,"history-edit-save");tap(&mut rt,"history-edit-save");ready(&mut rt,&rx);assert_eq!(page(&rt.state),["history-original"]);
        scroll(&mut rt,"history-cancel");tap(&mut rt,"history-cancel");assert_eq!(page(&rt.state),["history-original"]);
        scroll(&mut rt,"history-edit-save");tap(&mut rt,"history-edit-save");ready(&mut rt,&rx);scroll(&mut rt,"history-confirm");tap(&mut rt,"history-confirm");ready(&mut rt,&rx);assert_eq!(page(&rt.state),["history-revised"]);
        tap(&mut rt,&key);screenshots.capture(&mut rt,"character-history");
        scroll(&mut rt,"history-export");tap(&mut rt,"history-export");let file=profile.0.join("history-text.json");rt.resolve_file_dialog(Some(file.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);ready(&mut rt,&rx);
        let json:serde_json::Value=serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();assert_eq!(json["messages"].as_array().unwrap().len(),1);assert_eq!(json["messages"][0]["content"],"history-revised");
        scroll(&mut rt,"history-hide");tap(&mut rt,"history-hide");ready(&mut rt,&rx);scroll(&mut rt,"history-confirm");tap(&mut rt,"history-confirm");ready(&mut rt,&rx);assert!(page(&rt.state).is_empty());
        ChatApi::publish_message(CharacterId::Kind,UserInput::new("clear first".into()).unwrap()).unwrap();
        ChatApi::publish_message(CharacterId::Kind,UserInput::new("clear second".into()).unwrap()).unwrap();
        tap(&mut rt,"characters-history-refresh");ready(&mut rt,&rx);assert_eq!(page(&rt.state),["clear first","clear second"]);
        scroll(&mut rt,"history-clear");tap(&mut rt,"history-clear");ready(&mut rt,&rx);assert_eq!(page(&rt.state).len(),2);
        scroll(&mut rt,"history-confirm");tap(&mut rt,"history-confirm");ready(&mut rt,&rx);assert!(page(&rt.state).is_empty());
        // A committed response with a failed follow-up read must invalidate the old prefix.
        rt.state.characters_ui.history.as_mut().unwrap().pending=Some(u64::MAX);
        assert!(rt.state.character_history_action_result(u64::MAX,CharacterId::Kind,Ok(crate::desktop_common::runtime::CharacterHistoryOutcome::Applied(Err("fixture refresh failure".into())))));
        assert!(rt.state.characters_ui.history.as_ref().unwrap().page.is_none());
        assert!(rt.state.characters_ui.history.as_ref().unwrap().actions.browse());
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"characters-history-refresh");ready(&mut rt,&rx);assert!(page(&rt.state).is_empty());
        assert_eq!(rt.state.selection,Some(active));scroll(&mut rt,"characters-history-close");tap(&mut rt,"characters-history-close");tap(&mut rt,"characters-select-Crazy");scroll(&mut rt,"characters-history-open");tap(&mut rt,"characters-history-open");ready(&mut rt,&rx);assert_eq!(page(&rt.state),["history-private"]);
    }

    #[test]
    fn character_maintenance_reviews_capacity_graph_and_rejects_stale_plans() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::{character::CharacterMemorySnapshot,memory::{MemoryCommand,MemoryId,MemoryKind,MemoryPriority,MemoryRecord,MemoryRelation,MemoryState}};
        let profile=Profile(std::env::temp_dir().join(format!("rune-maintenance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        let mut screenshots = Screenshots::new();wait_for(&mut rt,&rx,|s|s.selection.is_some()&&s.characters_ui.ready());
        let active=rt.state.selection.unwrap();
        tap(&mut rt,"settings-tab-characters");tap(&mut rt,"characters-select-Kind");
        fn scroll(rt:&mut Runtime<State>,key:&str){let key=key.to_owned();rt.update_if(move|_,tx|{tx.scroll_into_view(&key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        fn click(rt:&mut Runtime<State>,key:&str){scroll(rt,key);tap(rt,key);}
        fn settled(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>){wait_for(rt,rx,|s|s.characters_ui.memory.as_ref().is_some_and(|d|d.pending.is_none()));}
        fn ready(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>){settled(rt,rx);assert!(rt.state.characters_ui.memory.as_ref().unwrap().error.is_none(),"{:?}",rt.state.characters_ui.memory.as_ref().unwrap().error);}
        fn snapshot(rt:&Runtime<State>)->CharacterMemorySnapshot{rt.state.characters_ui.memory.as_ref().unwrap().page.as_ref().unwrap().snapshot().clone()}
        fn owner_edit(rt:&mut Runtime<State>,rx:&mpsc::Receiver<Update>,commands:Vec<MemoryCommand>){
            let ticket=uuid::Uuid::new_v4();let expected=snapshot(rt);assert!(rt.state.dispatch(Command::MemoryEdit(ticket,expected,commands)));
            let deadline=Instant::now()+Duration::from_secs(30);
            loop {let update=rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();match update{
                Update::MemorySaved(id) if id==ticket=>break,
                Update::MemoryEditError(id,e) if id==ticket=>panic!("fixture owner edit failed: {e}"),
                other=>if let Some(update)=UiUpdate::project(other){rt.update_if(|s,_|s.apply(update));}
            }}
        }
        click(&mut rt,"settings-section-characters-maintenance");click(&mut rt,"characters-maintenance-open");ready(&mut rt,&rx);
        let ids=[MemoryId(uuid::Uuid::new_v4()),MemoryId(uuid::Uuid::new_v4()),MemoryId(uuid::Uuid::new_v4()),MemoryId(uuid::Uuid::new_v4())];
        let mut protected=MemoryRecord::fact(ids[0],MemoryPriority::Low,"fixture protected");protected.protected=true;
        owner_edit(&mut rt,&rx,vec![MemoryCommand::ImportRecord{record:protected},MemoryCommand::ImportRecord{record:MemoryRecord::fact(ids[1],MemoryPriority::Critical,"fixture critical")},MemoryCommand::ImportRecord{record:MemoryRecord::fact(ids[2],MemoryPriority::Normal,"fixture graph source")}]);
        click(&mut rt,"memory-refresh");ready(&mut rt,&rx);
        let explicit=MemoryRelation{subject:"fixture".into(),predicate:"keeps".into(),object:"canonical".into()};
        let extracted=MemoryRelation{subject:"fixture".into(),predicate:"has".into(),object:"derived".into()};
        let revision=snapshot(&rt).source_revision(ids[2]).unwrap();
        owner_edit(&mut rt,&rx,vec![MemoryCommand::LinkEntities(explicit.clone()),MemoryCommand::ReplaceExtractedRelations{source:ids[2],expected_revision:revision,relations:vec![extracted.clone()]}]);
        click(&mut rt,"memory-refresh");ready(&mut rt,&rx);assert_eq!(snapshot(&rt).extracted_relations().len(),1);
        click(&mut rt,"memory-graph-open");
        assert_eq!(rt.state.characters_ui.memory.as_ref().unwrap().graph.as_ref().unwrap().page().total_edges,2);
        assert!(rt.find("memory-graph-canvas").is_some());assert!(rt.find("memory-graph-clear").is_none());
        screenshots.capture_at(&mut rt,"character-graph",Some("memory-graph-canvas"));
        click(&mut rt,"memory-graph-edge-0");assert!(rt.find("memory-graph-edge-back").is_some());
        screenshots.capture_at(&mut rt,"character-graph-source",Some("memory-graph-details"));
        click(&mut rt,"memory-graph-edge-back");click(&mut rt,"memory-graph-node-2");click(&mut rt,"memory-graph-focus");
        assert_eq!(rt.state.characters_ui.memory.as_ref().unwrap().graph.as_ref().unwrap().page().matching_edges,2);
        click(&mut rt,"memory-graph-zoom-in");click(&mut rt,"memory-graph-zoom-reset");click(&mut rt,"memory-graph-all");
        click(&mut rt,"memory-graph-search");rt.paste("DERIVED".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"memory-graph-submit");
        assert_eq!(rt.state.characters_ui.memory.as_ref().unwrap().graph.as_ref().unwrap().page().matching_edges,1);
        click(&mut rt,"memory-refresh");ready(&mut rt,&rx);
        assert_eq!(rt.state.characters_ui.memory.as_ref().unwrap().graph.as_ref().unwrap().page().matching_edges,1);
        assert_eq!(snapshot(&rt).relations().len(),2);assert_eq!(rt.state.selection,Some(active));
        click(&mut rt,"memory-graph-back");assert!(rt.state.characters_ui.memory.as_ref().unwrap().graph.is_none());
        click(&mut rt,&format!("memory-record-{}",ids[2].0));
        assert!(!rt.state.characters_ui.graph_reindex);click(&mut rt,"memory-graph-reindex");assert!(rt.state.characters_ui.memory.as_ref().unwrap().pending.is_none());
        click(&mut rt,"memory-graph-clear");ready(&mut rt,&rx);assert_eq!(snapshot(&rt).extracted_relations().len(),1);
        screenshots.capture_at(&mut rt,"character-graph-review",Some("memory-maintenance-confirm"));
        click(&mut rt,"memory-maintenance-confirm");ready(&mut rt,&rx);assert!(snapshot(&rt).extracted_relations().is_empty());assert!(snapshot(&rt).relations().contains(&explicit));
        click(&mut rt,"memory-capacity-limit/value/input");rt.key(rune::KeyEvent{key:rune::Key::Command('a'),mods:rune::Mods{cmd:true,..Default::default()}});rt.paste("2".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"memory-capacity-preview");ready(&mut rt,&rx);assert_eq!(snapshot(&rt).records().iter().filter(|r|r.kind==MemoryKind::Fact&&r.state==MemoryState::Active).count(),3);
        click(&mut rt,"memory-maintenance-cancel");assert!(rt.find("memory-maintenance-confirm").is_none());
        click(&mut rt,"memory-capacity-preview");ready(&mut rt,&rx);
        owner_edit(&mut rt,&rx,vec![MemoryCommand::ImportRecord{record:MemoryRecord::fact(ids[3],MemoryPriority::Low,"fixture late fact")}]);
        click(&mut rt,"memory-maintenance-confirm");settled(&mut rt,&rx);assert!(rt.state.characters_ui.memory.as_ref().unwrap().error.is_some());
        click(&mut rt,"memory-refresh");ready(&mut rt,&rx);assert_eq!(snapshot(&rt).records().iter().filter(|r|r.kind==MemoryKind::Fact&&r.state==MemoryState::Active).count(),4);
        click(&mut rt,"memory-capacity-preview");ready(&mut rt,&rx);screenshots.capture_at(&mut rt,"character-capacity-review",Some("memory-maintenance-confirm"));
        click(&mut rt,"memory-maintenance-confirm");ready(&mut rt,&rx);
        let after=snapshot(&rt);for (id,state) in ids.into_iter().zip([MemoryState::Active,MemoryState::Active,MemoryState::Forgotten,MemoryState::Forgotten]) {assert_eq!(after.records().iter().find(|r|r.id==id).unwrap().state,state);}
        assert_eq!(rt.state.selection,Some(active));
        click(&mut rt,&format!("memory-record-{}",ids[2].0));
        click(&mut rt,"memory-recall-query/value/input");rt.paste("fixture graph source".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        click(&mut rt,"memory-recall");wait_for(&mut rt,&rx,|s|s.characters_ui.memory.as_ref().is_some_and(|d|d.recall_result().is_some()));
        let result=rt.state.characters_ui.memory.as_ref().unwrap().recall_result().unwrap();
        assert!(matches!(result,Ok(Some(text)) if text.contains("fixture graph source")),"{result:?}");
        click(&mut rt,"memory-refresh");ready(&mut rt,&rx);assert_eq!(snapshot(&rt).records().iter().find(|r|r.id==ids[2]).unwrap().state,MemoryState::Forgotten);
        click(&mut rt,&format!("memory-record-{}",ids[2].0));click(&mut rt,"memory-restore");ready(&mut rt,&rx);
        click(&mut rt,&format!("memory-record-{}",ids[2].0));click(&mut rt,"memory-content");rt.key(rune::KeyEvent{key:rune::Key::Command('a'),mods:rune::Mods{cmd:true,..Default::default()}});rt.paste("stale local edit".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        owner_edit(&mut rt,&rx,vec![MemoryCommand::Update{id:ids[2],priority:None,content:"external edit".into()}]);
        click(&mut rt,"memory-save");settled(&mut rt,&rx);assert!(rt.state.characters_ui.memory.as_ref().unwrap().error.is_some());
        click(&mut rt,"memory-discard");click(&mut rt,"memory-refresh");ready(&mut rt,&rx);assert_eq!(snapshot(&rt).records().iter().find(|r|r.id==ids[2]).unwrap().content,"external edit");
        click(&mut rt,"memory-export");let file=profile.0.join("no-clobber.json");std::fs::write(&file,b"original").unwrap();rt.resolve_file_dialog(Some(file.clone())).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);settled(&mut rt,&rx);
        assert!(rt.state.characters_ui.memory.as_ref().unwrap().error.is_some());assert_eq!(std::fs::read(&file).unwrap(),b"original");
        assert!(!std::fs::read_dir(&profile.0).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().ends_with(".pending")));
    }

    struct RecipeVideo {
        screenshots: Screenshots,
        output: Option<std::path::PathBuf>,
        target: Option<rune::render::Offscreen>,
        clip: String,
        frame: usize,
    }
    impl RecipeVideo {
        fn new() -> Self {
            let screenshots = Screenshots::new();
            let output = std::env::var_os("NEUROMITA_TEST_RECIPE_VIDEO_DIR").map(std::path::PathBuf::from);
            let target = output.as_ref().map(|_| {
                let (_,gpu,_) = screenshots.target.as_ref().expect("video capture requires NEUROMITA_TEST_CAPTURE_DIR");
                rune::render::Offscreen::new(&gpu.device,1440,900)
            });
            Self { screenshots, output, target, clip:String::new(), frame:0 }
        }
        fn start(&mut self, clip: &str) {
            self.clip = clip.to_owned(); self.frame = 0;
            if let Some(dir) = &self.output { std::fs::create_dir_all(dir.join(clip)).unwrap(); }
        }
        fn capture<S: 'static>(&mut self, rt: &mut Runtime<S>, name: &str) {
            self.screenshots.capture(rt,name);
        }
        fn frames(&mut self, rt: &mut Runtime<State>, count: usize) {
            let (Some(dir),Some(target),Some((_,gpu,renderer))) = (&self.output,&self.target,&mut self.screenshots.target) else { return; };
            for _ in 0..count {
                rt.frame(1.0/12.0);
                renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,target,rt);
                let pixels = target.read(&gpu.device);
                rune::render::write_png(&dir.join(&self.clip).join(format!("{:05}.png",self.frame)),1440,900,&pixels).unwrap();
                if let Some((x,y)) = rt.pointer() {
                    use std::io::Write;
                    let mut trace = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(&self.clip).join("pointer.tsv")).unwrap();
                    writeln!(trace,"{}\t{}\t{}\t{}", self.frame,x,y,rt.pressing()).unwrap();
                }
                self.frame+=1;
            }
        }
        fn tap(&mut self, rt: &mut Runtime<State>, key: &str) {
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            if self.output.is_none() { tap(rt,key); return; }
            let (x,y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            rt.pointer_move(x,y); self.frames(rt,2);
            rt.pointer_down(x,y); self.frames(rt,1);
            rt.pointer_up(x,y); self.frames(rt,5);
            rt.settle_all(); rt.frame(0.016);
        }
    }

    #[test]
    fn hub_model_parameters_preserve_core_commands_and_compact_choices() {
        use super::super::hub_state::{Confirm, DetailTab};
        use crate::desktop_common::runtime::{Command, WorkerBrowserCommand, WorkerBrowserUpdate};
        use neuromita::ai_runtime::{native_model::NativeBackend,native_worker_package::SavedWorkerExecution};
        use neuromita::settings::InferenceParameter;
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.page = Page::AiHub;
        state.preview = false;
        let (owner, mut commands) = DesktopRuntime::test_channel();
        state.runtime = Some(owner);
        let key = |hub: &super::super::hub_state::Hub, id: &str| hub.packages.iter().find(|p| p.key.package_id == id).unwrap().key.clone();
        state.hub.select_package(key(&state.hub,"f5-tts"));
        let mut rt=Runtime::new(state,super::super::view,(1440.0,900.0),Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let mut shots=Screenshots::new();
        shots.capture(&mut rt,"hub-parameters-f5");
        assert!(rt.find("hub-weights-section").is_none());
        assert_eq!(rt.state.hub.gpu.as_deref(),Some("fixture-gpu"));
        assert!(rt.find("hub-model-install").is_none());
        assert!(rt.find("hub-save-steps").is_none());
        tap(&mut rt,"hub-gpu");
        shots.capture(&mut rt,"hub-parameters-gpu-choice");
        assert!(rt.find("hub-gpu-option-").is_none());
        tap(&mut rt,"hub-gpu-option-fixture-gpu2");
        assert_eq!(rt.state.hub.gpu.as_deref(),Some("fixture-gpu2"));
        tap(&mut rt,"hub-backend");
        shots.capture(&mut rt,"hub-parameters-backend-choice");
        assert!(rt.find("hub-backend-install-trt").is_some());
        tap(&mut rt,"hub-backend-install-trt");
        assert!(matches!(rt.state.hub.confirmation,Some(Confirm::Runtime(_))));
        assert!(commands.try_recv().is_err());
        tap(&mut rt,"hub-confirm-cancel");
        tap(&mut rt,"hub-backend");tap(&mut rt,"hub-backend-option-wgpu");
        assert_eq!(rt.state.hub.backend,Some(NativeBackend::Wgpu));
        assert_eq!(rt.state.hub.gpu.as_deref(),Some("fixture-gpu"));
        tap(&mut rt,"hub-model");tap(&mut rt,"hub-model-option-f5_tts_cross_lingual");
        assert!(matches!(rt.state.hub.confirmation,Some(Confirm::Model(_))));
        tap(&mut rt,"hub-confirm-cancel");
        assert_eq!(rt.state.hub.model.as_deref(),Some("f5_tts_ru"));
        tap(&mut rt,&"hub-rvc-toggle-f5-tts".to_owned());
        assert!(commands.try_recv().is_err());
        assert!(rt.state.hub.voice_conversion_enabled(&rt.state.hub.model().unwrap().receipts[0]));
        assert!(!rt.state.hub.model().unwrap().receipts[0].rvc_enabled);
        rt.update_if(|s,_|{s.hub.parameters.get_mut(&InferenceParameter::Steps).unwrap().replace_text("24");s.hub.parameters.get_mut(&InferenceParameter::Seed).unwrap().replace_text("123");true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"hub-save-execution");assert!(matches!(rt.state.hub.confirmation,Some(Confirm::Execution)));
        tap(&mut rt,"hub-confirm-accept");
        match commands.try_recv().unwrap() {
            Command::BrowseWorkers(WorkerBrowserCommand::SaveConfiguration{execution:Some((NativeBackend::Wgpu,Some(gpu))),edits,conversions,..}) => {
                assert_eq!(gpu,"fixture-gpu");
                assert_eq!(conversions, vec![neuromita::settings::WorkerVoiceConversionEdit { model: neuromita::settings::SpeechModelReference::rust("f5_tts_ru", "f5-tts"), enabled: true }]);
                assert_eq!(edits,vec![neuromita::settings::WorkerInferenceEdit::Parameter(InferenceParameter::Steps,24),neuromita::settings::WorkerInferenceEdit::Parameter(InferenceParameter::Seed,123)]);
            }, _ => panic!("expected one atomic configuration command")
        }
        assert!(commands.try_recv().is_err());
        rt.update_if(|s,_|{s.hub.pending=None;let key=s.hub.selected.clone().unwrap();s.hub.select_package(key);true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.find("hub-detail-resources").is_none());
        rt.update_if(|s,_|{s.hub.pending=None;s.hub.select_package(key(&s.hub,"silero-tts"));true});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.hub.detail_tab,DetailTab::Parameters);
        assert!(rt.find("hub-gpu").is_none());
        assert!(rt.find("hub-backend").is_none());
        shots.capture(&mut rt,"hub-parameters-silero");
        rt.set_viewport((1120.0,680.0),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let save = rt.presented("hub-save-execution").unwrap().0;
        assert!(save[1]+save[3] <= 656.0,"voice save must fit compact viewport: {save:?}");
        rt.set_viewport((1440.0,900.0),1.0);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"hub-character");
        shots.capture(&mut rt,"hub-parameters-character-choice");
        tap(&mut rt,"hub-character-option-Kind");
        assert_eq!(rt.state.hub.voice_character,neuromita::character::CharacterId::Kind);
        tap(&mut rt,"hub-speaker");tap(&mut rt,"hub-speaker-option-xenia");
        assert_eq!(rt.state.hub.voice_speaker.as_deref(),Some("xenia"));
        assert!(rt.state.hub.has_draft_changes());
        tap(&mut rt,"hub-model");tap(&mut rt,"hub-model-option-v3_en");
        assert!(matches!(rt.state.hub.confirmation,Some(Confirm::Model(_))));
        tap(&mut rt,"hub-confirm-accept");
        assert_eq!(rt.state.hub.model.as_deref(),Some("v3_en"));
        assert_eq!(rt.state.hub.detail_menu,None);
        tap(&mut rt,"hub-speaker");
        assert!(rt.find("hub-speaker-option-en_0").is_some());
        shots.capture(&mut rt,"hub-parameters-speaker-choice");
        rt.key(rune::KeyEvent {key:rune::Key::Escape,mods:Default::default()});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.state.hub.detail_menu.is_none());
        // Additional model install uses its exact ID, rather than the worker default.
        assert!(commands.try_recv().is_err());
        tap(&mut rt,"hub-model-install");
        assert!(matches!(commands.try_recv().unwrap(),Command::BrowseWorkers(WorkerBrowserCommand::PrepareRecipe{model:Some(id),..}) if id=="v3_en"));
    }

    #[test]
    fn hub_installation_popup_projects_background_recipe_and_requires_review() {
        use super::super::hub_state::{Confirm, Pending, RecipeStage};
        use crate::desktop_common::runtime::{Command, WorkerBrowserCommand, WorkerBrowserUpdate};
        use neuromita::ai_runtime::{native_model::NativeBackend, native_worker_package::WorkerPackage,
            native_worker_recipe::{WorkerRecipeSelection, WorkerRecipePlan, WorkerRecipeEntry, WorkerRecipeModel}};
        use neuromita::presentation::ai_hub_catalog::SpeechHubResourceState;
        use neuromita::settings::WorkerExecutionPreference;
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.preview = false;
        let (owner, mut commands) = DesktopRuntime::test_channel();
        state.runtime = Some(owner);
        state.navigate(Page::AiHub);
        assert!(matches!(commands.try_recv().unwrap(), Command::CheckWorkerUpdates { explicit: false }));
        let pos = state.hub.packages.iter().position(|p| p.key.package_id == "silero-tts").unwrap();
        let mut package = state.hub.packages.remove(pos);
        package.verified = false;
        package.rvc_available = false;
        for model in &mut package.models { model.readiness.weights_ready = false; }
        let key = package.key.clone();
        let card = state.hub.cards.iter_mut().find(|c| c.key.as_ref() == Some(&key)).unwrap();
        card.status = SpeechHubResourceState::Discovered;
        let index: serde_json::Value = serde_json::from_slice(include_bytes!("../../../resources/native-workers/staged-release-index.json")).unwrap();
        let packages: Vec<WorkerPackage> = serde_json::from_value(index["packages"].clone()).unwrap();
        let mut descriptor = packages.iter().find(|p| p.package_id == "silero-tts").unwrap().clone();
        descriptor.archive.sha256 = key.archive_sha256.clone();
        package.version = descriptor.package_version.clone();
        card.version = Some(descriptor.package_version.clone());
        card.bytes = Some(descriptor.archive.size_bytes);
        let selection = WorkerRecipeSelection { package_id: key.package_id.clone(), archive_sha256: key.archive_sha256.clone(), model_ids: vec!["v5_ru".into()], include_rvc: true, replace_archive: None };
        let review = |selection: WorkerRecipeSelection| {
            let models = selection.model_ids.iter().map(|id| WorkerRecipeModel { id: id.clone(), title: if id == "v5_ru" { "Silero v5 Russian".into() } else { "Silero v3 English".into() }, bytes: if id == "v5_ru" { 145_380_000 } else { 57_194_546 }, installed: false, destination: "fixture/weights".into(), revision: [0;32] }).collect();
            Box::new(WorkerRecipePlan { entries: vec![WorkerRecipeEntry { package: descriptor.clone(), execution: WorkerExecutionPreference { backend: NativeBackend::Flex, gpu: None }, recommended: false, installed: true, destination: "fixture/worker".into(), models, archive_cached: false }], pending_rvc: selection.include_rvc.then(|| packages.iter().find(|p| p.package_id == "rvc-v2").unwrap().clone()), selection, runtimes: vec![], settings_revision: None, inventory_revision: 0 })
        };
        let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let mut video = RecipeVideo::new();
        video.start("01-preparation-cancellation");
        let card_height = rt.presented("hub-card-silero-tts").unwrap().0[3];
        video.frames(&mut rt,6);
        video.tap(&mut rt, "hub-open-silero-tts");
        assert!(matches!(rt.state.hub.confirmation, Some(Confirm::Package(_))));
        assert!(rt.state.hub.recipe.is_none());
        assert!(commands.try_recv().is_err(), "information must not download anything");
        video.capture(&mut rt,"install-info");
        video.tap(&mut rt, "hub-confirm-cancel");
        video.tap(&mut rt, "hub-install-silero-tts");
        assert!(rt.state.hub.confirmation.is_none(), "direct install stays in card");
        assert!(matches!(commands.try_recv().unwrap(), Command::BrowseWorkers(WorkerBrowserCommand::PrepareRecipe {..})));
        for percent in [12,35,67] {
            rt.update_if(|s,_| { s.hub.download = Some((format!("Получено {:.1} / 24 МиБ",24.0*percent as f32/100.0),percent,true)); true });
            video.frames(&mut rt,4);
        }
        video.frames(&mut rt,8);
        video.capture(&mut rt,"install-card-preparing");
        video.tap(&mut rt, "hub-install-silero-tts");
        video.capture(&mut rt,"install-preparing");
        video.tap(&mut rt, "hub-confirm-cancel");
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage, RecipeStage::Preparing);
        assert!(commands.try_recv().is_err(), "closing the popup must not cancel the transfer");
        // Explicit cancellation is separate, and leaves the worker in its verified inventory state.
        assert_eq!(rt.presented("hub-card-silero-tts").unwrap().0[3],card_height);
        video.tap(&mut rt, "hub-cancel-silero-tts");
        assert!(commands.try_recv().is_err(), "destructive action requires confirmation");
        video.frames(&mut rt,10);
        video.capture(&mut rt,"install-cancel-review");
        video.tap(&mut rt, "hub-cancel-keep");
        assert!(rt.state.hub.confirmation.is_none());
        assert!(commands.try_recv().is_err());
        video.tap(&mut rt, "hub-cancel-silero-tts");
        video.tap(&mut rt, "hub-cancel-confirm");
        assert!(matches!(commands.try_recv().unwrap(),Command::CancelWorkerRecipe));
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Cancelling);
        rt.update_if(|s,_| { s.hub.download = None; s.hub.result(Err("fixture cancellation".into())); true });
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Cancelled);
        assert_eq!(rt.presented("hub-card-silero-tts").unwrap().0[3],card_height);
        video.tap(&mut rt,"hub-install-silero-tts");
        video.capture(&mut rt,"install-cancelled");
        video.frames(&mut rt,9);
        video.tap(&mut rt,"hub-confirm-accept");
        assert!(matches!(commands.try_recv().unwrap(), Command::BrowseWorkers(WorkerBrowserCommand::PrepareRecipe {..})));
        video.tap(&mut rt,"hub-confirm-cancel");
        // Project a verified archive result while the modal is closed.
        package.verified = true;
        rt.update_if(|s,_| { s.hub.packages.push(package); s.hub.cards.iter_mut().find(|c|c.key.as_ref()==Some(&key)).unwrap().status=SpeechHubResourceState::PackageOnly; s.hub.pending=None; s.hub.download=None; s.hub.recipe.as_mut().unwrap().prepared(selection.clone(),Ok(review(selection.clone()))); true });
        assert!(rt.state.hub.confirmation.is_none());
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage, RecipeStage::Review);
        assert!(commands.try_recv().is_err(), "model weights require confirmation");
        video.start("02-selection-installation");
        video.frames(&mut rt,9);
        video.capture(&mut rt,"install-card-review");
        video.tap(&mut rt,"hub-install-silero-tts");
        video.capture(&mut rt,"install-review");
        video.tap(&mut rt,"hub-recipe-model-trigger");
        video.frames(&mut rt,7);
        video.capture(&mut rt,"install-model-selector");
        video.tap(&mut rt,"hub-recipe-models-option-v5_ru");
        assert!(rt.state.hub.recipe.as_ref().unwrap().selection.as_ref().unwrap().model_ids.is_empty());
        video.tap(&mut rt,"hub-recipe-models-option-v5_ru");
        video.tap(&mut rt,"hub-recipe-models-option-v3_en");
        assert!(commands.try_recv().is_err(), "checkbox edits are batched while the menu is open");
        video.frames(&mut rt,7);
        video.capture(&mut rt,"install-models-checked");
        rt.key(rune::KeyEvent { key:rune::Key::Escape, mods:Default::default() }); rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let selected = match commands.try_recv().unwrap() { Command::BrowseWorkers(WorkerBrowserCommand::PreviewRecipe(selection)) => selection, _ => panic!("expected review") };
        assert_eq!(selected.model_ids,vec!["v3_en","v5_ru"]);
        rt.update_if(|s,_| { s.hub.result(Ok(WorkerBrowserUpdate::RecipePlan(review(selected.clone())))); true });
        video.frames(&mut rt,6);
        // RVC archive discovery is its own consent boundary, never installs weights implicitly.
        video.tap(&mut rt,"hub-confirm-accept");
        assert!(matches!(commands.try_recv().unwrap(),Command::BrowseWorkers(WorkerBrowserCommand::DiscoverRecipeRvc {..})));
        video.tap(&mut rt,"hub-confirm-cancel");
        rt.update_if(|s,_| { let mut plan=review(selected.clone()); plan.pending_rvc=None; s.hub.result(Ok(WorkerBrowserUpdate::RecipePlan(plan))); true });
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Review);
        assert!(commands.try_recv().is_err());
        video.tap(&mut rt,"hub-install-silero-tts");
        video.tap(&mut rt,"hub-confirm-accept");
        assert!(matches!(commands.try_recv().unwrap(),Command::BrowseWorkers(WorkerBrowserCommand::ConfirmRecipe {..})));
        for percent in [8,22,42] {
            rt.update_if(|s,_| { s.hub.download=Some(("Загрузка весов Silero v5 Russian".into(),percent,true)); true });
            video.frames(&mut rt,4);
        }
        video.capture(&mut rt,"install-resources");
        video.tap(&mut rt,"hub-recipe-cancel-operation");
        assert!(commands.try_recv().is_err());
        video.tap(&mut rt,"hub-cancel-keep");
        assert!(matches!(rt.state.hub.confirmation, Some(Confirm::Package(_))));
        video.tap(&mut rt,"hub-confirm-cancel");
        video.frames(&mut rt,10);
        video.capture(&mut rt,"install-card-resources");
        for percent in [57,78,95] {
            rt.update_if(|s,_| { s.hub.download=Some(("Загрузка весов Silero v5 Russian".into(),percent,true)); true });
            video.frames(&mut rt,4);
        }
        assert_eq!(rt.state.hub.pending,Some(Pending::RecipeInstall));
        assert!(commands.try_recv().is_err());
        // Completion is independent of modal visibility, and readiness comes from inventory.
        rt.update_if(|s,_| { s.hub.download=None; s.apply(UiUpdate::HubWorker(Ok(WorkerBrowserUpdate::Installed {reused:false,warning:None}))); s.hub.cards.iter_mut().find(|c|c.key.as_ref()==Some(&key)).unwrap().status=SpeechHubResourceState::PackageAndAssets; true });
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Complete);
        assert!(rt.state.hub.confirmation.is_none(), "background completion must not reopen the popup");
        video.frames(&mut rt,18);
        assert!(rt.find("hub-confirm-layer").is_none());
        video.capture(&mut rt,"install-card-complete");
        video.frames(&mut rt,9);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn hub_update_starts_without_opening_a_resource_modal() {
        use crate::desktop_common::runtime::WorkerBrowserCommand;
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.preview = false;
        let (owner, mut commands) = DesktopRuntime::test_channel();
        state.runtime = Some(owner);
        state.navigate(Page::AiHub);
        assert!(matches!(commands.try_recv().unwrap(), Command::CheckWorkerUpdates { explicit: false }));
        let card = state.hub.cards.iter_mut().find(|card| card.id == "f5-tts").unwrap();
        let old = card.key.clone().unwrap();
        let mut next = old.clone();
        next.archive_sha256 = "e".repeat(64);
        card.update_target = Some(next.clone());
        state.hub_update_worker(old.clone(), Some("f5_tts_ru".into()));
        assert!(state.hub.confirmation.is_none());
        assert!(matches!(commands.try_recv().unwrap(),
            Command::BrowseWorkers(WorkerBrowserCommand::PrepareRecipe { digest, replace_archive: Some(source), .. })
            if digest == next.archive_sha256 && source == old.archive_sha256));
    }

    #[test]
    fn hub_opens_a_cached_package_and_checks_updates_on_request() {
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.preview = false;
        let (owner, mut commands) = DesktopRuntime::test_channel();
        state.runtime = Some(owner);
        state.navigate(Page::AiHub);
        assert!(matches!(commands.try_recv().unwrap(), Command::CheckWorkerUpdates { explicit: false }));
        state.navigate(Page::AiHub);
        let key = state.hub.packages[0].key.clone();
        state.hub_open(key);
        assert!(state.hub.model().is_some());
        assert!(state.hub.pending.is_none());
        assert!(commands.try_recv().is_err());
        let mut ui = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        ui.frame(0.016); ui.settle_all(); ui.frame(0.016);
        tap(&mut ui, "hub-detail-check-updates");
        assert!(matches!(commands.try_recv().unwrap(), Command::CheckWorkerUpdates { explicit: true }));
    }

    #[test]
    fn hub_installs_only_the_selected_missing_model() {
        use super::super::hub_state::{Confirm, Pending, RecipeStage};
        use crate::desktop_common::runtime::WorkerBrowserCommand;
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.preview = false;
        let (owner, mut commands) = DesktopRuntime::test_channel();
        state.runtime = Some(owner);
        state.navigate(Page::AiHub);
        assert!(matches!(commands.try_recv().unwrap(), Command::CheckWorkerUpdates { explicit: false }));
        let key = state.hub.packages.iter().find(|p| p.key.package_id == "silero-tts").unwrap().key.clone();
        state.hub.select_package(key.clone());
        assert_eq!(state.hub.model.as_deref(),Some("v5_ru"));
        assert!(state.hub.model().unwrap().readiness.weights_ready);
        let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(rt.find("hub-model-install").is_none());
        tap(&mut rt,"hub-model");
        tap(&mut rt,"hub-model-option-v3_en");
        assert_eq!(rt.state.hub.model.as_deref(), Some("v3_en"));
        assert!(rt.find("hub-detail-resources").is_none());
        let model_row = rt.presented("hub-model-section").unwrap().0;
        tap(&mut rt,"hub-model-install");
        assert!(rt.state.hub.confirmation.is_none());
        assert!(rt.find("hub-operation-status").is_some());
        assert_eq!(rt.presented("hub-model-section").unwrap().0, model_row);
        assert_eq!(rt.state.hub.pending,Some(Pending::RecipePrepare));
        assert_eq!(rt.state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Preparing);
        assert!(matches!(commands.try_recv().unwrap(),Command::BrowseWorkers(WorkerBrowserCommand::PrepareRecipe { model:Some(id), .. }) if id == "v3_en"));
        assert!(commands.try_recv().is_err());
        tap(&mut rt,"hub-session-open");
        assert!(matches!(rt.state.hub.confirmation,Some(Confirm::Package(ref k)) if k == &key));
        tap(&mut rt,"hub-confirm-cancel");
        assert!(rt.state.hub.confirmation.is_none());
        assert!(!rt.state.hub.recipe.as_ref().unwrap().review_auto_open);
        assert_eq!(rt.state.hub.pending,Some(Pending::RecipePrepare));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn hub_review_excludes_installed_models_and_rvc() {
        use super::super::hub_state::{RecipeSession, RecipeStage};
        use neuromita::ai_runtime::native_worker_recipe::WorkerRecipeSelection;
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.preview = false;
        state.navigate(Page::AiHub);
        let key = state.hub.packages.iter().find(|p|p.key.package_id=="silero-tts").unwrap().key.clone();
        state.hub.select_package(key.clone());
        let mut recipe = RecipeSession::new(key.clone());
        recipe.transition(RecipeStage::Review);
        recipe.selection = Some(WorkerRecipeSelection {package_id:key.package_id.clone(),archive_sha256:key.archive_sha256.clone(),model_ids:vec!["v3_en".into()],include_rvc:false,replace_archive:None});
        state.hub.recipe = Some(recipe);
        state.hub_show_recipe(key);
        let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(rt.find("hub-recipe-rvc-installed").is_some());
        assert!(rt.find("hub-recipe-rvc").is_none());
        tap(&mut rt,"hub-recipe-model-trigger");
        assert!(rt.find("hub-recipe-models-option-v5_ru").is_some());
        rt.update_if(|s,_| { s.hub_toggle_recipe_model("v5_ru"); s.hub_toggle_recipe_rvc(); true });
        let selection = rt.state.hub.recipe.as_ref().unwrap().selection.as_ref().unwrap();
        assert_eq!(selection.model_ids,vec!["v3_en"]);
        assert!(!selection.include_rvc);
        let mut video=RecipeVideo::new(); video.capture(&mut rt,"install-review-missing-only");
    }

    #[test]
    fn hub_recipe_completion_preserves_explicit_modal_visibility() {
        use super::super::hub_state::{Confirm, Pending, RecipeSession, RecipeStage};
        use crate::desktop_common::runtime::WorkerBrowserUpdate;
        for (opened, left_page, cancel_prompt) in [(false,false,false), (true,false,false), (true,true,false), (false,false,true), (true,false,true)] {
            let mut state = State::fixture();
            state.hub = super::super::hub_fixture::fixture();
            state.navigate(Page::AiHub);
            let key = state.hub.packages.iter().find(|p| p.key.package_id == "silero-tts").unwrap().key.clone();
            let mut recipe = RecipeSession::new(key.clone());
            recipe.transition(RecipeStage::Installing);
            state.hub.recipe = Some(recipe);
            state.hub.pending = Some(Pending::RecipeInstall);
            if opened { state.hub_show_recipe(key.clone()); }
            if cancel_prompt { state.hub_request_cancel_recipe(); }
            if left_page { state.navigate(Page::Home); }
            assert_eq!(state.hub.pending,Some(Pending::RecipeInstall));
            assert_eq!(state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Installing);
            state.apply(UiUpdate::HubWorker(Ok(WorkerBrowserUpdate::Installed {reused:false,warning:None})));
            if left_page { state.navigate(Page::AiHub); }
            assert_eq!(state.hub.recipe.as_ref().unwrap().stage,RecipeStage::Complete);
            assert_eq!(state.hub.confirmation.is_some(),opened && !left_page);
            if opened && !left_page {
                assert!(matches!(state.hub.confirmation,Some(Confirm::Package(ref k)) if k == &key));
            }
            let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            assert_eq!(rt.find("hub-confirm-layer").is_some(),opened && !left_page);
            if opened && !left_page {
                let mut video = RecipeVideo::new();
                video.capture(&mut rt,"install-complete-kept-open");
            }
        }
    }

    #[test]
    fn hub_published_update_warning_is_not_cancellation() {
        use super::super::hub_state::{Pending, RecipeSession, RecipeStage};
        use crate::desktop_common::runtime::WorkerBrowserUpdate;
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        let key = state.hub.packages.iter().find(|p| p.key.package_id == "silero-tts").unwrap().key.clone();
        let mut recipe = RecipeSession::new(key);
        recipe.transition(RecipeStage::Installing);
        recipe.transition(RecipeStage::Cancelling);
        state.hub.recipe = Some(recipe);
        state.hub.pending = Some(Pending::RecipeInstall);
        let warning = "TTS worker reinitialization failed".to_owned();
        state.apply(UiUpdate::HubWorker(Ok(WorkerBrowserUpdate::Installed { reused: false, warning: Some(warning.clone()) })));
        let recipe = state.hub.recipe.as_ref().unwrap();
        assert_eq!(recipe.stage, RecipeStage::Complete);
        assert_eq!(recipe.error.as_ref(), Some(&warning));
        assert_eq!(state.hub.error.as_ref(), Some(&warning));
    }

    #[test]
    fn gallery_preview_uses_native_zoom_metadata_and_resets_on_navigation() {
        use super::super::resource_state::Photo;
        let profile=Profile(std::env::temp_dir().join(format!("rune-gallery-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let mut state=State::fixture();state.navigate(Page::Gallery);
        let mut photos=Vec::new();
        for (i,(w,h)) in [(960u32,540u32),(320,240)].into_iter().enumerate(){
            let path=profile.0.join(format!("photo-{i}.png"));
            let pixels=(0..h).flat_map(|y|(0..w).flat_map(move|x|[(x%256) as u8,(y%256) as u8,150,255])).collect::<Vec<_>>();
            rune::render::write_png(&path,w,h,&pixels).unwrap();let m=std::fs::metadata(&path).unwrap();
            photos.push(Photo{path,modified:m.modified().unwrap(),bytes:m.len()});
        }
        state.resources.gallery=Ok(photos);state.resources.page_to(0);
        for (_,image) in &state.resources.thumbs{image.wait().unwrap();}
        let first=state.resources.thumbs[0].1.id();
        let mut rt=Runtime::new(state,super::super::view,(1440.0,900.0),Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        tap(&mut rt,"gallery-photo-0");
        let image=&rt.state.resources.selected.as_ref().unwrap().1;
        assert_eq!(image.id(),first);assert_eq!(image.size(),Some([960,540]));
        assert!(rt.find("gallery-metadata").is_some());assert!(rt.find("gallery-stage").is_some());
        assert!(rt.state.resources.gallery_stage_size[0]>500.0);
        let (x,y)=rt.find("gallery-stage").unwrap();
        rt.wheel_event(rune::WheelEvent::new(0.0,160.0).at(x,y).mods(rune::Mods{ctrl:true,..Default::default()}));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);assert!(rt.state.resources.gallery_zoom.zoomed());
        let mut screenshots=Screenshots::new();screenshots.capture(&mut rt,"gallery-zoom");
        tap(&mut rt,"gallery-next");assert!(!rt.state.resources.gallery_zoom.zoomed());
        assert_eq!(rt.state.resources.selected.as_ref().unwrap().1.size(),Some([320,240]));
        screenshots.capture(&mut rt,"gallery-fit");
        tap(&mut rt,"gallery-prev");assert!(!rt.state.resources.gallery_zoom.zoomed());
        tap(&mut rt,"gallery-back");assert!(rt.state.resources.selected.is_none());assert!(rt.find("gallery-photo-0").is_some());
    }

    #[test]
    fn logs_page_exposes_native_tail_and_opens_sandbox_debug() {
        use super::super::sandbox_state::InspectorTab;
        let mut state=State::fixture();
        state.navigate(Page::Logs);
        state.resources.logs=Ok("INFO native logger fixture\nWARN retained line".into());
        let mut rt=Runtime::new(state,super::super::view,(1440.0,900.0),Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.find("logs-scroll").is_some());
        assert!(rt.find("logs-copy").is_some());
        let mut shots=Screenshots::new();
        shots.capture(&mut rt,"logs-live-tail");
        tap(&mut rt,"logs-sandbox-debug");
        assert_eq!(rt.state.page,Page::Sandbox);
        assert_eq!(rt.state.sandbox_ui.inspector,InspectorTab::Debug);
        assert!(rt.state.sandbox_ui.inspector_open);
        assert!(rt.find("sandbox-debug-session").is_some());
    }

    #[test]
    fn asr_toolbar_adapts_picker_widths_and_centers_icon_buttons() {
        let mut state = State::fixture();
        state.hub = super::super::hub_fixture::fixture();
        state.settings = Some(super::super::settings_state::fixture());
        state.asr_ui.observe(&state.settings.as_ref().unwrap().values.speech.asr);
        state.navigate(Page::Settings);
        state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Asr));
        let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        let mut previous = [0.0; 3];
        for width in [1440.0, 1600.0] {
            rt.set_viewport((width, 900.0), 1.0);
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            let rect = |key| rt.presented(key).unwrap_or_else(|| panic!("missing {key}")).0;
            let fields = rect("settings-asr-pickers");
            let model = rect("settings-asr-model-value-trigger");
            let device = rect("settings-asr-device-value");
            let backend = rect("settings-asr-backend-value");
            let catalog = rect("settings-asr-catalog");
            let device_refresh = rect("settings-asr-refresh-devices");
            assert!((model[1] - backend[1]).abs() <= 1.0, "{model:?} vs {backend:?}");
            assert!((device[1] - backend[1]).abs() <= 1.0, "{device:?} vs {backend:?}");
            assert!(catalog[0] + catalog[2] < device[0]);
            assert!(device_refresh[0] + device_refresh[2] < backend[0]);
            assert!((backend[0] + backend[2] - fields[0] - fields[2]).abs() <= 1.0);
            let widths = [model[2], device[2], backend[2]];
            for (current, last) in widths.into_iter().zip(previous) {
                assert!(current - last > 1.0, "{widths:?} vs {previous:?}");
            }
            if width == 1440.0 {
                assert!((320.0..=345.0).contains(&model[2]), "{model:?}");
                assert!((330.0..=350.0).contains(&device[2]), "{device:?}");
                assert!((150.0..=165.0).contains(&backend[2]), "{backend:?}");
            }
            previous = widths;
            let button = rect("settings-asr-refresh-models");
            let glyph = rect("settings-asr-refresh-models-glyph");
            assert!(((button[0]+button[2]/2.0)-(glyph[0]+glyph[2]/2.0)).abs() <= 1.0, "{button:?} vs {glyph:?}");
            assert!(((button[1]+button[3]/2.0)-(glyph[1]+glyph[3]/2.0)).abs() <= 1.0, "{button:?} vs {glyph:?}");
            println!("{width}px viewport picker widths: {widths:?}");
        }

        rt.set_viewport((1120.0, 680.0), 1.0);
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let rect = |key| rt.presented(key).unwrap_or_else(|| panic!("missing {key}")).0;
        let model = rect("settings-asr-model-value-trigger");
        let device = rect("settings-asr-device-value");
        let backend = rect("settings-asr-backend-value");
        let fields = rect("settings-asr-pickers");
        assert!(model[1] < device[1] && device[1] < backend[1], "{model:?} {device:?} {backend:?}");
        for last in [rect("settings-asr-catalog"), rect("settings-asr-refresh-devices"), backend] {
            assert!((last[0] + last[2] - fields[0] - fields[2]).abs() <= 1.0, "{last:?} vs {fields:?}");
        }
        println!("stacked picker widths: {} / {} / {}", model[2], device[2], backend[2]);
        Screenshots::new().capture(&mut rt, "asr-toolbar-grid");
    }

    #[test]
    fn asr_input_device_help_shows_only_full_clipped_names() {
        use neuromita::audio::input_catalog::AudioInputDevice;
        let long = "Microphone FIFINE (USB Audio Device) — very long device name to demonstrate overflow";
        let short = "USB (FIFINE)";
        let mut state = State::fixture();
        state.settings = Some(super::super::settings_state::fixture());
        let prefs = &mut std::sync::Arc::make_mut(state.settings.as_mut().unwrap()).values.speech.asr;
        prefs.audio_backend = "Wasapi".into();
        prefs.device_id = "long".into();
        state.asr_ui.observe(prefs);
        state.asr_ui.devices = [
            ("long", long, "Wasapi"),
            ("short", short, "Wasapi"),
            ("other", short, "DirectShow"),
        ].into_iter().map(|(id,name,backend)| AudioInputDevice {
            id: id.into(), name: name.into(), backend: backend.into(),
        }).collect();
        state.navigate(Page::Settings);
        state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Asr));
        let mut rt = Runtime::new(state, super::super::view, (1440.0,900.0), Env::new(true,1.0));
        rt.add_font(include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let hover = |rt: &mut Runtime<State>, key| {
            let (x,y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            rt.pointer_move(x,y);
            for _ in 0..24 { rt.frame(0.05); }
        };
        hover(&mut rt, "settings-asr-device-value/text");
        assert_eq!(rt.help_tooltip().map(|(text,_)| text), Some(long));
        tap(&mut rt, "settings-asr-device-value");
        assert!(rt.state.asr_ui.device_combo.is_open());
        assert!(rt.find("settings-asr-device-option-10:DirectShowother").is_none());
        hover(&mut rt, "settings-asr-device-option-6:Wasapilong");
        assert_eq!(rt.help_tooltip().map(|(text,_)| text), Some(long));
        Screenshots::new().capture(&mut rt, "asr-input-device-tooltip");
        hover(&mut rt, "settings-asr-device-option-6:Wasapishort");
        assert!(rt.help_tooltip().is_none());
        for (id, name) in [("long", long), ("short", short)] {
            let key = format!("settings-asr-device-option-6:Wasapi{id}");
            let entry = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).unwrap();
            assert_eq!(entry.label.as_deref(), Some(name));
        }
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: Default::default() });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(!rt.state.asr_ui.device_combo.is_open());
        assert_eq!(rt.state.settings.as_ref().unwrap().values.speech.asr.device_id, "short");
        hover(&mut rt, "settings-asr-device-value/text");
        assert!(rt.help_tooltip().is_none());

        // With no backend selected, equally named cross-backend devices remain distinct.
        rt.update(|s, _| s.edit_settings(super::super::settings_state::Edit::AsrBackend(String::new())));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt, "settings-asr-device-value");
        for (key, name) in [
            ("settings-asr-device-option-6:Wasapishort", "USB (FIFINE) (Wasapi)"),
            ("settings-asr-device-option-10:DirectShowother", "USB (FIFINE) (DirectShow)"),
        ] {
            let entry = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
            assert_eq!(entry.label.as_deref(), Some(name));
        }
    }

    fn feedback_rects(rt: &Runtime<State>, keys: &[&str]) -> Vec<[f32; 4]> {
        keys.iter().map(|key| rt.presented(key).unwrap_or_else(|| panic!("missing {key}")).0).collect()
    }

    fn assert_feedback_geometry(rt: &mut Runtime<State>, keys: &[&str], baseline: &[[f32; 4]]) {
        // Check the settling frames, not only the final position after animations.
        for _ in 0..8 {
            rt.frame(0.016);
            let current = feedback_rects(rt, keys);
            for ((key, before), after) in keys.iter().zip(baseline).zip(current) {
                for (a, b) in before.iter().zip(after) {
                    assert!((a - b).abs() <= 0.6, "{key}: {before:?} -> {after:?}");
                }
            }
        }
    }

    #[test]
    fn voice_set_copy_keeps_name_and_size_without_implementation_note() {
        use neuromita::ai_runtime::{
            voice_set::{VoiceSetInventory, VoiceSetSummary},
            voice_set_distribution::VoiceSetInstallPlan,
        };
        let mut state = State::fixture();
        state.locale = neuromita::localization::LocaleId::new("ru").unwrap();
        state.hub = super::super::hub_fixture::fixture();
        state.navigate(Page::AiHub);
        state.hub.category = super::super::hub_state::Category::Voices;
        let id = neuromita::ai_runtime::voice_set::VoiceSetReference { id: "fixture-voice-set".into(), revision: "a".repeat(64) };
        state.voice_inventory = Some(Ok(Box::new(VoiceSetInventory {
            available: vec![VoiceSetSummary { identity: id.clone(), name: "Набор для Миты".into(), locale: "ru".into(), version: "1.0".into(), catalog_verified: true }],
            ..Default::default()
        })));
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(rt.a11y_json().contains("Набор для Миты"));
        assert!(!rt.a11y_json().contains("независимо от TTS"));
        rt.update(move |s, _| { s.hub.confirmation = Some(super::super::hub_state::Confirm::VoiceSet(VoiceSetInstallPlan {
            identity: id, missing_characters: Vec::new(), installed_files: Vec::new(), missing_files: Vec::new(), download_bytes: 2 * 1024 * 1024,
        })); });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let a11y = rt.a11y_json();
        assert!(a11y.contains("Набор для Миты") && a11y.contains("2.0 MiB"));
        assert!(!a11y.contains("независимо от TTS"));
        Screenshots::new().capture(&mut rt, "voice-set-copy");
    }

    #[test]
    fn sidebar_footer_keeps_community_above_flat_language_and_actual_version() {
        let mut state = State::fixture();
        state.settings = Some(super::super::settings_state::fixture());
        state.locale = neuromita::localization::LocaleId::new("ru").unwrap();
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        for (width, height) in [(1440.0, 900.0), (1120.0, 620.0)] {
            rt.set_viewport((width, height), 1.0);
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            let rect = |key| rt.presented(key).unwrap_or_else(|| panic!("missing {key}")).0;
            let nav = rect("nav-scroll");
            let community = rect("sidebar-community");
            let links = rect("community-links");
            let divider = rect("sidebar-footer-divider");
            let bottom = rect("sidebar-footer-bottom");
            let language = rect("language-shortcut");
            let version = rect("sidebar-version");
            assert!(nav[1] + nav[3] <= community[1] + 0.6);
            assert!(links[1] + links[3] < divider[1] && divider[1] + divider[3] < bottom[1]);
            assert!(language[0] + language[2] < version[0]);
            assert!((language[0] - bottom[0]).abs() <= 0.6);
            assert!((version[0] + version[2] - bottom[0] - bottom[2]).abs() <= 0.6);
            assert!((bottom[1] + bottom[3] - height + 15.0).abs() <= 0.6);
            for key in ["community-discord", "community-github", "community-youtube", "community-boosty", "language-shortcut"] {
                assert!(rt.elements().iter().any(|element| element.key.as_deref() == Some(key) && element.focusable));
            }
        }
        let a11y = rt.a11y_json();
        assert!(!a11y.contains("Ядро подключено"));
        assert!(a11y.contains(&format!("v{}", neuromita::version::VERSION)));
        Screenshots::new().capture(&mut rt, "sidebar-footer");
        rt.update(|_, tx| tx.focus("language-shortcut", true));
        rt.frame(0.016);
        assert_eq!(rt.presented_focus_key(), Some("language-shortcut"));
        rt.key(rune::KeyEvent { key: rune::Key::Text(" ".into()), mods: Default::default() });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert_eq!(rt.state.page, Page::Settings);
        assert!(matches!(rt.state.settings_ui.tab, super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Language)));
    }

    #[test]
    fn asr_number_stepper_disables_focused_arrows_and_callbacks() {
        struct Picker {
            enabled: bool,
            edit: rune::TextEdit,
            steps: Vec<i32>,
        }
        let mut rt = Runtime::new(
            Picker { enabled: true, edit: rune::TextEdit::new("0.800"), steps: Vec::new() },
            |s: &Picker, _| rune::col()
                .child(rune::el().key("before").focusable(true).size(20.0, 20.0))
                .child(super::super::settings_kit::spinbox(&s.edit, "number", "Threshold", s.enabled,
                    |s: &mut Picker| &mut s.edit, |s: &mut Picker, step| s.steps.push(step)))
                .child(rune::el().key("after").focusable(true).size(20.0, 20.0)),
            (280.0, 130.0),
            Env::new(true, 1.0),
        );
        let keys = ["number-up", "number-down"];
        let key = |key| rune::KeyEvent { key, mods: Default::default() };
        for arrow in keys {
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            let (x, y) = rt.find(arrow).unwrap();
            rt.pointer_down(x,y); rt.pointer_up(x,y);
            rt.frame(0.016);
        }
        assert_eq!(rt.state.steps, [1,-1]);
        rt.update(|_, tx| tx.focus("number-up", true));
        rt.frame(0.016);
        assert_eq!(rt.presented_focus_key(), Some("number-up"));
        rt.key(key(rune::Key::Text(" ".into())));
        rt.frame(0.016);
        assert_eq!(rt.state.steps, [1,-1,1]);
        rt.update(|s, _| s.enabled = false);
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert!(!keys.contains(&rt.presented_focus_key().unwrap_or_default()));
        for arrow in keys {
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(arrow) && !e.focusable));
            rt.update(|_, tx| tx.focus(arrow, true));
            rt.frame(0.016);
            assert_ne!(rt.presented_focus_key(), Some(arrow));
            assert!(!rt.accessibility_action(arrow, rune::accesskit::Action::Click, None));
            let (x, y) = rt.find(arrow).unwrap();
            rt.pointer_move(x,y);
            assert_eq!(rt.cursor(), rune::Cursor::Default);
            rt.pointer_down(x,y); rt.pointer_up(x,y);
            rt.frame(0.016);
            rt.key(key(rune::Key::Text(" ".into())));
        }
        rt.update(|_, tx| tx.focus("before", true));
        rt.frame(0.016);
        rt.key(key(rune::Key::Tab));
        rt.frame(0.016);
        assert_eq!(rt.presented_focus_key(), Some("after"));
        assert_eq!(rt.state.steps, [1,-1,1]);
        rt.update(|s, _| s.enabled = true);
        rt.frame(0.016);
        let (x,y) = rt.find("number-down").unwrap();
        rt.pointer_down(x,y); rt.pointer_up(x,y);
        rt.frame(0.016);
        assert_eq!(rt.state.steps, [1,-1,1,-1]);
    }

    #[test]
    fn asr_number_stepper_in_settings_cannot_step_disabled_threshold() {
        let mut state = State::fixture();
        state.settings = Some(super::super::settings_state::fixture());
        state.navigate(Page::Settings);
        state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Asr));
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        rt.update(|_, tx| tx.scroll_into_view("settings-asr-threshold"));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let threshold = super::super::asr_state::Number::Threshold;
        let before = rt.state.asr_ui.numbers[&threshold].text.clone();
        for arrow in ["settings-asr-threshold-up", "settings-asr-threshold-down"] {
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(arrow) && !e.focusable));
            tap(&mut rt, arrow);
        }
        assert_eq!(rt.state.asr_ui.numbers[&threshold].text, before);
        assert!(rt.state.settings_ui.pending.is_none());
    }

    fn assert_trailing_feedback(rt: &Runtime<State>) {
        let rects = feedback_rects(rt, &["settings-section-header", "settings-section-heading", "settings-operation-feedback"]);
        let [header, heading, status] = [rects[0], rects[1], rects[2]];
        assert!(status[2] > 45.0);
        assert!(status[0] >= heading[0] + heading[2], "heading overlaps feedback: {rects:?}");
        assert!((header[0] + header[2] - status[0] - status[2]).abs() <= 0.6, "feedback is not at the trailing edge: {rects:?}");
        assert!((heading[1] + heading[3] * 0.5 - status[1] - status[3] * 0.5).abs() <= 0.6, "feedback is not on the heading row: {rects:?}");
    }

    #[test]
    fn operation_feedback_keeps_asr_geometry_during_real_save_and_rapid_clicks() {
        let _exclusive = DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e| e.into_inner());
        let profile = Profile(std::env::temp_dir().join(format!("rune-asr-stable-status-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt, rx) = open(&profile);
        rt.update(|state, _| state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Asr)));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let button = "settings-asr-confirm-streamed";
        rt.update(|_, tx| tx.scroll_into_view(button));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let keys = ["settings-section-header", "settings-section-heading", "settings-section-content", "settings-scroll-asr", "settings-asr-confirm-streamed-row", button, "settings-operation-feedback"];
        let baseline = feedback_rects(&rt, &keys);
        assert_trailing_feedback(&rt);
        let spinner = "settings-save-spinner";
        assert!(rt.presented(spinner).is_none());
        let previous = rt.state.settings.as_ref().unwrap().values.speech.asr.confirm_streamed_text;
        tap(&mut rt, button);
        assert!(rt.state.settings_ui.pending.is_some());
        // Hold the real Core reply in the channel while pointer clicks race it.
        for _ in 0..5 { tap(&mut rt, button); }
        assert!(rt.state.settings_ui.pending.is_some());
        assert_feedback_geometry(&mut rt, &keys, &baseline);
        let spinner_rect = rt.presented(spinner).unwrap().0;
        assert!((spinner_rect[2] - 16.0).abs() <= 0.6 && (spinner_rect[3] - 16.0).abs() <= 0.6);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(spinner) && !e.focusable));
        wait_for(&mut rt, &rx, |s| s.settings_ui.pending.is_none()
            && s.settings.as_ref().is_some_and(|v| v.values.speech.asr.confirm_streamed_text != previous
                && matches!(v.persistence, neuromita::settings::PersistenceState::Saved(_))));
        assert_feedback_geometry(&mut rt, &keys, &baseline);
        assert!(rt.presented(spinner).is_none());
        rt.update(|s, _| { s.apply(UiUpdate::Error("Fixture: the save failed without replacing controls.".repeat(7))); });
        assert_feedback_geometry(&mut rt, &keys, &baseline);
        let status = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("settings-operation-feedback")).unwrap();
        assert!(!status.focusable);
        assert!(rt.presented(spinner).is_none());
    }

    #[test]
    fn operation_feedback_keeps_api_and_hub_geometry() {
        let mut state = State::fixture();
        state.settings = Some(super::super::settings_state::fixture());
        state.api_ui.observe(super::super::api_state::fixture(), None);
        state.api_ui.select(neuromita::generation::PresetId(1));
        state.navigate(Page::Settings);
        state.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Api));
        let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        for width in [1120.0, 1440.0, 1600.0] {
            rt.set_viewport((width, 900.0), 1.0);
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
            let api = ["settings-section-header", "settings-section-heading", "api-editor-panel", "api-connection-scroll", "api-tab-connection", "settings-operation-feedback"];
            let baseline = feedback_rects(&rt, &api);
            assert_trailing_feedback(&rt);
            rt.update(|s, _| s.api_ui.checking = Some(1));
            assert_feedback_geometry(&mut rt, &api, &baseline);
            assert!(rt.presented("settings-save-spinner").is_none());
            rt.update(|s, _| { s.api_ui.checking = None; s.api_ui.error = Some("API fixture failure; no form movement.".repeat(6)); });
            assert_feedback_geometry(&mut rt, &api, &baseline);
            rt.update(|s, _| s.api_ui.error = None);
            assert_feedback_geometry(&mut rt, &api, &baseline);
        }

        rt.update(|s, _| { s.hub = super::super::hub_fixture::fixture(); s.navigate(Page::AiHub); });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let hub = ["hub-header", "hub-search", "hub-catalog-scroll", "hub-operation-feedback"];
        let baseline = feedback_rects(&rt, &hub);
        rt.update(|s, _| s.hub.pending = Some(super::super::hub_state::Pending::Refresh));
        assert_feedback_geometry(&mut rt, &hub, &baseline);
        rt.update(|s, _| { s.hub.pending = None; s.hub.notice = Some(super::super::strings::hub_installed()); });
        assert_feedback_geometry(&mut rt, &hub, &baseline);
        rt.update(|s, _| { s.hub.notice = None; s.hub.error = Some("Hub fixture operation failed.".repeat(7)); });
        assert_feedback_geometry(&mut rt, &hub, &baseline);
    }

    #[test]
    fn schema_files_editor_and_disabled_values_survive_real_core() {
        let _exclusive=DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e|e.into_inner());
        use neuromita::generation::parameter_schema::{Schema,Dialect};
        use serde_json::json;
        let profile=Profile(std::env::temp_dir().join(format!("rune-schema-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt,rx)=open(&profile);
        tap(&mut rt,"api-add");
        wait_for(&mut rt,&rx,|s|s.api_ui.selected.is_some()&&!s.api_ui.busy());
        let id=rt.state.api_ui.selected.unwrap();
        tap(&mut rt,"api-provider-value");
        tap(&mut rt,"api-provider-ollama");
        tap(&mut rt,"api-tab-generation");
        tap(&mut rt,"api-export");
        assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Save);
        let exported=profile.0.join("exported.json");
        rt.resolve_file_dialog(Some(exported.clone())).unwrap();
        rt.frame(0.016); rt.settle_all();rt.frame(0.016);
        let mut schema=Schema::read(&std::fs::read(&exported).unwrap(),Dialect::OpenaiChatCompletions).unwrap();
        assert_eq!(schema.id,"local-openai");
        assert!(!std::fs::read_to_string(&exported).unwrap().contains("credential"));
        schema.fields.push(serde_json::from_value(json!({"id":"custom","path":["sampling","custom"],"type":"integer","default":7,"minimum":0,"maximum":20})).unwrap());
        let import=profile.0.join("import.json");
        std::fs::write(&import,serde_json::to_vec(&schema).unwrap()).unwrap();
        tap(&mut rt,"api-import");
        assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Open);
        rt.resolve_file_dialog(Some(import.clone())).unwrap();
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.api_ui.parameters.document().unwrap().schema,schema);
        let mut bad=schema.clone();bad.fields.last_mut().unwrap().path=vec!["messages".into()];
        std::fs::write(&import,serde_json::to_vec(&bad).unwrap()).unwrap();
        tap(&mut rt,"api-import");rt.resolve_file_dialog(Some(import)).unwrap();rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.state.api_ui.error.is_some());
        assert_eq!(rt.state.api_ui.parameters.document().unwrap().schema,schema);
        tap(&mut rt,"api-customize");
        assert!(rt.state.api_ui.parameters.dialog.is_some());
        tap(&mut rt,"api-schema-tab-json");
        tap(&mut rt,"api-schema-tab-fields");
        tap(&mut rt,"api-schema-add");
        tap(&mut rt,"api-schema-save");
        assert!(rt.state.api_ui.parameters.dialog.is_none());
        assert!(rt.state.api_ui.parameters.document().unwrap().schema.fields.iter().any(|f|f.id=="parameter_1"));
        fn scroll(rt:&mut Runtime<State>,key:&'static str){rt.update_if(|_,tx|{tx.scroll_into_view(key);true});rt.frame(0.016);rt.settle_all();rt.frame(0.016);}
        scroll(&mut rt,"api-send-custom");tap(&mut rt,"api-send-custom");
        scroll(&mut rt,"api-param-custom");tap(&mut rt,"api-param-custom/value/input");
        rt.update_if(|_,tx|{tx.focus("api-param-custom/value/input",true);true});rt.frame(0.016);
        // Replace the selected default using the text input's ordinary selection action.
        rt.key(rune::KeyEvent { key:rune::Key::Command('a'), mods:rune::Mods { cmd:true,..Default::default() } });
        rt.paste("9".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.api_ui.parameters.document().unwrap().values["custom"],json!(9));
        tap(&mut rt,"api-send-custom");
        let expected=rt.state.api_ui.parameters.edit().unwrap();
        assert!(!expected.enabled.contains("custom"));
        tap(&mut rt,"api-save");assert!(rt.state.api_ui.busy());
        wait_for(&mut rt,&rx,|s|!s.api_ui.busy());
        assert!(!rt.state.api_ui.dirty(),"{:?}",rt.state.api_ui.error);
        drop(rt);drop(rx);
        let (rt,_rx)=open(&profile);
        let record=rt.state.api_ui.catalog.as_ref().unwrap().records.iter().find(|r|r.id==id).unwrap();
        assert_eq!(record.parameters.as_ref(),Some(&expected));
        assert!(expected.compile(Dialect::OpenaiChatCompletions).unwrap().get("sampling").is_none());
    }

    #[test]
    fn routing_controls_save_and_reopen_through_real_core() {
        let _exclusive = DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e| e.into_inner());
        use neuromita::generation::openrouter_routing::{ProviderSort, DataCollection};
        let profile = Profile(std::env::temp_dir().join(format!("rune-routing-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let (mut rt, rx) = open(&profile);
        tap(&mut rt,"api-add");
        wait_for(&mut rt,&rx,|s| s.api_ui.selected.is_some() && !s.api_ui.busy());
        let id = rt.state.api_ui.selected.unwrap();
        tap(&mut rt,"api-provider-value");
        tap(&mut rt,"api-provider-openrouter");
        assert_eq!(rt.state.api_ui.template,"openrouter");
        fn scroll(rt: &mut Runtime<State>, key: &'static str) {
            rt.update_if(|_,tx| { tx.scroll_into_view(key); true });
            rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        }
        scroll(&mut rt,"settings-section-api-routing");
        tap(&mut rt,"settings-section-api-routing");
        scroll(&mut rt,"api-routing-enabled");
        tap(&mut rt,"api-routing-enabled");
        scroll(&mut rt,"api-routing-tail-system");
        tap(&mut rt,"api-routing-tail-system");
        scroll(&mut rt,"api-routing-order");
        tap(&mut rt,"api-routing-order/value/input");
        rt.paste("groq, together, groq".to_owned());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        scroll(&mut rt,"api-routing-sort-value");
        tap(&mut rt,"api-routing-sort-value");
        tap(&mut rt,"api-routing-sort-2");
        scroll(&mut rt,"api-routing-data-value");
        tap(&mut rt,"api-routing-data-value");
        tap(&mut rt,"api-routing-data-2");
        scroll(&mut rt,"api-routing-zdr");
        tap(&mut rt,"api-routing-zdr");
        scroll(&mut rt,"api-routing-prompt");
        tap(&mut rt,"api-routing-prompt/value/input");
        rt.paste("0,05".to_owned());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let expected = rt.state.api_ui.edit().unwrap().connection.unwrap().routing.unwrap();
        assert!(expected.enabled && expected.zdr && !expected.tail_system_to_user);
        assert_eq!(expected.order,["groq","together"]);
        assert_eq!(expected.sort,Some(ProviderSort::Latency));
        assert_eq!(expected.data_collection,Some(DataCollection::Deny));
        assert_eq!(expected.max_price.prompt,Some(0.05));
        tap(&mut rt,"api-save");
        assert!(rt.state.api_ui.busy());
        wait_for(&mut rt,&rx,|s| !s.api_ui.busy());
        assert!(!rt.state.api_ui.dirty(), "{:?}",rt.state.api_ui.error);
        drop(rt); drop(rx);
        let (rt,_rx)=open(&profile);
        let record=rt.state.api_ui.catalog.as_ref().unwrap().records.iter().find(|r| r.id==id).unwrap();
        assert_eq!(record.routing.as_ref(),Some(&expected));
    }

    #[test]
    fn click_check_and_save_reopens_persisted_draft() {
        let _exclusive = DESKTOP_ACCEPTANCE.lock().unwrap_or_else(|e| e.into_inner());
        use super::super::api_state::Field;
        let profile = Profile(std::env::temp_dir().join(format!("rune-api-acceptance-{}",uuid::Uuid::new_v4())));
        std::fs::create_dir(&profile.0).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now()+Duration::from_secs(30);
            let mut socket = loop {
                match listener.accept() { Ok((socket,_)) => break socket, Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<deadline => std::thread::sleep(Duration::from_millis(10)), Err(e) => panic!("fixture accept: {e}") }
            };
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut req=Vec::new();
            while !req.ends_with(b"\r\n\r\n") { let mut byte=[0]; socket.read_exact(&mut byte).unwrap(); req.push(byte[0]); }
            assert!(String::from_utf8_lossy(&req).starts_with("GET /v1/models HTTP/1.1"));
            let body=r#"{"data":[{"id":"fixture-model","name":"Fixture Free","canonical_slug":"free-canonical","is_free":true,"context_length":4096,"currency":"USD","pricing":{"prompt":"0","completion":"0"},"rpm":100},{"id":"fixture-paid","name":"Fixture Paid","canonical_slug":"paid-canonical","is_free":false,"context_length":131072,"currency":"USD","pricing":{"prompt":"0.000002","completion":"0.000005"},"rpm":9},{"id":"fixture-unknown"}]}"#;
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        });
        let (mut rt, rx) = open(&profile);
        tap(&mut rt,"api-add");
        wait_for(&mut rt,&rx,|s| s.api_ui.selected.is_some() && !s.api_ui.busy());
        let backup=rt.state.api_ui.selected.unwrap();
        tap(&mut rt,"api-provider-value");
        tap(&mut rt,"api-provider-ollama");
        tap(&mut rt,"api-save");
        wait_for(&mut rt,&rx,|s| !s.api_ui.busy() && s.api_ui.record().is_some_and(|r| r.configured));
        tap(&mut rt,"api-add");
        wait_for(&mut rt,&rx,|s| s.api_ui.selected.is_some_and(|id| id != backup) && !s.api_ui.busy());
        let id=rt.state.api_ui.selected.unwrap();
        tap(&mut rt,"api-provider-value");
        tap(&mut rt,"api-provider-ollama");
        assert_eq!(rt.state.api_ui.template,"ollama");
        tap(&mut rt,"api-url-address");
        rt.paste(format!("http://{address}/v1/chat/completions"));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        assert_eq!(rt.state.api_ui.field(Field::Endpoint).text,address);
        let field=rt.presented("api-url-address").unwrap().0;
        let line=rt.text_line("api-url-address",0).unwrap().rect;
        assert!(((line[1]+line[3]/2.0)-(field[1]+field[3]/2.0)).abs()<=2.0, "{line:?} vs {field:?}");
        tap(&mut rt,"api-check");
        assert!(rt.state.api_ui.checking.is_some(), "check click did not dispatch");
        wait_for(&mut rt,&rx,|s| s.api_ui.probe_result.is_some());
        assert!(rt.state.api_ui.probe_result.as_ref().unwrap().is_ok(), "{:?}",rt.state.api_ui.probe_result);
        server.join().unwrap();
        let clipboard=rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        assert!(rt.find("api-model-option-fixture-model").is_some());
        assert!(rt.find("api-model-option-fixture-paid").is_none());
        tap(&mut rt,"api-models-copy");
        let copied=clipboard.text().expect("model table copied");
        assert!(copied.contains("Input $/1M")&&copied.contains("fixture-model")&&!copied.contains("fixture-paid"),"{copied:?}");
        tap(&mut rt,"api-models-paid");
        assert!(rt.find("api-model-option-fixture-paid").is_some());
        tap(&mut rt,"api-models-list/viewport/content/header/context");
        tap(&mut rt,"api-models-list/viewport/content/header/context");
        tap(&mut rt,"api-models-copy");
        let copied=clipboard.text().expect("sorted table copied");
        assert!(copied.contains("Requests PER Minute"),"{copied:?}");
        assert!(copied.find("fixture-paid").unwrap()<copied.find("fixture-model").unwrap(),"{copied:?}");
        tap(&mut rt,"api-models-search/value/input");
        rt.paste("free-canonical".to_owned());rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.find("api-model-option-fixture-paid").is_none());
        assert_eq!(rt.state.api_ui.models_ui.selected(rt.state.api_ui.probe_result.as_ref().unwrap().as_ref().unwrap()),Some("fixture-model"));
        tap(&mut rt,"api-model-option-fixture-model");
        tap(&mut rt,"api-models-use");
        assert_eq!(rt.state.api_ui.field(Field::Model).text,"fixture-model");
        assert!(rt.state.api_ui.dirty());
        tap(&mut rt,"settings-section-api-advanced");
        rt.update_if(|_,tx| { tx.scroll_into_view("api-pipeline"); true });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt,"api-pipeline");
        assert!(rt.state.api_ui.pipeline_dialog.is_some());
        tap(&mut rt,"api-transform-add");
        tap(&mut rt,"api-transform-add");
        tap(&mut rt,"api-transform-up");
        tap(&mut rt,"api-transform-cancel");
        assert!(rt.state.api_ui.transforms.is_empty());
        tap(&mut rt,"api-pipeline");
        tap(&mut rt,"api-transform-add");
        tap(&mut rt,"api-transform-choice-value");
        tap(&mut rt,"api-transform-choice-ensure_alternating_roles");
        tap(&mut rt,"api-transform-add");
        tap(&mut rt,"api-transform-up");
        tap(&mut rt,"api-transform-apply");
        use neuromita::generation::MessageTransformKind;
        assert_eq!(rt.state.api_ui.transforms.iter().map(|t|t.kind()).collect::<Vec<_>>(),[MessageTransformKind::EnsureAlternatingRoles,MessageTransformKind::NormalizeSystemMessages]);
        tap(&mut rt,"settings-section-api-reserve-keys");
        rt.update_if(|_,tx| { tx.scroll_into_view("api-reserve-add"); true });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt,"api-reserve-add");
        rt.update_if(|_,tx| { tx.scroll_into_view("api-reserve-key-1"); true });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt,"api-reserve-key-1/value/input");
        rt.paste("fixture-reserve-gui-key".to_owned());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        rt.update_if(|_,tx| { tx.scroll_into_view("api-reserve-distribute"); true });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt,"api-reserve-distribute");
        rt.update_if(|_,tx| { tx.scroll_into_view("settings-section-api-fallbacks"); true });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt,"settings-section-api-fallbacks");
        rt.update_if(|_,tx| { tx.scroll_into_view("api-fallback-add"); true });
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        tap(&mut rt,"api-fallback-add");
        assert!(rt.find("api-fallback-model-2/value/input").is_none());
        let resilience = rt.state.api_ui.edit().unwrap().resilience.unwrap();
        assert_eq!(resilience.reserve_keys.len(),1);
        assert!(resilience.distribute);
        assert_eq!(resilience.fallbacks[0].preset_id,backup);
        tap(&mut rt,"api-save");
        assert!(rt.state.api_ui.busy(), "save click did not dispatch");
        wait_for(&mut rt,&rx,|s| !s.api_ui.busy());
        assert!(!rt.state.api_ui.dirty(), "{:?}",rt.state.api_ui.error);
        assert_eq!(rt.state.api_ui.record().unwrap().model,"fixture-model");
        let disk = std::fs::read_to_string(profile.0.join("presets.json")).unwrap();
        assert!(disk.contains("fixture-model"));
        assert!(!disk.contains("fixture-reserve-gui-key"));
        drop(rt); drop(rx);
        let (rt,_rx)=open(&profile);
        let record=rt.state.api_ui.catalog.as_ref().unwrap().records.iter().find(|r| r.id==id).unwrap();
        assert_eq!(record.model,"fixture-model");
        assert!(record.distribute_keys);
        assert_eq!(record.reserve_keys.len(),1);
        assert_eq!(record.reserve_keys[0].key.as_ref().unwrap().expose(),"fixture-reserve-gui-key");
        assert_eq!(record.fallbacks[0].preset_id,backup);
        assert_eq!(record.template_id,"ollama");
        assert_eq!(record.endpoint,format!("http://{address}/v1/chat/completions"));
        assert_eq!(record.transforms.iter().map(|t|t.kind()).collect::<Vec<_>>(),[MessageTransformKind::EnsureAlternatingRoles,MessageTransformKind::NormalizeSystemMessages]);
    }
}
