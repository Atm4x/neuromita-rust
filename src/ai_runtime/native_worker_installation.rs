//! Resource inventory owned by the current publisher worker.
use std::{collections::BTreeMap, fs, io::Read, path::Path};

use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, sync::mpsc};
use tokio_util::sync::CancellationToken;

use super::{
    AiService,
    native_https::{DownloadStage, NativeHttpsError, NativeTransferPhase, NativeTransferProgress, ensure_not_cancelled},
    native_package_install::NativePackageInstallResult,
    native_registry::{NativeFileRef, check_path},
    native_worker_store as store,
    native_speech::NativeSpeechKind,
    native_worker_package::WorkerPackage,
    native_worker_weights::{LocalWorkerArtifact, WorkerModelRequest, WorkerWeightsPlan},
};

const MAX_RECORD_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledServiceWorker {
    pub model_id: String,
    pub package_id: String,
    pub service: AiService,
    pub weights_ready: bool,
    pub selected: bool,
    pub worker_ready: bool,
    pub verification_error: Option<String>,
}

impl InstalledServiceWorker {
    pub(super) fn matches(&self, model_id: &str, package_id: &str) -> bool {
        self.model_id == model_id && self.package_id == package_id
    }

    pub(super) fn is_selected(&self, settings: &crate::settings::AppSettings) -> bool {
        match self.service {
            AiService::Tts | AiService::Asr => settings.speech.model_for(self.service).is_some_and(|model| {
                model.worker_id().is_some_and(|id| self.matches(&model.model_id, id))
            }),
            AiService::Embedding => settings.native_knowledge.0.as_ref().is_some_and(|selection| {
                self.matches(&selection.embedding.model_id, &selection.embedding.package_id)
            }),
            AiService::Reranker => settings.native_knowledge.0.as_ref().and_then(|selection| selection.reranker.as_ref()).is_some_and(|selection| {
                self.matches(&selection.model.model_id, &selection.model.package_id)
            }),
            AiService::VoiceConversion => settings.speech.rvc_model.as_ref().is_some_and(|selection| self.matches(&selection.model_id, &selection.package_id)),
            AiService::Beats => false,
        }
    }
}

/// The stored resource contains only its input pins, not the owning worker descriptor.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResourceRecord {
    model_id: String,
    service: Option<AiService>,
    local_artifacts: BTreeMap<String, NativeFileRef>,
}

/// Resolved view of a resource within the verified current worker or explicit candidate.
#[derive(Debug)]
pub(super) struct InstalledWorkerResource {
    pub package: WorkerPackage,
    pub request: WorkerModelRequest,
    pub service: Option<AiService>,
}

impl InstalledWorkerResource {
    fn record(&self) -> ResourceRecord {
        ResourceRecord {
            model_id: self.request.model_id.clone(), service: self.service,
            local_artifacts: self.request.local_artifacts.iter().map(|(key, artifact)| (key.clone(), artifact.file.clone())).collect(),
        }
    }

    pub fn speech_kind(&self) -> Option<NativeSpeechKind> {
        match self.service {
            Some(AiService::Tts) => Some(NativeSpeechKind::Tts),
            Some(AiService::Asr) => Some(NativeSpeechKind::Asr),
            _ => None,
        }
    }

    pub fn recorded_packages(root: &Path) -> Result<Vec<WorkerPackage>, NativeHttpsError> {
        store::active_packages(root)
    }

    pub fn models_for_package(root: &Path, package: &WorkerPackage) -> Result<Vec<Self>, NativeHttpsError> {
        if !store::installed(root, package)? { return Ok(Vec::new()); }
        let worker = package.worker_dir(root)?;
        let models = worker.join("resources");
        if !models.try_exists()? { return Ok(Vec::new()); }
        check_path(&models, true)?;
        let mut records = Vec::new();
        for entry in fs::read_dir(models)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() { continue; }
            let path = entry.path().join("resource.json");
            if !path.try_exists()? { return Err(NativeHttpsError::Integrity); }
            let record = Self::read_path(package, &path)?;
            if store::model_directory(&worker, &record.request.model_id)? != entry.path() { return Err(NativeHttpsError::Integrity); }
            records.push(record);
            if records.len() > 256 { return Err(NativeHttpsError::TooLarge); }
        }
        records.sort_by(|a,b| a.request.model_id.cmp(&b.request.model_id));
        Ok(records)
    }

    pub fn services_for_package(root: &Path, package: &WorkerPackage) -> Result<Vec<InstalledServiceWorker>, NativeHttpsError> {
        Ok(Self::models_for_package(root, package)?.into_iter().filter_map(|record| Some(InstalledServiceWorker {
            model_id: record.request.model_id,
            package_id: package.package_id.clone(),
            service: record.service?, weights_ready: false, selected: false, worker_ready: false, verification_error: None,
        })).collect())
    }

    pub fn new(package: WorkerPackage, mut request: WorkerModelRequest, declared_service: Option<&str>) -> Self {
        request.tensorrt = None;
        for artifact in request.local_artifacts.values_mut() { artifact.source = None; }
        let service = super::native_worker_package::WorkerPurpose::from_declaration(&package.package_id, declared_service)
            .and_then(super::native_worker_package::WorkerPurpose::service);
        Self { package, request, service }
    }

    pub(super) async fn install(
        &self,
        root: &Path,
        plan: WorkerWeightsPlan,
        sources: &BTreeMap<String, LocalWorkerArtifact>,
        stop: &CancellationToken,
        progress: &mpsc::UnboundedSender<NativeTransferProgress>,
    ) -> Result<NativePackageInstallResult, NativeHttpsError> {
        ensure_not_cancelled(stop)?;
        if plan.model_id != self.request.model_id || !store::installed(root, &self.package)? {
            return Err(NativeHttpsError::Invalid("worker resource is not prepared"));
        }
        let digest = plan.digest()?;
        let worker = self.package.worker_dir(root)?;
        let destination = store::model_directory(&worker, &self.request.model_id)?;
        let reused = destination.try_exists()?;
        if reused {
            let record = Self::read_path(&self.package, &destination.join("resource.json"))?;
            if record.record() != self.record() {
                return Err(NativeHttpsError::Invalid("model already has different resource pins"));
            }
            tokio::task::spawn_blocking(move || plan.verify_installed(&destination.join("weights")))
                .await.map_err(|_| NativeHttpsError::InstallerTask)??;
            ensure_not_cancelled(stop)?;
        } else {
            let staging = store::transfer_root(root, &self.package.package_id)?;
            let stage = DownloadStage::new(&staging, "resource")?;
            plan.materialize(&stage.package.join("weights"), sources, stop, progress).await?;
            self.write_record(&stage.package).await?;
            let total = plan.download_size_bytes(sources);
            let _ = progress.send(NativeTransferProgress {
                phase: NativeTransferPhase::Publishing,
                transferred_bytes: total,
                planned_bytes: Some(total),
            });
            self.publish_staged(root, &worker, &destination, &stage, stop)?;
        }
        Ok(NativePackageInstallResult {
            model_id: self.request.model_id.clone(),
            manifest_sha256: digest,
            reused_package: reused,
            new_runtime_files: 0,
        })
    }

    async fn write_record(&self, directory: &Path) -> Result<(), NativeHttpsError> {
        let bytes = serde_json::to_vec(&self.record())?;
        if bytes.len() > MAX_RECORD_BYTES { return Err(NativeHttpsError::TooLarge); }
        let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true)
            .open(directory.join("resource.json")).await?;
        file.write_all(&bytes).await?;
        file.sync_all().await?;
        Ok(())
    }

    fn publish_staged(
        &self,
        root: &Path,
        worker: &Path,
        destination: &Path,
        stage: &DownloadStage,
        stop: &CancellationToken,
    ) -> Result<(), NativeHttpsError> {
        if !store::installed(root, &self.package)? || self.package.worker_dir(root)? != worker {
            return Err(NativeHttpsError::Invalid("worker changed during resource installation"));
        }
        let parent = destination.parent().expect("resource directory parent");
        if !parent.try_exists()? { fs::create_dir(parent)?; }
        check_path(parent, true)?;
        if destination.try_exists()? { return Err(NativeHttpsError::Invalid("model resource already exists")); }
        ensure_not_cancelled(stop)?;
        fs::rename(&stage.package, destination)?;
        Ok(())
    }

    pub fn read_for_package(root: &Path, package: &WorkerPackage, model_id: &str) -> Result<Option<Self>, NativeHttpsError> {
        if !store::installed(root, package)? { return Ok(None); }
        let dir = store::model_directory(&package.worker_dir(root)?, model_id)?;
        if !dir.try_exists()? { return Ok(None); }
        check_path(&dir, true)?;
        let path = dir.join("resource.json");
        if !path.try_exists()? { return Err(NativeHttpsError::Integrity); }
        let record = Self::read_path(package, &path)?;
        if record.request.model_id != model_id { return Err(NativeHttpsError::Integrity); }
        Ok(Some(record))
    }

    pub fn read(root: &Path, package_id: &str, model_id: &str) -> Result<Option<Self>, NativeHttpsError> {
        let Some(package) = store::active_package(root, package_id)? else { return Ok(None); };
        Self::read_for_package(root, &package, model_id)
    }

    fn read_path(package: &WorkerPackage, path: &Path) -> Result<Self, NativeHttpsError> {
        check_path(path, false)?;
        let mut bytes = Vec::new();
        fs::File::open(path)?.take((MAX_RECORD_BYTES + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_RECORD_BYTES { return Err(NativeHttpsError::TooLarge); }
        let record: ResourceRecord = serde_json::from_slice(&bytes)?;
        let request = WorkerModelRequest {
            package_id: package.package_id.clone(), archive_sha256: package.archive.sha256.clone(), model_id: record.model_id,
            local_artifacts: record.local_artifacts.into_iter().map(|(key, file)| (key, LocalWorkerArtifact { file, source: None, retained: false })).collect(), tensorrt: None,
        };
        Ok(Self { package: package.clone(), request, service: record.service })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{AppSettings, SpeechModelReference};
    use super::super::native_worker_weights::ModelArtifact;

    #[test]
    fn selection_is_scoped_to_worker_and_model() {
        let resource = InstalledServiceWorker { model_id: "same".into(), package_id: "whisper".into(), service: AiService::Asr, weights_ready: true, selected: false, worker_ready: false, verification_error: None };
        let mut settings = AppSettings::initial_profile();
        for (reference, expected) in [(SpeechModelReference::python("same"), false), (SpeechModelReference::rust("same", "gigaam-v3"), false), (SpeechModelReference::rust("same", "whisper"), true)] {
            settings.speech.select_model(AiService::Asr, Some(reference)).unwrap();
            assert_eq!(resource.is_selected(&settings), expected);
        }
    }

    async fn fixture_resource(package: &WorkerPackage, id: &str, source: &Path) -> (InstalledWorkerResource, WorkerWeightsPlan, BTreeMap<String, LocalWorkerArtifact>) {
        let artifact = LocalWorkerArtifact::fingerprint(source.to_owned(), None, 1024, &CancellationToken::new()).await.unwrap();
        let sources = BTreeMap::from([("--weights".into(), artifact.clone())]);
        let plan = WorkerWeightsPlan {
            model_id: id.into(), source_revision: "a".repeat(40), launch_arguments: Vec::new(),
            downloads: vec![ModelArtifact { role: "weights".into(), argument: "--weights".into(), url: None, file: artifact.file.clone() }],
        };
        let resource = InstalledWorkerResource::new(package.clone(), WorkerModelRequest {
            package_id: package.package_id.clone(), archive_sha256: package.archive.sha256.clone(),
            model_id: id.into(), local_artifacts: sources.clone(), tensorrt: None,
        }, Some("tts"));
        (resource, plan, sources)
    }

    fn worker_fixture(root: &Path) -> (WorkerPackage, std::path::PathBuf) {
        let package = super::super::native_worker_package::bundled_index().unwrap().into_iter().find(|p| p.package_id == "silero-tts").unwrap();
        let dir = package.worker_dir(root).unwrap();
        fs::create_dir_all(&dir).unwrap();
        store::write_descriptor(&dir, &package).unwrap();
        (package, dir)
    }

    #[tokio::test]
    async fn two_models_share_one_worker_and_have_independent_resource_records() {
        let temp = DownloadStage::new(&std::env::temp_dir(), "worker-resource").unwrap();
        let root = &temp.package;
        let (package, dir) = worker_fixture(root);
        let source = temp.root.join("checkpoint.pt");
        fs::write(&source, b"verified checkpoint").unwrap();
        let stop = CancellationToken::new();
        let (progress, _) = mpsc::unbounded_channel();
        for id in ["v3_en", "v5_ru"] {
            let (resource, plan, sources) = fixture_resource(&package, id, &source).await;
            assert!(!resource.install(root, plan, &sources, &stop, &progress).await.unwrap().reused_package);
            let record = InstalledWorkerResource::read(root, &package.package_id, id).unwrap().unwrap();
            assert_eq!(record.request.model_id, id);
            let directory = store::model_directory(&dir, id).unwrap();
            let json = fs::read_to_string(directory.join("resource.json")).unwrap();
            assert!(!json.contains("archive_sha256") && !json.contains("package_id"));
            assert_eq!(fs::read(directory.join("weights/checkpoint.pt")).unwrap(), b"verified checkpoint");
            let (_, plan, _) = fixture_resource(&package, id, &source).await;
            assert!(resource.install(root, plan, &sources, &stop, &progress).await.unwrap().reused_package);
        }
        assert_eq!(InstalledWorkerResource::recorded_packages(root).unwrap(), vec![package.clone()]);
        assert_eq!(InstalledWorkerResource::services_for_package(root, &package).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn resource_publication_is_atomic_across_cancellation_failure_and_recovery() {
        let temp = DownloadStage::new(&std::env::temp_dir(), "worker-resource").unwrap();
        let root = &temp.package;
        let (package, dir) = worker_fixture(root);
        let source = temp.root.join("checkpoint.pt");
        fs::write(&source, b"verified checkpoint").unwrap();
        let (resource, plan, sources) = fixture_resource(&package, "v5_ru", &source).await;
        let (progress, _) = mpsc::unbounded_channel();
        let stop = CancellationToken::new();
        let staging = store::transfer_root(root, &package.package_id).unwrap();
        let destination = store::model_directory(&dir, "v5_ru").unwrap();
        let stage = DownloadStage::new(&staging, "resource").unwrap();
        plan.materialize(&stage.package.join("weights"), &sources, &stop, &progress).await.unwrap();
        resource.write_record(&stage.package).await.unwrap();
        assert!(!destination.exists());
        assert!(InstalledWorkerResource::read(root, &package.package_id, "v5_ru").unwrap().is_none());
        stop.cancel();
        assert!(matches!(resource.publish_staged(root, &dir, &destination, &stage, &stop), Err(NativeHttpsError::Canceled)));
        assert!(!destination.exists());
        let orphan = stage.root.clone();
        std::mem::forget(stage);
        store::recover(root).unwrap();
        assert!(!orphan.exists());
        assert!(!destination.exists());
        assert!(InstalledWorkerResource::models_for_package(root, &package).unwrap().is_empty());
        let stop = CancellationToken::new();
        fs::write(&source, b"tampered checkpoint").unwrap();
        assert!(resource.install(root, plan, &sources, &stop, &progress).await.is_err());
        assert!(!destination.exists());
        assert!(fs::read_dir(&staging).unwrap().next().is_none());
        fs::write(&source, b"verified checkpoint").unwrap();
        let (_, plan, _) = fixture_resource(&package, "v5_ru", &source).await;
        assert!(!resource.install(root, plan, &sources, &stop, &progress).await.unwrap().reused_package);
        assert!(destination.join("resource.json").is_file());
        assert_eq!(fs::read(destination.join("weights/checkpoint.pt")).unwrap(), b"verified checkpoint");
        stop.cancel();
        let (_, plan, _) = fixture_resource(&package, "v5_ru", &source).await;
        assert!(matches!(resource.install(root, plan, &sources, &stop, &progress).await, Err(NativeHttpsError::Canceled)));
        assert!(InstalledWorkerResource::read(root, &package.package_id, "v5_ru").unwrap().is_some());
    }
}
