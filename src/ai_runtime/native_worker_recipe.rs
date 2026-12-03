//! Read-only installation review. Execution is owned by the native service.
use std::path::PathBuf;

use serde::Serialize;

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

#[derive(Debug)]
pub struct WorkerRecipeInstallOutcome {
    pub reused: bool,
    pub warning: Option<String>,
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

    pub fn cached_rvc(&self) -> Option<WorkerPackage> {
        self.entries.iter().find(|entry| entry.recommended && entry.archive_cached && entry.package.package_id == "rvc-v2")
            .map(|entry| entry.package.clone())
    }

    pub fn requires_license(&self) -> bool {
        self.runtimes.iter().any(|runtime| {
            !runtime.installed && runtime.dependency == WorkerBackendDependency::TensorRtRtx
        })
    }
}
