//! Provider dialects, parameter validation and prompt transforms without HTTP or Core state.

use neuromita_contracts::generation_contract::{PresetId, PromptMessage, PromptRole};
use thiserror::Error;

pub mod openai;
pub mod openrouter_routing;
pub mod parameter_schema;
pub mod transforms;
use transforms::MessageTransform;

#[derive(Debug, Error)]
pub enum PresetCatalogError {
    #[error("preset conflict: expected {expected}, actual {actual}")]
    Conflict { expected: u64, actual: u64 },
    #[error("no generation preset selected")]
    NoSelection,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetProtocol {
    Gemini,
    OpenAi(openai::OpenAiProtocol),
}

impl PresetProtocol {
    pub fn base_transforms(self) -> Vec<MessageTransform> {
        match self {
            Self::Gemini => Vec::new(),
            Self::OpenAi(protocol) => protocol.transforms(),
        }
    }
}
