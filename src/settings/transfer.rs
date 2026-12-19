use thiserror::Error;

use crate::migration::Migration;

use super::{PythonSettingsMigration, RustSettingsMigration, SettingsError, StoredSettings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsImportFormat {
    Rust,
    Python,
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum SettingsTransferError {
    #[error("settings transfer is not valid JSON: {0}")]
    MalformedJson(String),
    #[error("settings transfer is not a complete envelope: {0}")]
    NotFullSettingsTransfer(String),
    #[error("invalid settings transfer: {0}")]
    InvalidEnvelope(String),
    #[error("invalid settings values: {0}")]
    InvalidValue(String),
    #[error(
        "Python settings need a target Rust settings profile; use PythonSettingsMigration::preview"
    )]
    PythonNeedsTarget,
    #[error("Python settings have unmapped fields (explicit approval required): {0:?}")]
    UnmappedPythonFields(Vec<String>),
}

impl From<SettingsTransferError> for SettingsError {
    fn from(error: SettingsTransferError) -> Self {
        match error {
            SettingsTransferError::InvalidValue(message) => Self::Validation(message),
            other => Self::Storage(other.to_string()),
        }
    }
}

/// A complete validated current-schema envelope, ready to export or apply.
/// Preparation never mutates the live owner or its repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsTransfer {
    stored: StoredSettings,
}

impl super::AppSettings {
    pub(super) fn retain_local(&mut self, local: &Self) {
        self.project_assignments(&local.assignments());
        self.mcp = local.mcp.clone();
        self.capture.camera.device_id.clone_from(&local.capture.camera.device_id);
        self.native_workers.clone_from(&local.native_workers);
        self.native_knowledge.clone_from(&local.native_knowledge);
        self.tensorrt.clone_from(&local.tensorrt);
        let speech = &mut self.speech;
        let here = &local.speech;
        speech.asr.device_id.clone_from(&here.asr.device_id);
        speech.asr.audio_backend.clone_from(&here.asr.audio_backend);
        speech.asr.enabled = here.asr.enabled;
        speech.asr_model.clone_from(&here.asr_model);
        speech.tts_model.clone_from(&here.tts_model);
        speech.voice_set.clone_from(&here.voice_set);
        speech.rvc_model.clone_from(&here.rvc_model);
        speech.tts_conversion.clone_from(&here.tts_conversion);
    }
}

impl SettingsTransfer {
    pub(super) fn portable(mut stored: StoredSettings) -> Result<Self, SettingsTransferError> {
        stored.settings.retain_local(&super::AppSettings::initial_profile());
        Self::new(stored)
    }

    pub fn new(stored: StoredSettings) -> Result<Self, SettingsTransferError> {
        stored
            .settings
            .validate()
            .map_err(|error| SettingsTransferError::InvalidValue(error.to_string()))?;
        Ok(Self { stored })
    }

    pub fn prepare(
        format: SettingsImportFormat,
        bytes: &[u8],
    ) -> Result<Self, SettingsTransferError> {
        let stored = match format {
            SettingsImportFormat::Rust => RustSettingsMigration.migrate(bytes)?,
            SettingsImportFormat::Python => PythonSettingsMigration.migrate(bytes)?,
        };
        Self::new(stored)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SettingsTransferError> {
        Self::prepare(SettingsImportFormat::Rust, bytes)
    }

    pub fn encode(&self) -> Result<Vec<u8>, SettingsTransferError> {
        let mut bytes = serde_json::to_vec_pretty(&self.stored)
            .map_err(|error| SettingsTransferError::InvalidEnvelope(error.to_string()))?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn stored(&self) -> &StoredSettings {
        &self.stored
    }

    pub fn into_stored(self) -> StoredSettings {
        self.stored
    }
}
