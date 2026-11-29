use thiserror::Error;

#[derive(Debug, Error)]
pub enum LocalizationError {
    #[error("invalid locale: {0}")]
    InvalidLocale(String),
    #[error("unknown locale: {0}")]
    UnknownLocale(String),
    #[error("localization catalog: {0}")]
    Catalog(String),
    #[error("unknown localization ID: {0}")]
    UnknownId(String),
    #[error("source text differs from the declaration of {0}")]
    SourceMismatch(String),
    #[error("invalid template: {0}")]
    Template(String),
    #[error("localization arguments: {0}")]
    Arguments(String),
}
