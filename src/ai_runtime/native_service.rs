//! Core-owned native worker and package operation lifecycle.
//! The desktop sends commands and observes read models, but never holds a worker or download task.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use tokio::sync::{Mutex, mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    knowledge::{
        KnowledgeRetrieval, embedding::EmbeddingError, runtime::KnowledgeRuntime,
        semantic_memory::SemanticMemoryRetriever,
    },
    settings::{
        AppSettings, InstalledWorkerReference, NativeKnowledgeSelection, NativeKnowledgeSettings,
        NativeWorkerSettings, SettingsOwner, WorkerConversionCommit, WorkerExecutionPreference, WorkerVoiceConversionEdit,
    },
};

use super::{
    AiService,
    installation_owner::{
        InstallComponentKind, InstallationOwner, InstallationPermit, InstallationTarget,
    },
    model_identity::{AiModelIdentity, NativeModelSource, WorkerImplementation, is_manifest_key},
    native_download_operation::{
        NativeDownloadControl, NativeDownloadEvent, NativeDownloadOperation,
        NativeDownloadSelection,
    },
    native_https::{
        NativeHttpsError, NativeHttpsOrigin, NativeHttpsPackageRequest, NativeHttpsPackageTransfer,
        NativeInstallPlan, NativeTransferPhase,
    },
    native_model::{NativeBackend, NativeModelSnapshot, NativePhase},
    native_revisions::{NativeRevisionChoice, NativeRevisionOverview, NativeRevisionStore},
    native_speech::NativeSpeechKind,
    native_trust::{
        NativeAuthorizedRelease, NativePolicyPin, NativeReleaseTrust, NativeTrustError,
    },
    native_vendor_release::{self, VendorReleaseCatalog},
    native_worker_installation::InstalledWorkerResource,
    native_worker_store as worker_store,
    native_worker_package::{
        self, IndexedWorkerModel, IndexedWorkerSession, PackageMetadata, SavedWorkerExecution,
        WorkerPackage, WorkerPackagePlan, WorkerPurpose,
    },
    native_worker_runtime::{self, CudaRuntimePlan, TensorRtRuntime},
    native_worker_recipe::{WorkerRecipeSelection, WorkerRecipePlan, WorkerRecipeEntry, WorkerRecipeModel, WorkerRecipeRuntime, WorkerRecipeInstallOutcome, WorkerRecipePublication, RecipeProgress},
    native_worker_semantic::{
        IndexedEmbeddingProvider, IndexedRerankProvider, IndexedSemanticWorker,
    },
    native_worker_speech::IndexedSpeechSession,
    native_worker_weights::{WorkerModelRequest, WorkerWeightsPlan, prepare_sources},
    native_workflow::{NativeModelWorkflow, NativeWorkflowSnapshot},
    semantic_workers::{ServiceEmbeddingProvider, ServiceRerankProvider},
    service_workers::{ServiceInferencePermit, ServiceModel, ServiceWorkerRegistry, WorkerClaim},
};

struct NativeState {
    workflow: Option<NativeModelWorkflow>,
    download: Option<NativeDownloadOperation>,
    installation: Option<InstallationPermit>,
    recent_downloads: VecDeque<NativeDownloadStatus>,
    claims: HashMap<NativeSpeechKind, WorkerClaim>,
    indexed_speech: HashMap<NativeSpeechKind, Arc<IndexedSpeechSession>>,
    indexed_semantic: HashMap<AiService, Arc<IndexedSemanticWorker>>,
}

struct CatalogObservation {
    hardware: super::system_hardware::SystemHardware,
    settings: Option<AppSettings>,
    cuda_ready: bool,
    nvrtc_ready: bool,
    tensorrt: Option<TensorRtRuntime>,
    ready: HashMap<AiService, AiModelIdentity>,
}

impl CatalogObservation {
    fn populate_execution(&self, plan: &mut WorkerPackagePlan) {
        plan.cuda_ready = self.cuda_ready;
        plan.nvrtc_ready = self.nvrtc_ready;
        if plan
            .backends
            .iter()
            .any(|backend| backend.backend == NativeBackend::Trt)
        {
            plan.tensorrt.clone_from(&self.tensorrt);
        }
        if let Some(preferences) = self.settings.as_ref().and_then(|settings| {
            settings
                .native_workers
                .for_package(&plan.package.package_id)
        }) {
            plan.saved_execution = plan
                .models
                .iter()
                .filter_map(|model| {
                    let choice = *preferences.get(&model.model_id)?;
                    Some((model.model_id.clone(), plan.resolve_execution(choice)))
                })
                .collect();
        }
    }
}

struct PreparedIndexedWorker {
    model: IndexedWorkerModel,
    request: WorkerModelRequest,
    execution: SavedWorkerExecution,
}

pub(crate) const INDEXED_WORKER_START_DEADLINE: Duration = Duration::from_secs(270);
const RECENT_DOWNLOADS: usize = 16;

pub(crate) struct NativeSynthesisRequest<'a> {
    pub model_id: &'a str,
    pub source_key: &'a str,
    pub text: &'a str,
    pub voice: &'a str,
    pub language: &'a str,
    pub volume_percent: u8,
    pub character: Option<crate::character::CharacterId>,
    pub voice_set: Option<&'a super::voice_set::VoiceSetReference>,
    pub rvc_model: Option<&'a InstalledWorkerReference>,
    pub voice_conversion: bool,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct NativeDownloadStatus {
    pub revision: u64,
    pub operation_id: Option<Uuid>,
    pub phase: &'static str,
    pub transferred_bytes: u64,
    pub planned_bytes: Option<u64>,
    pub succeeded: Option<bool>,
    pub reused: Option<bool>,
    pub failure_code: Option<&'static str>,
    pub warning: Option<String>,
}

impl Default for NativeDownloadStatus {
    fn default() -> Self {
        Self {
            revision: 0,
            operation_id: None,
            phase: "idle",
            transferred_bytes: 0,
            planned_bytes: None,
            succeeded: None,
            reused: None,
            failure_code: None,
            warning: None,
        }
    }
}

/// At most one outstanding recipe owns unpublished worker files. This is a
/// session capability, not a package revision, and never reaches the disk.
struct WorkerRecipeReview {
    id: Uuid,
    revision: String,
    selection: WorkerRecipeSelection,
    candidate: Option<WorkerPackage>,
    discovery: Option<WorkerPackage>,
}

impl WorkerRecipeReview {
    fn same_pin(left: &WorkerPackage, right: &WorkerPackage) -> bool {
        left.package_id == right.package_id && left.archive.sha256 == right.archive.sha256
    }

    fn from_plan(plan: &WorkerRecipePlan) -> Result<Self, String> {
        let candidate = if plan.selection.replace_archive.is_some() {
            Some(plan.entries.first().ok_or("Missing update candidate")?.package.clone())
        } else { None };
        Ok(Self {
            id: plan.review_id,
            revision: plan.revision()?,
            selection: plan.selection.clone(),
            candidate,
            discovery: plan.cached_rvc(),
        })
    }

    fn cleanup(&self, root: &Path, retain: Option<&Self>) -> Result<(), NativeHttpsError> {
        if let Some(package) = &self.candidate
            && !retain.is_some_and(|next| next.candidate.as_ref().is_some_and(|retained| Self::same_pin(retained, package)))
        {
            worker_store::discard_candidate(root, &package.package_id, &package.archive.sha256)?;
        }
        if let Some(package) = &self.discovery
            && !retain.is_some_and(|next| next.discovery.as_ref().is_some_and(|retained| Self::same_pin(retained, package)))
        {
            worker_store::discard_discovery(root, package)?;
        }
        Ok(())
    }

    fn cleanup_guards(&self, root: &Path) -> Vec<worker_store::StageCleanup> {
        self.candidate.iter().map(|package| worker_store::StageCleanup::new(root.to_owned(), package.clone(), true, false))
            .chain(self.discovery.iter().map(|package| worker_store::StageCleanup::new(root.to_owned(), package.clone(), false, true)))
            .collect()
    }
}

/// The same gate that serializes worker mutations also owns the sole review.
#[derive(Default)]
struct WorkerTransaction {
    review: Option<WorkerRecipeReview>,
}

impl WorkerTransaction {
    fn issue_review(&mut self, root: &Path, mut plan: WorkerRecipePlan) -> Result<WorkerRecipePlan, String> {
        plan.review_id = Uuid::new_v4();
        let next = WorkerRecipeReview::from_plan(&plan)?;
        if let Some(previous) = self.review.as_ref() {
            previous.cleanup(root, Some(&next)).map_err(|e| e.to_string())?;
        }
        self.review = Some(next);
        Ok(plan)
    }

    fn reviewed_id(&self, selection: &WorkerRecipeSelection, revision: &str) -> Result<Uuid, String> {
        self.review.as_ref()
            .filter(|review| &review.selection == selection && review.revision == revision)
            .map(|review| review.id).ok_or_else(|| "Installation review is no longer current; review it again".into())
    }

    fn claim_review(&mut self, selection: &WorkerRecipeSelection, revision: &str) -> Result<WorkerRecipeReview, String> {
        self.reviewed_id(selection, revision)?;
        self.review.take().ok_or_else(|| "Installation review is no longer current; review it again".into())
    }

    fn discard_review(&mut self, root: &Path, id: Uuid) -> Result<(), String> {
        if let Some(review) = self.review.as_ref().filter(|review| review.id == id) {
            review.cleanup(root, None).map_err(|e| e.to_string())?;
            self.review.take();
        }
        Ok(())
    }

    fn discard_unowned_candidate(&self, root: &Path, package: &WorkerPackage) -> Result<(), String> {
        if !self.review.as_ref().is_some_and(|review| review.candidate.as_ref().is_some_and(|retained| WorkerRecipeReview::same_pin(retained, package))) {
            worker_store::discard_candidate(root, &package.package_id, &package.archive.sha256).map_err(|e| e.to_string())?;
        }
        worker_store::prune_empty_stage(root, &package.package_id);
        Ok(())
    }

}

pub struct AiHubNativeService {
    root: PathBuf,
    state: Mutex<NativeState>,
    indexed_worker: Mutex<Option<IndexedWorkerSession>>,
    rvc: Mutex<Option<super::native_worker_rvc::RvcSession>>,
    knowledge_transition: Mutex<()>,
    worker_transaction: Arc<Mutex<WorkerTransaction>>,
    stop: CancellationToken,
    registry: Arc<ServiceWorkerRegistry>,
    installation: Arc<InstallationOwner>,
    download_status: watch::Sender<NativeDownloadStatus>,
    vendor: Arc<VendorReleaseCatalog>,
    settings: Option<Arc<SettingsOwner>>,
    worker_index: std::sync::RwLock<Result<Vec<WorkerPackage>, String>>,
}

pub fn native_download_configured() -> bool {
    native_vendor_release::supported()
        || (publisher_policy_pin().is_ok_and(|pin| pin.is_some())
            && native_download_origin().is_ok())
}

fn native_download_origin() -> Result<NativeHttpsOrigin, String> {
    let origin = option_env!("NEUROMITA_NATIVE_PACKAGE_ORIGIN")
        .ok_or("Источник нативных пакетов не закреплён в сборке")?;
    NativeHttpsOrigin::parse(origin).map_err(|error| error.to_string())
}

fn publisher_policy_pin() -> Result<Option<NativePolicyPin>, String> {
    option_env!("NEUROMITA_NATIVE_PUBLISHER_POLICY_SHA256")
        .map(NativePolicyPin::from_sha256_hex)
        .transpose()
        .map_err(|error| error.to_string())
}

fn trust(root: &Path) -> Result<NativeReleaseTrust, String> {
    Ok(NativeReleaseTrust::new(
        root.join("Config/native-publisher-keys.json"),
        root.join("AIData/NativeApprovals"),
        publisher_policy_pin()?,
    ))
}

fn empty_snapshot() -> NativeWorkflowSnapshot {
    NativeWorkflowSnapshot {
        trust: Vec::new(),
        inventory: NativeRevisionOverview {
            revisions: Vec::new(),
            selections: Vec::new(),
        },
        active_revision: None,
        worker: None,
        service_workers: Vec::new(),
    }
}

fn open_workflow(
    root: &Path,
    vendor: Arc<VendorReleaseCatalog>,
) -> Result<Option<NativeModelWorkflow>, String> {
    let revisions = root.join("AIData/NativeModels/revisions");
    let runtime = root.join("AIData/NativeRuntime");
    let revisions_exist = revisions.try_exists().map_err(|error| error.to_string())?;
    let runtime_exists = runtime.try_exists().map_err(|error| error.to_string())?;
    if !revisions_exist && !runtime_exists {
        return Ok(None);
    }
    if !revisions_exist || !runtime_exists {
        return Err("Нативное хранилище установлено не полностью".into());
    }
    let workflow = NativeModelWorkflow::with_trust(
        NativeRevisionStore::new(revisions, runtime),
        trust(root)?.with_vendor(vendor),
    );
    workflow.snapshot().map_err(|error| error.to_string())?;
    Ok(Some(workflow))
}

fn ensure_storage(path: &Path) -> Result<(), String> {
    for part in path.ancestors() {
        if let Ok(metadata) = std::fs::symlink_metadata(part)
            && (metadata.file_type().is_symlink() || !metadata.is_dir())
        {
            return Err("Нативное хранилище содержит небезопасный каталог".into());
        }
    }
    std::fs::create_dir_all(path).map_err(|error| error.to_string())
}

impl AiHubNativeService {
    async fn indexed_model(
        &self,
        request: &WorkerModelRequest,
    ) -> Result<IndexedWorkerModel, String> {
        let package = self
            .resolve_worker_package(&request.package_id, &request.archive_sha256)
            .await?;
        let packages = self.worker_package_root();
        native_worker_package::installed_model(&packages, &package, request, &self.stop)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn worker_weights_plan(
        &self,
        request: &WorkerModelRequest,
    ) -> Result<WorkerWeightsPlan, String> {
        Ok(self.indexed_model(request).await?.weights)
    }

    pub async fn preview_worker_weights(
        &self,
        mut request: WorkerModelRequest,
        paths: BTreeMap<String, PathBuf>,
    ) -> Result<(WorkerModelRequest, WorkerWeightsPlan), String> {
        if !paths.is_empty() {
            request.local_artifacts = prepare_sources(paths, &self.stop)
                .await
                .map_err(|error| error.to_string())?;
        }
        let plan = self.worker_weights_plan(&request).await?;
        Ok((request, plan))
    }

    pub async fn start_worker_weights(
        self: &Arc<Self>,
        request: &WorkerModelRequest,
    ) -> Result<Uuid, String> {
        let gate = self.worker_transaction.clone().try_lock_owned().map_err(|_| "Worker installation is busy")?;
        self.start_worker_weights_inner(request, Some(gate)).await
    }

    async fn start_worker_weights_inner(
        self: &Arc<Self>, request: &WorkerModelRequest, gate: Option<tokio::sync::OwnedMutexGuard<WorkerTransaction>>,
    ) -> Result<Uuid, String> {
        let model = self.indexed_model(request).await?;
        if gate.is_some() && !model.package.is_active(&self.worker_package_root()) {
            return Err("A staged worker requires an explicit update review".into());
        }
        let installations = self.worker_package_root();
        let receipt = InstalledWorkerResource::new(
            model.package.clone(),
            request.clone(),
            model.service.as_deref(),
        );
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() || state.download.is_some() {
            return Err("Native download is busy or the application is shutting down".into());
        }
        let permit = self
            .installation
            .begin_vendor(InstallationTarget {
                kind: InstallComponentKind::Resource,
                service: None,
                module_id: request.package_id.replace('.', "_"),
                revision: model
                    .weights
                    .digest()
                    .map_err(|error| error.to_string())?
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect(),
                component: "weights".into(),
            })
            .map_err(|error| error.to_string())?;
        let (events, receiver) = mpsc::unbounded_channel();
        let control = NativeDownloadControl {
            id: permit.operation(),
            cancellation: permit.cancellation().clone(),
            events,
        };
        let sources = request.local_artifacts.clone();
        let package_id = request.package_id.clone();
        let operation =
            NativeDownloadOperation::spawn(control, move |cancel, progress| async move {
                let _gate = gate;
                let result = receipt.install(&installations, model.weights, &sources, &cancel, &progress).await;
                worker_store::prune_empty_stage(&installations, &package_id);
                result
            }).with_publication_boundary();
        Ok(self.track_download(&mut state, permit, operation, receiver))
    }

    pub async fn start_indexed_worker(
        &self,
        request: &WorkerModelRequest,
        backend: NativeBackend,
        gpu_luid: Option<&str>,
    ) -> Result<NativeModelSnapshot, String> {
        tokio::time::timeout(
            INDEXED_WORKER_START_DEADLINE,
            self.launch_indexed_worker(request, backend, gpu_luid),
        )
        .await
        .map_err(|_| "Indexed worker setup exceeded its deadline".to_owned())?
    }

    async fn launch_indexed_worker(
        &self,
        request: &WorkerModelRequest,
        backend: NativeBackend,
        gpu_luid: Option<&str>,
    ) -> Result<NativeModelSnapshot, String> {
        let mut active = self
            .indexed_worker
            .try_lock()
            .map_err(|_| "An indexed worker operation is already running")?;
        if self.stop.is_cancelled() || active.is_some() {
            return Err("An indexed worker is active or the application is shutting down".into());
        }
        if request.package_id == "rvc-v2" {
            return Err(
                "RVC starts through the voice conversion service with a selected VoiceSet".into(),
            );
        }
        let root = self.worker_package_root();
        let record = InstalledWorkerResource::read(&root, &request.package_id, &request.model_id)
            .map_err(|error| error.to_string())?.ok_or("Worker resource is not installed")?;
        if record.package.archive.sha256 != request.archive_sha256 || request.local_artifacts.iter().any(|(argument, input)| {
            record.request.local_artifacts.get(argument).is_none_or(|stored| stored.file != input.file)
        }) {
            return Err("Installed worker resource changed; review the model again".into());
        }
        let mut canonical = record.request;
        canonical.tensorrt = request.tensorrt.clone();
        let model = self.indexed_model(&canonical).await?;
        let (session, snapshot) = self
            .launch_prepared_worker(model, &canonical, backend, gpu_luid, None)
            .await?;
        *active = Some(session);
        Ok(snapshot)
    }

    async fn launch_prepared_worker(
        &self,
        model: IndexedWorkerModel,
        request: &WorkerModelRequest,
        backend: NativeBackend,
        gpu_luid: Option<&str>,
        initial_rvc_voice: Option<&super::voice_set::ResolvedRvcVoice>,
    ) -> Result<(IndexedWorkerSession, NativeModelSnapshot), String> {
        if !model.package.is_active(&self.worker_package_root()) { return Err("Worker changed during launch; retry".into()); }
        let sessions = self.root.join("AIData/WorkerSessions");
        ensure_storage(&sessions)?;
        let runtime = self.root.join("AIData/WorkerRuntimes");
        let launch = native_worker_package::launch_model(
            model,
            request,
            backend,
            gpu_luid,
            &runtime,
            &sessions,
            initial_rvc_voice,
        );
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err("Application is shutting down".into()),
            outcome = launch => outcome,
        }
    }

    pub async fn stop_indexed_worker(&self, session_id: Uuid) -> Result<(), String> {
        let mut active = self.indexed_worker.lock().await;
        if active
            .as_ref()
            .is_none_or(|worker| worker.snapshot().session_id != session_id)
        {
            return Err("No matching indexed worker is active".into());
        }
        let worker = active.take().ok_or("No indexed worker is active")?;
        worker.stop().await.map_err(|error| error.to_string())
    }

    #[cfg(test)]
    pub(crate) async fn probe_indexed_worker(
        &self,
        session_id: Uuid,
        payload: serde_json::Value,
        wav: Option<(&str, &[u8])>,
    ) -> Result<serde_json::Value, String> {
        let mut active = self.indexed_worker.lock().await;
        let worker = active
            .as_mut()
            .filter(|worker| worker.snapshot().session_id == session_id)
            .ok_or("No matching indexed worker is active")?;
        if let Some((field, wav)) = wav {
            worker.infer_wav(payload, field, wav).await
        } else {
            worker.infer(payload).await
        }
    }

    pub(crate) async fn infer_worker_probe(
        &self,
        session_id: Uuid,
        probe: native_worker_package::WorkerProbe,
    ) -> Result<serde_json::Value, String> {
        let mut active = self
            .indexed_worker
            .try_lock()
            .map_err(|_| "An indexed worker operation is already running")?;
        let worker = active
            .as_mut()
            .filter(|worker| worker.snapshot().session_id == session_id)
            .ok_or("No matching indexed worker is active")?;
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err("Application is shutting down".into()),
            result = worker.probe(probe) => result,
        }
    }

    #[cfg(test)]
    pub(crate) async fn probe_routed_tts(
        self: &Arc<Self>,
        text: &str,
        voice: &str,
    ) -> Result<crate::voice::AudioArtifact, crate::voice::VoiceError> {
        use crate::voice::{VoiceOptions, VoiceProvider};
        let router = super::native_speech::RoutedSpeechVoice::new(
            self.settings.as_ref().expect("profile settings").clone(),
            Arc::new(crate::voice::UnavailableVoiceProvider),
            Some(self.clone()),
            self.registry.clone(),
        );
        router
            .synthesize(
                Arc::from(text),
                VoiceOptions {
                    voice: voice.into(),
                    volume: crate::settings::Volume::new(100).unwrap(),
                    character: Some(crate::character::CharacterId::Crazy),
                },
            )
            .await
    }

    pub fn cuda_runtime_plan(&self) -> CudaRuntimePlan {
        native_worker_runtime::plan(&self.root.join("AIData/WorkerRuntimes"))
    }

    #[cfg(test)]
    pub(crate) async fn probe_routed_asr(
        self: &Arc<Self>,
        wav: &[u8],
    ) -> Result<super::speech::Transcript, crate::audio::session::SpeechSessionError> {
        use crate::audio::session::SpeechTranscriber;
        let router = super::native_speech::RoutedSpeechTranscriber::new(
            self.settings.as_ref().expect("profile settings").clone(),
            Some(self.clone()),
            self.registry.clone(),
        );
        router.transcribe(wav).await
    }

    pub fn tensorrt_runtime_plan(&self) -> native_worker_runtime::TensorRtRuntimePlan {
        native_worker_runtime::tensorrt_plan(&self.root.join("AIData/WorkerRuntimes"))
    }

    pub async fn start_cuda_runtime_install(
        self: &Arc<Self>,
        revision: &str,
    ) -> Result<Uuid, String> {
        if revision != native_worker_runtime::REVISION {
            return Err(
                "CUDA runtime plan changed. Refresh and confirm the current revision.".into(),
            );
        }
        self.start_gpu_runtime_install(revision, false).await
    }

    pub async fn start_tensorrt_runtime_install(
        self: &Arc<Self>,
        revision: &str,
        license_accepted: bool,
    ) -> Result<Uuid, String> {
        if revision != native_worker_runtime::TENSORRT_REVISION || !license_accepted {
            return Err("Confirm the current TensorRT-RTX revision and NVIDIA license.".into());
        }
        if !native_worker_runtime::vc_runtime_installed() {
            return Err(
                "Microsoft Visual C++ Redistributable x64 is required for TensorRT-RTX.".into(),
            );
        }
        self.start_gpu_runtime_install(revision, true).await
    }

    async fn start_gpu_runtime_install(
        self: &Arc<Self>,
        revision: &str,
        tensorrt: bool,
    ) -> Result<Uuid, String> {
        if !native_vendor_release::supported() {
            return Err("GPU worker runtime requires Windows x64".into());
        }
        let root = self.root.join("AIData/WorkerRuntimes");
        ensure_storage(&root)?;
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() || state.download.is_some() {
            return Err("Native download is busy or the application is shutting down".into());
        }
        let permit = self
            .installation
            .begin_vendor(InstallationTarget {
                kind: InstallComponentKind::RuntimeLibrary,
                service: None,
                module_id: if tensorrt { "tensorrt-rtx" } else { "cuda" }.into(),
                revision: revision.into(),
                component: "windows-runtime".into(),
            })
            .map_err(|error| error.to_string())?;
        let (events, receiver) = mpsc::unbounded_channel();
        let control = NativeDownloadControl {
            id: permit.operation(),
            cancellation: permit.cancellation().clone(),
            events,
        };
        let operation =
            NativeDownloadOperation::spawn(control, move |cancel, progress| async move {
                if tensorrt {
                    native_worker_runtime::install_tensorrt(&root, &cancel, &progress).await
                } else {
                    native_worker_runtime::install(&root, &cancel, &progress).await
                }
            }).with_publication_boundary();
        Ok(self.track_download(&mut state, permit, operation, receiver))
    }

    fn known_worker_packages(&self) -> Result<Vec<WorkerPackage>, String> {
        let mut packages = self
            .worker_index
            .read()
            .map_err(|_| "Worker index lock poisoned")?
            .clone()?;
        for package in
            InstalledWorkerResource::recorded_packages(&self.worker_package_root())
                .map_err(|error| error.to_string())?
        {
            if !packages.iter().any(|current| {
                current.package_id == package.package_id
                    && current.archive.sha256 == package.archive.sha256
            }) {
                packages.push(package);
            }
        }
        Ok(packages)
    }

    pub async fn start_voice_set_import(self: &Arc<Self>, path: PathBuf) -> Result<Uuid, String> {
        let identity = tokio::task::spawn_blocking({
            let path = path.clone();
            move || super::voice_set_archive::inspect(&path)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        let root = self.root.join("AIData/VoiceSets");
        ensure_storage(&root)?;
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() || state.download.is_some() {
            return Err("Native installation is busy or shutting down".into());
        }
        let permit = self
            .installation
            .begin(InstallationTarget {
                kind: InstallComponentKind::Resource,
                service: Some(AiService::Tts),
                module_id: identity.id.clone(),
                revision: identity.revision.clone(),
                component: "voice-set-import".into(),
            })
            .map_err(|e| e.to_string())?;
        let (events, receiver) = mpsc::unbounded_channel();
        let control = NativeDownloadControl {
            id: permit.operation(),
            cancellation: permit.cancellation().clone(),
            events,
        };
        let operation =
            NativeDownloadOperation::spawn(control, move |cancel, progress| async move {
                tokio::task::spawn_blocking(move || {
                    super::voice_set_archive::import(&root, &path, &identity, &cancel, &progress)
                })
                .await
                .map_err(|_| NativeHttpsError::InstallerTask)?
            });
        Ok(self.track_download(&mut state, permit, operation, receiver))
    }

    pub async fn preview_legacy_models(
        &self,
        request: crate::migration::legacy_models::LegacyModelsRequest,
    ) -> Result<crate::migration::legacy_models::LegacyModelsPlan, String> {
        let stop = self.stop.clone();
        tokio::task::spawn_blocking(move || {
            crate::migration::legacy_models::LegacyModelsMigration::scan(request, &stop)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
    }

    pub async fn start_legacy_models_migration(
        self: &Arc<Self>,
        request: crate::migration::legacy_models::LegacyModelsRequest,
        confirmation: String,
    ) -> Result<Uuid, String> {
        let plan = self.preview_legacy_models(request).await?;
        if plan.confirmation().map_err(|error| error.to_string())? != confirmation {
            return Err("Legacy Models changed after preview; scan again".into());
        }
        let root = self.root.join("AIData/VoiceSets");
        ensure_storage(&root)?;
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() || state.download.is_some() {
            return Err("Native installation is busy or shutting down".into());
        }
        let permit = self
            .installation
            .begin(InstallationTarget {
                kind: InstallComponentKind::Resource,
                service: Some(AiService::Tts),
                module_id: plan.draft.id.clone(),
                revision: confirmation,
                component: "legacy-models-migration".into(),
            })
            .map_err(|error| error.to_string())?;
        let (events, receiver) = mpsc::unbounded_channel();
        let control = NativeDownloadControl {
            id: permit.operation(),
            cancellation: permit.cancellation().clone(),
            events,
        };
        let operation =
            NativeDownloadOperation::spawn(control, move |cancel, progress| async move {
                tokio::task::spawn_blocking(move || {
                    super::voice_set_archive::publish_migration(&root, plan, &cancel, &progress)
                })
                .await
                .map_err(|_| NativeHttpsError::InstallerTask)?
            });
        Ok(self.track_download(&mut state, permit, operation, receiver))
    }

    pub async fn export_voice_set(
        &self,
        identity: super::voice_set::VoiceSetReference,
        path: PathBuf,
    ) -> Result<(), String> {
        let root = self.root.join("AIData/VoiceSets");
        let stop = self.stop.clone();
        tokio::task::spawn_blocking(move || {
            super::voice_set_archive::export(&root, &identity, &path, &stop)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }

    pub async fn create_voice_set_archive(
        &self,
        draft: super::voice_set::VoiceSetDraft,
        path: PathBuf,
    ) -> Result<super::voice_set::VoiceSetReference, String> {
        let stop = self.stop.clone();
        tokio::task::spawn_blocking(move || super::voice_set_archive::create(draft, &path, &stop))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }

    pub async fn refresh_voice_sets(&self) -> Result<(), String> {
        use super::voice_set_distribution as distribution;
        let origin = distribution::origin()?;
        let publisher = distribution::publisher()?;
        let verifier = trust(&self.root)?
            .load_verifier()
            .map_err(|e| e.to_string())?;
        let root = self.root.join("AIData/VoiceSets");
        ensure_storage(&root)?;
        distribution::refresh(&root, &verifier, publisher, &origin, &self.stop).await
    }

    fn voice_set_catalog(&self) -> Result<super::voice_set_distribution::Catalog, String> {
        use super::voice_set_distribution as distribution;
        let publisher = distribution::publisher()?;
        let verifier = trust(&self.root)?
            .load_verifier()
            .map_err(|e| e.to_string())?;
        distribution::cached(&self.root.join("AIData/VoiceSets"), &verifier, publisher)
    }

    fn voice_requirements_for(
        &self,
        speech: &crate::settings::SpeechSettings,
    ) -> Result<super::voice_set::VoiceRequirements, String> {
        let selected = speech
            .tts_model
            .as_ref()
            .filter(|m| m.implementation == WorkerImplementation::Rust)
            .ok_or("Select an installed native TTS model first")?;
        self.voice_requirements_of(selected, speech.rvc_enabled_for(selected))
    }

    pub async fn voice_set_plan(
        &self,
        selection: &super::voice_set::VoiceSetReference,
    ) -> Result<super::voice_set_distribution::VoiceSetInstallPlan, String> {
        let release = self.voice_set_catalog()?.find(selection)?;
        let root = self.root.join("AIData/VoiceSets");
        tokio::task::spawn_blocking(move || release.plan(&root))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn start_voice_set_install(
        self: &Arc<Self>,
        selection: &super::voice_set::VoiceSetReference,
        confirmation: &str,
    ) -> Result<Uuid, String> {
        let origin = super::voice_set_distribution::origin()?;
        let release = self.voice_set_catalog()?.find(selection)?;
        let plan = self.voice_set_plan(selection).await?;
        if plan.confirmation() != confirmation

        {
            return Err("VoiceSet plan changed".into());
        }
        let root = self.root.join("AIData/VoiceSets");
        ensure_storage(&root)?;
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() || state.download.is_some() {
            return Err("Native download is busy or the application is shutting down".into());
        }
        let permit = self
            .installation
            .begin(InstallationTarget {
                kind: InstallComponentKind::Resource,
                service: Some(AiService::Tts),
                module_id: selection.id.replace('.', "_"),
                revision: selection.revision.clone(),
                component: "voice-set".into(),
            })
            .map_err(|e| e.to_string())?;
        let (events, receiver) = mpsc::unbounded_channel();
        let control = NativeDownloadControl {
            id: permit.operation(),
            cancellation: permit.cancellation().clone(),
            events,
        };
        let operation =
            NativeDownloadOperation::spawn(control, move |cancel, progress| async move {
                release.install(root, origin, plan, cancel, progress).await
            });
        Ok(self.track_download(&mut state, permit, operation, receiver))
    }

    pub async fn refresh_worker_index(&self) -> Result<(), String> {
        if !native_vendor_release::supported() {
            return Ok(());
        }
        let packages = native_worker_package::list(&self.stop)
            .await
            .map_err(|error| error.to_string())?;
        *self
            .worker_index
            .write()
            .map_err(|_| "Worker index lock poisoned")? = Ok(packages);
        Ok(())
    }

    pub async fn worker_packages(&self) -> Result<Vec<(WorkerPackage, bool)>, String> {
        let root = self.worker_package_root();
        Ok(self
            .known_worker_packages()?
            .into_iter()
            .map(|package| {
                let present = native_worker_package::installed(&root, &package);
                (package, present)
            })
            .collect())
    }

    async fn resolve_worker_package(
        &self,
        package_id: &str,
        archive_sha256: &str,
    ) -> Result<WorkerPackage, String> {
        self.known_worker_packages()?
            .into_iter()
            .find(|p| p.package_id == package_id && p.archive.sha256 == archive_sha256)
            .ok_or_else(|| {
                "Worker archive is absent or has changed. Refresh and confirm the new plan.".into()
            })
    }

    fn worker_package_root(&self) -> PathBuf {
        self.root.join("AIData/WorkerPackages")
    }

    pub(super) fn selected_worker_content(&self, model: &crate::settings::SpeechModelReference) -> Option<String> {
        let id = model.worker_id()?;
        worker_store::active_package(&self.worker_package_root(), id).ok().flatten().map(|package| package.archive.sha256)
    }

    /// Observe only auxiliary services owned by this runtime. A busy owner is
    /// unobserved, not stopped; reading never starts or replaces a process.
    pub(crate) fn auxiliary_runtime_snapshot(&self) -> super::runtime_status::RuntimeSnapshot {
        use super::runtime_status::{RuntimeSnapshot, ServiceRuntimeStatus};
        let mut result = RuntimeSnapshot::default();
        if self.stop.is_cancelled() { return result; }
        if let Ok(_transition) = self.knowledge_transition.try_lock()
            && let Ok(state) = self.state.try_lock()
        {
            for service in [AiService::Embedding, AiService::Reranker] {
                let status = state.indexed_semantic.get(&service).and_then(|worker| {
                    let (identity, observed) = worker.observed();
                    observed.map(|worker| ServiceRuntimeStatus::from_native(&worker, identity.model.source_key().map(str::to_owned)))
                }).unwrap_or_default();
                result.services.insert(service, status);
            }
        }
        if let Ok(mut session) = self.rvc.try_lock() {
            result.services.insert(AiService::VoiceConversion, session.as_mut().map(|session| session.runtime_status()).unwrap_or_default());
        }
        result
    }

    async fn observe_catalog(&self) -> Result<CatalogObservation, String> {
        let settings = self
            .settings
            .as_ref()
            .map(|owner| owner.snapshot_all().map(|snapshot| snapshot.values.clone()))
            .transpose()
            .map_err(|error| error.to_string())?;
        let hardware = tokio::task::spawn_blocking(super::system_hardware::SystemHardware::detect)
            .await
            .map_err(|error| error.to_string())?;
        let runtime = self.root.join("AIData/WorkerRuntimes");
        let cuda_ready = native_worker_runtime::cuda_arguments(&runtime).is_ok();
        let nvrtc_ready = native_worker_runtime::nvrtc_arguments(&runtime).is_ok();
        let tensorrt = native_worker_runtime::installed_tensorrt(&runtime).or_else(|| {
            settings
                .as_ref()
                .and_then(|profile| profile.tensorrt.0.clone())
                .filter(|runtime_choice| runtime_choice.arguments(&runtime).is_ok())
        });
        let mut ready = HashMap::new();
        let state = self.state.lock().await;
        for (&kind, session) in &state.indexed_speech {
            let observation = session.snapshot(kind);
            if observation
                .worker
                .is_some_and(|worker| worker.phase == NativePhase::Ready)
            {
                let service = match kind {
                    NativeSpeechKind::Tts => AiService::Tts,
                    NativeSpeechKind::Asr => AiService::Asr,
                };
                ready.insert(
                    service,
                    AiModelIdentity {
                        model_id: observation.choice.model_id,
                        implementation: WorkerImplementation::Rust,
                        source: Some(NativeModelSource::from_key(session.family())),
                    },
                );
            }
        }
        for (&service, session) in &state.indexed_semantic {
            let (identity, observation) = session.observed();
            if observation.is_some_and(|worker| worker.phase == NativePhase::Ready) {
                ready.insert(service, identity.model.clone());
            }
        }
        drop(state);
        if let Ok(mut slot) = self.rvc.try_lock()
            && let Some(session) = slot.as_mut()
            && session.poll_ready()
        {
            ready.insert(AiService::VoiceConversion, session.identity());
        }
        Ok(CatalogObservation {
            hardware,
            settings,
            cuda_ready,
            nvrtc_ready,
            tensorrt,
            ready,
        })
    }

    pub async fn indexed_catalog(
        &self,
    ) -> Result<super::native_worker_package::IndexedCatalog, String> {
        let observed = self.observe_catalog().await?;
        let published = self.worker_index.read().map_err(|_| "Worker index lock poisoned")?.clone()?;
        let mut catalog = super::native_worker_package::IndexedCatalog {
            published,
            cuda_ready: observed.cuda_ready,
            tensorrt_ready: observed.tensorrt.is_some(),
            ..Default::default()
        };
        let root = self.root.join("AIData/VoiceSets");
        (catalog.voice_sets, catalog.voice_set_issues) =
            tokio::task::spawn_blocking(move || super::voice_set::installed_sets(&root))
                .await
                .map_err(|error| error.to_string())?;
        if super::voice_set_distribution::publisher().is_ok() {
            match self.voice_set_catalog() {
                Ok(index) => {
                    catalog.available_voice_sets = index
                        .releases
                        .iter()
                        .map(|release| release.summary())
                        .collect();
                    for installed in &mut catalog.voice_sets {
                        installed.catalog_verified = catalog
                            .available_voice_sets
                            .iter()
                            .any(|available| available.identity == installed.identity);
                    }
                }
                Err(error) => catalog.voice_set_issues.push(error),
            }
        }
        for package in self.known_worker_packages()? {
            if !package.is_active(&self.worker_package_root()) || !package.has_retained_archive(&self.worker_package_root()) {
                if worker_store::active_package(&self.worker_package_root(), &package.package_id).map_err(|e| e.to_string())?.is_none() {
                    catalog.discovered.push(package);
                }
                continue;
            }
            match self.plan_for_package(package.clone(), &observed).await {
                Ok(plan) => catalog.packages.push(plan),
                Err(error) => catalog
                    .issues
                    .push(super::native_worker_package::CatalogIssue { package, error }),
            }
        }
        let rvc_available = catalog.packages.iter().any(Self::rvc_plan_available);
        for plan in &mut catalog.packages {
            plan.rvc_available = rvc_available;
        }
        Ok(catalog)
    }

    fn rvc_plan_available(plan: &WorkerPackagePlan) -> bool {
        plan.package.package_id == "rvc-v2"
            && plan
                .models
                .iter()
                .any(|model| plan.readiness(model).selectable)
    }

    async fn rvc_plans(
        &self,
        observed: &CatalogObservation,
    ) -> Result<Vec<WorkerPackagePlan>, String> {
        let mut plans = Vec::new();
        for package in self
            .known_worker_packages()?
            .into_iter()
            .filter(|package| package.package_id == "rvc-v2" && package.is_active(&self.worker_package_root()) && package.has_retained_archive(&self.worker_package_root()))
        {
            match self.plan_for_package(package, observed).await {
                Ok(plan) => plans.push(plan),
                Err(error) => tracing::warn!(%error, "RVC package verification failed"),
            }
        }
        Ok(plans)
    }

    pub async fn worker_package_plan(
        &self,
        package_id: &str,
        archive_sha256: &str,
    ) -> Result<WorkerPackagePlan, String> {
        let package = self
            .resolve_worker_package(package_id, archive_sha256)
            .await?;
        let observed = self.observe_catalog().await?;
        let mut plan = self.plan_for_package(package, &observed).await?;
        if super::voice_set::VoiceRequirements::for_package(package_id, true)
            .is_some_and(|requirements| requirements.rvc)
        {
            plan.rvc_available = self
                .rvc_plans(&observed)
                .await?
                .iter()
                .any(Self::rvc_plan_available);
        }
        Ok(plan)
    }

    async fn plan_for_package(
        &self,
        package: WorkerPackage,
        observed: &CatalogObservation,
    ) -> Result<WorkerPackagePlan, String> {
        self.observed_package(package, observed).await.map(|(plan, _)| plan)
    }

    async fn observed_package(
        &self,
        package: WorkerPackage,
        observed: &CatalogObservation,
    ) -> Result<(WorkerPackagePlan, PackageMetadata), String> {
        let root = self.worker_package_root();
        let (mut plan, metadata) =
            native_worker_package::catalog_plan(&root, package, &observed.hardware, &self.stop)
                .await
                .map_err(|error| error.to_string())?;
        observed.populate_execution(&mut plan);
        let current = plan.package.is_active(&root);
        let receipts_root = self.worker_package_root();
        let mut receipts = InstalledWorkerResource::services_for_package(&receipts_root, &plan.package)
            .map_err(|error| error.to_string())?;
        for receipt in &mut receipts {
            receipt.selected = current && observed
                .settings
                .as_ref()
                .is_some_and(|settings| receipt.is_selected(settings));
            receipt.worker_ready = current && observed.ready.get(&receipt.service).is_some_and(|model| {
                model.implementation == WorkerImplementation::Rust
                    && model.source_key()
                        .is_some_and(|revision| receipt.matches(&model.model_id, revision))
            });
            let result = match InstalledWorkerResource::read_for_package(&receipts_root, &plan.package, &receipt.model_id) {
                Ok(Some(record))
                    if record.package == plan.package
                        && record.request.model_id == receipt.model_id
                        && record.service == Some(receipt.service) =>
                {
                    self.verify_resource(&metadata, &record)
                        .await
                        .map(|_| ())
                }
                Ok(_) => Err("Installed resource changed; refresh the catalog".into()),
                Err(error) => Err(error.to_string()),
            };
            receipt.weights_ready = result.is_ok();
            receipt.verification_error = result.err();
        }
        if let Some(settings) = &observed.settings {
            plan.inference_options = plan
                .models
                .iter()
                .map(|model| {
                    (
                        model.model_id.clone(),
                        settings
                            .worker_inference
                            .options(&plan.package.package_id, &model.model_id),
                    )
                })
                .collect();
            plan.rvc_enabled_models = settings.speech.tts_conversion.get(&plan.package.package_id).cloned().unwrap_or_default();
        }
        plan.service_installations = receipts;
        Ok((plan, metadata))
    }

    async fn verify_resource(
        &self,
        metadata: &PackageMetadata,
        record: &InstalledWorkerResource,
    ) -> Result<IndexedWorkerModel, String> {
        let model = metadata
            .installed_model(
                &self.worker_package_root(),
                &record.package,
                &record.request,
            )
            .map_err(|error| error.to_string())?;
        let purpose =
            WorkerPurpose::from_declaration(&record.package.package_id, model.service.as_deref());
        if purpose.and_then(WorkerPurpose::service) != record.service {
            return Err("Installed resource does not match the declared model service".into());
        }
        tokio::task::spawn_blocking(move || {
            model
                .weights
                .directory(&model.storage)
                .and_then(|directory| model.weights.verify_installed(&directory))
                .map_err(|error| error.to_string())?;
            Ok(model)
        })
        .await
        .map_err(|error| error.to_string())?
    }

    pub async fn save_worker_execution(
        &self,
        package_id: &str,
        archive_sha256: &str,
        model_id: &str,
        backend: NativeBackend,
        gpu_luid: Option<&str>,
    ) -> Result<SavedWorkerExecution, String> {
        let settings = self
            .settings
            .as_ref()
            .ok_or("Worker execution settings require a profile")?;
        let _transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        let plan = self.worker_package_plan(package_id, archive_sha256).await?;
        if !plan.package.is_active(&self.worker_package_root()) { return Err("Worker package is not current".into()); }
        if !plan.models.iter().any(|model| model.model_id == model_id) {
            return Err("Worker model is not listed in the approved package".into());
        }
        let choice = plan.execution_preference(backend, gpu_luid)?;
        let resolved = plan.resolve_execution(choice);
        settings
            .edit::<NativeWorkerSettings>(|settings| {
                settings.set(package_id.into(), model_id.into(), choice);
            })
            .map_err(|error| error.to_string())?;
        settings.flush().await.map_err(|error| error.to_string())?;
        Ok(resolved)
    }

    pub async fn save_worker_configuration(
        &self,
        request: &WorkerModelRequest,
        execution: Option<(NativeBackend, Option<String>)>,
        edits: Vec<crate::settings::WorkerInferenceEdit>,
        conversions: Vec<WorkerVoiceConversionEdit>,
    ) -> Result<WorkerPackagePlan, String> {
        let settings = self.settings.as_ref().ok_or("Worker configuration requires a profile")?;
        let _transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        let revision = settings.snapshot_all().map_err(|error| error.to_string())?.revision;
        let plan = self.worker_package_plan(&request.package_id, &request.archive_sha256).await?;
        if !plan.package.is_active(&self.worker_package_root()) || !plan.package_verified || !plan.models.iter().any(|model| model.model_id == request.model_id) {
            return Err("Worker model is not listed in a verified package".into());
        }
        let choice = execution.map(|(backend, gpu)| {
            let choice = plan.execution_preference(backend, gpu.as_deref())?;
            if plan.execution_facts(Some(&plan.resolve_execution(choice))) != (true, true) {
                return Err("Worker backend dependencies are not installed".into());
            }
            Ok::<_, String>(choice)
        }).transpose()?;
        let mut conversion_models = std::collections::BTreeSet::new();
        for edit in &conversions {
            let worker = edit.model.worker_id().ok_or("Publisher TTS worker required")?;
            if edit.model.model_id != request.model_id || worker != request.package_id || !conversion_models.insert(&edit.model.model_id)
                || !plan.service_installations.iter().any(|r| r.service == AiService::Tts && r.model_id == request.model_id && r.package_id == worker)
            {
                return Err("Voice conversion does not belong to this verified model".into());
            }
            self.validate_tts_conversion(&edit.model, edit.enabled)?;
            if super::voice_set::VoiceRequirements::for_package(&request.package_id, false).is_some_and(|r| r.rvc) {
                return Err("This model requires voice conversion".into());
            }
        }
        let rvc_selection = if conversions.iter().any(|edit| edit.enabled) {
            let observed = self.observe_catalog().await?;
            Some(self.rvc_selection_candidate(&observed, None).await?)
        } else {
            None
        };
        settings.commit_worker_configuration(revision, &request.package_id, &request.model_id, choice, edits,
            WorkerConversionCommit { edits: conversions, rvc_selection })
            .map_err(|error| error.to_string())?;
        settings.flush().await.map_err(|error| error.to_string())?;
        self.worker_package_plan(&request.package_id, &request.archive_sha256).await
    }

    pub async fn save_worker_inference(
        &self,
        request: &WorkerModelRequest,
        edit: crate::settings::WorkerInferenceEdit,
    ) -> Result<WorkerPackagePlan, String> {
        use crate::settings::WorkerInferenceSettings;
        let settings = self
            .settings
            .as_ref()
            .ok_or("Worker inference settings require a profile")?;
        let _transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        let plan = self
            .worker_package_plan(&request.package_id, &request.archive_sha256)
            .await?;
        if !plan.package.is_active(&self.worker_package_root()) { return Err("Worker package is not current".into()); }
        if !plan
            .models
            .iter()
            .any(|model| model.model_id == request.model_id)
        {
            return Err("Worker model is not listed in the official package".into());
        }
        settings
            .edit_checked::<WorkerInferenceSettings>(|options| {
                options
                    .edit(&request.package_id, &request.model_id, edit)
                    .map_err(crate::settings::SettingsError::Validation)
            })
            .map_err(|error| error.to_string())?;
        settings.flush().await.map_err(|error| error.to_string())?;
        self.worker_package_plan(&request.package_id, &request.archive_sha256)
            .await
    }

    fn settings_revision(&self) -> Result<Option<u64>, String> {
        self.settings
            .as_ref()
            .map(|owner| owner.snapshot_all().map(|snapshot| snapshot.revision))
            .transpose()
            .map_err(|error| error.to_string())
    }

    pub async fn preview_worker_recipe(
        &self,
        selection: WorkerRecipeSelection,
    ) -> Result<WorkerRecipePlan, String> {
        let mut transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        self.preview_worker_recipe_locked(&mut transaction, selection).await
    }

    async fn preview_worker_recipe_locked(&self, transaction: &mut WorkerTransaction, selection: WorkerRecipeSelection) -> Result<WorkerRecipePlan, String> {
        let (plan, _) = self.review_worker_recipe(selection).await?;
        if self.stop.is_cancelled() { return Err("Application is shutting down".into()); }
        transaction.issue_review(&self.worker_package_root(), plan)
    }

    pub async fn prepare_worker_recipe(
        self: &Arc<Self>, mut selection: WorkerRecipeSelection, model: Option<String>, cancel: &CancellationToken,
    ) -> Result<(WorkerPackagePlan, WorkerRecipePlan), String> {
        let mut transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        Self::check_recipe_cancel(cancel)?;
        let package = self.resolve_worker_package(&selection.package_id, &selection.archive_sha256).await?;
        if selection.replace_archive.is_some() {
            selection.model_ids = self.worker_update_models(&selection).await?;
        } else if worker_store::active_package(&self.worker_package_root(), &package.package_id).map_err(|e| e.to_string())?.is_some_and(|active| active != package) {
            return Err("A worker update requires an explicit replacement review".into());
        }
        let mut package_published = false;
        let result = async {
            let status = self.run_worker_package_transfer(package.clone(), None, false, cancel).await?;
            package_published = selection.replace_archive.is_none();
            if let Some(warning) = status.warning { tracing::warn!(%warning, "worker preparation warning"); }
            Self::check_recipe_cancel(cancel)?;
            let projection = self.worker_package_plan(&selection.package_id, &selection.archive_sha256).await?;
            selection.include_rvc = selection.replace_archive.is_none() && selection.package_id == "silero-tts" && !projection.rvc_available;
            let initial = match model {
                _ if selection.replace_archive.is_some() => None,
                Some(id) => {
                    let model = projection.models.iter().find(|model| model.model_id == id).ok_or("Selected model is not declared by this worker")?;
                    if projection.uses_local_artifacts(model) {
                        return Err("This worker release does not provide an automatic download for the selected model".into());
                    }
                    Some(model)
                }
                None if selection.model_ids.is_empty() => projection.default_download_model(),
                None => None,
            };
            if let Some(model) = initial.filter(|model| !projection.uses_local_artifacts(model) && !projection.readiness(model).weights_ready)
                && !selection.model_ids.contains(&model.model_id)
            {
                selection.model_ids.push(model.model_id.clone());
                selection.model_ids.sort();
            }
            let (plan, _) = self.review_worker_recipe(selection).await?;
            Self::check_recipe_cancel(cancel)?;
            Ok((projection, transaction.issue_review(&self.worker_package_root(), plan)?))
        }.await;
        if let Err(error) = result {
            let mut error = if package_published { format!("Worker package is installed; resource review failed: {error}") } else { error };
            if let Err(cleanup) = transaction.discard_unowned_candidate(&self.worker_package_root(), &package) {
                error.push_str(&format!("; staging cleanup failed: {cleanup}"));
            }
            return Err(error);
        }
        result
    }

    async fn review_worker_recipe(
        &self,
        selection: WorkerRecipeSelection,
    ) -> Result<(WorkerRecipePlan, BTreeMap<(String, String), WorkerModelRequest>), String> {
        let settings_revision = self.settings_revision()?;
        let inventory_revision = *self.observe_inventory().borrow();
        let observed = self.observe_catalog().await?;
        let tts = matches!(selection.package_id.as_str(), "silero-tts" | "f5-tts" | "fish-speech-1.5" | "omnivoice");
        if selection.include_rvc && !tts { return Err("RVC is only offered for TTS".into()); }
        if selection.model_ids.len() > 256 || selection.model_ids.iter().collect::<std::collections::BTreeSet<_>>().len() != selection.model_ids.len() {
            return Err("Invalid or duplicate model selection".into());
        }
        let package = self.resolve_worker_package(&selection.package_id, &selection.archive_sha256).await?;
        if selection.replace_archive.is_some() {
            let installed = self.worker_update_models(&selection).await?;
            if selection.include_rvc || selection.model_ids != installed {
                return Err("The update must retain exactly the installed models from this worker".into());
            }
        }
        if selection.replace_archive.is_none() && !package.is_active(&self.worker_package_root()) {
            return Err("A staged worker requires an explicit update review".into());
        }
        let (plan, metadata) = self.observed_package(package, &observed).await?;
        if !plan.package_verified { return Err("Install and verify the worker first".into()); }
        if selection.replace_archive.is_none() && plan.package.package_id == "rvc-v2" && plan.default_download_model().is_none_or(|model| !selection.model_ids.contains(&model.model_id)) {
            return Err("RVC requires its engine model and all declared dependencies".into());
        }
        let mut runtimes = Vec::new();
        let mut requests = BTreeMap::new();
        let updating = selection.replace_archive.is_some();
        if updating {
            if plan.saved_execution.iter().any(|(id, execution)| selection.model_ids.contains(id) && !execution.available) {
                return Err("The new release does not support the configured execution backend/device".into());
            }
            let source = self.update_source(&selection).await?;
            let root = self.worker_package_root();
            let (_, source_metadata) = native_worker_package::catalog_plan(
                &root, source.clone(), &observed.hardware, &self.stop,
            ).await.map_err(|error| error.to_string())?;
            for id in &selection.model_ids {
                let mut request = WorkerModelRequest {
                    package_id: selection.package_id.clone(), archive_sha256: selection.archive_sha256.clone(),
                    model_id: id.clone(), local_artifacts: Default::default(), tensorrt: None,
                };
                if plan.service_installations.iter().any(|record| record.model_id == *id && record.weights_ready) {
                    request = InstalledWorkerResource::read_for_package(&root, &plan.package, id)
                        .map_err(|error| error.to_string())?.ok_or("Prepared model resource disappeared")?.request;
                } else {
                    self.reuse_worker_inputs(&mut request, &source, &source_metadata, &plan.package, &metadata).await?;
                }
                requests.insert((selection.package_id.clone(), id.clone()), request);
            }
        }
        let mut entries = vec![self.recipe_entry(&plan, &metadata, &selection.model_ids, &mut requests, updating, false, false, &mut runtimes)?];
        let mut pending_rvc = None;
        if selection.include_rvc {
            let root = self.worker_package_root();
            // Installing another consumer must not implicitly replace an
            // already installed shared worker with a newer published release.
            let package = match worker_store::active_package(&root, "rvc-v2").map_err(|e| e.to_string())? {
                Some(package) => package,
                None => self.known_worker_packages()?.into_iter().find(|p| p.package_id == "rvc-v2")
                    .ok_or("RVC v2 is absent from the official worker index")?,
            };
            let cached = package.discovery_archive(&root).try_exists().map_err(|e| e.to_string())?;
            let available = if package.has_retained_archive(&root) {
                Some(self.observed_package(package.clone(), &observed).await?)
            } else if cached {
                let (mut plan, metadata) = native_worker_package::cached_recipe_plan(&root, package.clone(), &observed.hardware, &self.stop).await.map_err(|e| e.to_string())?;
                observed.populate_execution(&mut plan);
                Some((plan, metadata))
            } else { None };
            if let Some((plan, metadata)) = available {
                let model = plan.default_download_model().ok_or("RVC engine model is absent")?;
                entries.push(self.recipe_entry(&plan, &metadata, &[model.model_id.clone()], &mut requests, false, true, cached, &mut runtimes)?);
            } else { pending_rvc = Some(package); }
        }
        if self.settings_revision()? != settings_revision
            || *self.observe_inventory().borrow() != inventory_revision
        {
            return Err("Settings changed during installation review; refresh the plan".into());
        }
        Ok((WorkerRecipePlan {
            review_id: Uuid::nil(),
            selection,
            entries,
            runtimes,
            pending_rvc,
            settings_revision,
            inventory_revision,
        }, requests))
    }

    async fn reuse_worker_inputs(
        &self,
        request: &mut WorkerModelRequest,
        source: &WorkerPackage,
        source_metadata: &PackageMetadata,
        target: &WorkerPackage,
        target_metadata: &PackageMetadata,
    ) -> Result<(), String> {
        use super::native_worker_weights::LocalWorkerArtifact;
        let receipts_root = self.worker_package_root();
        let weights_root = source.worker_dir(&self.worker_package_root()).map_err(|e| e.to_string())?;
        let package_root = self.worker_package_root();
        let records = InstalledWorkerResource::models_for_package(&receipts_root, source)
            .map_err(|error| error.to_string())?;
        let mut reusable = BTreeMap::new();
        for record in records.into_iter().filter(|record| record.request.model_id == request.model_id) {
            let previous = source_metadata.installed_model(&package_root, source, &record.request)
                .map_err(|error| error.to_string())?.weights;
            let directory = previous.directory(&weights_root).map_err(|error| error.to_string())?;
            for item in previous.downloads {
                let file = item.file;
                let input = directory.join(&file.path);
                let check_dir = directory.clone();
                let check_file = file.clone();
                if tokio::task::spawn_blocking(move || super::native_registry::verify_file(&check_dir, &check_file).is_ok())
                    .await.map_err(|error| error.to_string())? {
                    reusable.insert(item.argument, LocalWorkerArtifact { source: Some(input), file, retained: true });
                }
            }
        }
        target_metadata.retain_verified_inputs(&package_root, target, request, reusable)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn update_source(&self, selection: &WorkerRecipeSelection) -> Result<WorkerPackage, String> {
        let digest = selection.replace_archive.as_deref().ok_or("Missing installed worker identity")?;
        let previous = self.resolve_worker_package(&selection.package_id, digest).await?;
        let published = self.worker_index.read().map_err(|_| "Worker index lock poisoned")?.clone()?;
        if !previous.is_active(&self.worker_package_root()) || !previous.has_retained_archive(&self.worker_package_root())
            || !published.iter().any(|next| next.archive.sha256 == selection.archive_sha256 && previous.can_update_to(next))
        {
            return Err("The published worker update changed; check for updates again".into());
        }
        Ok(previous)
    }

    async fn worker_update_models(&self, selection: &WorkerRecipeSelection) -> Result<Vec<String>, String> {
        let source = self.update_source(selection).await?;
        let records = InstalledWorkerResource::models_for_package(&self.worker_package_root(), &source)
            .map_err(|e| e.to_string())?;
        Ok(records.into_iter().map(|record| record.request.model_id).collect())
    }

    fn recipe_entry(
        &self,
        plan: &WorkerPackagePlan,
        metadata: &PackageMetadata,
        model_ids: &[String],
        requests: &mut BTreeMap<(String, String), WorkerModelRequest>,
        preserve_execution: bool,
        recommended: bool,
        archive_cached: bool,
        runtimes: &mut Vec<WorkerRecipeRuntime>,
    ) -> Result<WorkerRecipeEntry, String> {
        use super::native_worker_package::WorkerBackendDependency;
        let backend = plan.installation_backend().ok_or("No compatible default backend for this worker")?;
        let execution = plan.execution_preference(backend, None)?;
        let dependencies = plan.backends.iter().filter(|candidate| model_ids.iter().any(|id| {
            let selected = if preserve_execution {
                plan.saved_execution.get(id).map_or(backend, |saved| saved.backend)
            } else {
                backend
            };
            candidate.backend == selected
        })).flat_map(|candidate| plan.backend_dependencies(candidate));
        for (dependency, installed) in dependencies {
            if let Some(runtime) = runtimes
                .iter_mut()
                .find(|runtime| runtime.dependency == dependency)
            {
                runtime.installed &= installed;
                continue;
            }
            let (revision, version, bytes) = match dependency {
                WorkerBackendDependency::CudaRuntime => {
                    let runtime = self.cuda_runtime_plan();
                    (
                        runtime.revision,
                        runtime.version,
                        CudaRuntimePlan::download_size_bytes(),
                    )
                }
                WorkerBackendDependency::TensorRtRtx => {
                    let runtime = self.tensorrt_runtime_plan();
                    if !installed && !runtime.vc_runtime_installed {
                        return Err(
                            "Microsoft Visual C++ Redistributable x64 is required for TensorRT-RTX"
                                .into(),
                        );
                    }
                    (runtime.revision, runtime.version, runtime.size_bytes)
                }
            };
            runtimes.push(WorkerRecipeRuntime {
                dependency,
                revision,
                version,
                bytes,
                installed,
                destination: self.root.join("AIData/WorkerRuntimes"),
            });
        }
        let models = model_ids.iter()
            .map(|id| {
                let declared = plan
                    .models
                    .iter()
                    .find(|model| model.model_id == *id)
                    .ok_or("Model absent from package")?;
                let key = (plan.package.package_id.clone(), id.clone());
                let installed = plan.service_installations.iter().any(|item| item.model_id == *id && item.weights_ready);
                let request = match requests.get(&key) {
                    Some(request) => request.clone(),
                    None if installed => InstalledWorkerResource::read_for_package(&self.worker_package_root(), &plan.package, id)
                        .map_err(|error| error.to_string())?.ok_or("Installed resource disappeared during review")?.request,
                    None if plan.uses_local_artifacts(declared) => return Err("This model needs local artifacts; install the worker package first".to_owned()),
                    None => WorkerModelRequest {
                        package_id: plan.package.package_id.clone(),
                        archive_sha256: plan.package.archive.sha256.clone(),
                        model_id: id.clone(), local_artifacts: Default::default(), tensorrt: None,
                    },
                };
                let model = metadata.preview_model(&self.worker_package_root(), &plan.package, &request)
                    .map_err(|error| error.to_string())?;
                let revision = model.weights.digest().map_err(|error| error.to_string())?;
                let destination = model.weights.directory(&model.storage).map_err(|error| error.to_string())?;
                let bytes = if installed { 0 } else { model.weights.download_size_bytes(&request.local_artifacts) };
                requests.insert(key, request);
                Ok(WorkerRecipeModel {
                    id: id.clone(),
                    title: declared.catalog_title(),
                    bytes,
                    installed,
                    destination,
                    revision,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(WorkerRecipeEntry {
            package: plan.package.clone(),
            execution,
            recommended,
            installed: plan.package_verified,
            destination: plan.package.installed_dir(&self.worker_package_root()).map_err(|e| e.to_string())?,
            models,
            archive_cached,
        })
    }

    pub(crate) async fn install_reviewed_worker_recipe(
        self: &Arc<Self>,
        selection: WorkerRecipeSelection,
        revision: &str,
        license_accepted: bool,
        cancel: &CancellationToken,
        knowledge: Option<&KnowledgeRuntime>,
    ) -> Result<WorkerRecipeInstallOutcome, String> {
        let mut transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        // Claim the exact reviewed capability once. The cleanup guard is
        // installed before revalidation, so failures and cancellation cannot
        // strand this review's files or discard a newer review's files.
        let lease = match transaction.claim_review(&selection, revision) {
            Ok(lease) => lease,
            Err(error) => { Self::check_recipe_cancel(cancel)?; return Err(error); }
        };
        let root = self.worker_package_root();
        let _cleanup = lease.cleanup_guards(&root);
        let mut result: Result<WorkerRecipeInstallOutcome, String> = async {
            Self::check_recipe_cancel(cancel)?;
            let (mut plan, requests) = self.review_worker_recipe(selection).await?;
            plan.review_id = lease.id;
            Self::check_recipe_cancel(cancel)?;
            if plan.revision()? != revision {
                return Err("Installation plan changed; review it again".into());
            }
            if !plan.selection.has_resources() { return Err("Select at least one model or RVC; the verified worker package can be retained without installing resources".into()); }
            if plan.pending_rvc.is_some() { return Err("Discover RVC dependencies and confirm the complete plan first".into()); }
            if plan.requires_license() && !license_accepted {
                return Err("Confirm the NVIDIA license before installing TensorRT-RTX".into());
            }
            let mut progress = RecipeProgress::default();
            let execution = self.execute_worker_recipe(&plan, &requests, license_accepted, cancel, knowledge, &mut progress).await;
            Ok(progress.finish(execution))
        }.await;
        if let Err(cleanup) = lease.cleanup(&root, None) {
            match &mut result {
                Ok(outcome) => {
                    let warning = outcome.warning.get_or_insert_with(String::new);
                    if !warning.is_empty() { warning.push_str("; "); }
                    warning.push_str(&format!("Staging cleanup failed: {cleanup}"));
                }
                Err(error) => error.push_str(&format!("; staging cleanup failed: {cleanup}")),
            }
        }
        result
    }

    async fn execute_worker_recipe(
        self: &Arc<Self>,
        plan: &WorkerRecipePlan,
        requests: &BTreeMap<(String, String), WorkerModelRequest>,
        license_accepted: bool,
        cancel: &CancellationToken,
        knowledge: Option<&KnowledgeRuntime>,
        progress: &mut RecipeProgress,
    ) -> Result<(), String> {
        use super::native_worker_package::WorkerBackendDependency;
        for runtime in &plan.runtimes {
            Self::check_recipe_cancel(cancel)?;
            if runtime.installed {
                continue;
            }
            let updates = self.observe_download();
            let id = match runtime.dependency {
                WorkerBackendDependency::CudaRuntime => {
                    self.start_cuda_runtime_install(runtime.revision).await?
                }
                WorkerBackendDependency::TensorRtRtx => {
                    self.start_tensorrt_runtime_install(runtime.revision, license_accepted)
                        .await?
                }
            };
            let status = self.wait_recipe_download(id, updates, cancel).await?;
            if !status.reused.unwrap_or(false) {
                progress.published.push(WorkerRecipePublication::Runtime(runtime.dependency));
            }
            progress.warnings.extend(status.warning);
        }
        for entry in &plan.entries {
            Self::check_recipe_cancel(cancel)?;
            let package = &entry.package;
            if !entry.installed {
                let status = self.run_worker_package_transfer(package.clone(), Some(entry.execution.backend), false, cancel).await?;
                if package.is_active(&self.worker_package_root()) && !status.reused.unwrap_or(false) {
                    progress.published.push(WorkerRecipePublication::Package(package.package_id.clone()));
                }
                progress.warnings.extend(status.warning);
            }
            for model in &entry.models {
                Self::check_recipe_cancel(cancel)?;
                let request = requests.get(&(package.package_id.clone(), model.id.clone())).ok_or("Missing reviewed model request")?;
                let actual = self.worker_weights_plan(request).await?;
                if actual.digest().map_err(|error| error.to_string())? != model.revision {
                    return Err("Verified archive model plan changed; review it again".into());
                }
                Self::check_recipe_cancel(cancel)?;
                if !model.installed {
                    let updates = self.observe_download();
                    let id = self.start_worker_weights_inner(request, None).await?;
                    let status = self.wait_recipe_download(id, updates, cancel).await?;
                    if package.is_active(&self.worker_package_root()) && !status.reused.unwrap_or(false) {
                        progress.published.push(WorkerRecipePublication::Model {
                            package_id: package.package_id.clone(), model_id: model.id.clone(),
                        });
                    }
                    progress.warnings.extend(status.warning);
                }
            }
        }
        if plan.selection.replace_archive.is_some() {
            Self::check_recipe_cancel(cancel)?;
            let warning = self.apply_worker_update(plan, requests, knowledge, cancel).await?;
            progress.published.push(WorkerRecipePublication::Update(plan.selection.package_id.clone()));
            progress.warnings.extend(warning);
        } else if let Some(settings) = &self.settings {
            // Every requested resource is now canonical. Preferences are a
            // separate transaction; a stale revision must not undo publication.
            let configured = async {
                Self::check_recipe_cancel(cancel)?;
                let expected = plan.settings_revision.ok_or("Profile changed during installation")?;
                settings.edit_at_revision::<NativeWorkerSettings>(expected, |settings| {
                    for entry in &plan.entries {
                        for model in &entry.models {
                            if settings.for_package(&entry.package.package_id).is_none_or(|models| !models.contains_key(&model.id)) {
                                settings.set(entry.package.package_id.clone(), model.id.clone(), entry.execution);
                            }
                        }
                    }
                }).map_err(|error| error.to_string())?;
                settings.flush().await.map_err(|error| error.to_string())
            }.await;
            if let Err(error) = configured {
                progress.warnings.push(format!("Resources installed; execution preferences could not be saved: {error}"));
            }
        }
        Ok(())
    }

    async fn apply_worker_update(&self, plan: &WorkerRecipePlan, requests: &BTreeMap<(String, String), WorkerModelRequest>, knowledge: Option<&KnowledgeRuntime>, cancel: &CancellationToken) -> Result<Option<String>, String> {
        let previous = self.update_source(&plan.selection).await?;
        let entry = plan.entries.first().ok_or("Missing updated worker")?;
        let root = self.worker_package_root();
        let old = InstalledWorkerResource::models_for_package(&root, &previous).map_err(|e| e.to_string())?;
        let next = InstalledWorkerResource::models_for_package(&root, &entry.package).map_err(|e| e.to_string())?;
        if old.len() != next.len() || old.iter().any(|old| !next.iter().any(|new| new.request.model_id == old.request.model_id && new.service == old.service)) {
            return Err("The new worker does not provide every installed resource and service".into());
        }
        if self.settings_revision()? != plan.settings_revision { return Err("Settings changed during update; review the update again".into()); }
        let observed = self.observe_catalog().await?;
        let (candidate_plan, metadata) = native_worker_package::catalog_plan(&root, entry.package.clone(), &observed.hardware, &self.stop).await.map_err(|e| e.to_string())?;
        if !candidate_plan.package_verified { return Err("Updated worker archive is not verified".into()); }
        for record in &next {
            let request = requests.get(&(entry.package.package_id.clone(), record.request.model_id.clone())).ok_or("Missing updated model request")?;
            if !record.request.local_artifacts.iter().map(|(key, artifact)| (key, &artifact.file)).eq(request.local_artifacts.iter().map(|(key, artifact)| (key, &artifact.file))) {
                return Err("Updated model inputs changed after review".into());
            }
            self.verify_resource(&metadata, record).await?;
        }
        self.publish_worker_update(&previous, &entry.package, &old, plan.settings_revision, knowledge, cancel).await
    }

    async fn publish_worker_update(
        &self,
        previous: &WorkerPackage,
        next: &WorkerPackage,
        old: &[InstalledWorkerResource],
        reviewed_revision: Option<u64>,
        knowledge: Option<&KnowledgeRuntime>,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, String> {
        let root = self.worker_package_root();
        let (_knowledge_transition, selected, mut knowledge_state, transitions, mut indexed) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("Installation cancelled".into()),
            _ = self.stop.cancelled() => return Err("Application is shutting down".into()),
            guards = async {
                let knowledge_transition = self.knowledge_transition.lock().await;
                let selected = self.settings.as_ref().map(|settings| settings.snapshot_all().map_err(|e| e.to_string())).transpose()?.and_then(|snapshot| snapshot.values.native_knowledge.0.clone());
                let knowledge_affected = selected.as_ref().is_some_and(|selection| selection.embedding.package_id == previous.package_id || selection.reranker.as_ref().is_some_and(|reranker| reranker.model.package_id == previous.package_id));
                let knowledge_state = if knowledge_affected {
                    Some(knowledge.ok_or("Knowledge runtime unavailable")?.transition().await)
                } else { None };
                if knowledge_state.as_ref().is_some_and(|state| state.selection != selected) {
                    return Err("Knowledge selection changed; review again".into());
                }
                let mut transitions = Vec::new();
                for service in [AiService::Tts, AiService::Asr, AiService::VoiceConversion] {
                    if old.iter().any(|entry| entry.service == Some(service)) {
                        transitions.push(self.registry.transition_gate(service).await);
                    }
                }
                let indexed = self.indexed_worker.lock().await;
                Ok::<_, String>((knowledge_transition, selected, knowledge_state, transitions, indexed))
            } => guards?,
        };
        // Waiting for inference/knowledge leases may outlast the review or its
        // cancellation. Do not disturb live consumers until this final check.
        if self.settings_revision()? != reviewed_revision { return Err("Settings changed during update; review the update again".into()); }
        Self::check_recipe_cancel(cancel)?;
        let mut stopped_speech = Vec::new();
        let mut knowledge_stopped = false;
        let result = async {
            if let Some(state) = knowledge_state.as_mut() {
                state.current = None;
                knowledge_stopped = true;
                self.stop_semantic_workers().await?;
            }
            if indexed.as_ref().is_some_and(|session| session.belongs_to(&previous.package_id)) && let Some(session) = indexed.take() {
                session.stop().await.map_err(|e| e.to_string())?;
            }
            for record in old {
                if let Some(service) = record.service {
                    let reference = InstalledWorkerReference { model_id: record.request.model_id.clone(), package_id: previous.package_id.clone() };
                    if let Some(kind) = Self::speech_kind_for(service)
                        && self.state.lock().await.indexed_speech.get(&kind).is_some_and(|session| session.check(&reference.model_id, &reference.package_id).is_ok())
                    {
                        stopped_speech.push((kind, reference.clone()));
                    }
                    self.stop_matching_worker(service, &reference).await?;
                }
            }
            if self.settings_revision()? != reviewed_revision { return Err("Settings changed during update; review the update again".into()); }
            Self::check_recipe_cancel(cancel)?;
            worker_store::replace(&root, previous, next).map_err(|e| e.to_string())
        }.await;
        let published = result.is_ok();
        let mut failures = result.err().into_iter().collect::<Vec<_>>();
        if published {
            if let Err(error) = worker_store::finish(&root, &previous.package_id) {
                failures.push(format!("staging cleanup failed: {error}"));
            }
        }
        drop(indexed);
        // Re-open only sessions actually retired by this cutover. Hold their
        // transition gates until restoration completes, so a stable model ID
        // cannot be claimed by an intervening start or a stale stop command.
        for (kind, reference) in &stopped_speech {
            if self.stop.is_cancelled() { break; }
            match self.should_resume_speech(*kind, reference, reviewed_revision) {
                Ok(false) => continue,
                Ok(true) => {
                    if let Err(error) = self.activate_indexed_speech(*kind, &reference.model_id, &reference.package_id).await {
                        failures.push(format!("{kind:?} worker reinitialization failed: {error}"));
                    }
                }
                Err(error) => failures.push(error),
            }
        }
        drop(transitions);
        if knowledge_stopped && let Some(state) = knowledge_state.as_mut() {
            match self.build_knowledge(knowledge.expect("affected knowledge runtime"), selected).await {
                Ok(runtime) => { state.current = Some(runtime); state.failure = None; }
                Err(error) => { state.failure = Some(error.clone()); failures.push(format!("knowledge initialization failed: {error}")); }
            }
        }
        if published || knowledge_stopped || !stopped_speech.is_empty() {
            self.installation.inventory_changed();
        }
        if published { Ok((!failures.is_empty()).then(|| failures.join("; "))) }
        else { Err(failures.join("; ")) }
    }

    fn speech_kind_for(service: AiService) -> Option<NativeSpeechKind> {
        match service {
            AiService::Tts => Some(NativeSpeechKind::Tts),
            AiService::Asr => Some(NativeSpeechKind::Asr),
            _ => None,
        }
    }

    fn should_resume_speech(&self, kind: NativeSpeechKind, reference: &InstalledWorkerReference, reviewed_revision: Option<u64>) -> Result<bool, String> {
        let Some(settings) = &self.settings else { return Ok(true); };
        let snapshot = settings.snapshot_all().map_err(|e| e.to_string())?;
        if Some(snapshot.revision) == reviewed_revision { return Ok(true); }
        let speech = &snapshot.values.speech;
        let (service, enabled) = match kind {
            NativeSpeechKind::Tts => (AiService::Tts, speech.tts.enabled && speech.tts.backend == crate::settings::TtsBackend::Local),
            NativeSpeechKind::Asr => (AiService::Asr, speech.asr.enabled),
        };
        Ok(enabled && speech.model_for(service).is_some_and(|model| model.model_id == reference.model_id && model.worker_id() == Some(&reference.package_id)))
    }

    async fn stop_matching_worker(&self, service: AiService, model: &InstalledWorkerReference) -> Result<(), String> {
        match service {
            AiService::Asr | AiService::Tts => {
                let kind = if service == AiService::Asr { NativeSpeechKind::Asr } else { NativeSpeechKind::Tts };
                let session = self.state.lock().await.indexed_speech.get(&kind).filter(|session| session.check(&model.model_id, &model.package_id).is_ok()).cloned();
                if let Some(session) = session {
                    let result = session.stop().await;
                    self.state.lock().await.indexed_speech.remove(&kind);
                    result?;
                }
            }
            AiService::VoiceConversion => {
                let mut slot = self.rvc.lock().await;
                if slot.as_ref().is_some_and(|session| {
                    let active = session.identity();
                    active.model_id == model.model_id && active.source_key() == Some(&model.package_id)
                }) && let Some(session) = slot.take() { session.stop().await?; }
            }
            _ => {}
        }
        Ok(())
    }

    pub async fn stop_service_worker(&self, service: AiService, model: &InstalledWorkerReference) -> Result<(), String> {
        let _transition = self.registry.transition_gate(service).await;
        self.stop_matching_worker(service, model).await
    }

    fn check_recipe_cancel(cancel: &CancellationToken) -> Result<(), String> {
        if cancel.is_cancelled() { Err("Installation cancelled".into()) } else { Ok(()) }
    }

    async fn wait_recipe_download(
        &self,
        id: Uuid,
        mut updates: watch::Receiver<NativeDownloadStatus>,
        cancel: &CancellationToken,
    ) -> Result<NativeDownloadStatus, String> {
        let mut cancellation_sent = false;
        loop {
            if cancel.is_cancelled() && !cancellation_sent {
                self.cancel_download_if(Some(id)).await;
                cancellation_sent = true;
            }
            if let Some(status) = self.download_operation(id).await {
                match status.succeeded {
                    Some(true) => return Ok(status),
                    Some(false) if status.failure_code == Some("cancelled") => return Err("Installation cancelled".into()),
                    Some(false) => {
                        return Err(format!(
                            "Installation failed: {}",
                            status.failure_code.unwrap_or("install_failed")
                        ));
                    }
                    None => {}
                }
            }
            tokio::select! {
                _ = cancel.cancelled(), if !cancellation_sent => {},
                _ = self.stop.cancelled() => return Err("Application is shutting down".into()),
                changed = updates.changed() => changed.map_err(|error| error.to_string())?,
            }
        }
    }

    pub async fn discover_recipe_rvc(
        self: &Arc<Self>, selection: WorkerRecipeSelection, revision: &str, cancel: &CancellationToken,
    ) -> Result<WorkerRecipePlan, String> {
        let mut transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        Self::check_recipe_cancel(cancel)?;
        let review_id = transaction.reviewed_id(&selection, revision)?;
        let (mut plan, _) = self.review_worker_recipe(selection).await?;
        plan.review_id = review_id;
        Self::check_recipe_cancel(cancel)?;
        if plan.revision()? != revision { return Err("Installation plan changed; review it again".into()); }
        let package = plan.pending_rvc.ok_or("RVC discovery is not required")?;
        let result = async {
            self.run_worker_package_transfer(package.clone(), None, true, cancel).await?;
            Self::check_recipe_cancel(cancel)?;
            self.preview_worker_recipe_locked(&mut transaction, plan.selection).await
        }.await;
        if result.is_err() {
            worker_store::discard_discovery(&self.worker_package_root(), &package).map_err(|e| e.to_string())?;
            worker_store::prune_empty_stage(&self.worker_package_root(), &package.package_id);
        }
        result
    }

    pub async fn install_worker_recipe(
        self: &Arc<Self>, package_id: &str, archive_sha256: &str, backend: Option<NativeBackend>,
    ) -> Result<bool, String> {
        self.install_worker_package(package_id, archive_sha256, backend).await
    }

    pub async fn install_worker_package(
        self: &Arc<Self>, package_id: &str, archive_sha256: &str, backend: Option<NativeBackend>,
    ) -> Result<bool, String> {
        self.install_worker_package_cancellable(package_id, archive_sha256, backend, &CancellationToken::new()).await
    }

    pub async fn install_worker_package_cancellable(
        self: &Arc<Self>, package_id: &str, archive_sha256: &str, backend: Option<NativeBackend>, cancel: &CancellationToken,
    ) -> Result<bool, String> {
        let _transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        Self::check_recipe_cancel(cancel)?;
        let package = self.resolve_worker_package(package_id, archive_sha256).await?;
        if worker_store::active_package(&self.worker_package_root(), &package.package_id).map_err(|e| e.to_string())?.is_some_and(|active| active != package) {
            return Err("A worker update requires an explicit replacement review".into());
        }
        let result = self.run_worker_package_transfer(package.clone(), backend, false, cancel).await;
        worker_store::prune_empty_stage(&self.worker_package_root(), &package.package_id);
        result.map(|status| {
            if let Some(warning) = status.warning { tracing::warn!(%warning, "worker installation finalization warning"); }
            status.reused.unwrap_or(false)
        })
    }

    pub async fn discard_worker_recipe_stage(&self, review_id: Uuid) -> Result<(), String> {
        let mut transaction = self.worker_transaction.try_lock().map_err(|_| "Worker installation is busy")?;
        transaction.discard_review(&self.worker_package_root(), review_id)
    }

    async fn run_worker_package_transfer(
        self: &Arc<Self>, package: WorkerPackage, backend: Option<NativeBackend>, discovery: bool, cancel: &CancellationToken,
    ) -> Result<NativeDownloadStatus, String> {
        Self::check_recipe_cancel(cancel)?;
        let root = self.worker_package_root();
        ensure_storage(&root)?;
        let updates = self.observe_download();
        let id = {
            let mut state = self.state.lock().await;
            Self::check_recipe_cancel(cancel)?;
            if self.stop.is_cancelled() || state.download.is_some() {
                return Err("Native download is busy or the application is shutting down".into());
            }
            let permit = self.installation.begin_vendor(InstallationTarget {
                kind: InstallComponentKind::Package, service: None,
                module_id: package.package_id.replace('.', "_"), revision: package.archive.sha256.clone(),
                component: if discovery { "worker-discovery" } else { "native-worker" }.into(),
            }).map_err(|e| e.to_string())?;
            let (events, receiver) = mpsc::unbounded_channel();
            let control = NativeDownloadControl { id: permit.operation(), cancellation: permit.cancellation().clone(), events };
            let operation = NativeDownloadOperation::spawn(control, move |cancel, progress| async move {
                let reused_package = if discovery {
                    native_worker_package::cache_archive(&root, &package, &cancel, &progress).await?
                } else {
                    native_worker_package::install(&root, &package, backend, &cancel, &progress).await?
                };
                Ok(super::native_package_install::NativePackageInstallResult {
                    model_id: package.package_id, manifest_sha256: super::native_registry::parse_sha256(&package.archive.sha256)?,
                    reused_package, new_runtime_files: 0,
                })
            }).with_publication_boundary();
            self.track_download(&mut state, permit, operation, receiver)
        };
        self.wait_recipe_download(id, updates, cancel).await
    }

    pub fn new(root: PathBuf) -> Arc<Self> {
        let installation = InstallationOwner::new(root.join("AIData"));
        Self::with_registry_and_installation(root, ServiceWorkerRegistry::new(), installation)
    }

    pub fn with_registry(root: PathBuf, registry: Arc<ServiceWorkerRegistry>) -> Arc<Self> {
        let installation = InstallationOwner::new(root.join("AIData"));
        Self::with_registry_and_installation(root, registry, installation)
    }

    pub fn with_registry_and_installation(
        root: PathBuf,
        registry: Arc<ServiceWorkerRegistry>,
        installation: Arc<InstallationOwner>,
    ) -> Arc<Self> {
        Self::with_profile_settings(root, registry, installation, None)
    }

    pub(crate) fn with_profile_settings(
        root: PathBuf,
        registry: Arc<ServiceWorkerRegistry>,
        installation: Arc<InstallationOwner>,
        settings: Option<Arc<SettingsOwner>>,
    ) -> Arc<Self> {
        let (download_status, _) = watch::channel(NativeDownloadStatus::default());
        Arc::new(Self {
            root: root.clone(),
            state: Mutex::new(NativeState {
                workflow: None,
                download: None,
                installation: None,
                recent_downloads: VecDeque::new(),
                claims: HashMap::new(),
                indexed_speech: HashMap::new(),
                indexed_semantic: HashMap::new(),
            }),
            indexed_worker: Mutex::new(None),
            rvc: Mutex::new(None),
            knowledge_transition: Mutex::new(()),
            worker_transaction: Arc::new(Mutex::new(WorkerTransaction::default())),
            stop: CancellationToken::new(),
            registry,
            installation,
            download_status,
            vendor: Arc::new(VendorReleaseCatalog::default()),
            worker_index: std::sync::RwLock::new(
                worker_store::recover(&root.join("AIData/WorkerPackages")).and_then(|_| native_worker_package::bundled_index()).map_err(|error| error.to_string()),
            ),
            settings,
        })
    }

    pub fn download_snapshot(&self) -> NativeDownloadStatus {
        self.download_status.borrow().clone()
    }

    pub(crate) async fn download_operation(&self, id: Uuid) -> Option<NativeDownloadStatus> {
        let state = self.state.lock().await;
        let current = self.download_snapshot();
        if current.operation_id == Some(id) {
            return Some(current);
        }
        state
            .recent_downloads
            .iter()
            .find(|status| status.operation_id == Some(id))
            .cloned()
    }

    pub fn observe_inventory(&self) -> watch::Receiver<u64> {
        self.installation.observe_inventory()
    }

    pub fn observe_download(&self) -> watch::Receiver<NativeDownloadStatus> {
        self.download_status.subscribe()
    }

    pub async fn snapshot(&self) -> Result<NativeWorkflowSnapshot, String> {
        let state = self.state.lock().await;
        Self::runtime_snapshot(&state)
    }

    fn runtime_snapshot(state: &NativeState) -> Result<NativeWorkflowSnapshot, String> {
        let mut snapshot = match &state.workflow {
            Some(workflow) => workflow.snapshot().map_err(|error| error.to_string()),
            None => Ok(empty_snapshot()),
        }?;
        snapshot.service_workers.extend(
            state
                .indexed_speech
                .iter()
                .map(|(&service, worker)| worker.snapshot(service)),
        );
        Ok(snapshot)
    }

    pub async fn refresh(&self) -> Result<NativeWorkflowSnapshot, String> {
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        if state.workflow.is_none() {
            state.workflow = open_workflow(&self.root, Arc::clone(&self.vendor))?;
        }
        Self::runtime_snapshot(&state)
    }

    pub fn authorized_releases(&self) -> Result<Vec<NativeAuthorizedRelease>, String> {
        let mut authorized = match trust(&self.root)?.available_releases() {
            Ok(authorized) => authorized,
            Err(NativeTrustError::NotAuthorized) => Vec::new(),
            Err(error) => return Err(error.to_string()),
        };
        for release in self.vendor.releases() {
            if !authorized.iter().any(|item| {
                item.model_id == release.model_id() && item.manifest_sha256 == release.digest()
            }) {
                authorized.push(NativeAuthorizedRelease {
                    model_id: release.model_id().to_owned(),
                    manifest_sha256: release.digest(),
                    publisher_id: native_vendor_release::PUBLISHER.into(),
                    vendor: Some(release.metadata()),
                });
            }
        }
        Ok(authorized)
    }

    pub async fn refresh_releases(&self) -> Result<(), String> {
        self.vendor
            .refresh(&self.stop)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn cleanup_runtime(&self) -> Result<usize, String> {
        let state = self.state.lock().await;
        if self.stop.is_cancelled() || state.download.is_some() {
            return Err("Очистка недоступна во время установки или завершения работы".into());
        }
        let store = NativeRevisionStore::new(
            self.root.join("AIData/NativeModels/revisions"),
            self.root.join("AIData/NativeRuntime"),
        );
        tokio::task::spawn_blocking(move || store.maintain_runtime())
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())
    }

    pub async fn preview_download(
        &self,
        request: &NativeDownloadSelection,
    ) -> Result<NativeInstallPlan, String> {
        let manifest_sha256 = super::native_registry::parse_sha256(&request.manifest_sha256)
            .map_err(|e| e.to_string())?;
        if let Some(release) = self.vendor.find(&request.model_id, &manifest_sha256) {
            return release
                .preview(request.backend)
                .map_err(|error| error.to_string());
        }
        let origin = native_download_origin()?;
        let transfer = NativeHttpsPackageTransfer::new(Duration::from_secs(15))
            .map_err(|error| error.to_string())?;
        transfer
            .preview(
                &trust(&self.root)?,
                NativeHttpsPackageRequest {
                    model_id: &request.model_id,
                    manifest_sha256,
                    backend: request.backend,
                    origin: &origin,
                },
                &self.stop,
            )
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn select(
        &self,
        model_id: &str,
        manifest_sha256: &str,
        backend: NativeBackend,
    ) -> Result<(), String> {
        let state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        state
            .workflow
            .as_ref()
            .ok_or("Нативная ревизия недоступна")?
            .select_trusted(model_id, manifest_sha256, backend)
            .map_err(|error| error.to_string())
    }

    pub async fn activate(&self, model_id: &str) -> Result<NativeModelSnapshot, String> {
        let services = {
            let state = self.state.lock().await;
            if self.stop.is_cancelled() {
                return Err("Приложение завершает работу".into());
            }
            state
                .workflow
                .as_ref()
                .ok_or("Нативная ревизия недоступна")?
                .selected_speech_services(model_id)
                .map_err(|e| e.to_string())?
        };
        let _tts_gate = if services == [NativeSpeechKind::Tts] {
            Some(self.registry.transition_gate(super::AiService::Tts).await)
        } else {
            None
        };
        let _asr_gate = if services == [NativeSpeechKind::Asr] {
            Some(self.registry.transition_gate(super::AiService::Asr).await)
        } else {
            None
        };
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        match services.as_slice() {
            [] => state
                .workflow
                .as_mut()
                .ok_or("Нативная ревизия недоступна")?
                .activate_selected(model_id, Duration::from_secs(30))
                .await
                .map_err(|e| e.to_string()),
            [service] => {
                let service = *service;
                drop(state);
                self.activate_speech(service, model_id, None).await
            }
            _ => Err(
                "Для модели с несколькими сервисами необходима привязка к конкретному сервису"
                    .into(),
            ),
        }
    }

    async fn activate_speech(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        expected_revision: Option<[u8; 32]>,
    ) -> Result<NativeModelSnapshot, String> {
        let service_id = match service {
            NativeSpeechKind::Tts => super::AiService::Tts,
            NativeSpeechKind::Asr => super::AiService::Asr,
        };
        let (prepared, choice) = {
            let state = self.state.lock().await;
            if self.stop.is_cancelled() {
                return Err("Приложение завершает работу".into());
            }
            let workflow = state
                .workflow
                .as_ref()
                .ok_or("Нативная ревизия недоступна")?;
            let prepared = workflow
                .prepare_for_service(service, model_id, Duration::from_secs(30))
                .map_err(|e| e.to_string())?;
            let choice = prepared.choice();
            if expected_revision.is_some_and(|digest| choice.manifest_sha256 != digest) {
                return Err("Выбранная ревизия изменилась до запуска worker".into());
            }
            (prepared, choice)
        };
        let model = crate::settings::SpeechModelReference::rust(
            model_id,
            choice
                .manifest_sha256
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
        );
        let claim = self
            .registry
            .claim(ServiceModel {
                service: service_id,
                model: model.into(),
            })
            .map_err(|e| e.to_string())?;
        let (session, snapshot) = prepared.start().await.map_err(|e| e.to_string())?;
        let mut state = self.state.lock().await;
        if state.workflow.is_none() {
            session.deactivate().await.map_err(|e| e.to_string())?;
            return Err("Нативная ревизия недоступна".into());
        }
        if let Err(error) = state
            .workflow
            .as_mut()
            .unwrap()
            .install_active_speech(Arc::clone(&session))
        {
            session.deactivate().await.map_err(|e| e.to_string())?;
            return Err(error.to_string());
        }
        state.claims.insert(service, claim);
        Ok(snapshot)
    }

    pub async fn activate_generic_exact(
        &self,
        model_id: &str,
        revision: &str,
    ) -> Result<NativeModelSnapshot, String> {
        let digest =
            super::native_registry::parse_sha256(revision).map_err(|error| error.to_string())?;
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        state
            .workflow
            .as_mut()
            .ok_or("Нативная ревизия недоступна")?
            .activate_generic_exact(model_id, digest, Duration::from_secs(30))
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn deactivate_generic_exact(
        &self,
        model_id: &str,
        revision: &str,
    ) -> Result<(), String> {
        let digest =
            super::native_registry::parse_sha256(revision).map_err(|error| error.to_string())?;
        let mut state = self.state.lock().await;
        state
            .workflow
            .as_mut()
            .ok_or("Нативная сессия недоступна")?
            .deactivate_generic_exact(model_id, digest)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn activate_for_service(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
    ) -> Result<NativeModelSnapshot, String> {
        self.activate_for_service_pinned(service, model_id, None)
            .await
    }

    pub async fn activate_exact_for_service(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        revision: &str,
    ) -> Result<NativeModelSnapshot, String> {
        if !is_manifest_key(revision) {
            let service_id = match service {
                NativeSpeechKind::Tts => AiService::Tts,
                NativeSpeechKind::Asr => AiService::Asr,
            };
            let _transition = self.registry.transition_gate(service_id).await;
            return self.activate_indexed_speech(service, model_id, revision).await;
        }
        let digest = super::native_registry::parse_sha256(revision).map_err(|e| e.to_string())?;
        self.activate_for_service_pinned(service, model_id, Some(digest)).await
    }

    /// Caller holds the corresponding service transition gate.
    async fn activate_indexed_speech(&self, service: NativeSpeechKind, model_id: &str, package_id: &str) -> Result<NativeModelSnapshot, String> {
        if self.stop.is_cancelled() { return Err("Application is shutting down".into()); }
        let service_id = match service { NativeSpeechKind::Tts => AiService::Tts, NativeSpeechKind::Asr => AiService::Asr };
        let prepared = self.prepare_indexed_speech(service, model_id, package_id).await?.ok_or("Selected publisher worker is missing")?;
        let digest = prepared.model.content_digest().map_err(|e| e.to_string())?;
        let claim = self.registry.claim(ServiceModel {
            service: service_id,
            model: crate::settings::SpeechModelReference::rust(model_id, package_id).into(),
        }).map_err(|error| error.to_string())?;
        let (worker, snapshot) = tokio::time::timeout(
            INDEXED_WORKER_START_DEADLINE,
            self.launch_prepared_worker(prepared.model, &prepared.request, prepared.execution.backend, prepared.execution.gpu_luid.as_deref(), None),
        ).await.map_err(|_| "Indexed speech worker setup exceeded its deadline")??;
        let choice = NativeRevisionChoice { model_id: model_id.into(), manifest_sha256: digest, backend: prepared.execution.backend };
        let active = IndexedSpeechSession::new(worker, choice, prepared.request.package_id, claim);
        self.state.lock().await.indexed_speech.insert(service, Arc::new(active));
        Ok(snapshot)
    }

    pub(crate) async fn validate_speech_selection(
        &self,
        service: AiService,
        model: &crate::settings::SpeechModelReference,
    ) -> Result<(), String> {
        let kind = match service {
            AiService::Tts => NativeSpeechKind::Tts,
            AiService::Asr => NativeSpeechKind::Asr,
            _ => return Err("Not a speech service".into()),
        };
        let revision = model.source_key()
            .ok_or("Exact model revision required")?;
        if model.implementation != WorkerImplementation::Rust {
            return Err("Expected a Rust speech model".into());
        }
        self.validate_service_selection(kind, &model.model_id, revision)
            .await
    }

    pub(crate) async fn speech_selection_suggestion(
        &self,
        service: AiService,
        model: &crate::settings::SpeechModelReference,
    ) -> Result<Option<(String, WorkerExecutionPreference)>, String> {
        let kind = match service {
            AiService::Tts => NativeSpeechKind::Tts,
            AiService::Asr => NativeSpeechKind::Asr,
            _ => return Err("Not a speech service".into()),
        };
        let revision = model.source_key()
            .ok_or("Exact model revision required")?;
        let Some(record) = self.indexed_speech_record(kind, &model.model_id, revision)? else {
            self.validate_speech_selection(service, model).await?;
            return Ok(None);
        };
        let (plan, _) = self.verified_registered_worker(&record).await?;
        if let Some(execution) = plan.saved_execution.get(&record.request.model_id) {
            if plan.execution_facts(Some(execution)) != (true, true) {
                return Err("Saved backend or required runtime is unavailable; configure the model in AI Hub".into());
            }
            return Ok(None);
        }
        let (choice, _) = plan
            .suggested_speech_execution()
            .ok_or("No usable backend for this speech model")?;
        Ok(Some((record.package.package_id, choice)))
    }

    fn voice_requirements_of(
        &self,
        model: &crate::settings::SpeechModelReference,
        enabled: bool,
    ) -> Result<super::voice_set::VoiceRequirements, String> {
        if model.implementation != WorkerImplementation::Rust {
            return Err("RVC requires an installed publisher TTS resource".into());
        }
        let revision = model.source_key()
            .ok_or("Exact model revision required")?;
        let record =
            InstalledWorkerResource::read(&self.worker_package_root(), revision, &model.model_id)
                .map_err(|error| error.to_string())?
                .ok_or("TTS resource not installed")?;
        if record.service != Some(AiService::Tts)
            || record.request.model_id != model.model_id
            || !record.package.is_official()
        {
            return Err("Resource does not identify a supported native TTS".into());
        }
        super::voice_set::VoiceRequirements::for_package(&record.package.package_id, enabled)
            .ok_or("TTS does not support VoiceSet conversion".into())
    }

    pub(crate) fn validate_tts_conversion(
        &self,
        model: &crate::settings::SpeechModelReference,
        enabled: bool,
    ) -> Result<(), String> {
        self.voice_requirements_of(model, enabled).map(|_| ())
    }

    pub(crate) async fn prepare_tts_conversion(
        &self,
        model: &crate::settings::SpeechModelReference,
        enabled: bool,
    ) -> Result<(), String> {
        self.validate_tts_conversion(model, enabled)?;
        if enabled {
            self.ensure_rvc_selection(None).await?;
        }
        Ok(())
    }

    async fn prepare_indexed_speech(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        revision: &str,
    ) -> Result<Option<PreparedIndexedWorker>, String> {
        match self.indexed_speech_record(service, model_id, revision)? {
            Some(record) => self.prepare_registered_worker(record).await.map(Some),
            None => Ok(None),
        }
    }

    fn indexed_speech_record(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        revision: &str,
    ) -> Result<Option<InstalledWorkerResource>, String> {
        if is_manifest_key(revision) { return Ok(None); }
        let root = self.worker_package_root();
        let record = InstalledWorkerResource::read(&root, revision, model_id).map_err(|error| error.to_string())?.ok_or("Selected worker resource is not installed")?;
        if record.speech_kind() != Some(service) || record.request.model_id != model_id {
            return Err("Installed worker resource does not match the speech selection".into());
        }
        Ok(Some(record))
    }

    async fn verified_registered_worker(
        &self,
        record: &InstalledWorkerResource,
    ) -> Result<(WorkerPackagePlan, IndexedWorkerModel), String> {
        if !record.package.is_official() {
            return Err("Unsupported worker family; use an external API for custom engines".into());
        }
        let packages = self.worker_package_root();
        if !record.package.has_retained_archive(&packages) {
            return Err(
                "Reinstall the exact worker package in AI Hub before using this model".into(),
            );
        }
        let observed = self.observe_catalog().await?;
        let (mut plan, metadata) = native_worker_package::catalog_plan(
            &packages,
            record.package.clone(),
            &observed.hardware,
            &self.stop,
        )
        .await
        .map_err(|error| error.to_string())?;
        observed.populate_execution(&mut plan);
        if !plan.package_verified {
            return Err("Installed worker package failed verification".into());
        }
        let model = self.verify_resource(&metadata, record).await?;
        Ok((plan, model))
    }

    async fn prepare_registered_worker(
        &self,
        mut record: InstalledWorkerResource,
    ) -> Result<PreparedIndexedWorker, String> {
        let (plan, model) = self.verified_registered_worker(&record).await?;
        let execution = plan
            .saved_execution
            .get(&record.request.model_id)
            .cloned()
            .ok_or("Save a backend and optional GPU for this model in AI Hub")?;
        let (execution_configured, dependencies_ready) = plan.execution_facts(Some(&execution));
        if !execution_configured {
            return Err("Saved backend or physical GPU is unavailable for this model".into());
        }
        if !dependencies_ready {
            return Err("Selected backend dependencies are unavailable".into());
        }
        if execution.backend == NativeBackend::Trt {
            record.request.tensorrt = plan.tensorrt;
        }
        Ok(PreparedIndexedWorker {
            model,
            request: record.request,
            execution,
        })
    }

    async fn prepare_rvc(
        &self,
        reference: &InstalledWorkerReference,
    ) -> Result<PreparedIndexedWorker, String> {
        let record = InstalledWorkerResource::read(
            &self.worker_package_root(),
            &reference.package_id,
            &reference.model_id,
        )
        .map_err(|error| error.to_string())?
        .ok_or("RVC engine is not installed")?;
        if record.request.model_id != reference.model_id
            || record.service != Some(AiService::VoiceConversion)
            || record.package.package_id != "rvc-v2"
        {
            return Err("Receipt does not identify an installed RVC engine".into());
        }
        self.prepare_registered_worker(record).await
    }

    pub(crate) async fn ensure_rvc_selection(
        &self,
        requested: Option<&InstalledWorkerReference>,
    ) -> Result<InstalledWorkerReference, String> {
        let settings = self
            .settings
            .as_ref()
            .ok_or("RVC requires profile settings")?;
        let observed = self.observe_catalog().await?;
        let previous = observed
            .settings
            .as_ref()
            .and_then(|values| values.speech.rvc_model.clone());
        let (reference, suggestion) = self.rvc_selection_candidate(&observed, requested).await?;
        if previous.as_ref() != Some(&reference) || suggestion.is_some() {
            settings
                .commit_rvc_selection(previous, reference.clone(), suggestion)
                .map_err(|error| error.to_string())?;
        }
        settings.flush().await.map_err(|error| error.to_string())?;
        Ok(reference)
    }

    async fn rvc_selection_candidate(
        &self,
        observed: &CatalogObservation,
        requested: Option<&InstalledWorkerReference>,
    ) -> Result<(InstalledWorkerReference, Option<WorkerExecutionPreference>), String> {
        let previous = observed.settings.as_ref().and_then(|values| values.speech.rvc_model.as_ref());
        let mut candidates = Vec::new();
        for plan in self.rvc_plans(observed).await? {
            for receipt in &plan.service_installations {
                if receipt.service != AiService::VoiceConversion {
                    continue;
                }
                let Some(model) = plan
                    .models
                    .iter()
                    .find(|model| model.model_id == receipt.model_id)
                else {
                    continue;
                };
                if !plan.receipt_readiness(model, receipt).selectable {
                    continue;
                }
                let reference = InstalledWorkerReference {
                    model_id: receipt.model_id.clone(),
                    package_id: receipt.package_id.clone(),
                };
                if requested.is_some_and(|requested| requested != &reference) {
                    continue;
                }
                let suggestion = if plan.saved_execution.contains_key(&receipt.model_id) {
                    None
                } else {
                    plan.suggested_speech_execution().map(|(choice, _)| choice)
                };
                candidates.push((reference, suggestion));
            }
        }
        candidates.sort_by_key(|(reference, _)| {
            (
                previous != Some(reference),
                reference.model_id.clone(),
                reference.package_id.clone(),
            )
        });
        candidates.into_iter().next().ok_or_else(||
            "Install RVC v2 with HuBERT and RMVPE in AI Hub and configure an available backend".into()
        )
    }

    pub(crate) async fn prepare_tts_dependencies(
        &self,
        model: &crate::settings::SpeechModelReference,
    ) -> Result<(), String> {
        let enabled = self
            .settings
            .as_ref()
            .and_then(|settings| settings.snapshot_all().ok())
            .is_some_and(|snapshot| snapshot.values.speech.rvc_enabled_for(model));
        let revision = model.source_key()
            .ok_or("Exact model revision required")?;
        if self
            .indexed_speech_record(NativeSpeechKind::Tts, &model.model_id, revision)?
            .is_none()
        {
            return if enabled {
                Err("RVC requires an indexed native TTS installation".into())
            } else {
                Ok(())
            };
        }
        if self.voice_requirements_of(model, enabled)?.rvc {
            self.ensure_rvc_selection(None).await?;
        }
        Ok(())
    }

    pub(crate) async fn validate_voice_set(
        &self,
        reference: &super::voice_set::VoiceSetReference,
    ) -> Result<(), String> {
        let root = self.root.join("AIData/VoiceSets");
        let reference = reference.clone();
        tokio::task::spawn_blocking(move || {
            super::voice_set::VoiceSet::open(&root, &reference)
                .map(|_| ())
                .map_err(|error| error.to_string())
        })
        .await
        .map_err(|error| error.to_string())?
    }

    fn current_rvc_settings(
        &self,
    ) -> Result<
        (
            crate::settings::SpeechModelReference,
            super::voice_set::VoiceSetReference,
            InstalledWorkerReference,
            WorkerExecutionPreference,
        ),
        String,
    > {
        use crate::settings::TtsBackend;
        let snapshot = self
            .settings
            .as_ref()
            .ok_or("RVC requires profile settings")?
            .snapshot_all()
            .map_err(|error| error.to_string())?;
        let speech = &snapshot.values.speech;
        if !speech.tts.enabled
            || speech.tts.backend != TtsBackend::Local
            || !self.voice_requirements_for(speech)?.rvc
        {
            return Err("RVC is not enabled for the selected TTS".into());
        }
        let model = speech.tts_model.clone().ok_or("TTS is not selected")?;
        let voice_set = speech.voice_set.clone().ok_or("VoiceSet is not selected")?;
        let rvc = speech
            .rvc_model
            .clone()
            .ok_or("RVC engine is not selected")?;
        let execution = snapshot
            .values
            .native_workers
            .for_package("rvc-v2")
            .and_then(|models| models.get(&rvc.model_id))
            .copied()
            .ok_or("Configure RVC backend and GPU in AI Hub")?;
        Ok((model, voice_set, rvc, execution))
    }

    fn current_rvc_execution(
        &self,
        context: &super::native_worker_rvc::TtsExtensionContext,
    ) -> Result<WorkerExecutionPreference, String> {
        let (source, voice_set, rvc, execution) = self.current_rvc_settings()?;
        if source != context.source
            || voice_set != context.voice_set
            || rvc != context.model
            || !self.registry.active(AiService::Tts).is_ok_and(|active| {
                active.is_some_and(|active| active.model == source.clone().into())
            })
        {
            return Err("Speech selection changed before voice conversion".into());
        }
        Ok(execution)
    }

    pub(super) async fn reconcile_rvc(&self) {
        // A busy conversion owns the gate until its correlated IPC exchange finishes.
        // The next settings update or liveness tick will reconcile it.
        let Ok(slot) = self.rvc.try_lock() else {
            return;
        };
        if slot.is_none() {
            return;
        }
        drop(slot);
        let _transition = self
            .registry
            .transition_gate(AiService::VoiceConversion)
            .await;
        let mut slot = self.rvc.lock().await;
        let desired = self.current_rvc_settings();
        let keep = slot.as_mut().is_some_and(|session| {
            desired.as_ref().is_ok_and(|(source, _, rvc, execution)| {
                self.registry.active(AiService::Tts).is_ok_and(|active| {
                    active.is_some_and(|active| active.model == source.clone().into())
                }) && session.matches(rvc, *execution)
                    && session.poll_ready()
            })
        });
        if !keep
            && let Some(session) = slot.take()
            && let Err(error) = session.stop().await
        {
            tracing::warn!(%error, "unused RVC session shutdown failed");
        }
    }

    pub(super) async fn convert_rvc(
        &self,
        input: crate::voice::AudioArtifact,
        context: super::native_worker_rvc::TtsExtensionContext,
    ) -> Result<crate::voice::AudioArtifact, String> {
        let _transition = self
            .registry
            .transition_gate(AiService::VoiceConversion)
            .await;
        if self.stop.is_cancelled() {
            return Err("Application is shutting down".into());
        }
        let mut slot = self.rvc.lock().await;
        let execution = self.current_rvc_execution(&context)?;
        if slot.as_mut().is_some_and(|session| {
            !session.matches(&context.model, execution) || !session.poll_ready()
        }) {
            slot.take().unwrap().stop().await?;
        }
        if slot
            .as_ref()
            .is_none_or(|session| !session.uses_voice(&context.voice))
        {
            let voice = context.voice.clone();
            tokio::task::spawn_blocking(move || voice.verify().map_err(|error| error.to_string()))
                .await
                .map_err(|error| error.to_string())??;
        }
        if slot.is_none() {
            let prepared = self.prepare_rvc(&context.model).await?;
            if self.current_rvc_execution(&context)? != execution {
                return Err("RVC execution selection changed during preparation".into());
            }
            let claim = self
                .registry
                .claim(ServiceModel {
                    service: AiService::VoiceConversion,
                    model: AiModelIdentity {
                        model_id: context.model.model_id.clone(),
                        implementation: WorkerImplementation::Rust,
                        source: Some(NativeModelSource::from_key(&context.model.package_id)),
                    },
                })
                .map_err(|error| error.to_string())?;
            let (worker, _) = tokio::time::timeout(
                INDEXED_WORKER_START_DEADLINE,
                self.launch_prepared_worker(
                    prepared.model,
                    &prepared.request,
                    prepared.execution.backend,
                    prepared.execution.gpu_luid.as_deref(),
                    Some(&context.voice),
                ),
            )
            .await
            .map_err(|_| "RVC worker setup exceeded its deadline")??;
            *slot = Some(super::native_worker_rvc::RvcSession::new(
                worker,
                context.model.clone(),
                execution,
                context.voice.clone(),
                claim,
            ));
        }
        let result = if self
            .current_rvc_execution(&context)
            .is_ok_and(|current| current == execution)
        {
            let session = slot.as_mut().expect("RVC session initialized");
            tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err("Application is shutting down".into()),
                result = session.convert(input, context.voice, context.pitch) => result,
            }
        } else {
            Err("Speech or RVC execution changed during preparation".into())
        };
        if result.is_err()
            && let Some(session) = slot.take()
        {
            // Never leave an uncertain voice or a partially consumed IPC response active.
            if let Err(error) = session.abort().await {
                tracing::warn!(%error, "RVC cleanup failed");
            }
        }
        result
    }

    async fn prepare_semantic(
        &self,
        reference: &InstalledWorkerReference,
        service: AiService,
    ) -> Result<PreparedIndexedWorker, String> {
        let record = InstalledWorkerResource::read(
            &self.worker_package_root(),
            &reference.package_id,
            &reference.model_id,
        )
        .map_err(|error| error.to_string())?
        .ok_or("Semantic worker is not installed")?;
        if record.request.model_id != reference.model_id
            || record.service != Some(service)
            || record.package.package_id != "semantic"
        {
            return Err("Installed worker does not match the selected semantic service".into());
        }
        let prepared = self.prepare_registered_worker(record).await?;
        let expected = match service {
            AiService::Embedding => "embedding",
            AiService::Reranker => "reranker",
            _ => unreachable!("semantic service"),
        };
        if prepared.model.service.as_deref() != Some(expected) {
            return Err("Published model does not support the selected semantic service".into());
        }
        Ok(prepared)
    }

    pub(crate) async fn validate_knowledge_selection(
        &self,
        selection: &NativeKnowledgeSelection,
    ) -> Result<(), String> {
        self.prepare_semantic(&selection.embedding, AiService::Embedding)
            .await?;
        if let Some(reranker) = &selection.reranker {
            self.prepare_semantic(&reranker.model, AiService::Reranker)
                .await?;
        }
        Ok(())
    }

    async fn start_semantic(
        &self,
        reference: &InstalledWorkerReference,
        service: AiService,
    ) -> Result<(ServiceModel, NativeBackend, String, Arc<IndexedSemanticWorker>), EmbeddingError> {
        let prepared = self
            .prepare_semantic(reference, service)
            .await
            .map_err(EmbeddingError::Configuration)?;
        let backend = prepared.execution.backend;
        let content = prepared.model.content_digest().map_err(|e| EmbeddingError::Configuration(e.to_string()))?.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let model = ServiceModel {
            service,
            model: AiModelIdentity {
                model_id: reference.model_id.clone(),
                implementation: WorkerImplementation::Rust,
                source: Some(NativeModelSource::from_key(&reference.package_id)),
            },
        };
        let _transition = self.registry.transition_gate(service).await;
        let claim = self
            .registry
            .claim(model.clone())
            .map_err(|error| EmbeddingError::Transport(error.to_string()))?;
        let (worker, _) = tokio::time::timeout(
            INDEXED_WORKER_START_DEADLINE,
            self.launch_prepared_worker(
                prepared.model,
                &prepared.request,
                backend,
                prepared.execution.gpu_luid.as_deref(),
                None,
            ),
        )
        .await
        .map_err(|_| {
            EmbeddingError::Transport("Semantic worker setup exceeded its deadline".into())
        })?
        .map_err(EmbeddingError::Transport)?;
        Ok((
            model.clone(),
            backend,
            content,
            Arc::new(IndexedSemanticWorker::new(worker, model, claim)),
        ))
    }

    async fn stop_semantic_workers(&self) -> Result<(), String> {
        let _embedding = self.registry.transition_gate(AiService::Embedding).await;
        let _reranker = self.registry.transition_gate(AiService::Reranker).await;
        let workers = std::mem::take(&mut self.state.lock().await.indexed_semantic);
        let mut failure = None;
        for (service, worker) in workers {
            if let Err(error) = worker.stop().await {
                failure = Some(format!("{service:?} shutdown: {error}"));
            }
        }
        failure.map_or(Ok(()), Err)
    }

    pub(crate) async fn knowledge_retrieval(
        &self,
        selection: NativeKnowledgeSelection,
    ) -> Result<KnowledgeRetrieval, EmbeddingError> {
        let mut workers = HashMap::new();
        let result = async {
            let (model, backend, content, embedding) = self
                .start_semantic(&selection.embedding, AiService::Embedding)
                .await?;
            workers.insert(AiService::Embedding, embedding.clone());
            let adapter = IndexedEmbeddingProvider::open(
                embedding,
                &selection.embedding.model_id,
                &content,
                backend.as_str(),
            )
            .await?;
            let provider = Arc::new(ServiceEmbeddingProvider::new(
                self.registry.clone(),
                model,
                Arc::new(adapter),
            )?);
            let mut retriever = SemanticMemoryRetriever::new(provider, selection.cache_entries)?;
            if let Some(selected) = selection.reranker {
                let policy = selected.policy();
                let (model, _, _, worker) = self
                    .start_semantic(&selected.model, AiService::Reranker)
                    .await?;
                workers.insert(AiService::Reranker, worker.clone());
                let adapter = IndexedRerankProvider {
                    worker,
                    model_id: selected.model.model_id,
                };
                let scorer = Arc::new(ServiceRerankProvider::new(
                    self.registry.clone(),
                    model,
                    Arc::new(adapter),
                )?);
                retriever = retriever.with_reranker(scorer, policy)?;
            }
            KnowledgeRetrieval::semantic_fusion(Arc::new(retriever), selection.fusion)
        }
        .await;
        if result.is_ok() {
            self.state.lock().await.indexed_semantic.extend(workers);
        } else {
            for (service, worker) in workers {
                let _gate = self.registry.transition_gate(service).await;
                if let Err(error) = worker.stop().await {
                    tracing::warn!(?service, %error, "semantic activation cleanup failed");
                }
            }
        }
        result
    }

    async fn build_knowledge(
        &self,
        runtime: &KnowledgeRuntime,
        selection: Option<NativeKnowledgeSelection>,
    ) -> Result<Arc<KnowledgeRetrieval>, String> {
        let retrieval = match selection {
            Some(selection) => self
                .knowledge_retrieval(selection)
                .await
                .map_err(|e| e.to_string())?,
            None => KnowledgeRetrieval::lexical(),
        };
        runtime.bind(retrieval).map_err(|e| e.to_string())
    }

    /// The same transaction serves GUI and MCP. The persisted selection is
    /// changed only after the replacement runtime has successfully initialized.
    pub(crate) async fn apply_knowledge_selection(
        &self,
        runtime: &KnowledgeRuntime,
        expected: Option<NativeKnowledgeSelection>,
        next: Option<NativeKnowledgeSelection>,
    ) -> Result<(), String> {
        let _transition = self.knowledge_transition.lock().await;
        if self.stop.is_cancelled() {
            return Err("Native AI Hub is stopping".into());
        }
        let settings = self
            .settings
            .as_ref()
            .ok_or("Knowledge selection requires a profile")?;
        NativeKnowledgeSettings(next.clone())
            .validate()
            .map_err(|e| e.to_string())?;
        if settings
            .snapshot_all()
            .map_err(|e| e.to_string())?
            .values
            .native_knowledge
            .0
            != expected
        {
            return Err("Knowledge selection changed; refresh and retry".into());
        }
        if let Some(selection) = &next {
            self.validate_knowledge_selection(selection).await?;
        }
        let mut state = runtime.transition().await;
        if state.selection != expected {
            return Err("Persisted knowledge selection differs from running Core; restart before changing it".into());
        }
        if next.is_none() && expected.is_none() {
            return Ok(());
        }
        if expected.is_none() && state.current.as_ref().is_some_and(|r| !r.is_lexical()) {
            return Err(
                "An explicitly configured non-native knowledge runtime already owns the service"
                    .into(),
            );
        }
        let previous = state.current.take();
        let was_running = previous.is_some();
        let restore = if expected.is_none() {
            previous
        } else {
            drop(previous);
            None
        };
        let result = async {
            self.stop_semantic_workers().await?;
            let replacement = self.build_knowledge(runtime, next.clone()).await?;
            settings
                .commit_native_knowledge(expected.clone(), next.clone())
                .map_err(|error| error.to_string())?;
            Ok::<_, String>(replacement)
        }
        .await;
        match result {
            Ok(replacement) => {
                state.current = Some(replacement);
                state.selection = next;
                state.failure = None;
                settings.flush().await.map_err(|error| {
                    format!("Knowledge is active, but settings persistence failed: {error}")
                })
            }
            Err(error) => {
                if let Err(cleanup) = self.stop_semantic_workers().await {
                    tracing::warn!(%cleanup, "semantic transition cleanup failed");
                }
                let restored = if let Some(restore) = restore {
                    Ok(Some(restore))
                } else if was_running {
                    self.build_knowledge(runtime, expected).await.map(Some)
                } else {
                    Ok(None)
                };
                match restored {
                    Ok(current) => {
                        state.current = current;
                        state.failure = state.current.is_none().then(|| error.clone());
                        Err(error)
                    }
                    Err(rollback) => {
                        let failure = format!(
                            "Knowledge selection failed: {error}; previous runtime could not be restored: {rollback}"
                        );
                        state.failure = Some(failure.clone());
                        Err(failure)
                    }
                }
            }
        }
    }

    pub(crate) async fn validate_service_selection(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        revision: &str,
    ) -> Result<(), String> {
        if self
            .prepare_indexed_speech(service, model_id, revision)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let digest =
            super::native_registry::parse_sha256(revision).map_err(|error| error.to_string())?;
        let state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        let prepared = state
            .workflow
            .as_ref()
            .ok_or("Нативная ревизия недоступна")?
            .prepare_for_service(service, model_id, Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
        if prepared.choice().manifest_sha256 != digest {
            return Err("Выбранная ревизия изменилась".into());
        }
        Ok(())
    }

    async fn activate_for_service_pinned(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        expected_revision: Option<[u8; 32]>,
    ) -> Result<NativeModelSnapshot, String> {
        let ai_service = match service {
            NativeSpeechKind::Tts => super::AiService::Tts,
            NativeSpeechKind::Asr => super::AiService::Asr,
        };
        let _transition = self.registry.transition_gate(ai_service).await;
        let state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        let capabilities = state
            .workflow
            .as_ref()
            .ok_or("Нативная ревизия недоступна")?
            .selected_speech_services(model_id)
            .map_err(|e| e.to_string())?;
        if !capabilities.contains(&service) {
            return Err("Модель не поддерживает запрошенный сервис".into());
        }
        drop(state);
        self.activate_speech(service, model_id, expected_revision)
            .await
    }

    pub async fn deactivate_for_service(&self, service: NativeSpeechKind) -> Result<(), String> {
        self.deactivate_for_service_pinned(service, None).await
    }

    pub async fn deactivate_exact_for_service(
        &self,
        service: NativeSpeechKind,
        model_id: &str,
        revision: &str,
    ) -> Result<(), String> {
        self.deactivate_for_service_pinned(service, Some((model_id, revision)))
            .await
    }

    async fn deactivate_for_service_pinned(
        &self,
        service: NativeSpeechKind,
        expected: Option<(&str, &str)>,
    ) -> Result<(), String> {
        let ai_service = match service {
            NativeSpeechKind::Tts => super::AiService::Tts,
            NativeSpeechKind::Asr => super::AiService::Asr,
        };
        let _transition = self.registry.transition_gate(ai_service).await;
        let indexed = self
            .state
            .lock()
            .await
            .indexed_speech
            .get(&service)
            .cloned();
        if let Some(indexed) = indexed {
            if let Some((id, worker)) = expected {
                indexed.check(id, worker)?;
            }
            let outcome = indexed.stop().await;
            self.state.lock().await.indexed_speech.remove(&service);
            return outcome;
        }
        let session = {
            let state = self.state.lock().await;
            if self.stop.is_cancelled() {
                return Err("Приложение завершает работу".into());
            }
            let session = state
                .workflow
                .as_ref()
                .ok_or("Нативная сессия недоступна")?
                .speech_session(service)
                .map_err(|error| error.to_string())?;
            if expected.is_some_and(|(model_id, key)| {
                let actual = session.choice();
                actual.model_id != model_id || super::native_registry::parse_sha256(key).ok() != Some(actual.manifest_sha256)
            }) {
                return Err("Активная ревизия сервиса изменилась до остановки".into());
            }
            session
        };
        session
            .deactivate()
            .await
            .map_err(|error| error.to_string())?;
        let mut state = self.state.lock().await;
        state
            .workflow
            .as_mut()
            .ok_or("Нативная сессия недоступна")?
            .unpublish_stopped_speech(service, &session)
            .map_err(|error| error.to_string())?;
        state.claims.remove(&service);
        Ok(())
    }

    pub(crate) async fn synthesize_speech(
        self: &Arc<Self>,
        permit: &ServiceInferencePermit<'_>,
        request: NativeSynthesisRequest<'_>,
    ) -> Result<crate::voice::AudioArtifact, String> {
        if !permit.authorizes(self.registry.as_ref(), super::AiService::Tts) {
            return Err("Inference permit does not belong to the TTS owner".into());
        }
        let indexed = self
            .state
            .lock()
            .await
            .indexed_speech
            .get(&NativeSpeechKind::Tts)
            .cloned();
        if let Some(indexed) = indexed {
            use super::native_worker_rvc::{
                RvcTtsExtension, TtsExtensionContext, Wav2WavTtsExtension,
            };
            use super::voice_set::VoiceSet;
            let options = self
                .settings
                .as_ref()
                .map(|settings| settings.snapshot::<crate::settings::WorkerInferenceSettings>())
                .transpose()
                .map_err(|error| error.to_string())?
                .map(|snapshot| snapshot.value.options(indexed.family(), request.model_id))
                .unwrap_or_default();
            let kind = indexed.reference_kind();
            let conversion = indexed.requires_conversion(request.voice_conversion);
            if kind.is_none() && !conversion {
                return indexed.synthesize(request, None, &options).await;
            }
            let character = request
                .character
                .ok_or("VoiceSet synthesis requires a character ID")?;
            let selection = request
                .voice_set
                .ok_or("Select a VoiceSet for local speech")?
                .clone();
            let source_model = crate::settings::SpeechModelReference::rust(
                request.model_id,
                request.source_key,
            );
            let selected_set = selection.clone();
            indexed.check(request.model_id, request.source_key)?;
            let root = self.root.join("AIData/VoiceSets");
            let (reference, voice) = tokio::task::spawn_blocking(move || {
                let set = VoiceSet::open(&root, &selection).map_err(|error| error.to_string())?;
                let reference = kind
                    .map(|kind| set.reference(character, kind))
                    .transpose()
                    .map_err(|error| error.to_string())?;
                let voice = if conversion {
                    let voice = set
                        .rvc_voice(character)
                        .map_err(|error| error.to_string())?;
                    Some(voice)
                } else {
                    None
                };
                Ok::<_, String>((reference, voice))
            })
            .await
            .map_err(|error| error.to_string())??;
            let volume = request.volume_percent;
            if let Some(voice) = voice {
                let model = match request.rvc_model {
                    Some(reference) => reference.clone(),
                    None => self.ensure_rvc_selection(None).await?,
                };
                let mut source = request;
                source.volume_percent = 100;
                let pitch = if indexed.family() == "silero-tts" {
                    options.voice(source.model_id, character).pitch
                } else {
                    0
                };
                let audio = indexed.synthesize(source, reference, &options).await?;
                let converted = RvcTtsExtension(self.clone())
                    .infer(
                        audio,
                        &TtsExtensionContext {
                            model,
                            voice,
                            source: source_model,
                            voice_set: selected_set,
                            pitch,
                        },
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                return super::native_worker_speech::scale_volume(converted, volume);
            }
            return indexed.synthesize(request, reference, &options).await;
        }
        if request.voice_conversion || !is_manifest_key(request.source_key) {
            return Err("Selected publisher TTS worker is not running".into());
        }
        let session = {
            let state = self.state.lock().await;
            if self.stop.is_cancelled() {
                return Err("Приложение завершает работу".into());
            }
            state
                .workflow
                .as_ref()
                .ok_or("Нативная сессия недоступна")?
                .speech_session(NativeSpeechKind::Tts)
                .map_err(|error| error.to_string())?
        };
        session
            .synthesize(
                request.model_id,
                request.source_key,
                request.text,
                request.voice,
                request.language,
                request.volume_percent,
            )
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn asr_capabilities(&self, model: &crate::settings::SpeechModelReference) -> Result<super::speech::AsrCapabilities, String> {
        let revision = model.source_key().ok_or("Exact ASR revision required")?;
        let indexed = self.state.lock().await.indexed_speech.get(&NativeSpeechKind::Asr).cloned();
        if let Some(session) = indexed {
            session.check(&model.model_id, revision)?;
            if session.snapshot(NativeSpeechKind::Asr).worker.is_none_or(|worker| worker.phase != super::native_model::NativePhase::Ready) {
                return Err("ASR worker is not ready".into());
            }
            return session.asr_capabilities().ok_or_else(|| "Active model does not expose ASR capabilities".into());
        }
        Ok(Default::default())
    }

    pub(crate) async fn transcribe_speech_stream(
        &self, permit: &ServiceInferencePermit<'_>, model: &crate::settings::SpeechModelReference,
        input: mpsc::Receiver<super::speech::AsrStreamInput>, partial: &watch::Sender<String>, stop: &CancellationToken,
    ) -> Result<super::speech::Transcript, String> {
        if !permit.authorizes(self.registry.as_ref(), AiService::Asr) { return Err("Inference permit does not belong to ASR owner".into()); }
        let revision = model.source_key().ok_or("Exact ASR revision required")?;
        let session = self.state.lock().await.indexed_speech.get(&NativeSpeechKind::Asr).cloned().ok_or("No active indexed ASR session")?;
        session.transcribe_stream(&model.model_id, revision, input, partial, stop).await
    }

    pub(crate) async fn transcribe_speech(
        &self,
        permit: &ServiceInferencePermit<'_>,
        model_id: &str,
        manifest_sha256: &str,
        wav: &[u8],
        language: &str,
    ) -> Result<crate::ai_runtime::speech::Transcript, String> {
        if !permit.authorizes(self.registry.as_ref(), super::AiService::Asr) {
            return Err("Inference permit does not belong to the ASR owner".into());
        }
        let indexed = self
            .state
            .lock()
            .await
            .indexed_speech
            .get(&NativeSpeechKind::Asr)
            .cloned();
        if let Some(indexed) = indexed {
            return indexed
                .transcribe(model_id, manifest_sha256, wav, language)
                .await;
        }
        if !is_manifest_key(manifest_sha256) { return Err("Selected publisher ASR worker is not running".into()); }
        let session = {
            let state = self.state.lock().await;
            if self.stop.is_cancelled() {
                return Err("Приложение завершает работу".into());
            }
            state
                .workflow
                .as_ref()
                .ok_or("Нативная сессия недоступна")?
                .speech_session(NativeSpeechKind::Asr)
                .map_err(|error| error.to_string())?
        };
        session
            .transcribe(model_id, manifest_sha256, wav, language)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn deactivate(&self) -> Result<(), String> {
        let _tts_gate = self.registry.transition_gate(super::AiService::Tts).await;
        let _asr_gate = self.registry.transition_gate(super::AiService::Asr).await;
        let _rvc_gate = self
            .registry
            .transition_gate(AiService::VoiceConversion)
            .await;
        if let Some(session) = self.rvc.lock().await.take()
            && let Err(error) = session.stop().await
        {
            tracing::warn!(%error, "voice conversion shutdown failed");
        }
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        if state.workflow.is_none() && state.indexed_speech.is_empty() {
            return Err("Нативная сессия недоступна".into());
        }
        let mut failure = None;
        for (_, session) in state.indexed_speech.drain() {
            if let Err(error) = session.stop().await {
                failure = Some(error);
            }
        }
        if let Some(workflow) = state.workflow.as_mut() {
            workflow
                .deactivate_all()
                .await
                .map_err(|error| error.to_string())?;
        }
        state.claims.clear();
        failure.map_or(Ok(()), Err)
    }

    pub async fn refresh_worker(&self) -> Result<(), String> {
        let (tts, asr) = {
            let mut state = self.state.lock().await;
            let Some(workflow) = state.workflow.as_mut() else {
                return Ok(());
            };
            workflow
                .refresh_generic_worker()
                .await
                .map_err(|error| error.to_string())?;
            (
                workflow.speech_session(NativeSpeechKind::Tts).ok(),
                workflow.speech_session(NativeSpeechKind::Asr).ok(),
            )
        };
        let tts_refresh = async {
            if let Some(worker) = tts {
                worker.refresh().await.map_err(|error| error.to_string())?;
            }
            Ok::<(), String>(())
        };
        let asr_refresh = async {
            if let Some(worker) = asr {
                worker.refresh().await.map_err(|error| error.to_string())?;
            }
            Ok::<(), String>(())
        };
        let (tts_result, asr_result) = tokio::join!(tts_refresh, asr_refresh);
        tts_result?;
        asr_result
    }

    pub async fn start_download(
        self: &Arc<Self>,
        request: NativeDownloadSelection,
    ) -> Result<Uuid, String> {
        let mut state = self.state.lock().await;
        if self.stop.is_cancelled() {
            return Err("Приложение завершает работу".into());
        }
        if state.download.is_some() {
            return Err("Установка уже выполняется".into());
        }
        let digest = super::native_registry::parse_sha256(&request.manifest_sha256)
            .map_err(|error| error.to_string())?;
        let vendor = self.vendor.find(&request.model_id, &digest);
        let trust = trust(&self.root)?;
        let origin = if let Some(release) = &vendor {
            release
                .preview(request.backend)
                .map_err(|error| error.to_string())?;
            None
        } else {
            let origin = native_download_origin()?;
            trust
                .verify(&request.model_id, &digest)
                .map_err(|error| error.to_string())?;
            Some(origin)
        };
        let revisions = self.root.join("AIData/NativeModels/revisions");
        let runtime = self.root.join("AIData/NativeRuntime");
        let staging = self.root.join("AIData/NativeDownloads");
        for path in [&revisions, &runtime, &staging] {
            ensure_storage(path)?;
        }
        let permit = self
            .installation
            .begin(InstallationTarget {
                kind: InstallComponentKind::Bundle,
                service: None,
                module_id: request.model_id.clone(),
                revision: request.manifest_sha256.clone(),
                component: "package".into(),
            })
            .map_err(|error| error.to_string())?;
        let (inner_events, inner_receiver) = mpsc::unbounded_channel();
        let store = NativeRevisionStore::new(revisions, runtime);
        let control = NativeDownloadControl {
            id: permit.operation(),
            cancellation: permit.cancellation().clone(),
            events: inner_events,
        };
        let operation = match origin {
            Some(origin) => NativeDownloadOperation::start_with_cancellation(
                store,
                trust,
                origin,
                request,
                staging,
                Duration::from_secs(3600),
                control,
            ),
            None => NativeDownloadOperation::start_vendor(
                store,
                vendor.expect("vendor release validated above"),
                request.backend,
                staging,
                control,
            ),
        }
        .map_err(|error| error.to_string())?;
        Ok(self.track_download(&mut state, permit, operation, inner_receiver))
    }

    fn track_download(
        self: &Arc<Self>,
        state: &mut NativeState,
        permit: InstallationPermit,
        operation: NativeDownloadOperation,
        mut inner_receiver: mpsc::UnboundedReceiver<NativeDownloadEvent>,
    ) -> Uuid {
        let id = operation.id();
        state.installation = Some(permit);
        state.download = Some(operation);
        let revision = self.download_status.borrow().revision.saturating_add(1);
        self.download_status.send_replace(NativeDownloadStatus {
            revision,
            operation_id: Some(id),
            phase: "starting",
            transferred_bytes: 0,
            planned_bytes: None,
            succeeded: None,
            reused: None,
            failure_code: None,
            warning: None,
        });
        let updates = self.download_status.clone();
        let owner = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(event) = inner_receiver.recv().await {
                if let NativeDownloadEvent::Finished {
                    result: Err(error), ..
                } = &event
                {
                    tracing::warn!(%error, "native package install failed");
                }
                let terminal = matches!(event, NativeDownloadEvent::Finished { .. });
                let snapshot = match &event {
                    NativeDownloadEvent::Progress { id, progress } => NativeDownloadStatus {
                        revision: updates.borrow().revision.saturating_add(1),
                        operation_id: Some(*id),
                        phase: match progress.phase {
                            NativeTransferPhase::Manifest => "manifest",
                            NativeTransferPhase::Downloading => "downloading",
                            NativeTransferPhase::Publishing => "publishing",
                        },
                        transferred_bytes: progress.transferred_bytes,
                        planned_bytes: progress.planned_bytes,
                        succeeded: None,
                        reused: None,
                        failure_code: None,
                        warning: None,
                    },
                    NativeDownloadEvent::Finished { id, result } => NativeDownloadStatus {
                        revision: updates.borrow().revision.saturating_add(1),
                        operation_id: Some(*id),
                        phase: if result.is_ok() {
                            "transfer_completed"
                        } else {
                            "transfer_failed"
                        },
                        transferred_bytes: updates.borrow().transferred_bytes,
                        planned_bytes: updates.borrow().planned_bytes,
                        succeeded: None,
                        reused: result.as_ref().ok().map(|result| result.reused_package),
                        failure_code: result.as_ref().err().map(|error| match error {
                            NativeHttpsError::Canceled => "cancelled",
                            NativeHttpsError::Transport(error) if error.is_timeout() => {
                                "network_timeout"
                            }
                            NativeHttpsError::Transport(_) | NativeHttpsError::HttpStatus => {
                                "network_error"
                            }
                            NativeHttpsError::Timeout => "transfer_timeout",
                            NativeHttpsError::Integrity | NativeHttpsError::TooLarge => {
                                "integrity_error"
                            }
                            _ => "install_failed",
                        }),
                        warning: None,
                    },
                };
                updates.send_replace(snapshot);
                if terminal {
                    if let Some(owner) = owner.upgrade()
                        && let Err(error) = owner.finish_download(event.id()).await
                    {
                        tracing::warn!(%error, "native package finalization failed");
                    }
                    break;
                }
            }
        });
        id
    }

    pub async fn cancel_download(&self) -> bool {
        self.cancel_download_if(None).await
    }

    async fn cancel_download_if(&self, id: Option<Uuid>) -> bool {
        let state = self.state.lock().await;
        if let Some(operation) = state.download.as_ref().filter(|operation| id.is_none_or(|id| operation.id() == id)) {
            if let Some(permit) = state.installation.as_ref() {
                self.installation.cancel(permit.operation());
            }
            operation.cancel();
            let mut status = self.download_status.borrow().clone();
            status.phase = "cancel_requested";
            status.revision = status.revision.saturating_add(1);
            self.download_status.send_replace(status);
            true
        } else {
            false
        }
    }

    pub async fn finish_download(&self, id: Uuid) -> Result<bool, String> {
        let mut state = self.state.lock().await;
        if state
            .download
            .as_ref()
            .is_none_or(|operation| operation.id() != id)
        {
            return Ok(false);
        }
        let (succeeded, committed) = if let Some(mut operation) = state.download.take() {
            let committed = operation.committed_on_success();
            (operation.join().await, committed)
        } else {
            (false, false)
        };
        let finalized = if let Some(permit) = state.installation.take() {
            if succeeded {
                if committed { permit.complete_published() } else { permit.complete() }
                    .map_err(|error| error.to_string())
            } else {
                permit.fail().map_err(|error| error.to_string())
            }
        } else {
            Ok(())
        };
        let ready_inventory = if succeeded && finalized.is_ok() && state.workflow.is_none() {
            open_workflow(&self.root, Arc::clone(&self.vendor)).map(|workflow| {
                state.workflow = workflow;
            })
        } else {
            Ok(())
        };
        let installed = succeeded && (committed || (finalized.is_ok() && ready_inventory.is_ok()));
        let mut status = self.download_status.borrow().clone();
        if succeeded && committed {
            let warnings = finalized.as_ref().err().into_iter().chain(ready_inventory.as_ref().err()).cloned().collect::<Vec<_>>();
            status.warning = (!warnings.is_empty()).then(|| warnings.join("; "));
        }
        status.phase = if installed { "installed" } else { "failed" };
        status.succeeded = Some(installed);
        if !installed {
            status.reused = None;
            status.failure_code.get_or_insert("install_failed");
        }
        status.revision = status.revision.saturating_add(1);
        if state.recent_downloads.len() == RECENT_DOWNLOADS {
            state.recent_downloads.pop_front();
        }
        state.recent_downloads.push_back(status.clone());
        self.download_status.send_replace(status);
        finalized?;
        ready_inventory?;
        Ok(true)
    }

    pub(crate) fn begin_shutdown(&self) {
        self.stop.cancel();
    }

    pub async fn shutdown(&self) {
        self.begin_shutdown();
        let _knowledge_transition = self.knowledge_transition.lock().await;
        if let Some(worker) = self.indexed_worker.lock().await.take()
            && let Err(error) = worker.stop().await
        {
            tracing::warn!(%error, "indexed worker shutdown failed");
        }
        if let Err(error) = self.stop_semantic_workers().await {
            tracing::warn!(%error, "indexed semantic worker shutdown failed");
        }
        let _tts_gate = self.registry.transition_gate(super::AiService::Tts).await;
        let _asr_gate = self.registry.transition_gate(super::AiService::Asr).await;
        let _rvc_gate = self
            .registry
            .transition_gate(super::AiService::VoiceConversion)
            .await;
        if let Some(session) = self.rvc.lock().await.take()
            && let Err(error) = session.stop().await
        {
            tracing::warn!(%error, "voice conversion shutdown failed");
        }
        let mut state = self.state.lock().await;
        if let Some(mut operation) = state.download.take() {
            if let Some(permit) = state.installation.as_ref() {
                self.installation.cancel(permit.operation());
            }
            operation.cancel();
            let _ = operation.join().await;
        }
        state.installation.take();
        for session in state.indexed_speech.drain().map(|(_, session)| session) {
            if let Err(error) = session.stop().await {
                tracing::warn!(%error, "indexed speech worker shutdown failed");
            }
        }
        if let Some(workflow) = state.workflow.as_mut()
            && let Err(error) = workflow.deactivate_all().await
        {
            tracing::warn!(%error, "native worker shutdown failed");
        }
        state.claims.clear();
        drop(state);
        if let Ok(mut transaction) = self.worker_transaction.try_lock() {
            let id = transaction.review.as_ref().map(|review| review.id);
            if let Some(id) = id && let Err(error) = transaction.discard_review(&self.worker_package_root(), id) {
                tracing::warn!(%error, "worker review shutdown cleanup failed");
            }
        }
    }
}

#[cfg(all(test, unix))]
#[path = "native_service/rvc_tests.rs"]
mod rvc_tests;

#[cfg(test)]
mod tests {
    fn review_fixture_plan(package: WorkerPackage, previous: Option<String>) -> WorkerRecipePlan {
        WorkerRecipePlan {
            review_id: Uuid::nil(),
            selection: WorkerRecipeSelection {
                package_id: package.package_id.clone(), archive_sha256: package.archive.sha256.clone(),
                model_ids: Vec::new(), include_rvc: false, replace_archive: previous,
            },
            entries: vec![WorkerRecipeEntry {
                package, execution: WorkerExecutionPreference { backend: NativeBackend::Flex, gpu: None },
                recommended: false, installed: true, destination: PathBuf::from("fixture"),
                models: vec![], archive_cached: false,
            }],
            runtimes: vec![], pending_rvc: None, settings_revision: None, inventory_revision: 0,
        }
    }

    #[tokio::test]
    async fn review_owner_rejects_stale_same_pin_confirm_and_discard() {
        let root = std::env::temp_dir().join(format!("worker-review-owner-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let packages = owner.worker_package_root();
        let old = native_worker_package::bundled_index().unwrap().remove(0);
        let mut next = old.clone();
        next.package_version = "999.0.0".into();
        next.archive.sha256 = "a".repeat(64);
        next.archive.path = format!("{}_v{}_win_x86_64.zip", next.package_id, next.package_version);
        let active = worker_store::directory(&packages, &old).unwrap();
        std::fs::create_dir_all(&active).unwrap();
        worker_store::write_descriptor(&active, &old).unwrap();
        let candidate = worker_store::directory(&packages, &next).unwrap();
        std::fs::create_dir_all(&candidate).unwrap();
        worker_store::write_descriptor(&candidate, &next).unwrap();
        std::fs::write(candidate.join("fixture-retained"), b"same candidate").unwrap();
        let previous = Some(old.archive.sha256.clone());
        let (first, second) = {
            let mut gate = owner.worker_transaction.lock().await;
            let first = gate.issue_review(&packages, review_fixture_plan(next.clone(), previous.clone())).unwrap();
            let second = gate.issue_review(&packages, review_fixture_plan(next.clone(), previous.clone())).unwrap();
            (first, second)
        };
        assert_ne!(first.review_id, second.review_id);
        assert_ne!(first.revision().unwrap(), second.revision().unwrap());
        *owner.worker_index.write().unwrap() = Ok(vec![next.clone()]);
        let direct = owner.install_worker_package(&next.package_id, &next.archive.sha256, None).await.unwrap_err();
        assert!(direct.contains("explicit replacement review"));
        owner.discard_worker_recipe_stage(first.review_id).await.unwrap();
        assert!(candidate.join("fixture-retained").exists());
        let cancel = CancellationToken::new();
        let error = owner.install_reviewed_worker_recipe(first.selection.clone(), &first.revision().unwrap(), false, &cancel, None).await.unwrap_err();
        assert!(error.contains("no longer current"));
        assert!(candidate.join("fixture-retained").exists());
        // A cancelled *current* confirmation must release its exact stage
        // without ever stopping the old worker or starting a transfer.
        cancel.cancel();
        assert_eq!(owner.install_reviewed_worker_recipe(second.selection.clone(), &second.revision().unwrap(), false, &cancel, None).await.unwrap_err(), "Installation cancelled");
        assert!(!candidate.exists());
        assert_eq!(worker_store::active_package(&packages, &old.package_id).unwrap(), Some(old));
        assert!(owner.worker_transaction.lock().await.review.is_none());
        assert!(owner.download_snapshot().operation_id.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn review_owner_transfers_discovery_and_releases_it_on_opt_out() {
        let root = std::env::temp_dir().join(format!("worker-review-discovery-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let packages = owner.worker_package_root();
        let catalog = native_worker_package::bundled_index().unwrap();
        let tts = catalog.iter().find(|p| p.package_id == "silero-tts").unwrap().clone();
        let mut rvc = catalog.into_iter().find(|p| p.package_id == "rvc-v2").unwrap();
        let bytes = b"verified discovery fixture";
        rvc.archive.size_bytes = bytes.len() as u64;
        rvc.archive.sha256 = super::super::voice_set::digest(bytes);
        rvc.archive.path = format!("{}_v{}_win_x86_64.zip", rvc.package_id, rvc.package_version);
        let archive = worker_store::transfer_root(&packages, &rvc.package_id).unwrap().join("discovery.zip");
        std::fs::write(&archive, bytes).unwrap();
        let with_rvc = || {
            let mut plan = review_fixture_plan(tts.clone(), None);
            plan.selection.include_rvc = true;
            let mut entry = review_fixture_plan(rvc.clone(), None).entries.remove(0);
            entry.recommended = true;
            entry.archive_cached = true;
            entry.installed = false;
            plan.entries.push(entry);
            plan
        };
        let first = owner.worker_transaction.lock().await.issue_review(&packages, with_rvc()).unwrap();
        let second = owner.worker_transaction.lock().await.issue_review(&packages, with_rvc()).unwrap();
        owner.discard_worker_recipe_stage(first.review_id).await.unwrap();
        assert_eq!(std::fs::read(&archive).unwrap(), bytes);
        let third = owner.worker_transaction.lock().await.issue_review(&packages, review_fixture_plan(tts, None)).unwrap();
        assert!(!archive.exists());
        owner.discard_worker_recipe_stage(second.review_id).await.unwrap();
        assert_eq!(owner.worker_transaction.lock().await.review.as_ref().unwrap().id, third.review_id);
        owner.discard_worker_recipe_stage(third.review_id).await.unwrap();
        assert!(owner.worker_transaction.lock().await.review.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn cancelled_recipe_cannot_create_storage_or_start_another_component() {
        use super::*;
        let root = std::env::temp_dir().join(format!("cancelled-recipe-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let cancel = CancellationToken::new();
        cancel.cancel();
        let selection = WorkerRecipeSelection { package_id: "silero-tts".into(), archive_sha256: "a".repeat(64), model_ids: vec!["v5_ru".into()], include_rvc: true, replace_archive: None };
        assert_eq!(owner.install_worker_package_cancellable(&selection.package_id, &selection.archive_sha256, None, &cancel).await.unwrap_err(), "Installation cancelled");
        assert_eq!(owner.prepare_worker_recipe(selection.clone(), None, &cancel).await.unwrap_err(), "Installation cancelled");
        assert_eq!(owner.discover_recipe_rvc(selection.clone(), "stale", &cancel).await.unwrap_err(), "Installation cancelled");
        assert_eq!(owner.install_reviewed_worker_recipe(selection, "stale", false, &cancel, None).await.unwrap_err(), "Installation cancelled");
        assert!(!root.exists());
        assert!(owner.download_snapshot().operation_id.is_none());
    }

    #[tokio::test]
    async fn recipe_review_requires_installed_archive_and_catalog_is_worker_only() {
        use super::*;
        let root = std::env::temp_dir().join(format!("recipe-review-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let packages = native_worker_package::bundled_index().unwrap();
        let package = packages.iter().find(|p| p.package_id == "silero-tts").unwrap();
        let selection = WorkerRecipeSelection { package_id: package.package_id.clone(), archive_sha256: package.archive.sha256.clone(), model_ids: vec!["v3_en".into(), "v5_ru".into()], include_rvc: true, replace_archive: None };
        assert!(owner.preview_worker_recipe(selection).await.is_err());
        let catalog = owner.indexed_catalog().await.unwrap();
        assert!(catalog.packages.is_empty());
        assert_eq!(catalog.discovered.len(), packages.len());
        assert!(!root.exists(), "review must not create installation directories");
    }

    use super::*;

    #[tokio::test]
    async fn invalid_semantic_selection_preserves_live_runtime_and_cannot_bypass_owner() {
        use crate::settings::{
            MemorySettingsRepository, SettingsConfig, SettingsLifecycle, SettingsSource,
        };
        let root =
            std::env::temp_dir().join(format!("native-semantic-preflight-{}", Uuid::new_v4()));
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: Arc::new(MemorySettingsRepository::new()),
        })
        .await
        .unwrap();
        let settings = lifecycle.owner();
        let owner = AiHubNativeService::with_profile_settings(
            root.clone(),
            ServiceWorkerRegistry::new(),
            InstallationOwner::new(root.join("AIData")),
            Some(settings.clone()),
        );
        let runtime = KnowledgeRuntime::for_test(Arc::new(KnowledgeRetrieval::lexical()));
        let selection = NativeKnowledgeSelection {
            embedding: InstalledWorkerReference {
                model_id: "missing_embedding".into(),
                package_id: "semantic".into(),
            },
            cache_entries: 128,
            fusion: crate::knowledge::retrieval_fusion::FusionMode::VectorOnly,
            reranker: None,
        };
        assert!(
            owner
                .apply_knowledge_selection(&runtime, None, Some(selection.clone()))
                .await
                .is_err()
        );
        assert!(runtime.read().await.unwrap().is_lexical());
        let before = settings.snapshot_all().unwrap();
        assert!(before.values.native_knowledge.0.is_none());
        assert!(
            settings
                .replace(before.revision, NativeKnowledgeSettings(Some(selection)))
                .is_err()
        );
        assert_eq!(settings.snapshot_all().unwrap().revision, before.revision);
        owner.shutdown().await;
    }

    #[tokio::test]
    async fn auxiliary_snapshot_observes_idle_owners_but_never_invents_busy_states() {
        use super::super::runtime_status::RuntimePhase;
        let root = std::env::temp_dir().join(format!("native-observe-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let snapshot = owner.auxiliary_runtime_snapshot();
        for service in [AiService::Embedding, AiService::Reranker, AiService::VoiceConversion] {
            assert_eq!(snapshot.services[&service].phase, RuntimePhase::Stopped);
        }
        assert!(!snapshot.services.contains_key(&AiService::Beats));
        let transition = owner.knowledge_transition.lock().await;
        let rvc = owner.rvc.lock().await;
        assert!(owner.auxiliary_runtime_snapshot().services.is_empty());
        drop(rvc); drop(transition);
        owner.shutdown().await;
        assert!(owner.auxiliary_runtime_snapshot().services.is_empty());
        assert!(!root.exists());
    }

    #[tokio::test]
    async fn empty_native_owner_is_not_a_ready_worker() {
        let root = std::env::temp_dir().join(format!("native-owner-empty-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let snapshot = owner.refresh().await.unwrap();
        assert!(snapshot.worker.is_none());
        assert!(snapshot.inventory.revisions.is_empty());
        assert!(owner.activate("arbitrary").await.is_err());
        owner.shutdown().await;
        assert!(owner.refresh().await.is_err());
        assert!(!root.exists());
    }

    #[tokio::test]
    async fn download_without_pinned_origin_is_rejected_before_touching_storage() {
        let root = std::env::temp_dir().join(format!("native-owner-untrusted-{}", Uuid::new_v4()));
        let owner = AiHubNativeService::new(root.clone());
        let result = owner
            .start_download(NativeDownloadSelection {
                model_id: "voice".into(),
                manifest_sha256: "aa".repeat(32),
                backend: NativeBackend::Cpu,
            })
            .await;
        assert!(result.is_err());
        assert_eq!(owner.download_snapshot().phase, "idle");
        assert!(!root.exists());
    }
}
