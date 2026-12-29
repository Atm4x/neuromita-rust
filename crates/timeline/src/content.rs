use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::model::{EventDraft, EventKind};

/// Resolve the single canonical content location for a Timeline event.
/// Revisions store their replacement inside `message`; original events may
/// retain the legacy top-level representation.
pub fn canonical_message_content(draft: &EventDraft) -> Option<&Value> {
    let nested = || {
        draft
            .payload
            .get("message")
            .and_then(|value| value.get("content"))
    };
    if draft.kind == EventKind::MessageRevised {
        nested()
    } else {
        draft.payload.get("content").or_else(nested)
    }
}

#[derive(Debug, Error)]
pub enum TimelineAssetError {
    #[error("invalid Timeline asset reference or media type")]
    InvalidReference,
    #[error("Timeline asset root must be an absolute path")]
    InvalidRoot,
    #[error("Timeline asset exceeds the configured byte limit")]
    TooLarge,
    #[error("Timeline asset is missing")]
    Missing,
    #[error("Timeline asset integrity check failed")]
    Corrupt,
    #[error("attachment is not present in the current visible message")]
    NotVisible,
    #[error("Timeline asset I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Content identity is independent of event identity. Timeline owns the
/// reference, while the injected AssetStore owns the corresponding bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineAssetRef {
    pub digest: String,
    pub size: u64,
    pub media_type: String,
}

impl TimelineAssetRef {
    pub fn validate(&self) -> Result<(), TimelineAssetError> {
        if self.digest.len() != 64
            || !self
                .digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || !valid_media_type(&self.media_type)
        {
            return Err(TimelineAssetError::InvalidReference);
        }
        Ok(())
    }
}

pub fn valid_media_type(media_type: &str) -> bool {
    let Some((major, minor)) = media_type.split_once('/') else {
        return false;
    };
    !major.is_empty()
        && !minor.is_empty()
        && media_type.len() <= 127
        && major.bytes().chain(minor.bytes()).all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.')
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TimelineMessagePart {
    Text { text: String },
    Image { asset: TimelineAssetRef },
    Audio { asset: TimelineAssetRef },
    File { asset: TimelineAssetRef },
}

impl TimelineMessagePart {
    pub fn asset(&self) -> Option<&TimelineAssetRef> {
        match self {
            Self::Text { .. } => None,
            Self::Image { asset } | Self::Audio { asset } | Self::File { asset } => Some(asset),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TimelineContentError {
    #[error("message content is not valid typed parts")]
    Invalid,
    #[error("message content exceeds the part count limit")]
    TooManyParts,
    #[error("media part kind and declared MIME type disagree")]
    WrongMediaType,
}

/// Accept historical string and text-only part objects without silently
/// interpreting unknown media shapes. Unknown fields/types are errors.
pub fn parse_message_content(
    value: &Value,
) -> Result<Vec<TimelineMessagePart>, TimelineContentError> {
    match value {
        Value::String(text) => Ok(vec![TimelineMessagePart::Text { text: text.clone() }]),
        Value::Array(parts) => {
            if parts.len() > 32 {
                return Err(TimelineContentError::TooManyParts);
            }
            parts
                .iter()
                .map(|part| {
                    let Some(object) = part.as_object() else {
                        return Err(TimelineContentError::Invalid);
                    };
                    let parsed = if object.len() == 1 && object.contains_key("text") {
                        TimelineMessagePart::Text {
                            text: object["text"]
                                .as_str()
                                .ok_or(TimelineContentError::Invalid)?
                                .to_owned(),
                        }
                    } else {
                        serde_json::from_value::<TimelineMessagePart>(part.clone())
                            .map_err(|_| TimelineContentError::Invalid)?
                    };
                    match &parsed {
                        TimelineMessagePart::Image { asset }
                            if !asset.media_type.starts_with("image/") =>
                        {
                            Err(TimelineContentError::WrongMediaType)
                        }
                        TimelineMessagePart::Audio { asset }
                            if !asset.media_type.starts_with("audio/") =>
                        {
                            Err(TimelineContentError::WrongMediaType)
                        }
                        _ => Ok(parsed),
                    }
                })
                .collect()
        }
        _ => Err(TimelineContentError::Invalid),
    }
}

pub fn spoken_text(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(segments) => {
            let parts = segments
                .iter()
                .map(|segment| segment.get("text").and_then(Value::as_str))
                .collect::<Option<Vec<_>>>()?;
            Some(
                parts
                    .iter()
                    .map(|text| text.trim())
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        }
        _ => None,
    }
}
