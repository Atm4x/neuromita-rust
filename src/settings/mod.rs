mod instance_lease;
mod mcp;
mod migration;
mod model;
pub use mcp::McpSettings;
mod preset_activation;
mod python_presets;
mod python_schemas;
mod speech;
mod storage;
mod transfer;
mod worker_inference;
mod workers;
pub use worker_inference::{
    InferenceParameter, SileroVoice, WorkerInferenceEdit, WorkerInferenceOptions,
    WorkerInferenceSettings, WorkerVoiceConversionEdit, silero_speakers,
};

pub use crate::generation::PresetId;
pub(crate) use instance_lease::SettingsInstanceLease;
pub(crate) use migration::SettingsStartupMigration;
pub use migration::{PythonSettingsMigration, PythonSettingsPreview, RustSettingsMigration};
pub use model::*;
pub use preset_activation::{
    PresetActivation, PresetActivationError, PresetRecovery, PresetStorageLease,
    PythonSettingsImportReview,
};
pub use python_presets::{
    PythonPresetPreferencesReview, PythonPresetStage, PythonPresetStageError,
    PythonPresetStagePreview,
};
pub use python_schemas::{
    PythonSchemaAuditError, PythonSchemaDirectoryReview, PythonSchemaFileKind,
    PythonSchemaFileReview,
};
pub use speech::*;
pub(crate) use storage::LeasedJsonSettingsRepository;
pub use storage::*;
pub use transfer::{SettingsImportFormat, SettingsTransfer, SettingsTransferError};
pub use workers::{
    InstalledWorkerReference, NativeKnowledgeSelection, NativeKnowledgeSettings,
    NativeRerankerSelection, NativeWorkerSettings, TensorRtSettings, WorkerExecutionPreference,
    WorkerGpuIdentity,
};

use std::sync::{Arc, Mutex};

use thiserror::Error;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

use crate::lifecycle::Lifecycle;

#[derive(Default)]
pub(crate) struct WorkerConversionCommit {
    pub edits: Vec<WorkerVoiceConversionEdit>,
    pub rvc_selection: Option<(InstalledWorkerReference, Option<WorkerExecutionPreference>)>,
}

/// Static settings entry point; its runtime-bound methods are implemented in `crate::api`.
pub struct SettingsApi;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum SettingsError {
    #[error("settings are not initialized")]
    Uninitialized,
    #[error("settings are stopping")]
    Stopped,
    #[error("settings conflict: expected {expected}, actual {actual}")]
    Conflict { expected: u64, actual: u64 },
    #[error("invalid settings: {0}")]
    Validation(String),
    #[error("settings storage: {0}")]
    Storage(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceState {
    Pending,
    Saved(u64),
    Failed { revision: u64, error: SettingsError },
}

#[derive(Debug, Clone)]
pub struct SettingsSnapshot {
    pub closed: bool,
    pub revision: u64,
    pub values: AppSettings,
    pub persisted_revision: Option<u64>,
    pub persistence: PersistenceState,
}

pub enum SettingsSource {
    Initial(Box<AppSettings>),
    Stored,
}
impl SettingsSource {
    pub fn initial(settings: AppSettings) -> Self {
        Self::Initial(Box::new(settings))
    }
}

pub struct SettingsConfig {
    pub source: SettingsSource,
    pub repository: Arc<dyn SettingsRepository>,
}

struct State {
    snapshot: Arc<SettingsSnapshot>,
    closed: bool,
    save_generation: u64,
}
pub(crate) struct SettingsOwner {
    state: Mutex<State>,
    updates: watch::Sender<Arc<SettingsSnapshot>>,
    save: Notify,
}

impl SettingsOwner {
    pub(crate) fn subscribe(&self) -> watch::Receiver<Arc<SettingsSnapshot>> {
        self.updates.subscribe()
    }

    pub(crate) fn snapshot<T: SettingsSection>(&self) -> Result<SectionSnapshot<T>, SettingsError> {
        let snapshot = self.snapshot_all()?;
        Ok(SectionSnapshot {
            revision: snapshot.revision,
            value: T::read(&snapshot.values),
        })
    }
    pub(crate) fn snapshot_all(&self) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        Ok(Arc::clone(&state.snapshot))
    }
    pub(crate) fn observe(&self) -> Result<watch::Receiver<Arc<SettingsSnapshot>>, SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        Ok(self.updates.subscribe())
    }

    pub(crate) fn export(&self) -> Result<SettingsTransfer, SettingsError> {
        let snapshot = self.snapshot_all()?;
        Ok(SettingsTransfer::new(StoredSettings {
            revision: snapshot.revision,
            settings: snapshot.values.clone(),
        })?)
    }

    pub(crate) fn import(
        &self,
        expected_revision: u64,
        transfer: SettingsTransfer,
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        self.change(Some(expected_revision), move |settings| {
            *settings = transfer.into_stored().settings;
        })
    }
    pub(crate) fn replace<T: SettingsSection>(
        &self,
        expected_revision: u64,
        value: T,
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        let snapshot = self.change(Some(expected_revision), move |settings| {
            value.replace(settings)
        })?;
        Ok(SectionSnapshot {
            revision: snapshot.revision,
            value: T::read(&snapshot.values),
        })
    }
    /// The edit must be short and must not block or re-enter SettingsApi.
    pub(crate) fn edit<T: SettingsSection>(
        &self,
        edit: impl FnOnce(&mut T),
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        let snapshot = self.change(None, move |settings| {
            let mut value = T::read(settings);
            edit(&mut value);
            value.replace(settings);
        })?;
        Ok(SectionSnapshot {
            revision: snapshot.revision,
            value: T::read(&snapshot.values),
        })
    }
    pub(crate) fn edit_at_revision<T: SettingsSection>(
        &self,
        expected: u64,
        edit: impl FnOnce(&mut T),
    ) -> Result<(), SettingsError> {
        self.change(Some(expected), move |settings| {
            let mut value = T::read(settings);
            edit(&mut value);
            value.replace(settings);
        })?;
        Ok(())
    }

    pub(crate) fn edit_checked<T: SettingsSection>(
        &self,
        edit: impl FnOnce(&mut T) -> Result<(), SettingsError>,
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        let snapshot = self.try_change(None, move |settings| {
            let mut value = T::read(settings);
            edit(&mut value)?;
            value.replace(settings);
            Ok(())
        })?;
        Ok(SectionSnapshot {
            revision: snapshot.revision,
            value: T::read(&snapshot.values),
        })
    }
    pub(crate) async fn flush(&self) -> Result<(), SettingsError> {
        let mut updates = self.observe()?;
        let target = updates.borrow().revision;
        self.save.notify_one();
        loop {
            let snapshot = Arc::clone(&updates.borrow_and_update());
            if snapshot
                .persisted_revision
                .is_some_and(|revision| revision >= target)
            {
                return Ok(());
            }
            if let PersistenceState::Failed { revision, error } = &snapshot.persistence
                && *revision >= target
            {
                return Err(error.clone());
            }
            if snapshot.closed {
                return Err(SettingsError::Stopped);
            }
            updates
                .changed()
                .await
                .map_err(|_| SettingsError::Stopped)?;
        }
    }
}

impl SettingsOwner {
    pub(crate) fn request_save(&self) -> Result<(), SettingsError> {
        let mut state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        state.save_generation = state
            .save_generation
            .checked_add(1)
            .ok_or_else(|| SettingsError::Validation("save generation exhausted".into()))?;
        let mut snapshot = (*state.snapshot).clone();
        snapshot.persistence = PersistenceState::Pending;
        state.snapshot = Arc::new(snapshot);
        self.updates.send_replace(Arc::clone(&state.snapshot));
        self.save.notify_one();
        Ok(())
    }
    fn change(
        &self,
        expected: Option<u64>,
        change: impl FnOnce(&mut AppSettings),
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        self.try_change(expected, |settings| {
            change(settings);
            Ok(())
        })
    }
    pub(crate) fn commit_worker_configuration(
        &self,
        expected: u64,
        package: &str,
        model: &str,
        execution: Option<WorkerExecutionPreference>,
        edits: Vec<WorkerInferenceEdit>,
        conversion: WorkerConversionCommit,
    ) -> Result<(), SettingsError> {
        self.try_change(Some(expected), |values| {
            for edit in edits {
                values.worker_inference.edit(package, model, edit).map_err(SettingsError::Validation)?;
            }
            if let Some(choice) = execution {
                values.native_workers.set(package.into(), model.into(), choice);
            }
            for edit in conversion.edits {
                if edit.model.model_id != model {
                    return Err(SettingsError::Validation("Voice conversion belongs to another model".into()));
                }
                values.speech.set_rvc_enabled(&edit.model, edit.enabled)?;
            }
            if let Some((reference, suggestion)) = conversion.rvc_selection {
                if let Some(preference) = suggestion {
                    values.native_workers.set("rvc-v2".into(), reference.model_id.clone(), preference);
                }
                values.speech.rvc_model = Some(reference);
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn commit_speech_selection(
        &self,
        service: crate::ai_runtime::AiService,
        model: Option<SpeechModelReference>,
        suggestion: Option<(String, WorkerExecutionPreference)>,
    ) -> Result<(), SettingsError> {
        self.try_change(None, |values| {
            if let (Some(model), Some((package, preference))) = (&model, suggestion) {
                if values
                    .native_workers
                    .for_package(&package)
                    .is_some_and(|models| models.contains_key(&model.model_id))
                {
                    return Err(SettingsError::Validation(
                        "Worker execution changed; select the model again".into(),
                    ));
                }
                values
                    .native_workers
                    .set(package, model.model_id.clone(), preference);
            }
            values.speech.select_model(service, model)
        })?;
        Ok(())
    }

    pub(crate) fn commit_worker_update(
        &self,
        expected: u64,
        replacements: &[crate::ai_runtime::native_worker_recipe::WorkerReceiptReplacement],
        entries: &[crate::ai_runtime::native_worker_recipe::WorkerRecipeEntry],
    ) -> Result<(), SettingsError> {
        use crate::ai_runtime::AiService;
        self.try_change(Some(expected), |values| {
            for entry in entries {
                for model in &entry.models {
                    let package = &entry.package.package_id;
                    if values.native_workers.for_package(package).is_none_or(|models| !models.contains_key(&model.id)) {
                        values.native_workers.set(package.clone(), model.id.clone(), entry.execution);
                    }
                }
            }
            for replacement in replacements {
                let old = &replacement.previous;
                let new = &replacement.next;
                match replacement.service {
                    service @ (AiService::Tts | AiService::Asr) => {
                        let before = SpeechModelReference::rust(&old.model_id, &old.revision);
                        let after = SpeechModelReference::rust(&new.model_id, &new.revision);
                        if service == AiService::Tts && values.speech.rvc_enabled_for(&before) {
                            values.speech.set_rvc_enabled(&after, true)?;
                        }
                        if values.speech.model_for(service).as_ref() == Some(&before) {
                            values.speech.select_model(service, Some(after))?;
                        }
                    }
                    AiService::VoiceConversion if values.speech.rvc_model.as_ref() == Some(old) => {
                        values.speech.rvc_model = Some(new.clone());
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn commit_rvc_selection(
        &self,
        expected: Option<InstalledWorkerReference>,
        model: InstalledWorkerReference,
        suggestion: Option<WorkerExecutionPreference>,
    ) -> Result<(), SettingsError> {
        self.try_change(None, |values| {
            if values.speech.rvc_model != expected {
                return Err(SettingsError::Validation(
                    "RVC selection changed; retry".into(),
                ));
            }
            if let Some(preference) = suggestion {
                if values
                    .native_workers
                    .for_package("rvc-v2")
                    .is_some_and(|models| models.contains_key(&model.model_id))
                {
                    return Err(SettingsError::Validation(
                        "RVC execution changed; retry".into(),
                    ));
                }
                values
                    .native_workers
                    .set("rvc-v2".into(), model.model_id.clone(), preference);
            }
            values.speech.rvc_model = Some(model);
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn commit_native_knowledge(
        &self,
        expected: Option<NativeKnowledgeSelection>,
        next: Option<NativeKnowledgeSelection>,
    ) -> Result<(), SettingsError> {
        self.try_change_owned(None, true, |values| {
            if values.native_knowledge.0 != expected {
                return Err(SettingsError::Validation(
                    "Knowledge selection changed; refresh and retry".into(),
                ));
            }
            values.native_knowledge.0 = next;
            Ok(())
        })?;
        Ok(())
    }

    fn try_change(
        &self,
        expected: Option<u64>,
        change: impl FnOnce(&mut AppSettings) -> Result<(), SettingsError>,
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        self.try_change_owned(expected, false, change)
    }

    fn try_change_owned(
        &self,
        expected: Option<u64>,
        knowledge_owner: bool,
        change: impl FnOnce(&mut AppSettings) -> Result<(), SettingsError>,
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        let mut state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        if let Some(expected) = expected
            && expected != state.snapshot.revision
        {
            return Err(SettingsError::Conflict {
                expected,
                actual: state.snapshot.revision,
            });
        }
        let mut values = state.snapshot.values.clone();
        change(&mut values)?;
        if !knowledge_owner && values.native_knowledge != state.snapshot.values.native_knowledge {
            return Err(SettingsError::Validation(
                "Native knowledge selection must be changed through the running AI Hub owner"
                    .into(),
            ));
        }
        values.validate()?;
        if values == state.snapshot.values {
            return Ok(Arc::clone(&state.snapshot));
        }
        let revision = state
            .snapshot
            .revision
            .checked_add(1)
            .ok_or_else(|| SettingsError::Validation("revision exhausted".into()))?;
        let snapshot = Arc::new(SettingsSnapshot {
            closed: false,
            revision,
            values,
            persisted_revision: state.snapshot.persisted_revision,
            persistence: PersistenceState::Pending,
        });
        state.save_generation = state
            .save_generation
            .checked_add(1)
            .ok_or_else(|| SettingsError::Validation("save generation exhausted".into()))?;
        state.snapshot = Arc::clone(&snapshot);
        self.updates.send_replace(Arc::clone(&snapshot));
        self.save.notify_one();
        Ok(snapshot)
    }
    pub(crate) fn close(&self) {
        let mut state = self.state.lock().expect("settings mutex poisoned");
        state.closed = true;
        let mut snapshot = (*state.snapshot).clone();
        snapshot.closed = true;
        state.snapshot = Arc::new(snapshot);
        self.updates.send_replace(Arc::clone(&state.snapshot));
    }
}

pub struct SettingsLifecycle {
    owner: Arc<SettingsOwner>,
    repository: Arc<dyn SettingsRepository>,
}

impl SettingsLifecycle {
    pub(crate) async fn prepare(config: SettingsConfig) -> Result<Self, SettingsError> {
        let stored = match config.source {
            SettingsSource::Initial(settings) => {
                let settings = *settings;
                settings.validate()?;
                StoredSettings {
                    revision: 0,
                    settings,
                }
            }
            SettingsSource::Stored => {
                let repository = Arc::clone(&config.repository);
                tokio::task::spawn_blocking(move || repository.load())
                    .await
                    .map_err(|error| SettingsError::Storage(error.to_string()))??
            }
        };
        stored.settings.validate()?;
        let snapshot = Arc::new(SettingsSnapshot {
            closed: false,
            revision: stored.revision,
            values: stored.settings,
            persisted_revision: None,
            persistence: PersistenceState::Pending,
        });
        let (updates, _) = watch::channel(Arc::clone(&snapshot));
        Ok(Self {
            owner: Arc::new(SettingsOwner {
                state: Mutex::new(State {
                    snapshot,
                    closed: false,
                    save_generation: 0,
                }),
                updates,
                save: Notify::new(),
            }),
            repository: config.repository,
        })
    }
    pub(crate) fn owner(&self) -> Arc<SettingsOwner> {
        Arc::clone(&self.owner)
    }

    async fn persist(&self) -> Result<(), SettingsError> {
        let (snapshot, generation) = {
            let state = self.owner.state.lock().expect("settings mutex poisoned");
            (Arc::clone(&state.snapshot), state.save_generation)
        };
        if snapshot.persisted_revision == Some(snapshot.revision) {
            return Ok(());
        }
        let stored = StoredSettings {
            revision: snapshot.revision,
            settings: snapshot.values.clone(),
        };
        let repository = Arc::clone(&self.repository);
        let result = tokio::task::spawn_blocking(move || repository.save(&stored))
            .await
            .map_err(|error| SettingsError::Storage(error.to_string()))
            .and_then(|result| result);
        let mut state = self.owner.state.lock().expect("settings mutex poisoned");
        if result.is_err() && state.save_generation != generation {
            return result;
        }
        let mut next = (*state.snapshot).clone();
        match &result {
            Ok(()) => {
                next.persisted_revision = Some(snapshot.revision);
                next.persistence = if next.revision == snapshot.revision {
                    PersistenceState::Saved(snapshot.revision)
                } else {
                    PersistenceState::Pending
                };
            }
            Err(error) => {
                next.persistence = PersistenceState::Failed {
                    revision: snapshot.revision,
                    error: error.clone(),
                };
            }
        }
        state.snapshot = Arc::new(next);
        self.owner.updates.send_replace(Arc::clone(&state.snapshot));
        result
    }
}

impl Lifecycle for SettingsLifecycle {
    type Error = SettingsError;
    async fn run(self, stop: CancellationToken) -> Result<(), Self::Error> {
        let _ = self.persist().await;
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => { self.owner.close(); return self.persist().await; }
                _ = self.owner.save.notified() => { let _ = self.persist().await; }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn worker_configuration_commits_all_fields_once_or_none() {
        let repository = Arc::new(MemorySettingsRepository::new());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()), repository: repository.clone(),
        }).await.unwrap();
        let owner = lifecycle.owner();
        let revision = owner.snapshot_all().unwrap().revision;
        let preference = WorkerExecutionPreference { backend: crate::ai_runtime::native_model::NativeBackend::Wgpu, gpu: None };
        let edits = vec![WorkerInferenceEdit::Parameter(InferenceParameter::Steps, 20), WorkerInferenceEdit::Parameter(InferenceParameter::Seed, 123)];
        let tts = SpeechModelReference::rust("f5_tts_ru", "a".repeat(64));
        let rvc = InstalledWorkerReference { model_id: "rvc_v2".into(), revision: "b".repeat(64) };
        let conversion = WorkerConversionCommit {
            edits: vec![WorkerVoiceConversionEdit { model: tts.clone(), enabled: true }],
            rvc_selection: Some((rvc.clone(), Some(preference))),
        };
        owner.commit_worker_configuration(revision,"f5-tts","f5_tts_ru",Some(preference),edits,conversion).unwrap();
        let saved = owner.snapshot_all().unwrap();
        assert_eq!(saved.revision,revision+1);
        let options = saved.values.worker_inference.options("f5-tts","f5_tts_ru");
        assert_eq!(options.value(InferenceParameter::Steps),20);
        assert_eq!(options.value(InferenceParameter::Seed),123);
        assert_eq!(saved.values.native_workers.for_package("f5-tts").unwrap().get("f5_tts_ru"),Some(&preference));
        assert!(saved.values.speech.rvc_enabled_for(&tts));
        assert_eq!(saved.values.speech.rvc_model, Some(rvc.clone()));
        assert_eq!(saved.values.native_workers.for_package("rvc-v2").unwrap().get("rvc_v2"), Some(&preference));
        assert!(owner.commit_worker_configuration(revision,"f5-tts","f5_tts_ru",None,vec![],WorkerConversionCommit::default()).is_err());
        assert!(owner.commit_worker_configuration(saved.revision,"f5-tts","f5_tts_ru",None,vec![WorkerInferenceEdit::Parameter(InferenceParameter::Steps,25),WorkerInferenceEdit::Parameter(InferenceParameter::Seed,-1)],WorkerConversionCommit::default()).is_err());
        let foreign = WorkerConversionCommit { edits: vec![WorkerVoiceConversionEdit { model: SpeechModelReference::rust("other", "c".repeat(64)), enabled: true }], rvc_selection: None };
        assert!(owner.commit_worker_configuration(saved.revision,"f5-tts","f5_tts_ru",None,vec![WorkerInferenceEdit::Parameter(InferenceParameter::Steps,25)],foreign).is_err());
        assert_eq!(owner.snapshot_all().unwrap().revision,saved.revision);
        assert_eq!(owner.snapshot_all().unwrap().values.worker_inference.options("f5-tts","f5_tts_ru"),options);
        lifecycle.persist().await.unwrap();
        let persisted = repository.load().unwrap().settings;
        assert_eq!(persisted.worker_inference.options("f5-tts","f5_tts_ru"),options);
        assert!(persisted.speech.rvc_enabled_for(&tts));
        assert_eq!(persisted.speech.rvc_model, Some(rvc));
    }

    #[tokio::test]
    async fn rvc_selection_persists_receipt_and_execution_together() {
        let repository = Arc::new(MemorySettingsRepository::new());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        let model = InstalledWorkerReference {
            model_id: "rvc_v2".into(),
            revision: "a".repeat(64),
        };
        let preference = WorkerExecutionPreference {
            backend: crate::ai_runtime::native_model::NativeBackend::Cpu,
            gpu: None,
        };
        lifecycle
            .owner
            .commit_rvc_selection(None, model.clone(), Some(preference))
            .unwrap();
        assert!(
            lifecycle
                .owner
                .commit_rvc_selection(None, model.clone(), None)
                .is_err()
        );
        lifecycle.persist().await.unwrap();
        let saved = repository.load().unwrap().settings;
        assert_eq!(saved.speech.rvc_model, Some(model));
        assert_eq!(
            saved
                .native_workers
                .for_package("rvc-v2")
                .unwrap()
                .get("rvc_v2"),
            Some(&preference)
        );
    }

    struct GatedFailure {
        entered: Mutex<Option<oneshot::Sender<()>>>,
        release: Arc<Barrier>,
    }
    impl SettingsRepository for GatedFailure {
        fn migrate(&self) -> Result<(), SettingsError> {
            Err(SettingsError::Storage("not used".into()))
        }
        fn load(&self) -> Result<StoredSettings, SettingsError> {
            Err(SettingsError::Storage("not used".into()))
        }
        fn save(&self, _: &StoredSettings) -> Result<(), SettingsError> {
            if let Some(entered) = self.entered.lock().unwrap().take() {
                let _ = entered.send(());
            }
            self.release.wait();
            Err(SettingsError::Storage("old attempt failed".into()))
        }
    }

    #[tokio::test]
    async fn old_save_failure_cannot_overwrite_explicit_retry() {
        let (entered, started) = oneshot::channel();
        let release = Arc::new(Barrier::new(2));
        let repository = Arc::new(GatedFailure {
            entered: Mutex::new(Some(entered)),
            release: Arc::clone(&release),
        });
        let lifecycle = Arc::new(
            SettingsLifecycle::prepare(SettingsConfig {
                source: SettingsSource::initial(AppSettings::initial_profile()),
                repository,
            })
            .await
            .unwrap(),
        );
        let saving = Arc::clone(&lifecycle);
        let save = tokio::spawn(async move { saving.persist().await });
        started.await.unwrap();
        lifecycle.owner.request_save().unwrap();
        tokio::task::spawn_blocking(move || release.wait())
            .await
            .unwrap();
        assert!(save.await.unwrap().is_err());
        assert_eq!(
            lifecycle.owner.state.lock().unwrap().snapshot.persistence,
            PersistenceState::Pending
        );
    }
    struct GuideFailOnce {
        attempts: std::sync::atomic::AtomicUsize,
        saved: Mutex<Option<StoredSettings>>,
    }

    impl SettingsRepository for GuideFailOnce {
        fn migrate(&self) -> Result<(), SettingsError> {
            Ok(())
        }

        fn load(&self) -> Result<StoredSettings, SettingsError> {
            self.saved
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| SettingsError::Storage("no durable snapshot".into()))
        }

        fn save(&self, snapshot: &StoredSettings) -> Result<(), SettingsError> {
            use std::sync::atomic::Ordering;
            if self.attempts.fetch_add(1, Ordering::SeqCst) == 1 {
                return Err(SettingsError::Storage("injected disk failure".into()));
            }
            *self.saved.lock().unwrap() = Some(snapshot.clone());
            Ok(())
        }
    }

    #[tokio::test]
    async fn guide_level_and_page_survive_failed_save_only_after_retry() {
        let repository = Arc::new(GuideFailOnce {
            attempts: std::sync::atomic::AtomicUsize::new(0),
            saved: Mutex::new(None),
        });
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let owner = lifecycle.owner();
        let baseline = repository.load().unwrap();
        let before = owner.snapshot_all().unwrap().revision;

        owner
            .edit::<OnboardingSettings>(|state| {
                state.guide_level = GuideLevel::Full;
                state.guide_page = 2;
            })
            .unwrap();
        assert_eq!(owner.snapshot_all().unwrap().revision, before + 1);
        let error = lifecycle.persist().await.unwrap_err();
        assert!(error.to_string().contains("injected disk failure"));
        let after_failure = owner.snapshot_all().unwrap();
        assert_eq!(
            after_failure.values.onboarding.guide_level,
            GuideLevel::Full
        );
        assert_eq!(after_failure.values.onboarding.guide_page, 2);
        assert_eq!(after_failure.persisted_revision, Some(before));
        assert_eq!(repository.load().unwrap(), baseline);
        assert!(matches!(
            after_failure.persistence,
            PersistenceState::Failed { revision, .. } if revision == before + 1
        ));

        owner.request_save().unwrap();
        lifecycle.persist().await.unwrap();
        let durable = repository.load().unwrap();
        assert_eq!(durable.revision, before + 1);
        assert_eq!(durable.settings.onboarding.guide_level, GuideLevel::Full);
        assert_eq!(durable.settings.onboarding.guide_page, 2);
        let after_retry = owner.snapshot_all().unwrap();
        assert_eq!(after_retry.persisted_revision, Some(after_retry.revision));
        assert_eq!(after_retry.persistence, PersistenceState::Saved(before + 1));
    }

    #[tokio::test]
    async fn failed_guide_retry_includes_intervening_unrelated_settings_edit() {
        let repository = Arc::new(GuideFailOnce {
            attempts: std::sync::atomic::AtomicUsize::new(0),
            saved: Mutex::new(None),
        });
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let owner = lifecycle.owner();
        owner
            .edit::<OnboardingSettings>(|state| {
                state.guide_level = GuideLevel::Full;
                state.guide_page = 2;
            })
            .unwrap();
        assert!(lifecycle.persist().await.is_err());
        assert_eq!(repository.load().unwrap().revision, 0);

        owner
            .edit::<InterfaceSettings>(|interface| {
                interface.language = Language::English;
            })
            .unwrap();
        let pending = owner.snapshot_all().unwrap();
        assert_eq!(pending.revision, 2);
        assert_eq!(pending.persisted_revision, Some(0));
        owner.request_save().unwrap();
        lifecycle.persist().await.unwrap();

        let saved = repository.load().unwrap();
        assert_eq!(saved.revision, 2);
        assert_eq!(saved.settings.onboarding.guide_level, GuideLevel::Full);
        assert_eq!(saved.settings.onboarding.guide_page, 2);
        assert_eq!(saved.settings.interface.language, Language::English);
        assert_eq!(owner.snapshot_all().unwrap().persisted_revision, Some(2));
    }
}
