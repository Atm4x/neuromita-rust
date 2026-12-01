use std::sync::Arc;

use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::{KnowledgeRetrieval, embedding::EmbeddingError, semantic_memory::DispatchAuthority};
use crate::settings::NativeKnowledgeSelection;

/// A generation pins one retrieval instance across all of its semantic reads.
/// A writer drains those leases before releasing the corresponding workers.
pub(crate) struct KnowledgeRuntime {
    state: RwLock<KnowledgeRuntimeState>,
    authority: Option<Arc<DispatchAuthority>>,
}

pub(crate) struct KnowledgeRuntimeState {
    pub(crate) current: Option<Arc<KnowledgeRetrieval>>,
    pub(crate) selection: Option<NativeKnowledgeSelection>,
    pub(crate) failure: Option<String>,
}

impl KnowledgeRuntime {
    pub(crate) fn new(
        initial: Result<KnowledgeRetrieval, EmbeddingError>,
        selection: Option<NativeKnowledgeSelection>,
        authority: Arc<DispatchAuthority>,
    ) -> Result<Self, EmbeddingError> {
        let (current, failure) = match initial {
            Ok(retrieval) => {
                retrieval.bind_dispatch_authority(authority.clone())?;
                (Some(Arc::new(retrieval)), None)
            }
            Err(error) => (None, Some(error.to_string())),
        };
        Ok(Self {
            state: RwLock::new(KnowledgeRuntimeState {
                current,
                selection,
                failure,
            }),
            authority: Some(authority),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(initial: Arc<KnowledgeRetrieval>) -> Self {
        Self {
            state: RwLock::new(KnowledgeRuntimeState {
                current: Some(initial),
                selection: None,
                failure: None,
            }),
            authority: None,
        }
    }

    pub(crate) async fn read(
        &self,
    ) -> Result<RwLockReadGuard<'_, KnowledgeRetrieval>, EmbeddingError> {
        let guard = self.state.read().await;
        RwLockReadGuard::try_map(guard, |state| state.current.as_deref()).map_err(|state| {
            EmbeddingError::Configuration(
                state
                    .failure
                    .clone()
                    .unwrap_or_else(|| "Knowledge runtime unavailable".into()),
            )
        })
    }

    pub(crate) fn try_read(&self) -> Option<RwLockReadGuard<'_, KnowledgeRetrieval>> {
        RwLockReadGuard::try_map(self.state.try_read().ok()?, |state| {
            state.current.as_deref()
        })
        .ok()
    }

    pub(crate) fn native_failure(&self) -> Option<(NativeKnowledgeSelection, String)> {
        let state = self.state.try_read().ok()?;
        Some((state.selection.clone()?, state.failure.clone()?))
    }

    pub(crate) async fn transition(&self) -> RwLockWriteGuard<'_, KnowledgeRuntimeState> {
        self.state.write().await
    }

    pub(crate) fn bind(
        &self,
        retrieval: KnowledgeRetrieval,
    ) -> Result<Arc<KnowledgeRetrieval>, EmbeddingError> {
        if let Some(authority) = &self.authority {
            retrieval.bind_dispatch_authority(authority.clone())?;
        }
        Ok(Arc::new(retrieval))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn transition_waits_for_all_retrieval_leases_and_does_not_fallback() {
        let runtime = Arc::new(KnowledgeRuntime::for_test(Arc::new(
            KnowledgeRetrieval::lexical(),
        )));
        let read = runtime.read().await.unwrap();
        let runtime_for_task = runtime.clone();
        let writer = tokio::spawn(async move {
            let mut state = runtime_for_task.transition().await;
            state.current = None;
            state.failure = Some("selected embedding unavailable".into());
        });
        tokio::task::yield_now().await;
        assert!(!writer.is_finished());
        assert!(read.is_lexical());
        drop(read);
        writer.await.unwrap();
        assert!(
            matches!(runtime.read().await, Err(EmbeddingError::Configuration(reason)) if reason == "selected embedding unavailable")
        );
        assert!(runtime.try_read().is_none());
    }
}
