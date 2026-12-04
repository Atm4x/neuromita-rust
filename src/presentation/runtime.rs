//! Presentation of the AI worker lifecycle and explicit speech worker commands.

use std::sync::Weak;

use tokio::sync::watch;

use crate::{
    ai_runtime::{AiService, runtime_status::{RuntimePhase, RuntimeSnapshot, ServiceRuntimeStatus}},
    knowledge::runtime::KnowledgeRuntime,
};

/// Presenter-facing view of the native speech owner’s latest state.
/// Subscribers receive coalesced snapshots rather than an event history.
#[derive(Clone)]
pub struct RuntimeStatePresenter {
    updates: Option<watch::Receiver<RuntimeSnapshot>>,
    live_speech: Weak<crate::ai_runtime::live_speech::LiveSpeechRuntime>,
    startup_failure: Option<RuntimeSnapshot>,
    native: Weak<crate::ai_runtime::native_service::AiHubNativeService>,
    knowledge: Weak<KnowledgeRuntime>,
}

impl RuntimeStatePresenter {
    pub(crate) fn new(updates: Option<watch::Receiver<RuntimeSnapshot>>) -> Self {
        Self {
            updates,
            live_speech: Weak::new(),
            startup_failure: None,
            native: Weak::new(),
            knowledge: Weak::new(),
        }
    }

    /// An unsuccessful automatic activation is a real failed startup, not an active model.
    #[cfg(test)]
    pub(crate) fn with_startup_failure(mut self, services: &[AiService], reason: &str) -> Self {
        let mut snapshot = RuntimeSnapshot::default();
        for service in services {
            snapshot.services.insert(
                *service,
                ServiceRuntimeStatus {
                    phase: RuntimePhase::Failed,
                    last_error: Some(reason.to_owned()),
                    ..Default::default()
                },
            );
        }
        self.startup_failure = Some(snapshot);
        self
    }

    pub(crate) fn with_live_speech(
        mut self,
        runtime: Weak<crate::ai_runtime::live_speech::LiveSpeechRuntime>,
    ) -> Self {
        self.live_speech = runtime;
        self
    }

    pub(crate) fn with_native_owner(mut self, native: Weak<crate::ai_runtime::native_service::AiHubNativeService>, knowledge: Weak<KnowledgeRuntime>) -> Self {
        self.native = native;
        self.knowledge = knowledge;
        self
    }

    /// Reconcile a worker that exited outside any IPC operation.
    /// No new process or model is created by this call.
    pub async fn refresh_status(&self) -> RuntimeSnapshot {
        if let Some(runtime) = self.live_speech.upgrade() {
            runtime.refresh().await;
        }
        self.snapshot()
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        let mut snapshot = self.updates.as_ref().map_or_else(
            || self.startup_failure.clone().unwrap_or_default(),
            |updates| updates.borrow().clone(),
        );
        if let Some(live) = self.live_speech.upgrade() {
            snapshot.services.extend(live.snapshot().services);
        }
        if let Some(native) = self.native.upgrade() {
            snapshot.services.extend(native.auxiliary_runtime_snapshot().services);
        }
        if let Some((selection, failure)) = self.knowledge.upgrade().and_then(|runtime| runtime.native_failure()) {
            for service in [AiService::Embedding, AiService::Reranker] {
                if service == AiService::Reranker && selection.reranker.is_none() { continue; }
                snapshot.services.insert(service, ServiceRuntimeStatus { phase: RuntimePhase::Failed, last_error: Some(failure.clone()), ..Default::default() });
            }
        }
        snapshot
    }

    pub fn observe(&self) -> Option<watch::Receiver<RuntimeSnapshot>> {
        self.updates.clone()
    }

    pub fn observe_live_speech(&self) -> Option<watch::Receiver<RuntimeSnapshot>> {
        self.live_speech.upgrade().map(|runtime| runtime.observe())
    }

    pub fn start_local_tts(&self, settings: &super::SettingsPresenter) -> Result<(), String> {
        let runtime = self
            .live_speech
            .upgrade()
            .ok_or("Local speech runtime is unavailable")?;
        let model = settings
            .enable_local_tts()
            .map_err(|error| error.to_string())?;
        runtime.start_local_tts(model)
    }

    pub fn restart_asr(&self) -> Result<(), String> {
        let runtime = self
            .live_speech
            .upgrade()
            .ok_or("Local speech runtime is unavailable")?;
        runtime.restart_asr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_runtime::{
        AiService,
        runtime_status::{RuntimePhase, ServiceRuntimeStatus},
    };

    #[tokio::test]
    async fn configured_knowledge_failure_is_not_an_active_worker() {
        use crate::{knowledge::{embedding::EmbeddingError, retrieval_fusion::FusionMode}, settings::{InstalledWorkerReference, NativeKnowledgeSelection}};
        let root = std::env::temp_dir().join(format!("native-presenter-{}", uuid::Uuid::new_v4()));
        let native = crate::ai_runtime::native_service::AiHubNativeService::new(root.clone());
        let knowledge = std::sync::Arc::new(KnowledgeRuntime::new(
            Err(EmbeddingError::Configuration("missing selected embedding".into())),
            Some(NativeKnowledgeSelection { embedding: InstalledWorkerReference { model_id: "missing".into(), package_id: "semantic".into() }, cache_entries: 128, fusion: FusionMode::VectorOnly, reranker: None }),
            std::sync::Arc::new(|_,_| Box::pin(async { Err(EmbeddingError::StaleKnowledge) })),
        ).unwrap());
        let presenter = RuntimeStatePresenter::new(None).with_native_owner(std::sync::Arc::downgrade(&native),std::sync::Arc::downgrade(&knowledge));
        let snapshot = presenter.refresh_status().await;
        assert_eq!(snapshot.service(AiService::Embedding).phase, RuntimePhase::Failed);
        assert!(snapshot.service(AiService::Embedding).last_error.unwrap().contains("missing selected embedding"));
        assert!(snapshot.service(AiService::Embedding).active_model.is_none());
        assert_eq!(snapshot.services[&AiService::Reranker].phase, RuntimePhase::Stopped);
        assert!(!snapshot.services.contains_key(&AiService::Beats));
        native.shutdown().await;
        assert!(!root.exists());
    }

    #[test]
    fn detached_presenter_never_reports_an_active_model() {
        let presenter = RuntimeStatePresenter::new(None);
        let snapshot = presenter.snapshot();
        for service in [AiService::Tts, AiService::Asr] {
            let status = snapshot.service(service);
            assert_eq!(status.phase, RuntimePhase::Stopped);
            assert!(status.generation.is_none());
            assert!(status.active_model.is_none());
        }
        assert!(presenter.observe().is_none());
    }

    #[test]
    fn startup_failure_is_observable_without_a_fake_worker() {
        let presenter = RuntimeStatePresenter::new(None)
            .with_startup_failure(&[AiService::Asr], "missing locked dependency");
        let status = presenter.snapshot().service(AiService::Asr);
        assert_eq!(status.phase, RuntimePhase::Failed);
        assert_eq!(
            status.last_error.as_deref(),
            Some("missing locked dependency")
        );
        assert!(status.active_model.is_none());
        assert_eq!(
            presenter.snapshot().service(AiService::Tts).phase,
            RuntimePhase::Stopped
        );
        assert!(presenter.observe().is_none());
    }

    #[tokio::test]
    async fn detached_refresh_is_inert_and_never_starts_a_worker() {
        let presenter = RuntimeStatePresenter::new(None);
        let state = presenter.refresh_status().await;
        for service in [AiService::Tts, AiService::Asr] {
            assert_eq!(state.service(service).phase, RuntimePhase::Stopped);
        }
    }

    #[tokio::test]
    async fn presenter_observes_typed_snapshots_without_editing_them() {
        let (sender, updates) = watch::channel(RuntimeSnapshot::default());
        let presenter = RuntimeStatePresenter::new(Some(updates));
        let mut observed = presenter.observe().unwrap();
        sender.send_modify(|snapshot| {
            snapshot.services.insert(
                AiService::Asr,
                ServiceRuntimeStatus {
                    phase: RuntimePhase::Starting,
                    pending_model: Some("whisper".into()),
                    ..Default::default()
                },
            );
        });
        observed.changed().await.unwrap();
        let state = presenter.snapshot().service(AiService::Asr);
        assert_eq!(state.phase, RuntimePhase::Starting);
        assert_eq!(state.pending_model.as_deref(), Some("whisper"));
        assert!(state.active_model.is_none());
    }
}
