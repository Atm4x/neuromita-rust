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

/// Validated input. Portable encoding and local storage use separate contracts.
/// Preparation never mutates the live owner or its repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsTransfer {
    stored: StoredSettings,
    requirements: Option<ProfileRequirements>,
}

use super::{
    AppSettings, ProfileRequirements,
    profile::{Profile, UserPreferences},
};

fn validate_portable_resources(settings: &AppSettings) -> Result<(), SettingsTransferError> {
    let speech = &settings.speech;
    let mut labels = [&settings.voice.voice, &speech.tts.default_voice_id]
        .into_iter()
        .chain(speech.tts.character_voice_ids.values())
        .chain(speech.asr.model_languages.values());
    if labels.any(|id| id.contains(['/', '\\', ':']) || id.chars().any(char::is_control))
        || speech
            .asr
            .model_languages
            .keys()
            .any(|model| !crate::ai_contract::valid_identifier(model))
    {
        return Err(SettingsTransferError::InvalidValue(
            "portable speech preferences require model and voice IDs without paths".into(),
        ));
    }
    Ok(())
}

fn validate_requirements(list: &ProfileRequirements) -> Result<(), SettingsTransferError> {
    use crate::ai_contract::portable_component;
    list.validate()?;
    if list.models.iter().any(|item| {
        !portable_component(&item.worker) || !item.model.split('/').all(portable_component)
    }) {
        return Err(SettingsTransferError::InvalidEnvelope(
            "non-portable worker or model identifier".into(),
        ));
    }
    Ok(())
}

impl SettingsTransfer {
    pub fn portable(stored: StoredSettings) -> Result<Self, SettingsTransferError> {
        validate_portable_resources(&stored.settings)?;
        let mut settings = AppSettings::initial_profile();
        UserPreferences::read(&stored.settings).apply(&mut settings);
        Self::new(StoredSettings {
            revision: stored.revision,
            settings,
        })
    }

    pub fn with_requirements(stored: StoredSettings) -> Result<Self, SettingsTransferError> {
        let speech = &stored.settings.speech;
        if [&speech.tts_model, &speech.asr_model]
            .into_iter()
            .flatten()
            .any(|model| model.worker_id().is_none())
        {
            return Err(SettingsTransferError::InvalidValue(
                "component list cannot represent standalone or Python speech models; export preferences without requirements".into(),
            ));
        }
        let requirements = ProfileRequirements::from_settings(&stored.settings);
        validate_requirements(&requirements)?;
        let mut transfer = Self::portable(stored)?;
        transfer.requirements = Some(requirements);
        Ok(transfer)
    }

    pub fn requirements(&self) -> Option<&ProfileRequirements> {
        self.requirements.as_ref()
    }

    pub(super) fn import_profile(&self, local: &mut AppSettings) -> Result<(), SettingsError> {
        // A portable rollback cannot restore local resource paths overwritten by preferences.
        validate_portable_resources(local).map_err(|_| {
            SettingsError::Validation(
                "profile import would replace local speech bindings that cannot be exported".into(),
            )
        })?;
        validate_portable_resources(&self.stored.settings)?;
        self.apply_preferences(local);
        Ok(())
    }

    pub(super) fn apply_preferences(&self, local: &mut AppSettings) {
        UserPreferences::read(&self.stored.settings).apply(local);
    }

    pub fn new(stored: StoredSettings) -> Result<Self, SettingsTransferError> {
        stored
            .settings
            .validate()
            .map_err(|error| SettingsTransferError::InvalidValue(error.to_string()))?;
        Ok(Self {
            stored,
            requirements: None,
        })
    }

    pub fn prepare(
        format: SettingsImportFormat,
        bytes: &[u8],
    ) -> Result<Self, SettingsTransferError> {
        let stored = match format {
            SettingsImportFormat::Rust => return Self::decode(bytes),
            SettingsImportFormat::Python => PythonSettingsMigration.migrate(bytes)?,
        };
        Self::new(stored)
    }

    pub fn save_profile_copy(&self, path: &std::path::Path) -> Result<(), SettingsError> {
        let bytes = self.encode()?;
        crate::portable::space::require_for_file(path, [bytes.len() as u64])
            .and_then(|()| crate::portable::file_publication::atomic_create(path, &bytes))
            .map_err(|error| SettingsError::Storage(error.to_string()))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SettingsTransferError> {
        let document = crate::import_json::parse_unique_json(bytes)
            .map_err(|error| SettingsTransferError::InvalidEnvelope(error.0))?;
        let profile: Profile = serde_json::from_value(document)
            .map_err(|e| SettingsTransferError::InvalidEnvelope(e.to_string()))?;
        if let Some(requirements) = &profile.requirements {
            validate_requirements(requirements)?;
        }
        let mut settings = AppSettings::initial_profile();
        profile.preferences.apply(&mut settings);
        validate_portable_resources(&settings)?;
        let mut result = Self::new(StoredSettings {
            revision: profile.revision,
            settings,
        })?;
        result.requirements = profile.requirements;
        Ok(result)
    }

    pub fn decode_store(bytes: &[u8]) -> Result<Self, SettingsTransferError> {
        Self::new(RustSettingsMigration.migrate(bytes)?)
    }

    pub fn encode(&self) -> Result<Vec<u8>, SettingsTransferError> {
        validate_portable_resources(&self.stored.settings)?;
        Self::serialize(&Profile {
            revision: self.stored.revision,
            preferences: UserPreferences::read(&self.stored.settings),
            requirements: self.requirements.clone(),
        })
    }

    pub fn encode_store(&self) -> Result<Vec<u8>, SettingsTransferError> {
        Self::serialize(&self.stored)
    }

    fn serialize(value: &impl serde::Serialize) -> Result<Vec<u8>, SettingsTransferError> {
        let mut bytes = serde_json::to_vec_pretty(value)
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
