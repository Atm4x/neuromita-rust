use std::{fs, io::Read, path::Path};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::{
    AiService,
    native_https::{DownloadStage, NativeHttpsError, ensure_not_cancelled},
    native_registry::{check_path, parse_sha256},
    native_speech::NativeSpeechKind,
    native_worker_package::WorkerPackage,
    native_worker_weights::WorkerModelRequest,
};

const MAX_RECEIPT_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct InstalledServiceWorker {
    pub model_id: String,
    pub revision: String,
    pub service: AiService,
}

/// Installed model input pins. Origins used to import external weights are never retained.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorkerInstallation {
    schema_version: u32,
    pub package: WorkerPackage,
    pub request: WorkerModelRequest,
    pub service: Option<AiService>,
}

impl WorkerInstallation {
    pub fn speech_kind(&self) -> Option<NativeSpeechKind> {
        match self.service {
            Some(AiService::Tts) => Some(NativeSpeechKind::Tts),
            Some(AiService::Asr) => Some(NativeSpeechKind::Asr),
            _ => None,
        }
    }

    pub fn services_for_package(
        root: &Path,
        package: &WorkerPackage,
    ) -> Result<Vec<InstalledServiceWorker>, NativeHttpsError> {
        if !root.try_exists()? {
            return Ok(Vec::new());
        }
        check_path(root, true)?;
        let mut result = Vec::new();
        for entry in fs::read_dir(root)?.take(1024) {
            let entry = entry?;
            let name = entry.file_name();
            let Some(revision) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            let Ok(Some(record)) = Self::read(root, revision) else {
                continue;
            };
            if &record.package == package
                && let Some(service) = record.service
            {
                result.push(InstalledServiceWorker {
                    model_id: record.request.model_id,
                    revision: revision.into(),
                    service,
                });
            }
        }
        result.sort_by(|one, other| {
            one.model_id
                .cmp(&other.model_id)
                .then(one.revision.cmp(&other.revision))
        });
        Ok(result)
    }

    pub fn new(
        package: WorkerPackage,
        mut request: WorkerModelRequest,
        declared_service: Option<&str>,
    ) -> Self {
        request.tensorrt = None;
        for artifact in request.local_artifacts.values_mut() {
            artifact.source = None;
        }
        let service = match (package.package_id.as_str(), declared_service) {
            ("silero-tts" | "f5-tts" | "fish-speech-1.5" | "omnivoice", _) => Some(AiService::Tts),
            ("gigaam-v3" | "whisper", _) => Some(AiService::Asr),
            ("semantic", Some("embedding")) => Some(AiService::Embedding),
            ("semantic", Some("reranker")) => Some(AiService::Reranker),
            _ => None,
        };
        Self {
            schema_version: 1,
            package,
            request,
            service,
        }
    }

    pub async fn publish(
        &self,
        root: &Path,
        stop: &CancellationToken,
    ) -> Result<(), NativeHttpsError> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_RECEIPT_BYTES {
            return Err(NativeHttpsError::TooLarge);
        }
        let revision = revision(&bytes);
        let target = root.join(format!("{revision}.json"));
        if target.try_exists()? {
            Self::read(root, &revision)?;
            return Ok(());
        }
        let stage = DownloadStage::new(root, "worker-installation")?;
        let path = stage.root.join("receipt.json");
        use tokio::io::AsyncWriteExt as _;
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await?;
        file.write_all(&bytes).await?;
        file.sync_all().await?;
        drop(file);
        ensure_not_cancelled(stop)?;
        fs::rename(path, target)?;
        Ok(())
    }

    pub fn read(root: &Path, revision_id: &str) -> Result<Option<Self>, NativeHttpsError> {
        parse_sha256(revision_id)?;
        let path = root.join(format!("{revision_id}.json"));
        if !path.try_exists()? {
            return Ok(None);
        }
        check_path(&path, false)?;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take((MAX_RECEIPT_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_RECEIPT_BYTES || revision(&bytes) != revision_id {
            return Err(NativeHttpsError::Integrity);
        }
        let record: Self = serde_json::from_slice(&bytes)?;
        record.package.validate()?;
        if record.schema_version != 1
            || record.package.package_id != record.request.package_id
            || record.package.archive.sha256 != record.request.archive_sha256
            || record.request.tensorrt.is_some()
            || record
                .request
                .local_artifacts
                .values()
                .any(|artifact| artifact.source.is_some())
        {
            return Err(NativeHttpsError::Invalid(
                "invalid installed worker receipt",
            ));
        }
        Ok(Some(record))
    }
}

fn revision(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
