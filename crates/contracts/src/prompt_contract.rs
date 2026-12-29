//! Prompt selection value validation, independent of filesystem/catalog ownership.
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PromptError {
    #[error("prompt filesystem: {0}")]
    Io(#[from] std::io::Error),
    #[error("prompt metadata: {0}")]
    Metadata(#[from] serde_json::Error),
    #[error("invalid prompt selection: {0}")]
    InvalidSelection(String),
    #[error("prompt set is missing: {0}")]
    MissingSet(String),
    #[error("prompt DSL: {0}")]
    Dsl(String),
}

pub fn validate_set_name(name: &str) -> Result<(), PromptError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.chars().any(char::is_control)
    {
        return Err(PromptError::InvalidSelection(name.to_owned()));
    }
    Ok(())
}
