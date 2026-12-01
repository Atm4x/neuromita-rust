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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledServiceWorker {
    pub model_id: String,
    pub revision: String,
    pub service: AiService,
    pub weights_ready: bool,
    pub selected: bool,
    pub worker_ready: bool,
    pub verification_error: Option<String>,
}

impl InstalledServiceWorker {
    pub(super) fn matches(&self, model_id: &str, revision: &str) -> bool {
        self.model_id == model_id && self.revision == revision
    }

    pub(super) fn is_selected(&self, settings: &crate::settings::AppSettings) -> bool {
        use super::model_identity::WorkerImplementation;
        match self.service {
            AiService::Tts | AiService::Asr => {
                settings
                    .speech
                    .model_for(self.service)
                    .is_some_and(|model| {
                        model.implementation == WorkerImplementation::Rust
                            && model
                                .revision
                                .as_deref()
                                .is_some_and(|revision| self.matches(&model.model_id, revision))
                    })
            }
            AiService::Embedding => settings
                .native_knowledge
                .0
                .as_ref()
                .is_some_and(|selection| {
                    self.matches(&selection.embedding.model_id, &selection.embedding.revision)
                }),
            AiService::Reranker => settings
                .native_knowledge
                .0
                .as_ref()
                .and_then(|selection| selection.reranker.as_ref())
                .is_some_and(|selection| {
                    self.matches(&selection.model.model_id, &selection.model.revision)
                }),
            AiService::VoiceConversion => settings
                .speech
                .rvc_model
                .as_ref()
                .is_some_and(|selection| self.matches(&selection.model_id, &selection.revision)),
            AiService::Beats => false,
        }
    }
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
    pub(super) fn identity(&self) -> Result<String, NativeHttpsError> {
        let bytes = serde_json::to_vec(self).map_err(|_| NativeHttpsError::Invalid("invalid worker receipt"))?;
        Ok(revision(&bytes))
    }

    pub fn speech_kind(&self) -> Option<NativeSpeechKind> {
        match self.service {
            Some(AiService::Tts) => Some(NativeSpeechKind::Tts),
            Some(AiService::Asr) => Some(NativeSpeechKind::Asr),
            _ => None,
        }
    }

    pub fn recorded_packages(root: &Path) -> Result<Vec<WorkerPackage>, NativeHttpsError> {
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
            if record.package.is_official() && !result.contains(&record.package) {
                result.push(record.package);
            }
        }
        result.sort_by(|a, b| {
            a.package_id
                .cmp(&b.package_id)
                .then(a.archive.sha256.cmp(&b.archive.sha256))
        });
        Ok(result)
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
                    weights_ready: false,
                    selected: false,
                    worker_ready: false,
                    verification_error: None,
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
        let service = super::native_worker_package::WorkerPurpose::from_declaration(
            &package.package_id,
            declared_service,
        )
        .and_then(super::native_worker_package::WorkerPurpose::service)
        .filter(|service| *service != AiService::Beats);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{AppSettings, SpeechModelReference};

    #[test]
    fn selection_is_exact_and_rust_only() {
        let revision = "a".repeat(64);
        let receipt = InstalledServiceWorker {
            model_id: "same".into(),
            revision: revision.clone(),
            service: AiService::Asr,
            weights_ready: true,
            selected: false,
            worker_ready: false,
            verification_error: None,
        };
        let mut settings = AppSettings::initial_profile();
        settings
            .speech
            .select_model(AiService::Asr, Some(SpeechModelReference::python("same")))
            .unwrap();
        assert!(!receipt.is_selected(&settings));
        settings
            .speech
            .select_model(
                AiService::Asr,
                Some(SpeechModelReference::rust("same", "b".repeat(64))),
            )
            .unwrap();
        assert!(!receipt.is_selected(&settings));
        settings
            .speech
            .select_model(
                AiService::Asr,
                Some(SpeechModelReference::rust("same", &revision)),
            )
            .unwrap();
        assert!(receipt.is_selected(&settings));
    }

    #[tokio::test]
    async fn historical_receipt_survives_absent_archive() {
        let root =
            std::env::temp_dir().join(format!("native-receipt-fixture-{}", uuid::Uuid::new_v4()));
        let package = super::super::native_worker_package::bundled_index()
            .unwrap()
            .into_iter()
            .find(|p| p.package_id == "silero-tts")
            .unwrap();
        let record = WorkerInstallation::new(
            package.clone(),
            WorkerModelRequest {
                package_id: package.package_id.clone(),
                archive_sha256: package.archive.sha256.clone(),
                model_id: "fixture".into(),
                local_artifacts: Default::default(),
                tensorrt: None,
            },
            Some("tts"),
        );
        fs::create_dir(&root).unwrap();
        record
            .publish(&root, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            WorkerInstallation::recorded_packages(&root).unwrap(),
            vec![package.clone()]
        );
        assert_eq!(
            WorkerInstallation::services_for_package(&root, &package)
                .unwrap()
                .len(),
            1
        );
        fs::remove_dir_all(root).unwrap();
    }
}
