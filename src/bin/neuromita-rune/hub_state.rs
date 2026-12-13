//! UI projection and pending commands for the indexed AI Hub. Core owns all admission and receipts.
mod download;
pub(super) mod choices;
pub(super) use download::{DownloadUi, DownloadChange};
use super::{state::State, strings};
use crate::desktop_common::runtime::{
    Command, SpeechSelector, WorkerBrowserCommand, WorkerBrowserUpdate, VoiceSetAction, HubWorkerAction,
};
use neuromita::{
    ai_runtime::{
        AiService,
        native_model::{NativeBackend, NativeModelSnapshot},
        native_worker_package::{
            IndexedCatalog, IndexedModelReadiness, WorkerBackendDependency, WorkerPackagePlan,
        },
        native_worker_weights::WorkerModelRequest,
        native_worker_recipe::{WorkerRecipePlan, WorkerRecipeSelection},
        voice_set::VoiceRequirements,
    },
    character::CharacterId,
    presentation::ai_hub_catalog::{
        PublishedWorkerPackageKey, SpeechHubResourceState, UnifiedHubCatalog, worker_label,
    },
    settings::{
        InferenceParameter, InstalledWorkerReference, SileroVoice, SpeechModelReference,
        WorkerInferenceEdit, WorkerInferenceOptions, WorkerVoiceConversionEdit, silero_speakers,
    },
};
use rune::TextEdit;
use std::{collections::BTreeMap, path::PathBuf};

pub type Key = PublishedWorkerPackageKey;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Category {
    #[default]
    Tts,
    Asr,
    Runtime,
    Rag,
    Other,
    Voices,
}
impl Category {
    pub const ALL: [Self; 6] = [Self::Tts, Self::Asr, Self::Runtime, Self::Rag, Self::Voices, Self::Other];
    pub fn key(self) -> &'static str {
        match self {
            Self::Tts => "tts",
            Self::Asr => "asr",
            Self::Runtime => "core",
            Self::Rag => "rag",
            Self::Other => "else",
            Self::Voices => "voices",
        }
    }
    pub fn title(self) -> neuromita::localization::LocalizedText {
        match self {
            Self::Tts => strings::hub_tts(),
            Self::Asr => strings::hub_asr(),
            Self::Runtime => strings::hub_runtime(),
            Self::Rag => strings::hub_rag(),
            Self::Other => strings::hub_other(),
            Self::Voices => strings::hub_voice_sets(),
        }
    }
    pub fn accepts(self, category: &str) -> bool {
        self.key() == category
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Card {
    pub key: Option<Key>,
    pub id: String,
    pub category: String,
    pub title: String,
    pub status: SpeechHubResourceState,
    pub ready: bool,
    pub selected: bool,
    pub dependency: Option<WorkerBackendDependency>,
    pub issue: Option<String>,
    pub version: Option<String>,
    pub bytes: Option<u64>,
    pub update_target: Option<Key>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backend {
    pub id: NativeBackend,
    pub gpu: bool,
    pub available: bool,
    pub adapters: Vec<(String, String)>,
    pub missing: Option<WorkerBackendDependency>,
    pub errors: Vec<String>,
}
impl Backend {
    pub fn title(&self) -> &'static str {
        match self.id {
            NativeBackend::Cpu => "CPU",
            NativeBackend::Flex => "Flex",
            NativeBackend::Cuda => "CUDA",
            NativeBackend::Wgpu => "WGPU",
            NativeBackend::Trt => "TensorRT-RTX",
            NativeBackend::Onnx => "ONNX",
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Receipt {
    pub reference: InstalledWorkerReference,
    pub service: AiService,
    pub selectable: bool,
    pub selected: bool,
    pub ready: bool,
    pub rvc_available: bool,
    pub rvc_required: bool,
    pub rvc_enabled: bool,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub title: String,
    pub language: String,
    pub readiness: IndexedModelReadiness,
    pub receipts: Vec<Receipt>,
    pub execution: Option<(NativeBackend, Option<String>, bool)>,
    pub inference: WorkerInferenceOptions,
    pub artifacts: Vec<(String, bool)>,
    pub automatic_download: bool,
}
impl Model {
    pub fn recipe_installable(&self) -> bool {
        self.automatic_download && !self.readiness.weights_ready
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Package {
    pub key: Key,
    pub title: String,
    pub version: String,
    pub verified: bool,
    pub supported: bool,
    pub bytes: u64,
    pub rvc_available: bool,
    pub allows_recipe_model_selection: bool,
    pub preferred_model: Option<String>,
    pub preferred_backend: Option<NativeBackend>,
    pub models: Vec<Model>,
    pub backends: Vec<Backend>,
}
impl Package {
    fn project(plan: &WorkerPackagePlan) -> Self {
        let id = &plan.package.package_id;
        let models = plan
            .models
            .iter()
            .map(|model| {
                let required = VoiceRequirements::for_package(id, false).is_some_and(|r| r.rvc);
                let rvc = VoiceRequirements::for_package(id, true).is_some_and(|r| r.rvc);
                let receipts = plan
                    .service_installations
                    .iter()
                    .filter(|r| r.model_id == model.model_id)
                    .map(|r| {
                        let ready = plan.receipt_readiness(model, r);
                        let rvc_available =
                            r.service == AiService::Tts && rvc && plan.rvc_available;
                        Receipt {
                            reference: InstalledWorkerReference {
                                model_id: r.model_id.clone(),
                                package_id: r.package_id.clone(),
                            },
                            service: r.service,
                            selectable: ready.selectable,
                            selected: ready.selected,
                            ready: ready.worker_ready,
                            rvc_available,
                            rvc_required: r.service == AiService::Tts && required,
                            rvc_enabled: r.service == AiService::Tts
                                && plan.rvc_enabled_models.contains(&r.model_id),
                        }
                    })
                    .collect();
                let local = plan.uses_local_artifacts(model);
                let artifacts = model
                    .artifact_arguments
                    .iter()
                    .map(|a| (a.clone(), local))
                    .chain(
                        plan.optional_artifacts()
                            .iter()
                            .filter(|a| !model.artifact_arguments.iter().any(|b| b == **a))
                            .map(|a| (a.to_string(), false)),
                    )
                    .collect();
                Model {
                    id: model.model_id.clone(),
                    title: model.catalog_title(),
                    language: model.catalog_language().into(),
                    readiness: plan.readiness(model),
                    receipts,
                    execution: plan
                        .saved_execution
                        .get(&model.model_id)
                        .map(|e| (e.backend, e.gpu_luid.clone(), e.available)),
                    inference: plan
                        .inference_options
                        .get(&model.model_id)
                        .cloned()
                        .unwrap_or_default(),
                    artifacts,
                    automatic_download: !local,
                }
            })
            .collect();
        let preferred_model = plan
            .models
            .iter()
            .find(|m| plan.readiness(m).selected)
            .or_else(|| plan.default_download_model())
            .or_else(|| plan.models.first())
            .map(|m| m.model_id.clone());
        Self {
            key: Key {
                package_id: id.clone(),
                archive_sha256: plan.package.archive.sha256.clone(),
            },
            title: worker_label(id).0.into(),
            version: plan.package.package_version.clone(),
            verified: plan.package_verified,
            supported: plan.host_supported,
            bytes: plan.package.archive.size_bytes,
            rvc_available: plan.rvc_available,
            allows_recipe_model_selection: plan.allows_recipe_model_selection(),
            preferred_model,
            preferred_backend: plan.preferred_backend(),
            models,
            backends: plan
                .backends
                .iter()
                .map(|b| Backend {
                    id: b.backend,
                    gpu: b.uses_gpu(),
                    available: plan.host_supported && b.hardware_available(),
                    adapters: b
                        .adapters
                        .iter()
                        .filter(|a| a.selectable())
                        .map(|a| (a.luid.clone(), a.name.clone()))
                        .collect(),
                    missing: plan.missing_backend_dependency(b),
                    errors: b.hardware_errors.clone(),
                })
                .collect(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pending {
    Stop,
    Remove,
    RecipePrepare,
    RecipeReview,
    RecipeDiscover,
    RecipeInstall,
    VoiceSet,
    Install,
    Review,
    Weights,
    Execution,
    Inference,
    SpeechSelection,
    KnowledgeSelection,
    Runtime,
    Refresh,
    RvcSelection,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PendingOperation {
    pub kind: Pending,
    pub ticket: uuid::Uuid,
}

impl Pending {
    fn worker_receipt(self) -> bool {
        !matches!(self, Self::VoiceSet | Self::SpeechSelection | Self::RvcSelection)
    }
}
#[derive(Clone)]
pub enum Confirm {
    Package(Key),
    Remove { key: Key, model: Option<String> },
    CancelRecipe { key: Key, return_to_recipe: bool },
    VoiceSet(neuromita::ai_runtime::voice_set_distribution::VoiceSetInstallPlan),
    Runtime(WorkerBackendDependency),
    Execution,
    Discard,
    Model(String),
    Character(CharacterId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeStage {
    Preparing,
    Review,
    Discovering,
    Installing,
    Cancelling,
    Complete,
    Failed,
    Cancelled,
}
impl RecipeStage {
    pub fn transferring(self) -> bool {
        matches!(self, Self::Preparing | Self::Discovering | Self::Installing | Self::Cancelling)
    }
    pub fn terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Failed | Self::Cancelled)
    }
}

/// The installation workflow survives dismissal of its presentation. The desktop
/// runtime owns the work and cancellation; this state only projects its results.
pub struct RecipeSession {
    pub key: Key,
    pub requested_model: Option<String>,
    pub replaces: Option<Key>,
    pub review_auto_open: bool,
    pub stage: RecipeStage,
    pub selection: Option<WorkerRecipeSelection>,
    pub plan: Option<Box<WorkerRecipePlan>>,
    pub error: Option<String>,
    pub model_menu: bool,
}
impl RecipeSession {
    pub fn new(key: Key) -> Self {
        Self { key, requested_model: None, replaces: None, review_auto_open: false, stage: RecipeStage::Preparing, selection: None, plan: None,
            error: None, model_menu: false }
    }
    pub fn transition(&mut self, stage: RecipeStage) {
        self.model_menu = false;
        self.stage = stage;
    }
    pub fn fail(&mut self, error: String) {
        self.transition(if self.stage == RecipeStage::Cancelling { RecipeStage::Cancelled } else { RecipeStage::Failed });
        self.error = Some(error);
    }
    pub fn prepared(&mut self, selection: WorkerRecipeSelection, review: Result<Box<WorkerRecipePlan>, String>) {
        if self.key.package_id != selection.package_id || self.key.archive_sha256 != selection.archive_sha256 { return; }
        if self.stage == RecipeStage::Cancelling { self.transition(RecipeStage::Cancelled); return; }
        self.transition(RecipeStage::Review);
        self.selection = Some(selection);
        match review { Ok(plan) => { self.plan = Some(plan); self.error = None; }, Err(error) => { self.plan = None; self.error = Some(error); } }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DetailTab {
    #[default]
    Parameters,
    Resources,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetailMenu {
    Model,
    Backend,
    Gpu,
    Character,
    Speaker,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct DetailScope {
    package: Option<Key>,
    model: Option<String>,
    backend: Option<NativeBackend>,
    character: CharacterId,
    tab: DetailTab,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum CatalogObservation {
    #[default]
    Awaiting,
    Ready,
    Failed(String),
}
impl CatalogObservation {
    pub fn awaiting(&self) -> bool { matches!(self, Self::Awaiting) }
    pub fn error(&self) -> Option<&str> {
        match self { Self::Failed(error) => Some(error), _ => None }
    }
}

pub struct Hub {
    pub(super) catalog_observation: CatalogObservation,
    pub voice_inventory: Option<Result<Box<neuromita::ai_runtime::voice_set::VoiceSetInventory>, String>>,
    pub cards: Vec<Card>,
    pub packages: Vec<Package>,
    pub loaded: bool,
    pub category: Category,
    pub search: TextEdit,
    pub installed_only: bool,
    pub selected: Option<Key>,
    pub model: Option<String>,
    pub backend: Option<NativeBackend>,
    pub gpu: Option<String>,
    pub pending: Option<PendingOperation>,
    pub confirmation: Option<Confirm>,
    pub recipe: Option<RecipeSession>,
    pub error: Option<String>,
    pub notice: Option<neuromita::localization::LocalizedText>,
    pub show_files: bool,
    pub detail_tab: DetailTab,
    pub detail_menu: Option<DetailMenu>,
    pub review: Option<(WorkerModelRequest, u64)>,
    pub paths: BTreeMap<String, PathBuf>,
    pub parameters: BTreeMap<InferenceParameter, TextEdit>,
    conversion_draft: BTreeMap<String, bool>,
    pub voice_character: CharacterId,
    pub voice_speaker: Option<String>,
    pub voice_pitch: TextEdit,
    pub download: DownloadUi,
    pub session: Option<NativeModelSnapshot>,
    pub discovery_errors: usize,
}
impl Hub {
    pub fn new() -> Self {
        Self {
            cards: vec![],
            packages: vec![],
            loaded: false,
            catalog_observation: CatalogObservation::Awaiting,
            voice_inventory: None,
            category: Category::Tts,
            search: TextEdit::new(""),
            installed_only: false,
            selected: None,
            model: None,
            backend: None,
            gpu: None,
            pending: None,
            confirmation: None,
            recipe: None,
            error: None,
            notice: None,
            show_files: false,
            detail_tab: DetailTab::Parameters,
            detail_menu: None,
            review: None,
            paths: BTreeMap::new(),
            parameters: BTreeMap::new(),
            conversion_draft: BTreeMap::new(),
            voice_character: CharacterId::Crazy,
            voice_speaker: None,
            voice_pitch: TextEdit::new("0"),
            download: DownloadUi::default(),
            session: None,
            discovery_errors: 0,
        }
    }
    pub fn update_for(&self, key: &Key) -> Option<&Key> {
        self.cards.iter().find(|card| card.key.as_ref() == Some(key))
            .and_then(|card| card.update_target.as_ref())
            .or_else(|| {
                self.recipe.as_ref().filter(|recipe| {
                    recipe.replaces.as_ref() == Some(key) && recipe.stage != RecipeStage::Complete
                }).map(|recipe| &recipe.key)
            })
    }
    pub fn package(&self) -> Option<&Package> {
        let key = self.selected.as_ref()?;
        self.packages.iter().find(|p| &p.key == key)
    }
    pub fn model(&self) -> Option<&Model> {
        let id = self.model.as_ref()?;
        self.package()?.models.iter().find(|m| &m.id == id)
    }
    pub fn backend(&self) -> Option<&Backend> {
        let id = self.backend?;
        self.package()?.backends.iter().find(|b| b.id == id)
    }
    pub fn request(&self) -> Option<WorkerModelRequest> {
        let p = self.package()?;
        Some(WorkerModelRequest {
            package_id: p.key.package_id.clone(),
            archive_sha256: p.key.archive_sha256.clone(),
            model_id: self.model()?.id.clone(),
            local_artifacts: Default::default(),
            tensorrt: None,
        })
    }
    pub fn recipe_for(&self, key: &Key) -> Option<&RecipeSession> {
        self.recipe.as_ref().filter(|r| &r.key == key)
    }
    pub fn recipe_reserved(&self) -> bool {
        self.recipe.as_ref().is_some_and(|r| !r.stage.terminal())
    }
    pub fn locked(&self) -> bool {
        self.busy() || self.confirmation.is_some() || self.recipe_reserved()
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.download.as_ref().is_some_and(|d| d.2)
    }
    pub fn dirty_execution(&self) -> bool {
        self.model().is_some_and(|m| {
            self.backend.is_some()
                && m.execution
                    .as_ref()
                    .is_none_or(|(b, g, ok)| Some(*b) != self.backend || g != &self.gpu || !ok)
        })
    }
    pub fn inference_edits(&self) -> Result<Vec<WorkerInferenceEdit>, ()> {
        let m = self.model().ok_or(())?;
        let p = self.package().ok_or(())?;
        let mut edits = Vec::new();
        for (&k, text) in &self.parameters {
            let (min, max, _) = k.range();
            let value = text.text.parse::<i32>().ok().filter(|v| (min..=max).contains(v)).ok_or(())?;
            if value != m.inference.value(k) {
                edits.push(WorkerInferenceEdit::Parameter(k, value));
            }
        }
        if p.key.package_id == "silero-tts" {
            let speaker = self.voice_speaker.clone().filter(|v| silero_speakers(&m.id).contains(v)).ok_or(())?;
            let pitch = self.voice_pitch.text.parse::<i32>().ok().filter(|v| (-24..=24).contains(v)).ok_or(())?;
            let voice = SileroVoice { speaker, pitch };
            if voice != m.inference.voice(&m.id, self.voice_character) {
                edits.push(WorkerInferenceEdit::SileroVoice(self.voice_character, voice));
            }
        }
        Ok(edits)
    }
    pub fn voice_conversion_enabled(&self, receipt: &Receipt) -> bool {
        self.conversion_draft.get(&receipt.reference.package_id).copied().unwrap_or(receipt.rvc_enabled)
    }
    pub fn toggle_voice_conversion(&mut self, revision: &str) {
        if self.locked() { return; }
        let Some(receipt) = self.model().and_then(|m| m.receipts.iter().find(|r| r.service == AiService::Tts && r.reference.package_id == revision && !r.rvc_required)) else { return; };
        let enabled = !self.voice_conversion_enabled(receipt);
        if enabled && !receipt.rvc_available { return; }
        if enabled == receipt.rvc_enabled { self.conversion_draft.remove(revision); }
        else { self.conversion_draft.insert(revision.into(), enabled); }
    }
    pub fn conversion_edits(&self) -> Result<Vec<WorkerVoiceConversionEdit>, ()> {
        let model = self.model().ok_or(())?;
        self.conversion_draft.iter().filter_map(|(revision, &enabled)| {
            let Some(receipt) = model.receipts.iter().find(|r| r.service == AiService::Tts && r.reference.package_id == *revision && !r.rvc_required) else { return Some(Err(())); };
            if enabled && !receipt.rvc_available { return Some(Err(())); }
            (enabled != receipt.rvc_enabled).then(|| Ok(WorkerVoiceConversionEdit {
                model: SpeechModelReference::rust(&receipt.reference.model_id, revision), enabled,
            }))
        }).collect()
    }
    pub fn can_save(&self) -> bool {
        !self.busy()
            && self.package().is_some_and(|p| p.verified)
            && self.inference_edits().is_ok_and(|edits| self.conversion_edits().is_ok_and(|conversions| self.dirty_execution() || !edits.is_empty() || !conversions.is_empty()))
            && (!self.dirty_execution() || self.backend().is_some_and(|b| {
                b.available && b.missing.is_none()
                    && (!b.gpu || b.adapters.is_empty() || self.gpu.as_ref().is_some_and(|id| b.adapters.iter().any(|(a, _)| a == id)))
            }))
    }
    fn default_gpu(p: &Package, backend: Option<NativeBackend>, saved: Option<&str>) -> Option<String> {
        let b = p.backends.iter().find(|b| Some(b.id) == backend && b.gpu)?;
        saved.filter(|id| b.adapters.iter().any(|(a, _)| a == id)).map(str::to_owned)
            .or_else(|| b.adapters.first().map(|(id, _)| id.clone()))
    }
    pub fn reviewed(&self) -> bool {
        self.request()
            .zip(self.review.as_ref())
            .is_some_and(|(r, (a, _))| {
                r.package_id == a.package_id
                    && r.archive_sha256 == a.archive_sha256
                    && r.model_id == a.model_id
            })
    }
    pub fn filter(&self, card: &Card) -> bool {
        self.category.accepts(&card.category)
            && (!self.installed_only || card.status == SpeechHubResourceState::PackageAndAssets)
            && {
                let q = self.search.text.trim().to_lowercase();
                q.is_empty()
                    || card.title.to_lowercase().contains(&q)
                    || card.id.to_lowercase().contains(&q)
            }
    }
    fn reset_draft(&mut self, model: Option<String>) {
        self.model = model;
        self.detail_menu = None;
        self.review = None;
        self.show_files = false;
        self.paths.clear();
        self.parameters.clear();
        self.conversion_draft.clear();
        let Some(p) = self.package() else {
            self.backend = None;
            self.gpu = None;
            return;
        };
        let Some(m) = self.model() else {
            self.backend = None;
            self.gpu = None;
            return;
        };
        let has_local_artifacts = m.artifacts.iter().any(|(_, required)| *required);
        let backend = m.execution.as_ref().map(|e| e.0).or(p.preferred_backend);
        let gpu = m
            .execution
            .as_ref()
            .filter(|e| Some(e.0) == backend)
            .and_then(|e| e.1.clone());
        let gpu = Self::default_gpu(p, backend, gpu.as_deref());
        let parameters = InferenceParameter::parameters(&p.key.package_id)
            .iter()
            .map(|&k| (k, TextEdit::new(m.inference.value(k).to_string())))
            .collect();
        let v = m.inference.voice(&m.id, self.voice_character);
        self.backend = backend;
        if !has_local_artifacts {
            self.detail_tab = DetailTab::Parameters;
        }
        self.gpu = gpu;
        self.parameters = parameters;
        if !self.backend().is_some_and(|b| b.gpu) {
            self.gpu = None;
        }
        self.voice_speaker = Some(v.speaker);
        self.voice_pitch.replace_text(v.pitch.to_string());
    }
    pub fn has_draft_changes(&self) -> bool {
        let Some(m) = self.model() else {
            return false;
        };
        let p = self.package().unwrap();
        let expected_backend = m.execution.as_ref().map(|e| e.0).or(p.preferred_backend);
        let expected_gpu = m
            .execution
            .as_ref()
            .filter(|e| Some(e.0) == expected_backend)
            .and_then(|e| e.1.clone());
        let expected_gpu = Self::default_gpu(p, expected_backend, expected_gpu.as_deref());
        let voice = m.inference.voice(&m.id, self.voice_character);
        self.backend != expected_backend
            || self.gpu != expected_gpu
            || !self.paths.is_empty()
            || !self.conversion_draft.is_empty()
            || self
                .parameters
                .iter()
                .any(|(k, t)| t.text != m.inference.value(*k).to_string())
            || (p.key.package_id == "silero-tts"
                && (self.voice_speaker.as_ref() != Some(&voice.speaker)
                    || self.voice_pitch.text != voice.pitch.to_string()))
    }
    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.detail_tab = DetailTab::Parameters;
        self.reset_draft(None);
        self.error = None;
        self.notice = None;
    }
    pub fn select_package(&mut self, key: Key) {
        self.selected = Some(key);
        self.detail_tab = DetailTab::Parameters;
        let model = self.package().and_then(|p| p.preferred_model.clone());
        self.reset_draft(model);
        self.error = None;
        self.notice = None;
    }
    pub fn select_model(&mut self, id: String) {
        if !self.locked()
            && self.model.as_ref() != Some(&id)
            && self
                .package()
                .is_some_and(|p| p.models.iter().any(|m| m.id == id))
        {
            if self.has_draft_changes() {
                self.confirmation = Some(Confirm::Model(id));
            } else {
                self.reset_draft(Some(id));
                self.error = None;
            }
        }
    }
    pub(super) fn detail_scope(&self) -> DetailScope {
        DetailScope { package: self.selected.clone(), model: self.model.clone(), backend: self.backend,
            character: self.voice_character, tab: self.detail_tab }
    }
    pub(super) fn admits_detail(&self, scope: &DetailScope) -> bool {
        !self.locked() && self.selected == scope.package && self.model == scope.model
            && self.backend == scope.backend && self.voice_character == scope.character && self.detail_tab == scope.tab
    }
    pub(super) fn choose_gpu(&mut self, id: &str) {
        if !self.locked() && self.backend().is_some_and(|b| b.available && b.gpu && b.adapters.iter().any(|(a, _)| a == id)) {
            self.gpu = Some(id.to_owned());
        }
    }
    pub(super) fn choose_speaker(&mut self, id: &str) {
        if !self.locked() && self.model().is_some_and(|m| silero_speakers(&m.id).iter().any(|speaker| speaker == id)) {
            self.voice_speaker = Some(id.to_owned());
        }
    }
    pub(super) fn request_backend_install(&mut self, backend: NativeBackend, dependency: WorkerBackendDependency) {
        if !self.locked() && self.package().is_some_and(|p| p.backends.iter().any(|b| b.id == backend && b.available && b.missing == Some(dependency))) {
            self.detail_menu = None;
            self.confirmation = Some(Confirm::Runtime(dependency));
        }
    }
    pub fn choose_backend(&mut self, id: NativeBackend) {
        if !self.locked()
            && self.backend != Some(id)
            && self
                .package()
                .is_some_and(|p| p.backends.iter().any(|b| b.id == id && b.available && b.missing.is_none()))
        {
            self.backend = Some(id);
            self.gpu = self.package().and_then(|p| Self::default_gpu(p, Some(id), None));
        }
    }
    pub fn change_artifact(&mut self, key: &Key, model: &str, arg: String, path: Option<PathBuf>) {
        if self.selected.as_ref() == Some(key)
            && self.model.as_deref() == Some(model)
            && !self.busy()
        {
            self.review = None;
            if let Some(path) = path {
                self.paths.insert(arg, path);
            } else {
                self.paths.remove(&arg);
            }
        }
    }
    pub fn change_voice_character(&mut self, character: CharacterId) {
        if self.voice_character == character {
            return;
        }
        if self.model().is_some_and(|m| {
            let v = m.inference.voice(&m.id, self.voice_character);
            self.voice_speaker.as_ref() != Some(&v.speaker)
                || self.voice_pitch.text != v.pitch.to_string()
        }) {
            self.confirmation = Some(Confirm::Character(character));
            return;
        }
        self.reset_voice_character(character);
    }
    fn reset_voice_character(&mut self, character: CharacterId) {
        self.voice_character = character;
        self.detail_menu = None;
        if let Some(m) = self.model() {
            let v = m.inference.voice(&m.id, character);
            self.voice_speaker = Some(v.speaker);
            self.voice_pitch.replace_text(v.pitch.to_string());
        }
    }
    pub fn replace_catalog(&mut self, catalog: &IndexedCatalog) -> bool {
        let projected = UnifiedHubCatalog::from_indexed(catalog);
        let mut cards: Vec<Card> = projected
            .entries
            .into_iter()
            .map(|e| Card {
                key: e.indexed_key,
                id: e.identity.model_id,
                category: e.service,
                title: e.title,
                status: e.state,
                ready: e.worker_ready,
                selected: e.selected,
                dependency: match e.dependency.as_deref() {
                    Some("cuda-runtime") => Some(WorkerBackendDependency::CudaRuntime),
                    Some("tensorrt-rtx") => Some(WorkerBackendDependency::TensorRtRtx),
                    _ => None,
                },
                issue: None,
                version: None, bytes: None, update_target: None,
            })
            .chain(projected.pending_packages.into_iter().map(|p| Card {
                key: Some(Key {
                    package_id: p.package_id.clone(),
                    archive_sha256: p.archive_sha256,
                }),
                id: p.package_id.clone(),
                category: p.category,
                title: worker_label(&p.package_id).0.into(),
                status: SpeechHubResourceState::Discovered,
                ready: false,
                selected: false,
                dependency: None,
                issue: Some(p.metadata_error),
                version: None, bytes: None, update_target: None,
            }))
            .collect();
        let metadata = catalog.packages.iter().map(|plan| &plan.package)
            .chain(catalog.discovered.iter()).chain(catalog.issues.iter().map(|issue| &issue.package))
            .collect::<Vec<_>>();
        for card in &mut cards {
            let Some(key) = &card.key else { continue; };
            if let Some(package) = metadata.iter().find(|p| p.package_id == key.package_id && p.archive.sha256 == key.archive_sha256) {
                card.version = Some(package.package_version.clone());
                card.bytes = Some(package.archive.size_bytes);
            }
        }
        let cards = logical_cards(cards, &metadata, &catalog.published);
        let packages: Vec<Package> = catalog.packages.iter().map(Package::project).collect();
        if self.loaded && self.catalog_observation == CatalogObservation::Ready
            && self.cards == cards && self.packages == packages
            && self.discovery_errors == projected.discovery_error_count
        {
            return false;
        }
        self.cards = cards;
        self.packages = packages;
        self.discovery_errors = projected.discovery_error_count;
        self.loaded = true;
        self.catalog_observation = CatalogObservation::Ready;
        if let Some(key) = self.selected.clone() {
            if self.package().is_none() && !self.cards.iter().any(|c| c.key.as_ref() == Some(&key))
            {
                self.selected = None;
                self.reset_draft(None);
            } else if self.model().is_none() {
                self.select_package(key);
            }
        }
        true
    }

    pub fn observe_catalog_error(&mut self, error: String) -> bool {
        let next = CatalogObservation::Failed(error.clone());
        let changed = self.catalog_observation != next || self.error.as_deref() != Some(error.as_str());
        self.catalog_observation = next;
        self.error = Some(error);
        changed
    }

    pub fn observe_voice_inventory(&mut self, result: Result<Box<neuromita::ai_runtime::voice_set::VoiceSetInventory>, String>) -> bool {
        use neuromita::ai_runtime::voice_set::VoiceSetSummary;
        fn summaries_equal(a: &[VoiceSetSummary], b: &[VoiceSetSummary]) -> bool {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| {
                a.identity == b.identity && a.name == b.name && a.locale == b.locale
                    && a.version == b.version && a.catalog_verified == b.catalog_verified
            })
        }
        let unchanged = match (&self.voice_inventory, &result) {
            (Some(Ok(old)), Ok(next)) => old.issues == next.issues
                && summaries_equal(&old.installed, &next.installed)
                && summaries_equal(&old.available, &next.available),
            (Some(Err(old)), Err(next)) => old == next,
            _ => false,
        };
        if unchanged { return false; }
        self.voice_inventory = Some(result);
        true
    }
    fn replace_plan(&mut self, plan: &WorkerPackagePlan) {
        let p = Package::project(plan);
        let key = p.key.clone();
        if let Some(existing) = self.packages.iter_mut().find(|old| old.key == key) {
            *existing = p;
        } else {
            self.packages.push(p);
        }
        if self.selected.as_ref() == Some(&key) && self.model().is_none() {
            self.select_package(key);
        }
    }
    pub fn pending_kind(&self) -> Option<Pending> { self.pending.map(|p| p.kind) }
    pub fn pending_ticket(&self) -> Option<uuid::Uuid> { self.pending.map(|p| p.ticket) }

    #[cfg(test)]
    pub fn fixture_pending(&mut self, kind: Pending) -> uuid::Uuid {
        let ticket = uuid::Uuid::new_v4();
        self.pending = Some(PendingOperation { kind, ticket });
        ticket
    }

    fn take_pending(&mut self, kind: Pending, ticket: uuid::Uuid) -> bool {
        if self.pending != Some(PendingOperation { kind, ticket }) { return false; }
        self.pending = None;
        true
    }

    pub fn voice_set_result(&mut self, ticket: uuid::Uuid, result: Result<crate::desktop_common::runtime::VoiceSetUpdate, String>) -> bool {
        use crate::desktop_common::runtime::VoiceSetUpdate;
        if !self.take_pending(Pending::VoiceSet, ticket) { return false; }
        match result {
            Ok(VoiceSetUpdate::Plan(plan)) => self.confirmation = Some(Confirm::VoiceSet(plan)),
            Ok(VoiceSetUpdate::Requested) => self.notice = Some(strings::hub_install_started()),
            Ok(VoiceSetUpdate::Refreshed | VoiceSetUpdate::Exported) => self.notice = None,
            Err(error) => self.error = Some(error),
        }
        true
    }
    pub fn result(&mut self, ticket: uuid::Uuid, result: Result<WorkerBrowserUpdate, String>) -> bool {
        let Some(operation) = self.pending.filter(|p| p.ticket == ticket && p.kind.worker_receipt()) else { return false; };
        if let Ok(update) = &result {
            if (operation.kind == Pending::Refresh) != matches!(update, WorkerBrowserUpdate::UpdatesChecked) { return false; }
        }
        let pending = self.pending.take().map(|p| p.kind);
        match result {
            Err(e) => {
                if matches!(pending, Some(Pending::RecipePrepare | Pending::RecipeReview | Pending::RecipeDiscover | Pending::RecipeInstall)) {
                    if let Some(recipe) = &mut self.recipe {
                        if pending == Some(Pending::RecipeReview) {
                            recipe.transition(RecipeStage::Review);
                            recipe.error = Some(e);
                        } else { recipe.fail(e); }
                    }
                } else { self.error = Some(e); }
                self.notice = None;
            }
            Ok(update) => {
                self.error = None;
                let install_warning = match &update {
                    WorkerBrowserUpdate::Installed { warning, .. } => warning.clone(),
                    _ => None,
                };
                self.notice = match update {
                    WorkerBrowserUpdate::UpdatesChecked => Some(strings::hub_updates_checked()),
                    WorkerBrowserUpdate::Plan(plan) => {
                        self.replace_plan(&plan);
                        if pending == Some(Pending::Inference) {
                            self.conversion_draft.clear();
                            Some(strings::hub_saved())
                        } else {
                            None
                        }
                    }
                    WorkerBrowserUpdate::RecipePrepared { package, selection, review, already_installed } => {
                        self.replace_plan(&package);
                        if already_installed && self.recipe.as_ref().is_some_and(|recipe| {
                            recipe.stage == RecipeStage::Preparing
                                && recipe.key.package_id == selection.package_id
                                && recipe.key.archive_sha256 == selection.archive_sha256
                        }) {
                            self.recipe = None;
                            if matches!(&self.confirmation, Some(Confirm::Package(key))
                                if key.package_id == selection.package_id && key.archive_sha256 == selection.archive_sha256)
                            {
                                self.confirmation = None;
                            }
                            self.notice = Some(strings::hub_installed());
                            return true;
                        }
                        if let Some(recipe) = &mut self.recipe { recipe.prepared(selection, review); }
                        None
                    }
                    WorkerBrowserUpdate::RecipePlan(plan) => {
                        if let Some(recipe) = &mut self.recipe {
                            if recipe.stage == RecipeStage::Cancelling { recipe.transition(RecipeStage::Cancelled); }
                            else if recipe.selection.as_ref() == Some(&plan.selection) {
                                recipe.transition(RecipeStage::Review);
                                recipe.plan = Some(plan);
                                recipe.error = None;
                            }
                        }
                        None
                    }
                    WorkerBrowserUpdate::WeightsPlan(plan, request) => {
                        self.review = Some((*request, plan.size_bytes()));
                        None
                    }
                    WorkerBrowserUpdate::ExecutionSaved(id, choice) => {
                        if let Some(p) = self
                            .packages
                            .iter_mut()
                            .find(|p| Some(&p.key) == self.selected.as_ref())
                        {
                            if let Some(m) = p.models.iter_mut().find(|m| m.id == id) {
                                m.execution = Some((
                                    choice.backend,
                                    choice.gpu_luid.clone(),
                                    choice.available,
                                ));
                            }
                        }
                        Some(strings::hub_saved())
                    }
                    WorkerBrowserUpdate::Installed { .. }
                    | WorkerBrowserUpdate::RuntimeInstalled(..) => {
                        self.review = None;
                        let mut updated_key = None;
                        if pending == Some(Pending::RecipeInstall) {
                            if let Some(recipe) = &mut self.recipe {
                                recipe.transition(RecipeStage::Complete);
                                recipe.error = install_warning.clone();
                                if recipe.replaces.as_ref().is_some_and(|old| self.selected.as_ref() == Some(old)) {
                                    updated_key = Some((recipe.key.clone(), recipe.requested_model.clone().or_else(|| self.model.clone())));
                                }
                                if let Some(Confirm::CancelRecipe { key, return_to_recipe }) = &self.confirmation {
                                    if key == &recipe.key {
                                        self.confirmation = return_to_recipe.then(|| Confirm::Package(key.clone()));
                                    }
                                }
                            }
                        }
                        if let Some((key, model)) = updated_key {
                            self.select_package(key);
                            if let Some(model) = model.filter(|id| self.package().is_some_and(|p| p.models.iter().any(|m| &m.id == id))) {
                                self.reset_draft(Some(model));
                            }
                        }
                        self.error = install_warning;
                        Some(strings::hub_install_complete())
                    }
                    WorkerBrowserUpdate::WeightsRequested => Some(strings::hub_install_started()),
                    WorkerBrowserUpdate::KnowledgeSelected
                    | WorkerBrowserUpdate::VoiceConversionSaved => Some(strings::hub_saved()),
                    WorkerBrowserUpdate::Started(s) => {
                        self.session = Some(s);
                        Some(strings::hub_ready())
                    }
                    WorkerBrowserUpdate::Removed(warning) => {
                        self.session = None;
                        self.clear_selection();
                        self.error = warning;
                        Some(strings::hub_removed())
                    }
                    WorkerBrowserUpdate::Stopped => {
                        self.session = None;
                        Some(strings::hub_stopped())
                    }
                };
            }
        }
        true
    }
    pub(super) fn finish_rvc_selection(&mut self, ticket: uuid::Uuid, result: Result<(), String>) -> bool {
        if !self.take_pending(Pending::RvcSelection, ticket) { return false; }
        match result {
            Ok(()) => self.notice = Some(strings::hub_saved()),
            Err(error) => self.error = Some(error),
        }
        true
    }

    pub(super) fn interrupted(&mut self, error: &str) {
        if let Some(operation) = self.pending.take() {
            if matches!(operation.kind, Pending::RecipePrepare | Pending::RecipeReview | Pending::RecipeDiscover | Pending::RecipeInstall) {
                if let Some(recipe) = &mut self.recipe { recipe.fail(error.into()); }
            } else { self.error = Some(error.into()); }
        }
        // Core reconnect will publish the authoritative transfer state.
        self.download.set(None);
    }

    pub fn speech_result(&mut self, ticket: uuid::Uuid, result: Result<(), String>) -> bool {
        if !self.take_pending(Pending::SpeechSelection, ticket) { return false; }
        match result {
            Ok(()) => self.notice = Some(strings::hub_saved()),
            Err(e) => self.error = Some(e),
        }
        true
    }
}
impl State {
    fn hub_visible(&self, epoch: u64) -> bool {
        self.navigation_epoch() == epoch && self.page == super::state::Page::AiHub
            && !self.onboarding.requires_consent && !self.onboarding.requires_guide
    }

    fn hub_voice_import_current(&self, epoch: u64) -> bool {
        self.hub_visible(epoch) && self.hub.selected.is_none() && self.hub.category == Category::Voices && !self.hub.locked()
    }

    pub(super) fn choose_hub_voice_import(&mut self, epoch: u64, tx: &mut rune::Tx) {
        if !self.hub_voice_import_current(epoch) { tx.live_only(); return; }
        tx.open_file(rune::FileDialogOptions { title: self.t(strings::hub_voice_set_import()), ..Default::default() }, move |s: &mut State, result, tx| {
            if !s.hub_voice_import_current(epoch) { tx.live_only(); return; }
            match result {
                Ok(Some(path)) => s.hub_voice_set(VoiceSetAction::Import(path)),
                Ok(None) => tx.live_only(),
                Err(error) => s.hub.error = Some(error.to_string()),
            }
        });
    }

    fn hub_artifact_current(&self, epoch: u64, scope: &DetailScope, arg: &str, previous: Option<&PathBuf>) -> bool {
        self.hub_visible(epoch) && self.hub.admits_detail(scope) && scope.tab == DetailTab::Resources
            && self.hub.package().is_some_and(|p| p.verified)
            && self.hub.model().is_some_and(|m| m.artifacts.iter().any(|(a, required)| a == arg && (*required || self.hub.show_files)))
            && self.hub.paths.get(arg) == previous
    }

    pub(super) fn choose_hub_artifact(&mut self, epoch: u64, scope: DetailScope, arg: String, previous: Option<PathBuf>, tx: &mut rune::Tx) {
        if !self.hub_artifact_current(epoch, &scope, &arg, previous.as_ref()) { tx.live_only(); return; }
        tx.open_file(rune::FileDialogOptions { title: arg.clone(), ..Default::default() }, move |s: &mut State, result, tx| {
            if !s.hub_artifact_current(epoch, &scope, &arg, previous.as_ref()) { tx.live_only(); return; }
            match result {
                Ok(Some(path)) => s.hub.change_artifact(scope.package.as_ref().unwrap(), scope.model.as_deref().unwrap(), arg, Some(path)),
                Ok(None) => tx.live_only(),
                Err(error) => s.hub.error = Some(error.to_string()),
            }
        });
    }

    pub(super) fn remove_hub_artifact(&mut self, epoch: u64, scope: &DetailScope, arg: &str, previous: Option<&PathBuf>, tx: &mut rune::Tx) {
        if !self.hub_artifact_current(epoch, scope, arg, previous) || previous.is_none() { tx.live_only(); return; }
        self.hub.change_artifact(scope.package.as_ref().unwrap(), scope.model.as_deref().unwrap(), arg.to_owned(), None);
    }

    fn hub_submit(&mut self, pending: Pending, ticket: uuid::Uuid, command: Command) -> bool {
        if self.hub.busy() { return false; }
        self.hub_dispatch(pending, ticket, command)
    }

    fn hub_dispatch(&mut self, kind: Pending, ticket: uuid::Uuid, command: Command) -> bool {
        self.hub.error = None;
        self.hub.notice = None;
        if self.preview {
            self.hub.notice = Some(strings::preview_no_action());
            return false;
        }
        if self.dispatch(command) {
            self.hub.pending = Some(PendingOperation { kind, ticket });
            true
        } else {
            self.hub.error = self.error.take();
            false
        }
    }
    pub fn hub_voice_set(&mut self, action: VoiceSetAction) {
        let ticket = uuid::Uuid::new_v4();
        self.hub_submit(Pending::VoiceSet, ticket, Command::VoiceSetAt(ticket, action));
    }
    pub fn hub_browse(&mut self, pending: Pending, command: WorkerBrowserCommand) {
        let ticket = uuid::Uuid::new_v4();
        self.hub_submit(pending, ticket, Command::HubWorkerAt(ticket, HubWorkerAction::Browse(command)));
    }
    pub fn hub_open(&mut self, key: Key) {
        if self.hub.busy() {
            return;
        }
        self.hub.select_package(key);
    }
    pub fn hub_check_updates(&mut self) {
        let ticket = uuid::Uuid::new_v4();
        self.hub_submit(Pending::Refresh, ticket, Command::CheckWorkerUpdates(Some(ticket)));
    }

    pub fn hub_stop_worker(&mut self, service: AiService, model: InstalledWorkerReference) {
        self.hub_browse(Pending::Stop, WorkerBrowserCommand::StopService(service, model));
    }

    pub fn hub_update_worker(&mut self, old: Key, model: Option<String>) {
        if self.hub.locked() { return; }
        let Some(next) = self.hub.update_for(&old).cloned() else { return; };
        self.hub_prepare_recipe(next, model, Some(old));
    }
    pub fn hub_review_recipe(&mut self) {
        if self.hub.busy() { return; }
        let Some(recipe) = &mut self.hub.recipe else { return; };
        if recipe.stage != RecipeStage::Review { return; }
        recipe.plan = None;
        recipe.error = None;
        if let Some(selection) = recipe.selection.clone() {
            self.hub_browse(Pending::RecipeReview, WorkerBrowserCommand::PreviewRecipe(selection));
        }
    }
    pub fn hub_toggle_recipe_model(&mut self, id: &str) {
        if self.hub.busy() { return; }
        let Some(recipe) = &mut self.hub.recipe else { return; };
        if recipe.stage != RecipeStage::Review || recipe.selection.as_ref().is_some_and(|s| s.replace_archive.is_some()) { return; }
        if !self.hub.packages.iter().find(|p| p.key == recipe.key).is_some_and(|p| {
            p.allows_recipe_model_selection && p.models.iter().any(|m| m.id == id && m.recipe_installable())
        }) { return; }
        let Some(selection) = &mut recipe.selection else { return; };
        if selection.model_ids.iter().any(|m| m == id) { selection.model_ids.retain(|m| m != id); }
        else { selection.model_ids.push(id.into()); selection.model_ids.sort(); }
        if !recipe.model_menu { self.hub_review_recipe(); }
    }
    pub fn hub_finish_recipe_models(&mut self) {
        let Some(recipe) = &mut self.hub.recipe else { return; };
        if !recipe.model_menu { return; }
        recipe.model_menu = false;
        if recipe.stage == RecipeStage::Review && recipe.plan.as_ref().map(|plan| &plan.selection) != recipe.selection.as_ref() {
            self.hub_review_recipe();
        }
    }
    pub fn hub_toggle_recipe_rvc(&mut self) {
        if self.hub.busy() { return; }
        if let Some(recipe) = &mut self.hub.recipe {
            if recipe.stage != RecipeStage::Review || recipe.selection.as_ref().is_some_and(|s| s.replace_archive.is_some()) || self.hub.packages.iter().find(|p| p.key == recipe.key).is_some_and(|p| p.rvc_available) { return; }
            if let Some(selection) = &mut recipe.selection { selection.include_rvc = !selection.include_rvc; }
        }
        self.hub_review_recipe();
    }
    pub fn hub_show_recipe(&mut self, key: Key) {
        if let Some(Confirm::Package(_)) | None = &self.hub.confirmation {
            self.hub.confirmation = Some(Confirm::Package(key));
        }
    }
    pub fn hub_open_recipe(&mut self, key: Key) {
        self.hub_show_recipe(key.clone());
        self.hub_start_recipe(key);
    }
    pub fn hub_start_recipe(&mut self, key: Key) {
        self.hub_start_recipe_with_model(key, None);
    }
    pub fn hub_install_selected_model(&mut self, key: Key, model: String) {
        if self.hub.locked() { return; }
        if self.hub.update_for(&key).is_some() {
            self.hub_update_worker(key, Some(model));
            return;
        }
        if self.hub.packages.iter().find(|p| p.key == key)
            .is_some_and(|p| p.models.iter().any(|m| m.id == model && m.recipe_installable()))
        {
            self.hub_start_recipe_with_model(key, Some(model));
        }
    }
    fn hub_start_recipe_with_model(&mut self, key: Key, model: Option<String>) {
        self.hub_prepare_recipe(key, model, None);
    }
    fn hub_prepare_recipe(&mut self, key: Key, model: Option<String>, replaces: Option<Key>) {
        if self.hub.busy() || self.hub.recipe_reserved() { return; }
        if self.preview { self.hub.notice = Some(strings::preview_no_action()); return; }
        let mut recipe = RecipeSession::new(key.clone());
        recipe.review_auto_open = model.is_some() || replaces.is_some();
        recipe.requested_model.clone_from(&model);
        recipe.replaces.clone_from(&replaces);
        self.hub.recipe = Some(recipe);
        self.hub_browse(Pending::RecipePrepare, WorkerBrowserCommand::PrepareRecipe { id: key.package_id, digest: key.archive_sha256, model, replace_archive: replaces.map(|old| old.archive_sha256) });
        if self.hub.pending_kind() != Some(Pending::RecipePrepare) {
            if let Some(recipe) = &mut self.hub.recipe { recipe.fail(self.hub.error.take().unwrap_or_else(|| "Could not start installation".into())); }
        }
    }
    pub fn hub_worker_result(&mut self, ticket: uuid::Uuid, result: Result<WorkerBrowserUpdate, String>) -> bool {
        let prepared = match &result {
            Ok(WorkerBrowserUpdate::RecipePrepared { selection, .. }) => Some(Key {
                package_id: selection.package_id.clone(),
                archive_sha256: selection.archive_sha256.clone(),
            }),
            _ => None,
        };
        if !self.hub.result(ticket, result) { return false; }
        if let Some(key) = prepared { self.hub_resume_prepared_recipe(key); }
        true
    }

    fn hub_resume_prepared_recipe(&mut self, key: Key) {
        let Some(recipe) = self
            .hub
            .recipe_for(&key)
            .filter(|r| r.stage == RecipeStage::Review)
        else {
            return;
        };
        if let Some(plan) = recipe.plan.as_ref().filter(|plan| plan.selection.replace_archive.is_some()) {
            if plan.download_bytes() == 0 && !plan.requires_license() {
                self.hub_apply_recipe_plan();
            } else if recipe.review_auto_open && self.page == crate::desktop::state::Page::AiHub
                && (self.hub.selected.is_none() || self.hub.selected == recipe.replaces)
            {
                self.hub_show_recipe(key);
            }
            return;
        }
        let Some(model) = recipe.requested_model.as_ref() else {
            return;
        };
        if let Some(plan) = recipe.plan.as_ref()
            && plan.selection.model_ids.len() == 1
            && plan.selection.model_ids.first() == Some(model)
            && !plan.selection.include_rvc
            && plan.pending_rvc.is_none()
            && !plan.requires_license()
        {
            self.hub_apply_recipe_plan();
        } else if recipe.plan.is_some()
            && recipe.review_auto_open
            && self.page == crate::desktop::state::Page::AiHub
            && self.hub.selected.as_ref() == Some(&recipe.key)
        {
            self.hub_show_recipe(key);
        }
    }

    fn hub_apply_recipe_plan(&mut self) {
        if self.hub.pending.is_some() {
            return;
        }
        let Some(recipe) = self.hub.recipe.as_mut() else {
            return;
        };
        let Some(plan) = recipe.plan.as_ref() else {
            self.hub_review_recipe();
            return;
        };
        if recipe.selection.as_ref() != Some(&plan.selection) {
            self.hub_review_recipe();
            return;
        }
        if !plan.has_installation_targets() {
            return;
        }
        let revision = match plan.revision() {
            Ok(revision) => revision,
            Err(error) => {
                recipe.error = Some(error);
                return;
            }
        };
        let selection = plan.selection.clone();
        let license_accepted = plan.requires_license();
        let (stage, pending, command) = if plan.pending_rvc.is_some() {
            (
                RecipeStage::Discovering,
                Pending::RecipeDiscover,
                WorkerBrowserCommand::DiscoverRecipeRvc {
                    selection,
                    revision,
                },
            )
        } else {
            (
                RecipeStage::Installing,
                Pending::RecipeInstall,
                WorkerBrowserCommand::ConfirmRecipe {
                    selection,
                    revision,
                    license_accepted,
                },
            )
        };
        recipe.transition(stage);
        recipe.error = None;
        let ticket = uuid::Uuid::new_v4();
        self.hub_dispatch(pending, ticket, Command::HubWorkerAt(ticket, HubWorkerAction::Browse(command)));
        if self.hub.pending_kind() != Some(pending)
            && let Some(recipe) = &mut self.hub.recipe
        {
            recipe.fail(
                self.hub
                    .error
                    .take()
                    .unwrap_or_else(|| "Could not start installation".into()),
            );
        }
    }
    pub fn hub_request_cancel_recipe(&mut self) {
        let Some(recipe) = &self.hub.recipe else { return; };
        if !recipe.stage.transferring() || recipe.stage == RecipeStage::Cancelling { return; }
        let key = recipe.key.clone();
        let return_to_recipe = match &self.hub.confirmation {
            Some(Confirm::Package(current)) if current == &key => true,
            None => false,
            _ => return,
        };
        self.hub.confirmation = Some(Confirm::CancelRecipe { key, return_to_recipe });
    }
    fn hub_cancel_recipe(&mut self, key: &Key) {
        if !self.hub.recipe_for(key).is_some_and(|r| r.stage.transferring() && r.stage != RecipeStage::Cancelling) { return; }
        let Some(ticket) = self.hub.pending_ticket() else { return; };
        if self.dispatch(Command::CancelWorkerRecipe(ticket)) {
            if let Some(recipe) = &mut self.hub.recipe { recipe.transition(RecipeStage::Cancelling); }
        }
    }
    pub fn hub_defer_recipe(&mut self) {
        if !self.hub.busy() && self.hub.recipe.as_ref().is_some_and(|r| r.stage == RecipeStage::Review) {
            self.hub.recipe = None;
            self.hub_cancel_confirmation();
        }
    }
    pub fn hub_cancel_confirmation(&mut self) {
        let previous = self.hub.confirmation.take();
        if let Some(Confirm::Package(key)) = &previous {
            if let Some(recipe) = self.hub.recipe.as_mut().filter(|r| &r.key == key) { recipe.review_auto_open = false; }
        }
        self.hub_finish_recipe_models();
        if let Some(Confirm::CancelRecipe { key, return_to_recipe: true }) = previous {
            self.hub.confirmation = Some(Confirm::Package(key));
        }
    }
    pub fn hub_confirm(&mut self) {
        let Some(confirm) = self.hub.confirmation.take() else { return; };
        match confirm {
            Confirm::CancelRecipe { key, return_to_recipe } => {
                self.hub_cancel_recipe(&key);
                if return_to_recipe { self.hub.confirmation = Some(Confirm::Package(key)); }
            }
            Confirm::Package(key) => {
                self.hub.confirmation = Some(Confirm::Package(key.clone()));
                if self.hub.busy() { return; }
                let Some(recipe) = self.hub.recipe_for(&key) else { self.hub_start_recipe(key); return; };
                match recipe.stage {
                    RecipeStage::Complete => { self.hub_cancel_confirmation(); return; }
                    RecipeStage::Failed | RecipeStage::Cancelled => {
                        self.hub_prepare_recipe(key, recipe.requested_model.clone(), recipe.replaces.clone());
                        return;
                    }
                    RecipeStage::Review => {}
                    _ => return,
                }
                self.hub_apply_recipe_plan();
            }
            Confirm::VoiceSet(plan) => {
                let confirmation = plan.confirmation();
                self.hub_voice_set(VoiceSetAction::Install(plan.identity, confirmation));
            }
            Confirm::Runtime(dep) => {
                self.hub_browse(Pending::Runtime, WorkerBrowserCommand::InstallRuntime(dep))
            }
            Confirm::Remove { key, model } => self.hub_browse(
                Pending::Remove,
                WorkerBrowserCommand::RemoveWorker { id: key.package_id, digest: key.archive_sha256, model },
            ),
            Confirm::Execution => self.hub_save_execution(),
            Confirm::Discard => self.hub.clear_selection(),
            Confirm::Model(id) => self.hub.reset_draft(Some(id)),
            Confirm::Character(id) => self.hub.reset_voice_character(id),
        }
    }
    pub fn hub_save_execution(&mut self) {
        if !self.hub.can_save() { return; }
        let Some(request) = self.hub.request() else { return; };
        let Ok(edits) = self.hub.inference_edits() else { return; };
        let Ok(conversions) = self.hub.conversion_edits() else { return; };
        let execution = self.hub.dirty_execution().then(|| self.hub.backend.map(|b| (b, self.hub.gpu.clone()))).flatten();
        self.hub_browse(Pending::Inference, WorkerBrowserCommand::SaveConfiguration { request, execution, edits, conversions });
    }
    pub fn hub_close(&mut self) {
        if self.hub.locked() {
            return;
        }
        if self.hub.has_draft_changes() {
            self.hub.confirmation = Some(Confirm::Discard)
        } else {
            self.hub.clear_selection()
        }
    }
    pub fn hub_review_weights(&mut self) {
        let Some(request) = self.hub.request() else {
            return;
        };
        self.hub_browse(
            Pending::Review,
            WorkerBrowserCommand::PreviewWeights {
                request,
                paths: self.hub.paths.clone(),
            },
        );
    }
    pub fn hub_install_weights(&mut self) {
        if !self.hub.reviewed() {
            return;
        }
        if let Some(request) = self.hub.request() {
            self.hub_browse(
                Pending::Weights,
                WorkerBrowserCommand::InstallWeights(request),
            );
        }
    }
    pub fn hub_select(&mut self, receipt: Receipt) {
        if !receipt.selectable {
            return;
        }
        let r = receipt.reference;
        match receipt.service {
            AiService::Tts | AiService::Asr
                if self.settings_ui.pending_speech_model(receipt.service).is_some() => {}
            AiService::Tts | AiService::Asr => {
                let selector = SpeechSelector::Model(receipt.service, SpeechModelReference::rust(r.model_id, r.package_id));
                let ticket = uuid::Uuid::new_v4();
                if self.hub_submit(Pending::SpeechSelection, ticket, Command::SpeechSelectAt(ticket, selector.clone())) {
                    self.settings_ui.begin_speech_selection(ticket, selector);
                }
            }
            AiService::Embedding | AiService::Reranker => {
                let ticket = uuid::Uuid::new_v4();
                self.hub_submit(Pending::KnowledgeSelection, ticket, Command::HubWorkerAt(ticket, HubWorkerAction::SelectKnowledge(receipt.service, r)));
            }
            AiService::VoiceConversion => {
                let ticket = uuid::Uuid::new_v4();
                self.hub_submit(Pending::RvcSelection, ticket, Command::SelectRvcModelAt(ticket,r));
            }
            _ => {}
        }
    }

}

fn logical_cards(
    cards: Vec<Card>,
    metadata: &[&neuromita::ai_runtime::native_worker_package::WorkerPackage],
    published: &[neuromita::ai_runtime::native_worker_package::WorkerPackage],
) -> Vec<Card> {
    let version = |card: &Card| {
        let key = card.key.as_ref()?;
        metadata.iter().find(|p| p.package_id == key.package_id && p.archive.sha256 == key.archive_sha256)?.release_version()
    };
    let installed_rank = |card: &Card| match card.status {
        SpeechHubResourceState::PackageAndAssets => 2,
        SpeechHubResourceState::PackageOnly => 1,
        _ => 0,
    };
    let mut groups = BTreeMap::<String, Vec<Card>>::new();
    for card in cards { groups.entry(card.id.clone()).or_default().push(card); }
    groups.into_values().filter_map(|mut group| {
        group.sort_by_key(|card| {
            let is_published = card.key.as_ref().is_some_and(|key| published.iter()
                .any(|p| p.package_id == key.package_id && p.archive.sha256 == key.archive_sha256));
            (card.selected || card.ready, installed_rank(card), version(card), is_published, card.issue.is_none())
        });
        let mut card = group.pop()?;
        if installed_rank(&card) != 0
            && let Some(key) = &card.key
            && let Some(installed) = metadata.iter().find(|p| p.package_id == key.package_id && p.archive.sha256 == key.archive_sha256)
        {
            card.update_target = published.iter()
                .filter(|p| installed.can_update_to(p))
                .max_by_key(|p| p.release_version())
                .map(|p| Key { package_id: p.package_id.clone(), archive_sha256: p.archive.sha256.clone() });
        }
        Some(card)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn open(id: &str) -> Hub {
        let mut hub = super::super::hub_fixture::fixture();
        let key = hub
            .packages
            .iter()
            .find(|p| p.key.package_id == id)
            .unwrap()
            .key
            .clone();
        hub.select_package(key);
        hub
    }
    #[test]
    fn hub_resumes_a_prepared_update_while_previous_progress_is_still_visible() {
        use crate::desktop::state::Page;

        let (mut state, mut commands) = State::fixture_with_command_channel();
        state.page = Page::AiHub;
        let old = Key { package_id: "f5-tts".into(), archive_sha256: "a".repeat(64) };
        let next = Key { archive_sha256: "b".repeat(64), ..old.clone() };
        let selection = WorkerRecipeSelection {
            package_id: next.package_id.clone(),
            archive_sha256: next.archive_sha256.clone(),
            model_ids: vec!["f5_tts_ru".into()],
            include_rvc: false,
            replace_archive: Some(old.archive_sha256.clone()),
        };
        let plan = WorkerRecipePlan {
            selection: selection.clone(),
            entries: Vec::new(),
            runtimes: Vec::new(),
            pending_rvc: None,
            settings_revision: None,
            inventory_revision: 0,
        };
        let mut recipe = RecipeSession::new(next.clone());
        recipe.replaces = Some(old);
        recipe.review_auto_open = true;
        recipe.prepared(selection.clone(), Ok(Box::new(plan)));
        state.hub.recipe = Some(recipe);
        state.hub.download.set(Some(("Previous archive is publishing".into(), 100, true)));

        state.hub_resume_prepared_recipe(next);

        assert!(state.hub.confirmation.is_none());
        assert_eq!(state.hub.pending_kind(), Some(Pending::RecipeInstall));
        assert!(matches!(commands.try_recv().unwrap(),
            Command::HubWorkerAt(_, HubWorkerAction::Browse(WorkerBrowserCommand::ConfirmRecipe { selection: sent, .. }))
            if sent == selection));
    }

    #[test]
    fn hub_groups_releases_and_never_offers_a_downgrade() {
        use neuromita::ai_runtime::{native_registry::NativeFileRef, native_worker_package::WorkerPackage};
        let hub = super::super::hub_fixture::fixture();
        let make = |version: &str, digest: &str| WorkerPackage {
            package_id: "gigaam-v3".into(), package_version: version.into(),
            source_revision: "a".repeat(40), archive: NativeFileRef {
                path: "test.zip".into(), size_bytes: 1, sha256: digest.repeat(64),
            },
        };
        let old = make("1.0.2", "a");
        let latest = make("1.0.10", "b");
        let mut installed = hub.cards.iter().find(|card| card.id == old.package_id).unwrap().clone();
        installed.status = SpeechHubResourceState::PackageAndAssets;
        let mut available = installed.clone();
        available.status = SpeechHubResourceState::Discovered;
        available.key.as_mut().unwrap().archive_sha256 = latest.archive.sha256.clone();
        let cards = logical_cards(vec![available.clone(), installed.clone()], &[&old, &latest], &[latest.clone()]);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].key, installed.key);
        assert_eq!(cards[0].update_target, available.key);
        available.status = SpeechHubResourceState::PackageAndAssets;
        let cards = logical_cards(vec![installed, available.clone()], &[&old, &latest], &[old.clone()]);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].key, available.key);
        assert!(cards[0].update_target.is_none());
    }
    #[test]
    fn silero_prefers_russian_and_cpu_has_no_gpu() {
        let hub = open("silero-tts");
        assert_eq!(hub.model.as_deref(), Some("v5_ru"));
        assert!(!hub.backend().unwrap().gpu);
        assert!(hub.gpu.is_none());
        assert!(!hub.model().unwrap().receipts[0].rvc_required);
    }
    #[test]
    fn backend_switch_clears_gpu_and_preserves_dirty_model_selection() {
        let mut hub = open("f5-tts");
        assert_eq!(hub.gpu.as_deref(), Some("fixture-gpu"));
        hub.gpu = Some("fixture-gpu2".into());
        hub.choose_backend(NativeBackend::Wgpu);
        assert_eq!(hub.gpu.as_deref(), Some("fixture-gpu"));
        assert!(hub.can_save());
        hub.select_model("f5_tts_cross_lingual".into());
        assert!(matches!(hub.confirmation, Some(Confirm::Model(_))));
        assert_eq!(hub.model.as_deref(), Some("f5_tts_ru"));
    }
    #[test]
    fn search_and_category_are_intersected() {
        let mut hub = super::super::hub_fixture::fixture();
        assert_eq!(hub.cards.iter().filter(|c| hub.filter(c)).count(), 4);
        hub.search.replace_text("silero");
        assert_eq!(hub.cards.iter().filter(|c| hub.filter(c)).count(), 1);
        hub.category = Category::Asr;
        assert_eq!(hub.cards.iter().filter(|c| hub.filter(c)).count(), 0);
    }
    #[test]
    fn review_is_fenced_to_current_model_and_paths() {
        let mut hub = open("f5-tts");
        let request = hub.request().unwrap();
        hub.review = Some((request, 10));
        assert!(hub.reviewed());
        let key = hub.selected.clone().unwrap();
        hub.change_artifact(
            &key,
            "f5_tts_cross_lingual",
            "--checkpoint".into(),
            Some("foreign".into()),
        );
        assert!(hub.reviewed());
        hub.change_artifact(
            &key,
            "f5_tts_ru",
            "--checkpoint".into(),
            Some("current".into()),
        );
        assert!(!hub.reviewed());
    }
}
