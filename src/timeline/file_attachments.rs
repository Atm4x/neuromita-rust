//! User-selected local file ingress into canonical Timeline parts.
//! The caller supplies the asset root; no source path is persisted in Timeline.

use std::{fs::File, io, path::Path};

use serde_json::to_value;
use thiserror::Error;

use crate::{
    identity::CharacterId,
    vision::{ImageInput, Perspective, Trigger, VisualProvenance, VisualSource},
};

use super::{
    conversation::{ConversationAudience, ConversationMessage, ConversationSpeaker},
    domain::TimelineMessagePart,
    storage::assets::{TimelineAssetError, TimelineAssetStore},
    visual_assets::{self, VisualError},
};

#[derive(Debug, Error)]
pub enum LocalAttachmentError {
    #[error("attachment file cannot be opened: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Asset(#[from] TimelineAssetError),
    #[error("invalid visual attachment: {0}")]
    InvalidImage(String),
    #[error("attachment message text exceeds 64 KiB")]
    TextTooLarge,
}

pub fn file_media_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// Imports one file, bounded by the injected store limit. File names and absolute
/// source paths are deliberately not recorded in the canonical content.
pub fn import_local_file(
    store: &TimelineAssetStore,
    path: &Path,
) -> Result<TimelineMessagePart, LocalAttachmentError> {
    prepare_local_file(store, path).map(|(part, _)| part)
}

pub(crate) fn prepare_local_file(
    store: &TimelineAssetStore,
    path: &Path,
) -> Result<(TimelineMessagePart, Option<VisualProvenance>), LocalAttachmentError> {
    let media_type = file_media_type(path);
    let file = File::open(path)?;
    if media_type.starts_with("image/") {
        let bytes = visual_assets::read_visual_file(store, file).map_err(visual_error)?;
        let mut prepared = visual_assets::prepare(
            store,
            VisualSource::File,
            Perspective::Player,
            Trigger::ExplicitSend,
            &[ImageInput {
                media_type,
                bytes: &bytes,
            }],
        )
        .map_err(visual_error)?;
        let asset = prepared.assets.pop().expect("one input frame");
        return Ok((
            TimelineMessagePart::Image { asset },
            Some(prepared.provenance),
        ));
    }
    let reference = store.import(media_type, file)?;
    let part = if media_type.starts_with("audio/") {
        TimelineMessagePart::Audio { asset: reference }
    } else {
        TimelineMessagePart::File { asset: reference }
    };
    Ok((part, None))
}

fn visual_error(error: VisualError) -> LocalAttachmentError {
    match error {
        VisualError::Asset(error) => LocalAttachmentError::Asset(error),
        VisualError::Io(error) => LocalAttachmentError::Io(error),
        VisualError::Invalid(reason) => LocalAttachmentError::InvalidImage(reason),
    }
}

/// Creates one addressed player event, not a second text-only message.
/// This only constructs a message; the caller explicitly chooses whether to
/// publish it without generation or admit a reply through the Core.
pub fn compose_local_file_message(
    character: CharacterId,
    text: String,
    part: TimelineMessagePart,
) -> Result<ConversationMessage, LocalAttachmentError> {
    let provenance = matches!(part, TimelineMessagePart::Image { .. }).then(|| {
        VisualProvenance::new(
            VisualSource::File,
            Perspective::Player,
            Trigger::ExplicitSend,
            1,
        )
    });
    compose_attachment_message(character, text, vec![part], provenance)
}

pub(crate) fn compose_attachment_message(
    character: CharacterId,
    text: String,
    mut parts: Vec<TimelineMessagePart>,
    provenance: Option<VisualProvenance>,
) -> Result<ConversationMessage, LocalAttachmentError> {
    if text.len() > 64 * 1024 {
        return Err(LocalAttachmentError::TextTooLarge);
    }
    if !text.trim().is_empty() {
        parts.insert(0, TimelineMessagePart::Text { text });
    }
    let mut message = ConversationMessage::new(
        "local-attachment",
        ConversationSpeaker::Player,
        to_value(parts).expect("typed message parts serialize to JSON"),
        [character],
    );
    message.message_id = format!("local-attachment:{}", message.id.0);
    message.audience = ConversationAudience::player_to(character);
    message.visual_provenance = provenance;
    Ok(message)
}
