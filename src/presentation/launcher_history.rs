//! User-facing participant boundaries from canonical routing metadata.
use std::collections::{BTreeMap, BTreeSet};
use crate::{identity::{CharacterId, EventId}, timeline::{conversation::ConversationSpeaker, domain::{EventKind, TimelineFact}}};

pub type ParticipantHistory = BTreeMap<EventId, BTreeSet<ConversationSpeaker>>;

pub(super) fn participant_history(facts: &[TimelineFact]) -> ParticipantHistory {
    let mut history = ParticipantHistory::new();
    for fact in facts {
        let draft = &fact.draft;
        if !matches!(draft.kind, EventKind::PlayerMessage | EventKind::CharacterMessage) { continue; }
        let participants = draft.payload.get("message").and_then(|v| v.get("participants"))
            .and_then(serde_json::Value::as_array).and_then(|values| {
                values.iter().map(|value| match value.as_str()? {
                    "player" => Some(ConversationSpeaker::Player),
                    character => CharacterId::parse(character).map(ConversationSpeaker::Character),
                }).collect::<Option<BTreeSet<_>>>()
            }).filter(|values| !values.is_empty());
        let participants = participants.or_else(|| {
            let reply_to = draft.payload.get("reply_to")?.as_str()?;
            let id = EventId(uuid::Uuid::parse_str(reply_to).ok()?);
            history.get(&id).cloned()
        });
        if let Some(participants) = participants { history.insert(draft.id, participants); }
    }
    history
}
