mod instance_lease;
mod mcp;
mod migration;
mod model;
mod roleplay;
pub use mcp::McpSettings;
pub use roleplay::RoleplayMode;
mod persistence;
mod runtime_selection;
#[cfg(test)]
mod runtime_version_tests;
mod runtime_versions;
#[cfg(test)]
mod section_version_tests;
use runtime_versions::{RuntimeEdit, RuntimeVersions};
mod speech;
pub(crate) mod speech_input;
pub use persistence::SettingsDomain;
mod profile;
pub(crate) mod python_folder;
pub(crate) mod storage;
mod transfer;
pub use profile::{ModelRequirement, ProfileRequirements};
pub use python_folder::{PythonFolderReview, PythonUndo};
mod worker_inference;
mod workers;
pub use worker_inference::{
    InferenceParameter, SileroVoice, VoiceControls, WorkerInferenceEdit, WorkerInferenceOptions,
    WorkerInferenceSettings, WorkerVoiceConversionEdit, silero_speakers,
};

pub use crate::generation_contract::PresetId;
pub(crate) use instance_lease::SettingsInstanceLease;
pub(crate) use migration::SettingsStartupMigration;
pub use migration::{PythonSettingsMigration, PythonSettingsPreview, RustSettingsMigration};
pub use model::*;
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

impl From<crate::voice::VolumeError> for SettingsError {
    fn from(error: crate::voice::VolumeError) -> Self {
        Self::Validation(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceState {
    Pending,
    /// Repository acknowledged publication, not hardware power-loss certification.
    Saved(u64),
    Failed {
        revision: u64,
        error: SettingsError,
    },
}

#[derive(Debug, Clone)]
pub struct SettingsSnapshot {
    pub closed: bool,
    pub revision: u64,
    pub values: AppSettings,
    pub persisted_revision: Option<u64>,
    pub persistence: PersistenceState,
}

/// Session-local identity of the selected microphone, including coalesced round trips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsrDeviceSnapshot {
    pub audio_backend: String,
    pub device_id: String,
    pub epoch: u64,
    pub closed: bool,
}

impl AsrDeviceSnapshot {
    fn new(asr: &AsrPreferences, epoch: u64) -> Self {
        Self {
            audio_backend: asr.audio_backend.clone(),
            device_id: asr.device_id.clone(),
            epoch,
            closed: false,
        }
    }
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
    durable: Option<Arc<StoredSettings>>,
    atomic_domains: persistence::AtomicDomains,
    initial_revision: u64,
    sections: model::SectionOwners,
    runtime: RuntimeVersions,
    font_size_revision: u64,
    chat_presentation_revision: u64,
    memory_profile_revision: u64,
    worker_recipe_speech_revision: u64,
    // Read-only aggregate for subscribers, persistence and coherent cross-section reads.
    snapshot: Arc<SettingsSnapshot>,
    closed: bool,
    save_generation: u64,
    asr_policy_epoch: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct SectionKey(fn(&model::SectionOwners) -> u64);

impl SectionKey {
    pub(crate) fn of<T: SettingsSection>() -> Self {
        Self(|sections| T::owner(sections).revision)
    }
}

enum RevisionScope<'a> {
    All,
    Section(SectionKey),
    FontSize,
    ChatPresentation,
    MemoryProfile,
    Runtime(RuntimeEdit<'a>),
    WorkerRecipe,
}

impl State {
    fn section<T: SettingsSection>(&self) -> &model::SectionOwner<T> {
        T::owner(&self.sections)
    }

    fn check_revision(&self, expected: u64, last_change: u64) -> Result<(), SettingsError> {
        if expected > self.snapshot.revision || expected < last_change {
            return Err(SettingsError::Conflict {
                expected,
                actual: self.snapshot.revision,
            });
        }
        Ok(())
    }

    fn section_revision<T: SettingsSection>(&self) -> u64 {
        self.last_change(RevisionScope::Section(SectionKey::of::<T>()))
    }
    fn last_change(&self, scope: RevisionScope<'_>) -> u64 {
        match scope {
            RevisionScope::All => self.snapshot.revision,
            RevisionScope::Section(key) => key.0(&self.sections),
            RevisionScope::FontSize => self.font_size_revision,
            RevisionScope::ChatPresentation => self.chat_presentation_revision,
            RevisionScope::MemoryProfile => self.memory_profile_revision,
            RevisionScope::Runtime(edit) => self.runtime.last_change(edit, self),
            RevisionScope::WorkerRecipe => self
                .section_revision::<NativeWorkerSettings>()
                .max(self.section_revision::<WorkerInferenceSettings>())
                .max(self.section_revision::<TensorRtSettings>())
                .max(self.worker_recipe_speech_revision)
                .max(self.section_revision::<NativeKnowledgeSettings>()),
        }
    }
}

pub(crate) struct SettingsOwner {
    state: Mutex<State>,
    updates: watch::Sender<Arc<SettingsSnapshot>>,
    asr_device: watch::Sender<AsrDeviceSnapshot>,
    save: Notify,
}

impl SettingsOwner {
    pub(crate) fn subscribe(&self) -> watch::Receiver<Arc<SettingsSnapshot>> {
        self.updates.subscribe()
    }

    pub(crate) fn observe_asr_device(&self) -> watch::Receiver<AsrDeviceSnapshot> {
        self.asr_device.subscribe()
    }

    pub(crate) fn asr_policy(&self) -> (AsrPreferences, u64) {
        let state = self.state.lock().expect("settings mutex poisoned");
        (
            state.section::<SpeechSettings>().value.asr.clone(),
            state.asr_policy_epoch,
        )
    }

    pub(crate) fn snapshot<T: SettingsSection>(&self) -> Result<SectionSnapshot<T>, SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        Ok(SectionSnapshot {
            revision: state.snapshot.revision,
            value: state.section::<T>().value.clone(),
        })
    }
    pub(crate) fn snapshot_all(&self) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        Ok(Arc::clone(&state.snapshot))
    }

    /// Checks all dependencies against one state, including changes reverted since the snapshot.
    pub(crate) fn check_sections_since(
        &self,
        expected: u64,
        sections: &[SectionKey],
    ) -> Result<(), SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        let last_change = sections
            .iter()
            .map(|&key| state.last_change(RevisionScope::Section(key)))
            .max()
            .ok_or_else(|| SettingsError::Validation("no settings sections specified".into()))?;
        state.check_revision(expected, last_change)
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
        Ok(SettingsTransfer::portable(StoredSettings {
            revision: snapshot.revision,
            settings: snapshot.values.clone(),
        })?)
    }

    pub(crate) fn import(
        &self,
        expected_revision: u64,
        transfer: SettingsTransfer,
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        self.try_change(Some(expected_revision), move |settings| {
            transfer.import_profile(settings)
        })
    }
    pub(crate) fn replace<T: SettingsSection>(
        &self,
        expected_revision: u64,
        value: T,
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        self.edit_section(Some(expected_revision), |current| *current = value)
    }
    /// The edit must be short and must not block or re-enter SettingsApi.
    pub(crate) fn edit<T: SettingsSection>(
        &self,
        edit: impl FnOnce(&mut T),
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        self.edit_section(None, edit)
    }

    pub(crate) fn edit_section<T: SettingsSection>(
        &self,
        expected: Option<u64>,
        edit: impl FnOnce(&mut T),
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        self.edit_draft(expected, |draft| {
            edit(draft);
            Ok(())
        })
    }

    pub(crate) fn worker_recipe_snapshot(
        &self,
    ) -> Result<(u64, Arc<SettingsSnapshot>), SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        Ok((
            state.last_change(RevisionScope::WorkerRecipe),
            state.snapshot.clone(),
        ))
    }
    pub(crate) fn commit_worker_installation(
        &self,
        expected: u64,
        edit: impl FnOnce(&mut NativeWorkerSettings),
    ) -> Result<(), SettingsError> {
        self.try_change_owned(
            Some(expected),
            RevisionScope::WorkerRecipe,
            false,
            |values| {
                edit(&mut values.native_workers);
                Ok(())
            },
        )?;
        Ok(())
    }

    pub(crate) fn edit_checked<T: SettingsSection>(
        &self,
        edit: impl FnOnce(&mut T) -> Result<(), SettingsError>,
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        self.edit_draft(None, edit)
    }

    fn edit_draft<T: SettingsSection>(
        &self,
        expected: Option<u64>,
        edit: impl FnOnce(&mut T) -> Result<(), SettingsError>,
    ) -> Result<SectionSnapshot<T>, SettingsError> {
        let editor = {
            let state = self.state.lock().expect("settings mutex poisoned");
            Arc::clone(&state.section::<T>().editor)
        };
        let _writer = editor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (base, mut value) = {
            let state = self.state.lock().expect("settings mutex poisoned");
            if state.closed {
                return Err(SettingsError::Stopped);
            }
            let section = state.section::<T>();
            if let Some(expected) = expected {
                state.check_revision(expected, section.revision)?;
            }
            (state.snapshot.revision, section.value.clone())
        };
        edit(&mut value)?;
        value.validate_section()?;
        // Imports and coordinated edits can publish during a draft. Only a
        // change to this section invalidates it, including a change and revert.
        let mut state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        let section = state.section::<T>();
        state.check_revision(base, section.revision)?;
        if section.value != value {
            let mut next = state.sections.project();
            value.clone().replace(&mut next);
            self.publish(&mut state, next, false, |sections, _, revision| {
                value.clone().commit_to(sections, revision);
            })?;
        }
        Ok(SectionSnapshot {
            revision: state.snapshot.revision,
            value,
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
    pub(crate) fn apply_font_size(&self, revision: u64, size: u16) -> Result<(), SettingsError> {
        self.try_change_owned(Some(revision), RevisionScope::FontSize, false, |values| {
            values.interface.font_size = size;
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn apply_chat_presentation(
        &self,
        revision: u64,
        presentation: ChatPresentationSettings,
    ) -> Result<(), SettingsError> {
        self.try_change_owned(
            Some(revision),
            RevisionScope::ChatPresentation,
            false,
            |values| {
                values.interface.chat_presentation = presentation;
                Ok(())
            },
        )?;
        Ok(())
    }

    pub(crate) fn apply_memory_profile(
        &self,
        revision: u64,
        profile: MemoryProfile,
    ) -> Result<(), SettingsError> {
        self.try_change_owned(
            Some(revision),
            RevisionScope::MemoryProfile,
            false,
            |values| {
                profile.apply(values);
                Ok(())
            },
        )?;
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
    fn try_change(
        &self,
        expected: Option<u64>,
        change: impl FnOnce(&mut AppSettings) -> Result<(), SettingsError>,
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        self.try_change_owned(expected, RevisionScope::All, false, change)
    }

    fn try_change_owned(
        &self,
        expected: Option<u64>,
        scope: RevisionScope<'_>,
        knowledge_owner: bool,
        change: impl FnOnce(&mut AppSettings) -> Result<(), SettingsError>,
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        let mut state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        if let Some(expected) = expected {
            state.check_revision(expected, state.last_change(scope))?;
        }
        let mut values = state.sections.project();
        change(&mut values)?;
        values.validate_changes(Some(&state.snapshot.values))?;
        if values == state.snapshot.values {
            return Ok(Arc::clone(&state.snapshot));
        }
        self.publish(
            &mut state,
            values,
            knowledge_owner,
            model::SectionOwners::commit,
        )
    }

    fn publish(
        &self,
        state: &mut State,
        values: AppSettings,
        knowledge_owner: bool,
        commit: impl FnOnce(&mut model::SectionOwners, &AppSettings, u64),
    ) -> Result<Arc<SettingsSnapshot>, SettingsError> {
        if !knowledge_owner
            && values.native_knowledge != state.section::<NativeKnowledgeSettings>().value
        {
            return Err(SettingsError::Validation(
                "Native knowledge selection must be changed through the running AI Hub owner"
                    .into(),
            ));
        }
        let revision = state
            .snapshot
            .revision
            .checked_add(1)
            .ok_or_else(|| SettingsError::Validation("revision exhausted".into()))?;
        let asr_policy_epoch = state
            .asr_policy_epoch
            .checked_add(u64::from(
                values.speech.asr != state.snapshot.values.speech.asr,
            ))
            .ok_or_else(|| SettingsError::Validation("ASR policy epoch exhausted".into()))?;
        let generation = state
            .save_generation
            .checked_add(1)
            .ok_or_else(|| SettingsError::Validation("save generation exhausted".into()))?;
        let snapshot = Arc::new(SettingsSnapshot {
            closed: false,
            revision,
            values,
            persisted_revision: state.snapshot.persisted_revision,
            persistence: PersistenceState::Pending,
        });
        let before = Arc::clone(&state.snapshot);
        state
            .atomic_domains
            .record(&before.values, &snapshot.values, revision);
        commit(&mut state.sections, &snapshot.values, revision);
        state
            .runtime
            .record(&before.values, &snapshot.values, revision);
        if state.section_revision::<SpeechSettings>() == revision
            && !before
                .values
                .speech
                .same_worker_recipe_inputs(&snapshot.values.speech)
        {
            state.worker_recipe_speech_revision = revision;
        }
        if before.values.interface.font_size != snapshot.values.interface.font_size {
            state.font_size_revision = revision;
        }
        if before.values.interface.chat_presentation != snapshot.values.interface.chat_presentation
        {
            state.chat_presentation_revision = revision;
        }
        if !MemoryProfile::same_limits(&before.values, &snapshot.values) {
            state.memory_profile_revision = revision;
        }
        state.save_generation = generation;
        state.asr_policy_epoch = asr_policy_epoch;
        state.snapshot = Arc::clone(&snapshot);
        let previous = &before.values.speech.asr;
        let current = &snapshot.values.speech.asr;
        if previous.audio_backend != current.audio_backend
            || previous.device_id != current.device_id
        {
            // At most one increment per successful, overflow-checked settings revision.
            self.asr_device.send_modify(|device| {
                *device = AsrDeviceSnapshot::new(current, device.epoch + 1);
            });
        }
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
        self.asr_device.send_modify(|device| device.closed = true);
        self.updates.send_replace(Arc::clone(&state.snapshot));
    }
}

pub struct SettingsLifecycle {
    owner: Arc<SettingsOwner>,
    repository: Arc<dyn SettingsRepository>,
    persist_lock: tokio::sync::Mutex<()>,
}

impl SettingsLifecycle {
    pub(crate) async fn prepare(config: SettingsConfig) -> Result<Self, SettingsError> {
        let from_store = matches!(&config.source, SettingsSource::Stored);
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
        let durable = from_store.then(|| Arc::new(stored.clone()));
        let snapshot = Arc::new(SettingsSnapshot {
            closed: false,
            revision: stored.revision,
            values: stored.settings.clone(),
            persisted_revision: None,
            persistence: PersistenceState::Pending,
        });
        let (updates, _) = watch::channel(Arc::clone(&snapshot));
        let (asr_device, _) =
            watch::channel(AsrDeviceSnapshot::new(&snapshot.values.speech.asr, 0));
        Ok(Self {
            owner: Arc::new(SettingsOwner {
                state: Mutex::new(State {
                    durable,
                    atomic_domains: Default::default(),
                    initial_revision: stored.revision,
                    sections: model::SectionOwners::new(stored.settings, stored.revision),
                    runtime: Default::default(),
                    font_size_revision: stored.revision,
                    chat_presentation_revision: stored.revision,
                    memory_profile_revision: stored.revision,
                    worker_recipe_speech_revision: stored.revision,
                    snapshot,
                    closed: false,
                    save_generation: 0,
                    asr_policy_epoch: 0,
                }),
                updates,
                asr_device,
                save: Notify::new(),
            }),
            repository: config.repository,
            persist_lock: Default::default(),
        })
    }
    pub(crate) fn owner(&self) -> Arc<SettingsOwner> {
        Arc::clone(&self.owner)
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
    async fn grouped_revisions_preserve_unrelated_edits_and_reject_stale_plans() {
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: Arc::new(MemorySettingsRepository::new()),
        })
        .await
        .unwrap();
        let owner = lifecycle.owner();
        let (recipe, original) = owner.worker_recipe_snapshot().unwrap();
        owner
            .edit::<VoiceSettings>(|voice| voice.volume = Volume::new(31).unwrap())
            .unwrap();
        owner
            .apply_memory_profile(original.revision, MemoryProfile::Large)
            .unwrap();
        let large = owner.snapshot_all().unwrap();
        owner
            .apply_memory_profile(large.revision, MemoryProfile::Optimized)
            .unwrap();
        owner
            .apply_memory_profile(owner.snapshot_all().unwrap().revision, MemoryProfile::Large)
            .unwrap();
        assert!(matches!(
            owner.apply_memory_profile(large.revision, MemoryProfile::Balanced),
            Err(SettingsError::Conflict { .. })
        ));
        assert_eq!(owner.worker_recipe_snapshot().unwrap().0, recipe);
        owner
            .edit::<SpeechSettings>(|speech| {
                speech.asr.pause_while_speaking = !speech.asr.pause_while_speaking
            })
            .unwrap();
        assert_eq!(owner.worker_recipe_snapshot().unwrap().0, recipe);
        owner.commit_worker_installation(recipe, |_| {}).unwrap();
        owner
            .commit_speech_selection_since(
                original.revision,
                crate::ai_contract::AiService::Asr,
                Some(SpeechModelReference::rust("fixture", "gigaam-v3")),
                None,
            )
            .unwrap();
        assert!(matches!(
            owner.commit_worker_installation(recipe, |_| panic!("stale installation")),
            Err(SettingsError::Conflict { .. })
        ));
        owner
            .commit_worker_configuration(
                original.revision,
                "f5-tts",
                "f5_tts_ru",
                None,
                vec![],
                WorkerConversionCommit::default(),
            )
            .unwrap();
        assert_eq!(
            owner.snapshot::<VoiceSettings>().unwrap().value.volume,
            Volume::new(31).unwrap()
        );
    }

    #[tokio::test]
    async fn section_revision_check_is_read_only_and_rejects_stale_dependencies() {
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: Arc::new(MemorySettingsRepository::new()),
        })
        .await
        .unwrap();
        let owner = lifecycle.owner();
        let link = SectionKey::of::<GameLinkSettings>();
        let capture = SectionKey::of::<CaptureSettings>();
        let original = owner.snapshot_all().unwrap().revision;
        owner
            .edit::<VoiceSettings>(|voice| voice.volume = Volume::new(31).unwrap())
            .unwrap();
        let current = owner.snapshot_all().unwrap();
        let updates = owner.subscribe();
        let generation = owner.state.lock().unwrap().save_generation;
        assert_eq!(
            owner.check_sections_since(original, &[link, capture]),
            Ok(())
        );
        assert!(matches!(
            owner.check_sections_since(current.revision + 1, &[link]),
            Err(SettingsError::Conflict { .. })
        ));
        assert!(matches!(
            owner.check_sections_since(original, &[]),
            Err(SettingsError::Validation(_))
        ));
        assert!(Arc::ptr_eq(&current, &owner.snapshot_all().unwrap()));
        assert_eq!(owner.state.lock().unwrap().save_generation, generation);
        assert!(!updates.has_changed().unwrap());

        for _ in 0..2 {
            owner
                .edit::<CaptureSettings>(|c| c.game_images_allowed = !c.game_images_allowed)
                .unwrap();
        }
        let restored = owner.snapshot_all().unwrap();
        assert_eq!(current.values.capture, restored.values.capture);
        assert_eq!(owner.check_sections_since(original, &[link]), Ok(()));
        for dependencies in [[link, capture], [capture, link]] {
            assert_eq!(
                owner.check_sections_since(original, &dependencies),
                Err(SettingsError::Conflict {
                    expected: original,
                    actual: restored.revision,
                })
            );
        }
        owner
            .check_sections_since(restored.revision, &[link, capture])
            .unwrap();
        owner.close();
        assert_eq!(
            owner.check_sections_since(restored.revision, &[link, capture]),
            Err(SettingsError::Stopped)
        );
    }

    #[tokio::test]
    async fn section_conflicts_reject_aba_but_allow_unrelated_changes() {
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: Arc::new(MemorySettingsRepository::new()),
        })
        .await
        .unwrap();
        let owner = lifecycle.owner();
        let original = owner.snapshot::<InterfaceSettings>().unwrap();
        owner
            .edit::<VoiceSettings>(|voice| voice.volume = Volume::new(31).unwrap())
            .unwrap();
        let mut draft = original.value.clone();
        draft.font_size += 1;
        let edited = owner.replace(original.revision, draft.clone()).unwrap();
        owner.replace(edited.revision, original.value).unwrap();
        assert!(matches!(
            owner.replace(original.revision, draft),
            Err(SettingsError::Conflict { .. })
        ));
        assert_eq!(
            owner
                .snapshot::<VoiceSettings>()
                .unwrap()
                .value
                .volume
                .get(),
            31
        );
    }

    #[tokio::test]
    async fn live_profile_rejects_nonportable_bindings_on_either_side_without_a_revision() {
        for local_path in [true, false] {
            let mut local = AppSettings::initial_profile();
            let mut incoming = local.clone();
            incoming.interface.language = Language::English;
            let external = if local_path {
                &mut local
            } else {
                &mut incoming
            };
            external.speech.tts.default_voice_id = r"\\server\shared\voice.wav".into();
            let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
                source: SettingsSource::initial(local),
                repository: Arc::new(MemorySettingsRepository::new()),
            })
            .await
            .unwrap();
            let owner = lifecycle.owner();
            let before = owner.snapshot_all().unwrap();
            let transfer = SettingsTransfer::new(StoredSettings {
                revision: 99,
                settings: incoming,
            })
            .unwrap();
            assert!(matches!(
                owner.import(before.revision, transfer),
                Err(SettingsError::Validation(_))
            ));
            let after = owner.snapshot_all().unwrap();
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.values, before.values);
            lifecycle.persist().await.unwrap();
        }
    }

    #[tokio::test]
    async fn live_profile_import_preserves_local_mcp_policy() {
        let mut local = AppSettings::initial_profile();
        local.capture.camera.device_id = Some("private-camera".into());
        local.speech.asr.device_id = "private-microphone".into();
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(local.clone()),
            repository: Arc::new(MemorySettingsRepository::new()),
        })
        .await
        .unwrap();
        let mut incoming = local.clone();
        let export =
            String::from_utf8(lifecycle.owner().export().unwrap().encode().unwrap()).unwrap();
        assert!(!export.contains("private-camera") && !export.contains("private-microphone"));
        incoming.capture.camera.device_id = Some("foreign".into());
        incoming.speech.asr.device_id = "foreign".into();
        incoming.mcp = McpSettings {
            endpoint: "http://127.0.0.1:8767/other".into(),
            allow_content: true,
            ..incoming.mcp
        };
        incoming.interface.language = Language::English;
        let transfer = SettingsTransfer::new(StoredSettings {
            revision: 99,
            settings: incoming,
        })
        .unwrap();
        let snapshot = lifecycle.owner().import(0, transfer).unwrap();
        assert_eq!(snapshot.values.mcp, local.mcp);
        assert_eq!(
            snapshot.values.capture.camera.device_id,
            local.capture.camera.device_id
        );
        assert_eq!(
            snapshot.values.speech.asr.device_id,
            local.speech.asr.device_id
        );
        assert_eq!(snapshot.values.interface.language, Language::English);
        lifecycle.persist().await.unwrap();
        assert_eq!(lifecycle.repository.load().unwrap().settings.mcp, local.mcp);
    }

    #[tokio::test]
    async fn worker_configuration_commits_all_fields_once_or_none() {
        let repository = Arc::new(MemorySettingsRepository::new());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        let owner = lifecycle.owner();
        let revision = owner.snapshot_all().unwrap().revision;
        let preference = WorkerExecutionPreference {
            backend: crate::ai_contract::NativeBackend::Wgpu,
            gpu: None,
        };
        let edits = vec![
            WorkerInferenceEdit::Parameter(InferenceParameter::Steps, 20),
            WorkerInferenceEdit::Parameter(InferenceParameter::Seed, 123),
        ];
        let tts = SpeechModelReference::rust("f5_tts_ru", "f5-tts");
        let rvc = InstalledWorkerReference {
            model_id: "rvc_v2".into(),
            package_id: "rvc-v2".into(),
        };
        let conversion = WorkerConversionCommit {
            edits: vec![WorkerVoiceConversionEdit {
                model: tts.clone(),
                enabled: true,
            }],
            rvc_selection: Some((rvc.clone(), Some(preference))),
        };
        owner
            .commit_worker_configuration(
                revision,
                "f5-tts",
                "f5_tts_ru",
                Some(preference),
                edits,
                conversion,
            )
            .unwrap();
        let saved = owner.snapshot_all().unwrap();
        assert_eq!(saved.revision, revision + 1);
        let options = saved.values.worker_inference.options("f5-tts", "f5_tts_ru");
        assert_eq!(options.value(InferenceParameter::Steps), 20);
        assert_eq!(options.value(InferenceParameter::Seed), 123);
        assert_eq!(
            saved
                .values
                .native_workers
                .for_package("f5-tts")
                .unwrap()
                .get("f5_tts_ru"),
            Some(&preference)
        );
        assert!(saved.values.speech.rvc_enabled_for(&tts));
        assert_eq!(saved.values.speech.rvc_model, Some(rvc.clone()));
        assert_eq!(
            saved
                .values
                .native_workers
                .for_package("rvc-v2")
                .unwrap()
                .get("rvc_v2"),
            Some(&preference)
        );
        assert!(
            owner
                .commit_worker_configuration(
                    revision,
                    "f5-tts",
                    "f5_tts_ru",
                    None,
                    vec![],
                    WorkerConversionCommit::default()
                )
                .is_err()
        );
        assert!(
            owner
                .commit_worker_configuration(
                    saved.revision,
                    "f5-tts",
                    "f5_tts_ru",
                    None,
                    vec![
                        WorkerInferenceEdit::Parameter(InferenceParameter::Steps, 25),
                        WorkerInferenceEdit::Parameter(InferenceParameter::Seed, -1)
                    ],
                    WorkerConversionCommit::default()
                )
                .is_err()
        );
        let foreign = WorkerConversionCommit {
            edits: vec![WorkerVoiceConversionEdit {
                model: SpeechModelReference::rust("other", "c".repeat(64)),
                enabled: true,
            }],
            rvc_selection: None,
        };
        assert!(
            owner
                .commit_worker_configuration(
                    saved.revision,
                    "f5-tts",
                    "f5_tts_ru",
                    None,
                    vec![WorkerInferenceEdit::Parameter(
                        InferenceParameter::Steps,
                        25
                    )],
                    foreign
                )
                .is_err()
        );
        assert_eq!(owner.snapshot_all().unwrap().revision, saved.revision);
        assert_eq!(
            owner
                .snapshot_all()
                .unwrap()
                .values
                .worker_inference
                .options("f5-tts", "f5_tts_ru"),
            options
        );
        lifecycle.persist().await.unwrap();
        let persisted = repository.load().unwrap().settings;
        assert_eq!(
            persisted.worker_inference.options("f5-tts", "f5_tts_ru"),
            options
        );
        assert!(persisted.speech.rvc_enabled_for(&tts));
        assert_eq!(persisted.speech.rvc_model, Some(rvc));
    }

    #[tokio::test]
    async fn editing_an_inactive_tts_never_retargets_the_active_conversion() {
        use crate::ai_contract::AiService::Tts;
        let a = SpeechModelReference::rust("voice", "silero-tts");
        let b = SpeechModelReference::rust("voice", "f5-tts");
        let mut initial = AppSettings::initial_profile();
        initial.speech.select_model(Tts, Some(a.clone())).unwrap();
        let repository = Arc::new(MemorySettingsRepository::new());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(initial),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        let owner = lifecycle.owner();
        let rvc = InstalledWorkerReference {
            package_id: "rvc-v2".into(),
            model_id: "rvc_v2".into(),
        };
        let revision = owner.snapshot_all().unwrap().revision;
        owner
            .commit_worker_configuration(
                revision,
                "f5-tts",
                "voice",
                None,
                vec![],
                WorkerConversionCommit {
                    edits: vec![WorkerVoiceConversionEdit {
                        model: b.clone(),
                        enabled: true,
                    }],
                    rvc_selection: Some((rvc.clone(), None)),
                },
            )
            .unwrap();
        let snapshot = owner.snapshot_all().unwrap();
        assert_eq!(snapshot.values.speech.rvc_model, None);
        assert_eq!(snapshot.values.speech.conversion_for(Some(&b)), Some(&rvc));
        owner
            .commit_speech_selection(Tts, Some(a.clone()), Some(b.clone()), None)
            .unwrap();
        assert!(
            owner
                .commit_rvc_selection(snapshot.revision, None, &rvc, None)
                .is_err()
        );
        lifecycle.persist().await.unwrap();
        let mut speech = repository.load().unwrap().settings.speech;
        assert_eq!(speech.rvc_model, Some(rvc));
        speech.select_model(Tts, Some(a)).unwrap();
        assert_eq!(speech.rvc_model, None);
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
            package_id: "rvc-v2".into(),
        };
        let preference = WorkerExecutionPreference {
            backend: crate::ai_contract::NativeBackend::Cpu,
            gpu: None,
        };
        let revision = lifecycle.owner.snapshot_all().unwrap().revision;
        lifecycle
            .owner
            .commit_rvc_selection(revision, None, &model, Some(preference))
            .unwrap();
        assert!(
            lifecycle
                .owner
                .commit_rvc_selection(revision, None, &model, None)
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

        fn save_report(
            &self,
            snapshot: &StoredSettings,
        ) -> Result<crate::portable::PublicationDurability, SettingsError> {
            self.save(snapshot)?;
            Ok(crate::portable::PublicationDurability::Durable)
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
