use std::sync::Weak;

use tokio_util::sync::CancellationToken;

use crate::{
    character::{
        CharacterError, CharacterHandle, CharacterId, CharacterRegistry, MemoryEditResult,
    },
    memory::MemoryId,
};

use super::{
    graph::GraphExtractor,
    maintenance::{self, GraphMaintenanceMode, GraphMaintenancePreview},
    memory_transfer::{self, MemoryImportPreview, MemoryTransferError},
};

#[derive(Debug, thiserror::Error)]
pub enum GraphMaintenanceApiError {
    #[error("application is unavailable")]
    Unavailable,
    #[error("character is unavailable")]
    CharacterUnavailable,
    #[error("graph preview belongs to another character")]
    ForeignPreview,
    #[error(transparent)]
    Character(#[from] CharacterError),
    #[error(transparent)]
    Maintenance(#[from] crate::knowledge::maintenance::GraphMaintenanceError),
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryTransferApiError {
    #[error("application is unavailable")]
    Unavailable,
    #[error("character is unavailable")]
    CharacterUnavailable,
    #[error("transfer preview belongs to another character")]
    ForeignPreview,
    #[error(transparent)]
    Character(#[from] CharacterError),
    #[error(transparent)]
    Transfer(#[from] crate::knowledge::memory_transfer::MemoryTransferError),
}

/// Instance-bound operations over the canonical character memory owner.
/// Cloning this capability does not create another store or extend the extractor's lifetime.
#[derive(Clone)]
pub struct MemoryActions {
    characters: CharacterRegistry,
    extractor: Option<Weak<dyn GraphExtractor>>,
    stop: CancellationToken,
}

impl MemoryActions {
    pub(crate) fn new(
        characters: CharacterRegistry,
        extractor: Option<Weak<dyn GraphExtractor>>,
        stop: CancellationToken,
    ) -> Self {
        Self {
            characters,
            extractor,
            stop,
        }
    }

    fn graph_owner(
        &self,
        character: CharacterId,
    ) -> Result<CharacterHandle, GraphMaintenanceApiError> {
        if self.stop.is_cancelled() {
            return Err(GraphMaintenanceApiError::Unavailable);
        }
        self.characters
            .get(character)
            .ok_or(GraphMaintenanceApiError::CharacterUnavailable)
    }

    fn transfer_owner(
        &self,
        character: CharacterId,
    ) -> Result<CharacterHandle, MemoryTransferApiError> {
        if self.stop.is_cancelled() {
            return Err(MemoryTransferApiError::Unavailable);
        }
        self.characters
            .get(character)
            .ok_or(MemoryTransferApiError::CharacterUnavailable)
    }

    pub fn reindex_available(&self) -> Result<bool, GraphMaintenanceApiError> {
        if self.stop.is_cancelled() {
            return Err(GraphMaintenanceApiError::Unavailable);
        }
        Ok(self.extractor.as_ref().and_then(Weak::upgrade).is_some())
    }

    pub async fn preview_graph(
        &self,
        character: CharacterId,
        ids: &[MemoryId],
        as_of_unix_ms: u64,
        mode: GraphMaintenanceMode,
    ) -> Result<GraphMaintenancePreview, GraphMaintenanceApiError> {
        let snapshot = self.graph_owner(character)?.memories().await?;
        maintenance::preview_graph_maintenance(snapshot, ids, as_of_unix_ms, mode)
            .map_err(Into::into)
    }

    pub async fn apply_graph(
        &self,
        character: CharacterId,
        plan: GraphMaintenancePreview,
        confirmed: bool,
        cancel: &CancellationToken,
    ) -> Result<MemoryEditResult, GraphMaintenanceApiError> {
        if plan.character() != character {
            return Err(GraphMaintenanceApiError::ForeignPreview);
        }
        let owner = self.graph_owner(character)?;
        let extractor = self.extractor.as_ref().and_then(Weak::upgrade);
        maintenance::apply_graph_maintenance(&owner, plan, extractor.as_deref(), confirmed, cancel)
            .await
            .map_err(Into::into)
    }

    pub async fn export(&self, character: CharacterId) -> Result<Vec<u8>, MemoryTransferApiError> {
        let owner = self.transfer_owner(character)?;
        let snapshot = owner.memories().await?;
        let bytes = memory_transfer::export_memory(&snapshot)?;
        let fresh = owner.memories().await?;
        if snapshot.anchor() != fresh.anchor() || !snapshot.matches_version(&fresh) {
            return Err(MemoryTransferError::StalePreview.into());
        }
        Ok(bytes)
    }

    pub async fn preview_import(
        &self,
        target: CharacterId,
        bytes: &[u8],
    ) -> Result<MemoryImportPreview, MemoryTransferApiError> {
        let expected = self.transfer_owner(target)?.memories().await?;
        memory_transfer::preview_memory_import(expected, bytes).map_err(Into::into)
    }

    pub async fn apply_import(
        &self,
        target: CharacterId,
        preview: MemoryImportPreview,
        confirmed: bool,
        cancel: &CancellationToken,
    ) -> Result<MemoryEditResult, MemoryTransferApiError> {
        if preview.target_character() != target {
            return Err(MemoryTransferApiError::ForeignPreview);
        }
        let owner = self.transfer_owner(target)?;
        memory_transfer::apply_memory_import(&owner, preview, confirmed, cancel)
            .await
            .map_err(Into::into)
    }
}
