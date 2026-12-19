use std::sync::Arc;
use crate::{identity::CharacterId, request::RequestSource, audio::session::{ChatReplyTarget, SpeechSessionError}};

impl ChatReplyTarget {
    pub fn capture(
        character: CharacterId,
        source: RequestSource,
    ) -> Result<Self, SpeechSessionError> {
        let bindings = crate::runtime::current()
            .map_err(|_| SpeechSessionError::Conversation("application unavailable".into()))?;
        Ok(Self::bound(Arc::clone(&bindings.chat), character, source))
    }

}
