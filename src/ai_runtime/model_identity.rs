//! Immutable identity of a selected model implementation across AI services.
//! The visible model name is not its process identity or its worker backend.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerImplementation {
    Python,
    Rust,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct AiModelIdentity {
    pub model_id: String,
    pub implementation: WorkerImplementation,
    pub source: Option<NativeModelSource>,
}

/// Publisher worker identity is stable; standalone native packages use their own content pin.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NativeModelSource {
    Worker { package_id: String },
    Standalone { manifest_sha256: String },
}

impl NativeModelSource {
    pub fn from_key(key: impl Into<String>) -> Self {
        let key = key.into();
        if is_manifest_key(&key) { Self::Standalone { manifest_sha256: key } }
        else { Self::Worker { package_id: key } }
    }

    pub fn key(&self) -> &str {
        match self { Self::Worker { package_id } => package_id, Self::Standalone { manifest_sha256 } => manifest_sha256 }
    }

    pub fn worker_id(&self) -> Option<&str> {
        match self { Self::Worker { package_id } => Some(package_id), Self::Standalone { .. } => None }
    }

    pub fn valid(&self) -> bool {
        match self { Self::Worker { package_id } => valid_worker_id(package_id), Self::Standalone { manifest_sha256 } => is_manifest_key(manifest_sha256) }
    }
}

pub(crate) fn is_manifest_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn valid_worker_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && !is_manifest_key(id) && !id.starts_with('.') && !id.ends_with('.')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl AiModelIdentity {
    pub fn source_key(&self) -> Option<&str> { self.source.as_ref().map(NativeModelSource::key) }
}
