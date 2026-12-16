use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::Write,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::watch;

use super::{
    GenerationPreset, ProviderTemplate,
    gemini::{GeminiTemplate, GenerationSettings},
};

pub use crate::generation_contract::PresetId;

#[derive(Debug, Error)]
pub enum PresetCatalogError {
    #[error("preset catalog is unavailable")]
    Unavailable,
    #[error("preset {0:?} does not exist")]
    NotFound(PresetId),
    #[error("preset {0:?} is a runtime-only preset and cannot be edited")]
    RuntimeOnly(PresetId),
    #[error("preset identifier space is exhausted")]
    IdExhausted,
    #[error("invalid preset definition: {0}")]
    Invalid(String),
    #[error("credential reference is unavailable: {0}")]
    MissingCredential(String),
    #[error("preset storage error: {0}")]
    Storage(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeminiPresetDefinition {
    pub options: super::gemini::GeminiRequestOptions,
    pub transforms: Vec<super::MessageTransform>,
    pub endpoint: String,
    pub model: String,
    /// Explicit credential source; never the secret value itself.
    pub credential: super::CredentialReference,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetProtocol {
    Gemini,
    OpenAi(super::openai::OpenAiProtocol),
}

impl PresetProtocol {
    pub fn base_transforms(self) -> Vec<super::MessageTransform> {
        match self {
            Self::Gemini => Vec::new(),
            Self::OpenAi(protocol) => protocol.transforms(),
        }
    }
}

pub struct PresetTemplate {
    pub protocol: PresetProtocol,
    pub send_temperature: bool,
    pub send_max_output_tokens: bool,
    pub endpoint: String,
    pub credential: super::CredentialReference,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub timeout_ms: u64,
}

impl PresetTemplate {
    pub fn output_token_wire_key(&self) -> &'static str {
        match self.protocol {
            PresetProtocol::Gemini => "maxOutputTokens",
            PresetProtocol::OpenAi(super::openai::OpenAiProtocol::Responses) => "max_output_tokens",
            PresetProtocol::OpenAi(_) => "max_tokens",
        }
    }
    pub fn named(id: &str) -> Result<Self, PresetCatalogError> {
        use super::openai::OpenAiProtocol::*;
        if id == "gemini" {
            return Ok(Self::for_provider(super::ProviderKind::Gemini));
        }
        let (protocol, endpoint, credential) = match id {
            "compatible" => (
                Compatible,
                "https://api.openai.com/v1/chat/completions",
                "OPENAI_API_KEY",
            ),
            "mistral" => (
                Mistral,
                "https://api.mistral.ai/v1/chat/completions",
                "MISTRAL_API_KEY",
            ),
            "openrouter" => (
                OpenRouter,
                "https://openrouter.ai/api/v1/chat/completions",
                "OPENROUTER_API_KEY",
            ),
            "aiio" => (
                Aiio,
                "https://api.intelligence.io.solutions/api/v1/chat/completions",
                "AIIO_API_KEY",
            ),
            "proxyapi" => (
                ProxyApi,
                "https://openai.api.proxyapi.ru/v1/chat/completions",
                "PROXYAPI_KEY",
            ),
            "groq" => (
                Groq,
                "https://api.groq.com/openai/v1/chat/completions",
                "GROQ_API_KEY",
            ),
            "together" => (
                Together,
                "https://api.together.ai/v1/chat/completions",
                "TOGETHER_API_KEY",
            ),
            "chutes" => (
                Chutes,
                "https://llm.chutes.ai/v1/chat/completions",
                "CHUTES_API_KEY",
            ),
            "kodikrouter" => (
                KodikRouter,
                "https://api.kodikrouter.ru/v1/chat/completions",
                "KODIKROUTER_API_KEY",
            ),
            "lmstudio" => (
                LmStudio,
                "http://127.0.0.1:1234/v1/chat/completions",
                "LMSTUDIO_API_KEY",
            ),
            "ollama" => (
                Ollama,
                "http://127.0.0.1:11434/v1/chat/completions",
                "OLLAMA_API_KEY",
            ),
            "openai" => (
                Responses,
                "https://api.openai.com/v1/responses",
                "OPENAI_API_KEY",
            ),
            _ => {
                return Err(PresetCatalogError::Invalid(format!(
                    "unsupported provider template: {id}"
                )));
            }
        };
        Ok(Self {
            protocol: PresetProtocol::OpenAi(protocol),
            endpoint: endpoint.into(),
            credential: credential.into(),
            temperature: 0.7,
            max_output_tokens: 3000,
            timeout_ms: 60_000,
            send_temperature: true,
            send_max_output_tokens: true,
        })
    }

    pub fn for_provider(provider: super::ProviderKind) -> Self {
        match provider {
            super::ProviderKind::OpenAi => {
                Self::named("compatible").expect("built-in compatible template")
            }
            super::ProviderKind::Gemini => Self {
                protocol: PresetProtocol::Gemini,
                send_temperature: true,
                send_max_output_tokens: true,
                endpoint: GeminiTemplate::GOOGLE_ENDPOINT.into(),
                credential: "GEMINI_API_KEY".into(),
                temperature: 0.7,
                max_output_tokens: 3000,
                timeout_ms: 60_000,
            },
        }
    }

    pub fn configure(
        &self,
        name: String,
        model: String,
        credential: super::CredentialReference,
    ) -> Result<PresetRecord, PresetCatalogError> {
        if let PresetProtocol::OpenAi(protocol) = self.protocol {
            let record = PresetRecord { resilience: Default::default(),
                name,
                definition: PresetDefinition::OpenAi(super::openai::OpenAiPresetDefinition {
                    protocol,
                    endpoint: self.endpoint.clone(),
                    model,
                    credential: Some(credential),
                    temperature: self.temperature,
                    max_output_tokens: self.max_output_tokens,
                    timeout_ms: self.timeout_ms,
                    options: {
                        let mut options = protocol.options();
                        options.send_temperature = self.send_temperature;
                        options.send_max_output_tokens = self.send_max_output_tokens;
                        options
                    },
                    transforms: protocol.transforms(),
                }),
            };
            record.validate()?;
            return Ok(record);
        }
        let record = PresetRecord { resilience: Default::default(),
            name,
            definition: PresetDefinition::Gemini(GeminiPresetDefinition {
                options: super::gemini::GeminiRequestOptions {
                    send_temperature: self.send_temperature,
                    send_max_output_tokens: self.send_max_output_tokens,
                    ..Default::default()
                },
                transforms: Vec::new(),
                endpoint: self.endpoint.clone(),
                model,
                credential,
                temperature: self.temperature,
                max_output_tokens: self.max_output_tokens,
                timeout_ms: self.timeout_ms,
            }),
        };
        record.validate()?;
        Ok(record)
    }
}

impl GeminiPresetDefinition {
    fn validate(&self) -> Result<(), PresetCatalogError> {
        self.credential.validate()?;
        self.template("validation-key").map(|_| ())
    }

    pub(super) fn template(&self, credential: &str) -> Result<GeminiTemplate, PresetCatalogError> {
        let settings = GenerationSettings::new(
            self.temperature,
            self.max_output_tokens,
            Duration::from_millis(self.timeout_ms),
        )
        .map_err(|err| PresetCatalogError::Invalid(err.to_string()))?;
        GeminiTemplate::new(&self.endpoint, &self.model, credential, settings)
            .and_then(|template| {
                template
                    .with_transforms(self.transforms.clone())
                    .with_options(self.options.clone())
            })
            .map_err(|err| PresetCatalogError::Invalid(err.to_string()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "provider", content = "configuration", rename_all = "snake_case")]
pub enum PresetDefinition {
    Unconfigured,
    Gemini(GeminiPresetDefinition),
    OpenAi(super::openai::OpenAiPresetDefinition),
}

impl PresetDefinition {
    fn validate(&self) -> Result<(), PresetCatalogError> {
        match self {
            Self::Unconfigured => Ok(()),
            Self::Gemini(config) => config.validate(),
            Self::OpenAi(config) => super::openai::OpenAiTemplate::new(
                config.clone(),
                config.credential.as_ref().map(|_| "validation-key"),
            )
            .map(|_| ()),
        }
    }

    pub(super) fn materialize(
        &self,
        credentials: &dyn PresetCredentials,
    ) -> Result<ProviderTemplate, PresetCatalogError> {
        let credential = match self {
            Self::Unconfigured => None,
            Self::OpenAi(config) => config.credential.as_ref(),
            Self::Gemini(config) => Some(&config.credential),
        }.map(|reference| credentials.resolve(reference)).transpose()?;
        self.materialize_key(credential.as_deref())
    }

    pub(super) fn materialize_key(&self, key: Option<&str>) -> Result<ProviderTemplate, PresetCatalogError> {
        match self {
            Self::Unconfigured => Err(PresetCatalogError::Invalid("preset is not configured".into())),
            Self::OpenAi(config) => Ok(ProviderTemplate::OpenAi(super::openai::OpenAiTemplate::new(config.clone(), key)?)),
            Self::Gemini(config) => Ok(ProviderTemplate::Gemini(config.template(key.ok_or_else(|| PresetCatalogError::Invalid("Gemini requires a credential".into()))?)?)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetRecord {
    #[serde(default, skip_serializing_if = "super::PresetResilience::is_empty")]
    pub resilience: super::PresetResilience,
    pub name: String,
    pub definition: PresetDefinition,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PresetAdvancedEdit {
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    pub presence_penalty: Option<f32>,
    pub frequency_penalty: Option<f32>,
    pub thinking: Option<super::gemini::GeminiThinking>,
}

/// Connection/settings fields editable independently of the provider pipeline.
pub struct PresetGenerationEdit {
    pub parameters: Option<super::parameter_schema::Document>,
    pub routing: Option<super::openrouter_routing::OpenRouterRouting>,
    pub transforms: Option<Vec<super::MessageTransform>>,
    pub advanced: Option<PresetAdvancedEdit>,
    pub protocol: PresetProtocol,
    pub send_temperature: bool,
    pub send_max_output_tokens: bool,
    pub stream: bool,
    pub max_retries: u8,
    pub endpoint: String,
    pub model: String,
    pub credential: Option<super::CredentialReference>,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub timeout_ms: u64,
}

pub struct PresetConnectionEdit {
    pub resilience: Option<super::PresetResilienceEdit>,
    pub key: Option<super::SecretKey>,
    pub name: String,
    pub connection: Option<PresetGenerationEdit>,
}

impl PresetRecord {
    pub(super) fn validate(&self) -> Result<(), PresetCatalogError> {
        if self.name.trim().is_empty() {
            return Err(PresetCatalogError::Invalid(
                "preset name must not be empty".into(),
            ));
        }
        if matches!(self.definition, PresetDefinition::Unconfigured) && !self.resilience.is_empty() {
            return Err(PresetCatalogError::Invalid("unconfigured preset cannot own failover policy".into()));
        }
        self.resilience.validate()?;
        self.definition.validate()
    }
}

pub trait PresetCredentials: Send + Sync {
    fn store(
        &self,
        _key: &super::SecretKey,
    ) -> Result<super::CredentialReference, PresetCatalogError> {
        Err(PresetCatalogError::Storage(
            "credential store is read-only".into(),
        ))
    }
    fn get(&self, key: &str) -> Result<String, PresetCatalogError>;
    fn resolve(
        &self,
        reference: &super::CredentialReference,
    ) -> Result<String, PresetCatalogError> {
        reference.validate()?;
        match reference {
            super::CredentialReference::Environment(name) => self.get(name),
            super::CredentialReference::Local(_) => {
                Err(PresetCatalogError::MissingCredential(reference.to_string()))
            }
        }
    }
}

pub struct EnvironmentPresetCredentials;

impl PresetCredentials for EnvironmentPresetCredentials {
    fn get(&self, key: &str) -> Result<String, PresetCatalogError> {
        std::env::var(key)
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| PresetCatalogError::MissingCredential(key.into()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredPresets {
    schema_version: u32,
    next_id: u32,
    entries: BTreeMap<PresetId, PresetRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    order: Vec<PresetId>,
}

impl StoredPresets {
    pub(super) fn from_records(
        entries: BTreeMap<PresetId, PresetRecord>,
    ) -> Result<Self, PresetCatalogError> {
        let next_id = entries.keys().next_back().map_or(Ok(0), |id| {
            id.0.checked_add(1).ok_or(PresetCatalogError::IdExhausted)
        })?;
        let order = entries.keys().copied().collect();
        let stored = Self {
            schema_version: 1,
            next_id,
            entries,
            order,
        };
        stored.validate()?;
        Ok(stored)
    }

    /// Form a reviewed offline snapshot without reusing retired IDs or changing existing records.
    pub(crate) fn merge_for_import(
        existing: Option<&Self>,
        imported: &Self,
    ) -> Result<Self, PresetCatalogError> {
        imported.validate()?;
        let mut merged = existing.cloned().unwrap_or_else(|| Self::empty(1));
        merged.validate()?;
        if imported
            .entries
            .keys()
            .any(|id| id.0 == 0 || id.0 < merged.next_id || merged.entries.contains_key(id))
        {
            return Err(PresetCatalogError::Invalid(
                "imported preset ID overlaps existing or retired ID space".into(),
            ));
        }
        let existing_order = merged.effective_order();
        let imported_order = imported.effective_order();
        merged.entries.extend(imported.entries.clone());
        merged.order = existing_order.into_iter().chain(imported_order).collect();
        merged.next_id = merged.next_id.max(imported.next_id);
        merged.validate()?;
        Ok(merged)
    }

    pub(crate) fn with_order(mut self, ids: &[PresetId]) -> Result<Self, PresetCatalogError> {
        self.order = ids.to_vec();
        self.validate_order(true)?;
        Ok(self)
    }

    fn effective_order(&self) -> Vec<PresetId> {
        let mut result = self.order.clone();
        let specified: BTreeSet<PresetId> = result.iter().copied().collect();
        result.extend(
            self.entries
                .keys()
                .filter(|id| !specified.contains(id))
                .copied(),
        );
        result
    }

    fn ordered_records(&self) -> Vec<(PresetId, PresetRecord)> {
        self.effective_order()
            .into_iter()
            .filter_map(|id| self.entries.get(&id).cloned().map(|record| (id, record)))
            .collect()
    }

    fn validate_order(&self, complete: bool) -> Result<(), PresetCatalogError> {
        let unique: BTreeSet<_> = self.order.iter().copied().collect();
        if unique.len() != self.order.len()
            || self.order.iter().any(|id| !self.entries.contains_key(id))
            || (complete && self.order.len() != self.entries.len())
        {
            return Err(PresetCatalogError::Invalid(
                "preset display order must contain each existing user preset exactly once".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn id_values(&self) -> Vec<u32> {
        self.entries.keys().map(|id| id.0).collect()
    }

    pub(crate) fn local_credentials(&self) -> BTreeSet<&str> {
        self.entries
            .values()
            .flat_map(|record| {
                let primary = match &record.definition {
                    PresetDefinition::Unconfigured => None,
                    PresetDefinition::Gemini(config) => Some(&config.credential),
                    PresetDefinition::OpenAi(config) => config.credential.as_ref(),
                };
                primary.into_iter().chain(&record.resilience.reserve_keys)
            })
            .filter_map(|reference| match reference {
                super::CredentialReference::Local(name) => Some(name.as_str()),
                super::CredentialReference::Environment(_) => None,
            })
            .collect()
    }

    pub(crate) fn validate_for_activation(&self) -> Result<(), PresetCatalogError> {
        self.validate()
    }

    fn empty(next_id: u32) -> Self {
        Self {
            schema_version: 1,
            next_id,
            entries: BTreeMap::new(),
            order: Vec::new(),
        }
    }

    fn validate(&self) -> Result<(), PresetCatalogError> {
        if self.schema_version != 1 {
            return Err(PresetCatalogError::Storage(
                "unsupported preset catalog schema".into(),
            ));
        }
        if self.entries.keys().any(|id| id.0 >= self.next_id) {
            return Err(PresetCatalogError::Storage(
                "invalid preset identifier sequence".into(),
            ));
        }
        self.validate_order(false)?;
        for value in self.entries.values() {
            value.validate()?;
        }
        for (id, record) in &self.entries {
            for fallback in &record.resilience.fallbacks {
                if fallback.preset_id == *id {
                    return Err(PresetCatalogError::Invalid("a preset cannot be its own fallback".into()));
                }
                if !self.entries.contains_key(&fallback.preset_id) {
                    return Err(PresetCatalogError::NotFound(fallback.preset_id));
                }
            }
        }
        Ok(())
    }
}

pub trait PresetRepository: Send + Sync {
    fn load(&self) -> Result<Option<StoredPresets>, PresetCatalogError>;
    fn save(&self, value: &StoredPresets) -> Result<(), PresetCatalogError>;
}

pub struct JsonPresetRepository {
    path: PathBuf,
}

impl JsonPresetRepository {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl PresetRepository for JsonPresetRepository {
    fn load(&self) -> Result<Option<StoredPresets>, PresetCatalogError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(PresetCatalogError::Storage(error.to_string())),
        };
        let mut stored: StoredPresets = serde_json::from_slice(&bytes)
            .map_err(|error| PresetCatalogError::Storage(error.to_string()))?;
        // Former overrides could select the main preset or repeat one preset
        // with different models. Neither has a meaning in the new contract.
        for (id, record) in &mut stored.entries {
            let mut seen = BTreeSet::from([*id]);
            record.resilience.fallbacks.retain(|fallback| seen.insert(fallback.preset_id));
        }
        stored.validate()?;
        Ok(Some(stored))
    }

    fn save(&self, value: &StoredPresets) -> Result<(), PresetCatalogError> {
        let bytes = serde_json::to_vec_pretty(value)
            .map_err(|error| PresetCatalogError::Storage(error.to_string()))?;
        let temporary = self
            .path
            .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<(), std::io::Error> {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            std::fs::rename(&temporary, &self.path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|error| PresetCatalogError::Storage(error.to_string()))
    }
}

#[derive(Debug, Clone)]
pub struct PresetCatalogSnapshot {
    pub revision: u64,
    pub entries: BTreeMap<PresetId, PresetRecord>,
    pub order: Vec<PresetId>,
}

struct CatalogState {
    runtime: BTreeMap<PresetId, GenerationPreset>,
    stored: StoredPresets,
    revision: u64,
}

struct PresetUsage {
    gate: Arc<std::sync::Mutex<()>>,
    assigned: Box<dyn Fn(PresetId) -> bool + Send + Sync>,
}

pub struct PresetCatalog {
    usage: Option<PresetUsage>,
    state: RwLock<CatalogState>,
    repository: Option<Arc<dyn PresetRepository>>,
    credentials: Arc<dyn PresetCredentials>,
    changes: watch::Sender<Arc<PresetCatalogSnapshot>>,
    rotations: std::sync::Mutex<BTreeMap<PresetId, Arc<std::sync::atomic::AtomicUsize>>>,
}

impl fmt::Debug for PresetCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PresetCatalog").finish_non_exhaustive()
    }
}

impl PresetCatalog {
    pub fn new(entries: BTreeMap<PresetId, GenerationPreset>) -> Self {
        let next_id = entries
            .keys()
            .next_back()
            .and_then(|id| id.0.checked_add(1))
            .unwrap_or(1);
        let stored = StoredPresets::empty(next_id);
        let (changes, _) = watch::channel(Arc::new(PresetCatalogSnapshot {
            revision: 0,
            entries: stored.entries.clone(),
            order: stored.effective_order(),
        }));
        Self {
            usage: None,
            state: RwLock::new(CatalogState {
                runtime: entries,
                stored,
                revision: 0,
            }),
            repository: None,
            credentials: Arc::new(EnvironmentPresetCredentials),
            changes,
            rotations: Default::default(),
        }
    }

    pub fn single(preset: GenerationPreset) -> Self {
        Self::new(BTreeMap::from([(PresetId(0), preset)]))
    }

    pub fn open(
        runtime: BTreeMap<PresetId, GenerationPreset>,
        repository: Arc<dyn PresetRepository>,
        credentials: Arc<dyn PresetCredentials>,
    ) -> Result<Self, PresetCatalogError> {
        let min_next = runtime
            .keys()
            .next_back()
            .map_or(0, |id| id.0.saturating_add(1));
        let stored = repository
            .load()?
            .unwrap_or_else(|| StoredPresets::empty(min_next));
        stored.validate()?;
        if stored.entries.keys().any(|id| runtime.contains_key(id)) {
            return Err(PresetCatalogError::Storage(
                "persisted ID conflicts with runtime preset".into(),
            ));
        }
        if stored.next_id < min_next {
            return Err(PresetCatalogError::Storage(
                "persisted catalog overlaps reserved runtime IDs".into(),
            ));
        }
        let (changes, _) = watch::channel(Arc::new(PresetCatalogSnapshot {
            revision: 0,
            entries: stored.entries.clone(),
            order: stored.effective_order(),
        }));
        Ok(Self {
            usage: None,
            state: RwLock::new(CatalogState {
                runtime,
                stored,
                revision: 0,
            }),
            repository: Some(repository),
            credentials,
            changes,
            rotations: Default::default(),
        })
    }

    /// Check an identifier without materializing a provider or resolving credentials.
    pub fn contains_id(&self, id: PresetId) -> bool {
        let state = self.state.read().expect("preset catalog poisoned");
        state.runtime.contains_key(&id) || state.stored.entries.contains_key(&id)
    }

    pub fn get(&self, id: PresetId) -> Result<Option<GenerationPreset>, PresetCatalogError> {
        let state = self.state.read().expect("preset catalog poisoned");
        if let Some(preset) = state.runtime.get(&id) {
            return Ok(Some(preset.clone()));
        }
        let Some(record) = state.stored.entries.get(&id) else { return Ok(None); };
        let mut definitions = vec![(id, record.clone())];
        for fallback in &record.resilience.fallbacks {
            if let Some(target) = state.stored.entries.get(&fallback.preset_id) {
                definitions.push((fallback.preset_id, target.clone()));
            }
        }
        let definitions: Vec<_> = {
            let mut rotations = self.rotations.lock().expect("preset rotations poisoned");
            definitions.into_iter().map(|(id, record)| {
                let counter = if record.resilience.distribute { rotations.entry(id).or_default().clone() } else { Default::default() };
                (id, record, counter)
            }).collect()
        };
        drop(state);
        let mut seen = BTreeSet::new();
        let mut groups = Vec::new();
        let mut last_error = None;
        for (id, record, rotation) in definitions {
            if !seen.insert(id) { continue; }
            if matches!(record.definition, PresetDefinition::Unconfigured) {
                last_error = Some(PresetCatalogError::Invalid("preset is not configured".into()));
                continue;
            }
            match super::resilience::AttemptGroup::resolve(&record.definition, &record.resilience, self.credentials.as_ref(), rotation) {
                Ok(group) => groups.push(group),
                Err(error) => last_error = Some(error),
            }
        }
        if groups.is_empty() { return Err(last_error.unwrap_or_else(|| PresetCatalogError::Invalid("no usable preset".into()))); }
        Ok(Some(GenerationPreset::with_groups(groups)))
    }

    pub fn observe(&self) -> watch::Receiver<Arc<PresetCatalogSnapshot>> {
        self.changes.subscribe()
    }

    pub fn list(&self) -> Vec<(PresetId, PresetRecord)> {
        self.state
            .read()
            .expect("preset catalog poisoned")
            .stored
            .ordered_records()
    }

    /// Persist a complete user-preset display order without changing IDs or definitions.
    pub fn reorder(&self, order: &[PresetId]) -> Result<(), PresetCatalogError> {
        let mut state = self.state.write().expect("preset catalog poisoned");
        let next = state.stored.clone().with_order(order)?;
        if state.stored.effective_order() == next.effective_order() {
            return Ok(());
        }
        self.persist(&next)?;
        self.publish(&mut state, next);
        Ok(())
    }

    /// Move a persisted user preset one position inside a single catalog transaction.
    pub fn move_one(&self, id: PresetId, step: i32) -> Result<(), PresetCatalogError> {
        if step != -1 && step != 1 {
            return Err(PresetCatalogError::Invalid(
                "preset move direction must be -1 or 1".into(),
            ));
        }
        let mut state = self.state.write().expect("preset catalog poisoned");
        if state.runtime.contains_key(&id) {
            return Err(PresetCatalogError::RuntimeOnly(id));
        }
        let mut order = state.stored.effective_order();
        let position = order
            .iter()
            .position(|candidate| *candidate == id)
            .ok_or(PresetCatalogError::NotFound(id))?;
        let destination = if step < 0 {
            position.checked_sub(1)
        } else {
            (position + 1 < order.len()).then_some(position + 1)
        };
        let Some(destination) = destination else {
            return Ok(());
        };
        order.swap(position, destination);
        let next = state.stored.clone().with_order(&order)?;
        self.persist(&next)?;
        self.publish(&mut state, next);
        Ok(())
    }

    pub(crate) fn with_usage(mut self, gate: Arc<std::sync::Mutex<()>>, assigned: impl Fn(PresetId) -> bool + Send + Sync + 'static) -> Self {
        self.usage = Some(PresetUsage { gate, assigned: Box::new(assigned) });
        self
    }

    fn protect_assigned(&self, id: PresetId) -> Result<Option<std::sync::MutexGuard<'_, ()>>, PresetCatalogError> {
        let Some(usage) = &self.usage else { return Ok(None) };
        let guard = usage.gate.lock().expect("preset gate poisoned");
        if (usage.assigned)(id) {
            return Err(PresetCatalogError::Invalid(format!("preset {} is active or assigned to a character", id.0)));
        }
        Ok(Some(guard))
    }

    pub fn configured(&self, id: PresetId) -> Result<bool, PresetCatalogError> {
        let state = self.state.read().expect("preset catalog poisoned");
        if state.runtime.contains_key(&id) {
            return Ok(true);
        }
        match state.stored.entries.get(&id) {
            Some(record) => Ok(!matches!(record.definition, PresetDefinition::Unconfigured)),
            None => Err(PresetCatalogError::NotFound(id)),
        }
    }

    pub fn resolve_editor_key(&self, reference: &super::CredentialReference) -> Option<super::SecretKey> {
        self.credentials.resolve(reference).ok().map(super::SecretKey::new)
    }

    pub fn editor_key(&self, id: PresetId) -> Result<Option<super::SecretKey>, PresetCatalogError> {
        let state = self.state.read().expect("preset catalog poisoned");
        let record = state
            .stored
            .entries
            .get(&id)
            .ok_or(PresetCatalogError::NotFound(id))?;
        let reference = match &record.definition {
            PresetDefinition::Gemini(config) => Some(&config.credential),
            PresetDefinition::OpenAi(config) => config.credential.as_ref(),
            PresetDefinition::Unconfigured => None,
        };
        reference
            .map(|reference| {
                self.credentials
                    .resolve(reference)
                    .map(super::SecretKey::new)
            })
            .transpose()
    }

    pub fn contains(&self, id: PresetId) -> bool {
        let state = self.state.read().expect("preset catalog poisoned");
        state.runtime.contains_key(&id) || state.stored.entries.contains_key(&id)
    }

    pub fn create(&self, record: PresetRecord) -> Result<PresetId, PresetCatalogError> {
        record.validate()?;
        let mut state = self.state.write().expect("preset catalog poisoned");
        let id = PresetId(state.stored.next_id);
        let next_id = id.0.checked_add(1).ok_or(PresetCatalogError::IdExhausted)?;
        let mut next = state.stored.clone();
        next.next_id = next_id;
        next.entries.insert(id, record);
        next.order = next.effective_order();
        self.persist(&next)?;
        self.publish(&mut state, next);
        Ok(id)
    }

    pub fn update(&self, id: PresetId, record: PresetRecord) -> Result<(), PresetCatalogError> {
        record.validate()?;
        let _guard = if matches!(record.definition, PresetDefinition::Unconfigured) {
            self.protect_assigned(id)?
        } else { None };
        let mut state = self.state.write().expect("preset catalog poisoned");
        if state.runtime.contains_key(&id) {
            return Err(PresetCatalogError::RuntimeOnly(id));
        }
        if !state.stored.entries.contains_key(&id) {
            return Err(PresetCatalogError::NotFound(id));
        }
        let mut next = state.stored.clone();
        next.entries.insert(id, record);
        self.persist(&next)?;
        self.publish(&mut state, next);
        Ok(())
    }

    pub fn delete(&self, id: PresetId) -> Result<(), PresetCatalogError> {
        let _guard = self.protect_assigned(id)?;
        let mut state = self.state.write().expect("preset catalog poisoned");
        if state.runtime.contains_key(&id) {
            return Err(PresetCatalogError::RuntimeOnly(id));
        }
        let mut next = state.stored.clone();
        if next.entries.remove(&id).is_none() {
            return Err(PresetCatalogError::NotFound(id));
        }
        next.order.retain(|item| *item != id);
        for record in next.entries.values_mut() { record.resilience.fallbacks.retain(|fallback| fallback.preset_id != id); }
        self.persist(&next)?;
        self.publish(&mut state, next);
        self.rotations.lock().expect("preset rotations poisoned").remove(&id);
        Ok(())
    }

    pub fn update_connection(
        &self,
        id: PresetId,
        edit: PresetConnectionEdit,
    ) -> Result<(), PresetCatalogError> {
        self.update_connection_checked(id, None, edit)
    }

    pub fn update_connection_checked(
        &self,
        id: PresetId,
        expected_revision: Option<u64>,
        edit: PresetConnectionEdit,
    ) -> Result<(), PresetCatalogError> {
        let _guard = if edit.connection.is_none() { self.protect_assigned(id)? } else { None };
        let mut state = self.state.write().expect("preset catalog poisoned");
        if let Some(expected) = expected_revision
            && state.revision != expected
        {
            return Err(PresetCatalogError::Invalid(format!(
                "preset catalog revision conflict: expected {expected}, actual {}",
                state.revision
            )));
        }
        if state.runtime.contains_key(&id) {
            return Err(PresetCatalogError::RuntimeOnly(id));
        }
        let current = state
            .stored
            .entries
            .get(&id)
            .ok_or(PresetCatalogError::NotFound(id))?;
        let resilience = if edit.connection.is_none() { Default::default() } else { match edit.resilience {
            Some(policy) => current.resilience.apply(policy, self.credentials.as_ref())?,
            None => current.resilience.clone(),
        } };
        let edit_name = edit.name;
        let definition = match edit.connection {
            None => PresetDefinition::Unconfigured,
            Some(mut connection) => {
                if let Some(key) = edit.key {
                    connection.credential = if key.expose().is_empty() {
                        None
                    } else {
                        let previous = match &current.definition {
                            PresetDefinition::Gemini(config) => Some(&config.credential),
                            PresetDefinition::OpenAi(config) => config.credential.as_ref(),
                            PresetDefinition::Unconfigured => None,
                        };
                        if let Some(reference) = previous.filter(|r| {
                            self.credentials
                                .resolve(r)
                                .is_ok_and(|value| value == key.expose())
                        }) {
                            Some(reference.clone())
                        } else {
                            Some(self.credentials.store(&key)?)
                        }
                    };
                }
                let edit = connection;
                if let PresetProtocol::OpenAi(protocol) = edit.protocol {
                    let (transforms, mut options) = match &current.definition {
                        PresetDefinition::OpenAi(config) if config.protocol == protocol => {
                            (config.transforms.clone(), config.options.clone())
                        }
                        _ => (protocol.transforms(), protocol.options()),
                    };
                    options.send_temperature = edit.send_temperature;
                    options.send_max_output_tokens = edit.send_max_output_tokens;
                    options.stream = edit.stream;
                    options.max_retries = edit.max_retries;
                    if let Some(parameters) = edit.parameters { options.parameters = Some(parameters); options.top_p = None; options.presence_penalty = None; options.frequency_penalty = None; options.reasoning_enabled = None; }
                    if let Some(routing) = edit.routing {
                        if protocol != super::openai::OpenAiProtocol::OpenRouter {
                            return Err(PresetCatalogError::Invalid("routing belongs to OpenRouter".into()));
                        }
                        options.routing = Some(routing);
                    }
                    if let Some(advanced) = edit.advanced {
                        if advanced.top_k.is_some() || advanced.thinking.is_some() {
                            return Err(PresetCatalogError::Invalid("Gemini sampling options on OpenAI transport".into()));
                        }
                        options.top_p = advanced.top_p;
                        options.presence_penalty = advanced.presence_penalty;
                        options.frequency_penalty = advanced.frequency_penalty;
                    }
                    let definition =
                        PresetDefinition::OpenAi(super::openai::OpenAiPresetDefinition {
                            protocol,
                            endpoint: edit.endpoint,
                            model: edit.model,
                            credential: edit.credential,
                            temperature: edit.temperature,
                            max_output_tokens: edit.max_output_tokens,
                            timeout_ms: edit.timeout_ms,
                            options,
                            transforms: edit.transforms.unwrap_or(transforms),
                        });
                    let record = PresetRecord { resilience,
                        name: edit_name,
                        definition,
                    };
                    record.validate()?;
                    let mut next = state.stored.clone();
                    next.entries.insert(id, record);
                    self.persist(&next)?;
                    self.publish(&mut state, next);
                    return Ok(());
                }

                if edit.routing.is_some() {
                    return Err(PresetCatalogError::Invalid("routing belongs to OpenRouter".into()));
                }
                let (transforms, mut options) = match &current.definition {
                    PresetDefinition::Gemini(config) => {
                        (config.transforms.clone(), config.options.clone())
                    }
                    PresetDefinition::OpenAi(_) | PresetDefinition::Unconfigured => {
                        (Vec::new(), super::gemini::GeminiRequestOptions::default())
                    }
                };
                options.send_temperature = edit.send_temperature;
                options.send_max_output_tokens = edit.send_max_output_tokens;
                options.stream = edit.stream;
                options.max_retries = edit.max_retries;
                if let Some(parameters) = edit.parameters { options.parameters = Some(parameters); options.top_p = None; options.top_k = None; options.thinking = None; }
                if let Some(advanced) = edit.advanced {
                    if advanced.presence_penalty.is_some() || advanced.frequency_penalty.is_some() {
                        return Err(PresetCatalogError::Invalid("OpenAI penalties on Gemini transport".into()));
                    }
                    options.top_p = advanced.top_p;
                    options.top_k = advanced.top_k;
                    options.thinking = advanced.thinking;
                }
                PresetDefinition::Gemini(GeminiPresetDefinition {
                    endpoint: edit.endpoint,
                    model: edit.model,
                    credential: edit.credential.ok_or_else(|| {
                        PresetCatalogError::Invalid("Gemini requires a credential reference".into())
                    })?,
                    temperature: edit.temperature,
                    max_output_tokens: edit.max_output_tokens,
                    timeout_ms: edit.timeout_ms,
                    transforms: edit.transforms.unwrap_or(transforms),
                    options,
                })
            }
        };
        let record = PresetRecord { resilience,
            name: edit_name,
            definition,
        };
        record.validate()?;
        let mut next = state.stored.clone();
        next.entries.insert(id, record);
        self.persist(&next)?;
        self.publish(&mut state, next);
        Ok(())
    }

    fn publish(&self, state: &mut CatalogState, stored: StoredPresets) {
        state.revision += 1;
        state.stored = stored;
        self.changes.send_replace(Arc::new(PresetCatalogSnapshot {
            revision: state.revision,
            entries: state.stored.entries.clone(),
            order: state.stored.effective_order(),
        }));
    }

    fn persist(&self, value: &StoredPresets) -> Result<(), PresetCatalogError> {
        value.validate()?;
        if let Some(repo) = &self.repository {
            repo.save(value)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct TestCredentials(Mutex<BTreeMap<String, String>>);
    impl PresetCredentials for TestCredentials {
        fn get(&self, key: &str) -> Result<String, PresetCatalogError> {
            self.0
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .ok_or_else(|| PresetCatalogError::MissingCredential(key.into()))
        }
    }

    fn example(model: &str) -> PresetRecord {
        PresetRecord { resilience: Default::default(),
            name: model.into(),
            definition: PresetDefinition::Gemini(GeminiPresetDefinition {
                options: Default::default(),
                transforms: Vec::new(),
                endpoint: "http://127.0.0.1:8888/v1beta/".into(),
                model: model.into(),
                credential: "MY_TEST_API_KEY".into(),
                temperature: 0.7,
                max_output_tokens: 200,
                timeout_ms: 4000,
            }),
        }
    }

    #[test]
    fn fallback_is_a_unique_preset_reference_and_old_overrides_are_discarded() {
        let root = std::env::temp_dir().join(format!("fallback-schema-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("presets.json");
        let repo = Arc::new(JsonPresetRepository::new(path.clone()));
        let credentials = Arc::new(EnvironmentPresetCredentials);
        let catalog = PresetCatalog::open(Default::default(), repo.clone(), credentials.clone()).unwrap();
        let main = catalog.create(example("main")).unwrap();
        let backup = catalog.create(example("backup")).unwrap();
        let mut record = example("main");
        record.resilience.fallbacks = vec![super::super::FallbackPreset { preset_id: main }];
        assert!(catalog.update(main, record.clone()).is_err());
        record.resilience.fallbacks = vec![super::super::FallbackPreset { preset_id: backup }; 2];
        assert!(catalog.update(main, record.clone()).is_err());
        drop(catalog);
        let mut disk: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        disk["entries"][main.0.to_string()]["resilience"] = serde_json::json!({"reserve_keys":[],"distribute":false,"fallbacks":[
            {"preset_id":main,"model":"obsolete-self"}, {"preset_id":backup,"model":"obsolete-a"}, {"preset_id":backup,"model":"obsolete-b"}
        ]});
        std::fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        let catalog = PresetCatalog::open(Default::default(), repo, credentials).unwrap();
        let record = catalog.list().into_iter().find(|(id,_)| *id == main).unwrap().1;
        assert_eq!(record.resilience.fallbacks, vec![super::super::FallbackPreset { preset_id: backup }]);
        catalog.update(main, record).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk["entries"][main.0.to_string()]["resilience"]["fallbacks"], serde_json::json!([{"preset_id":backup}]));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn editor_reads_and_replaces_real_key_without_persisting_it_in_the_catalog() {
        let directory = std::env::temp_dir().join(format!("key-editor-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let credentials = Arc::new(super::super::ApplicationPresetCredentials::new(
            directory.join("keys.json"),
        ));
        let reference = credentials
            .store(&super::super::SecretKey::new("original-fixture-key"))
            .unwrap();
        let repository = Arc::new(JsonPresetRepository::new(directory.join("presets.json")));
        let catalog =
            PresetCatalog::open(Default::default(), repository.clone(), credentials.clone())
                .unwrap();
        let mut record = example("model");
        let PresetDefinition::Gemini(config) = &mut record.definition else {
            panic!()
        };
        config.credential = reference.clone();
        let id = catalog.create(record).unwrap();
        assert_eq!(
            catalog.editor_key(id).unwrap().unwrap().expose(),
            "original-fixture-key"
        );
        catalog
            .update_connection(
                id,
                PresetConnectionEdit { resilience: None,
                    key: Some(super::super::SecretKey::new("replacement-fixture-key")),
                    name: "edited".into(),
                    connection: Some(PresetGenerationEdit { parameters: None, routing: None,
                        transforms: None,
                        advanced: Some(PresetAdvancedEdit { top_p: Some(0.9), top_k: Some(40), thinking: Some(super::super::gemini::GeminiThinking::Budget { tokens: -1, include_thoughts: Some(true) }), ..Default::default() }),
                        protocol: PresetProtocol::Gemini,
                        send_temperature: true,
                        send_max_output_tokens: true,
                        endpoint: "http://127.0.0.1:8888/v1beta/".into(),
                        model: "model".into(),
                        credential: None,
                        temperature: 0.7,
                        max_output_tokens: 128,
                        timeout_ms: 1000,
                        stream: true,
                        max_retries: 4,
                    }),
                },
            )
            .unwrap();
        let reopened =
            PresetCatalog::open(Default::default(), repository, credentials.clone()).unwrap();
        let key = reopened.editor_key(id).unwrap().unwrap();
        assert_eq!(key.expose(), "replacement-fixture-key");
        assert!(!format!("{key:?}").contains("replacement-fixture-key"));
        let saved = reopened
            .list()
            .into_iter()
            .find(|(key, _)| *key == id)
            .unwrap()
            .1;
        let PresetDefinition::Gemini(saved) = saved.definition else {
            panic!()
        };
        assert!(saved.options.stream);
        assert_eq!(saved.options.max_retries, 4);
        assert_eq!(saved.options.top_p, Some(0.9));
        assert_eq!(saved.options.top_k, Some(40));
        assert_eq!(saved.options.thinking, Some(super::super::gemini::GeminiThinking::Budget { tokens: -1, include_thoughts: Some(true) }));
        let json = std::fs::read_to_string(directory.join("presets.json")).unwrap();
        assert!(
            !json.contains("original-fixture-key") && !json.contains("replacement-fixture-key")
        );
        assert_eq!(
            credentials.resolve(&reference).unwrap(),
            "original-fixture-key"
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn connection_edits_preserve_the_existing_provider_pipeline() {
        let catalog = PresetCatalog::new(BTreeMap::new());
        let mut record = example("before");
        let PresetDefinition::Gemini(config) = &mut record.definition else {
            panic!()
        };
        config.transforms = vec![super::super::MessageTransform::EnsureAlternatingRoles];
        config.options.send_temperature = false;
        let id = catalog.create(record).unwrap();
        catalog
            .update_connection(
                id,
                PresetConnectionEdit { resilience: None,
                    key: None,
                    name: "renamed".into(),
                    connection: Some(PresetGenerationEdit { parameters: None, routing: None,
                        transforms: None,
                        advanced: None,
                        protocol: PresetProtocol::Gemini,
                        send_temperature: false,
                        send_max_output_tokens: true,
                        endpoint: "http://127.0.0.1:9999/v1beta/".into(),
                        model: "after".into(),
                        credential: Some("OTHER_KEY".into()),
                        temperature: 1.0,
                        max_output_tokens: 3000,
                        timeout_ms: 1000,
                        stream: false,
                        max_retries: 0,
                    }),
                },
            )
            .unwrap();
        let record = catalog
            .list()
            .into_iter()
            .find(|(key, _)| *key == id)
            .unwrap()
            .1;
        let PresetDefinition::Gemini(config) = record.definition else {
            panic!()
        };
        assert_eq!(config.model, "after");
        assert!(!config.options.send_temperature);
        assert!(!config.options.stream);
        assert_eq!(config.options.max_retries, 0);
        assert_eq!(
            config.transforms,
            [super::super::MessageTransform::EnsureAlternatingRoles]
        );
    }

    #[test]
    fn catalog_crud_reopen_and_secret_free_storage() {
        let path =
            std::env::temp_dir().join(format!("neuromita-presets-{}.json", uuid::Uuid::new_v4()));
        let credentials = Arc::new(TestCredentials(Mutex::new(BTreeMap::from([(
            "MY_TEST_API_KEY".into(),
            "private-test-key".into(),
        )]))));
        let store: Arc<dyn PresetRepository> = Arc::new(JsonPresetRepository::new(path.clone()));
        let catalog =
            PresetCatalog::open(BTreeMap::new(), Arc::clone(&store), credentials.clone()).unwrap();
        let id = catalog.create(example("alpha")).unwrap();
        assert_eq!(id, PresetId(0));
        assert_eq!(catalog.list().len(), 1);
        assert!(format!("{:?}", catalog.get(id).unwrap().unwrap()).contains("alpha"));
        let prepared = catalog.get(id).unwrap().unwrap();
        catalog.update(id, example("beta")).unwrap();
        assert!(format!("{prepared:?}").contains("alpha"));
        assert!(format!("{:?}", catalog.get(id).unwrap().unwrap()).contains("beta"));
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("private-test-key"));
        assert!(saved.contains("MY_TEST_API_KEY"));
        let reopened = PresetCatalog::open(BTreeMap::new(), store, credentials).unwrap();
        assert_eq!(reopened.list().len(), 1);
        assert!(format!("{:?}", reopened.get(id).unwrap().unwrap()).contains("beta"));
        reopened.delete(id).unwrap();
        assert!(reopened.get(id).unwrap().is_none());
        let next_id = reopened.create(example("gamma")).unwrap();
        assert_ne!(next_id, id);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn missing_credentials_and_invalid_configs_are_explicit() {
        let credentials = Arc::new(TestCredentials(Mutex::new(BTreeMap::new())));
        let store: Arc<dyn PresetRepository> = Arc::new(MemoryPresetRepository::default());
        let catalog = PresetCatalog::open(BTreeMap::new(), store, credentials).unwrap();
        let id = catalog.create(example("model")).unwrap();
        assert!(matches!(
            catalog.get(id),
            Err(PresetCatalogError::MissingCredential(_))
        ));
        let mut invalid = example("bad/model");
        assert!(catalog.create(invalid.clone()).is_err());
        let PresetDefinition::Gemini(config) = &mut invalid.definition else {
            unreachable!()
        };
        config.model = "good".into();
        config.credential = "BAD-ENV".into();
        assert!(catalog.update(id, invalid).is_err());
        assert_eq!(catalog.list().len(), 1);
    }

    #[test]
    fn failed_persistence_does_not_publish_a_preset_or_notify_observers() {
        let directory = std::env::temp_dir().join(format!(
            "neuromita-no-preset-directory-{}",
            uuid::Uuid::new_v4()
        ));
        let catalog = PresetCatalog::open(
            BTreeMap::new(),
            Arc::new(JsonPresetRepository::new(directory.join("presets.json"))),
            Arc::new(TestCredentials(Mutex::new(BTreeMap::new()))),
        )
        .unwrap();
        let observer = catalog.observe();
        assert!(matches!(
            catalog.create(example("alpha")),
            Err(PresetCatalogError::Storage(_))
        ));
        assert!(catalog.list().is_empty());
        assert_eq!(observer.borrow().revision, 0);
        assert!(!observer.has_changed().unwrap());
    }

    #[derive(Default)]
    struct MemoryPresetRepository(Mutex<Option<StoredPresets>>);
    impl PresetRepository for MemoryPresetRepository {
        fn load(&self) -> Result<Option<StoredPresets>, PresetCatalogError> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn save(&self, value: &StoredPresets) -> Result<(), PresetCatalogError> {
            *self.0.lock().unwrap() = Some(value.clone());
            Ok(())
        }
    }
}
