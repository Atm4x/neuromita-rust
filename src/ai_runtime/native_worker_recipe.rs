//! Installation review projection and session-scoped ownership. Execution is owned by the native service.
use std::path::PathBuf;

use serde::Serialize;
use uuid::Uuid;

use super::{
    native_worker_package::{WorkerBackendDependency, WorkerPackage},
};
use crate::settings::WorkerExecutionPreference;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkerRecipeSelection {
    pub package_id: String,
    pub archive_sha256: String,
    pub model_ids: Vec<String>,
    pub include_rvc: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replace_archive: Option<String>,
}

impl WorkerRecipeSelection {
    pub fn has_resources(&self) -> bool {
        !self.model_ids.is_empty() || self.include_rvc || self.replace_archive.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerRecipePublication {
    Runtime(WorkerBackendDependency),
    Package(String),
    Model { package_id: String, model_id: String },
    Update(String),
}

impl std::fmt::Display for WorkerRecipePublication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Runtime(WorkerBackendDependency::CudaRuntime) => f.write_str("CUDA Runtime"),
            Self::Runtime(WorkerBackendDependency::TensorRtRtx) => f.write_str("TensorRT-RTX"),
            Self::Package(id) | Self::Update(id) => f.write_str(id),
            Self::Model { package_id, model_id } => write!(f, "{package_id}/{model_id}"),
        }
    }
}

#[derive(Debug)]
pub struct WorkerRecipeInterruption {
    pub cancelled: bool,
    pub error: String,
    pub published: Vec<WorkerRecipePublication>,
}

#[derive(Debug)]
pub struct WorkerRecipeInstallOutcome {
    pub reused: bool,
    pub warning: Option<String>,
    pub interruption: Option<WorkerRecipeInterruption>,
}

/// Invocation-local accounting only. The canonical inventory remains the source
/// of truth; prepared update candidates are never counted as publications.
#[derive(Default)]
pub(super) struct RecipeProgress {
    pub published: Vec<WorkerRecipePublication>,
    pub warnings: Vec<String>,
}

impl RecipeProgress {
    pub fn finish(self, result: Result<(), String>) -> WorkerRecipeInstallOutcome {
        let reused = self.published.is_empty();
        let warning = (!self.warnings.is_empty()).then(|| self.warnings.join("; "));
        let interruption = result.err().map(|error| WorkerRecipeInterruption {
            cancelled: error == "Installation cancelled",
            error,
            published: self.published,
        });
        WorkerRecipeInstallOutcome { reused, warning, interruption }
    }
}

#[derive(Debug, Serialize)]
pub struct WorkerRecipeModel {
    pub id: String,
    pub title: String,
    pub bytes: u64,
    pub installed: bool,
    pub destination: PathBuf,
    pub revision: [u8; 32],
}

#[derive(Debug, Serialize)]
pub struct WorkerRecipeEntry {
    pub package: WorkerPackage,
    pub execution: WorkerExecutionPreference,
    pub recommended: bool,
    pub installed: bool,
    pub destination: PathBuf,
    pub models: Vec<WorkerRecipeModel>,
    pub archive_cached: bool,
}

#[derive(Debug, Serialize)]
pub struct WorkerRecipeRuntime {
    pub dependency: WorkerBackendDependency,
    pub revision: &'static str,
    pub version: &'static str,
    pub bytes: u64,
    pub installed: bool,
    pub destination: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct WorkerRecipePlan {
    pub review_id: Uuid,
    pub selection: WorkerRecipeSelection,
    pub entries: Vec<WorkerRecipeEntry>,
    pub runtimes: Vec<WorkerRecipeRuntime>,
    pub pending_rvc: Option<WorkerPackage>,
    pub settings_revision: Option<u64>,
    pub inventory_revision: u64,
}

impl WorkerRecipePlan {
    pub fn revision(&self) -> Result<String, String> {
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        Ok(ring::digest::digest(&ring::digest::SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    }

    pub fn download_bytes(&self) -> u64 {
        self.pending_rvc.as_ref().map_or(0, |package| package.archive.size_bytes) + self.entries
            .iter()
            .map(|entry| {
                (if entry.installed || entry.archive_cached {
                    0
                } else {
                    entry.package.archive.size_bytes
                }) + entry
                    .models
                    .iter()
                    .filter(|model| !model.installed)
                    .map(|model| model.bytes)
                    .sum::<u64>()
            })
            .sum::<u64>()
            + self
                .runtimes
                .iter()
                .filter(|runtime| !runtime.installed)
                .map(|runtime| runtime.bytes)
                .sum::<u64>()
    }

    pub(super) fn cached_rvc(&self) -> Option<WorkerPackage> {
        self.entries.iter().find(|entry| entry.recommended && entry.archive_cached && entry.package.package_id == "rvc-v2")
            .map(|entry| entry.package.clone())
    }

    pub fn requires_license(&self) -> bool {
        self.runtimes.iter().any(|runtime| {
            !runtime.installed && runtime.dependency == WorkerBackendDependency::TensorRtRtx
        })
    }
}
