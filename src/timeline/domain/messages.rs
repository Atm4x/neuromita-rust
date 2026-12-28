use super::{EventKind, ProjectedMessage, TimelineMessagePart, parse_message_content};
use crate::identity::EventId;
use serde_json::{Map, Value};

/// The host binds a caption to one visible image or one ordered camera/TV observation.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageDescriptionTarget {
    pub(crate) event: EventId,
    content: Value,
}

impl ImageDescriptionTarget {
    pub(crate) fn capture(message: &ProjectedMessage) -> Option<Self> {
        if message.image_description().is_some() {
            return None;
        }
        Self::for_edit(message)
    }

    pub(crate) fn for_edit(message: &ProjectedMessage) -> Option<Self> {
        if !matches!(
            message.kind,
            EventKind::PlayerMessage | EventKind::CharacterObservation
        ) {
            return None;
        }
        let content = message.fields.get("content")?;
        let parts = parse_message_content(content).ok()?;
        let mut media = parts.iter().filter(|part| part.asset().is_some());
        if !matches!(media.next(), Some(TimelineMessagePart::Image { .. }))
            || media.any(|part| {
                !message.is_frame_sequence() || !matches!(part, TimelineMessagePart::Image { .. })
            })
        {
            return None;
        }
        Some(Self {
            event: message.event_id,
            content: content.clone(),
        })
    }

    pub(crate) fn revision(&self, description: String) -> Map<String, Value> {
        Map::from_iter([
            ("content".into(), self.content.clone()),
            ("image_description".into(), Value::String(description)),
        ])
    }
}

#[cfg(test)]
mod launcher_tests {
    use super::*;
    use crate::{
        identity::CharacterId,
        timeline::{
            conversation::{ConversationAudience, ConversationMessage, ConversationSpeaker},
            domain::{
                BranchId, EventDraft, MessageRole, SessionId, TimelineFact, character_messages,
                launcher_messages,
            },
            message_actions::MessageAction,
        },
    };

    #[test]
    fn launcher_chronology_does_not_change_character_knowledge() {
        let a = CharacterId::Crazy;
        let b = CharacterId::Kind;
        let branch = BranchId::new();
        let session = SessionId::new();
        let mut facts = Vec::new();
        let mut push = |draft: EventDraft| {
            let id = draft.id;
            facts.push(TimelineFact {
                session_id: session,
                branch_id: branch,
                sequence: facts.len() as u64 + 1,
                draft,
            });
            id
        };
        let mut first = ConversationMessage::new(
            "private-a",
            ConversationSpeaker::Player,
            serde_json::json!("First"),
            [a],
        );
        first.audience = ConversationAudience::player_to(a);
        let first = push(first.into_draft().unwrap());
        let mut second = ConversationMessage::new(
            "private-b",
            ConversationSpeaker::Player,
            serde_json::json!("Second"),
            [b],
        );
        second.audience = ConversationAudience::player_to(b);
        let second = push(second.into_draft().unwrap());
        let mut reply = ConversationMessage::new(
            "reply-b",
            ConversationSpeaker::Character(b),
            serde_json::json!("Response"),
            [b],
        );
        reply.reply_to = Some(second);
        let reply = push(reply.into_draft().unwrap());
        let mut reset = EventDraft::new(EventKind::CharacterContextReset);
        reset.observers.insert(a);
        push(reset);
        let hide = MessageAction::Hide {
            targets: vec![second],
        }
        .into_draft(EventId::new(), b);
        push(hide);
        assert!(character_messages(&facts, a).is_empty());
        assert!(
            character_messages(&facts, b)
                .iter()
                .all(|m| m.event_id != first && m.event_id != second)
        );
        let messages = launcher_messages(&facts);
        assert_eq!(
            messages.iter().map(|m| m.event_id).collect::<Vec<_>>(),
            vec![first, reply]
        );
        assert_eq!(messages[1].role, MessageRole::Assistant);
        let last = MessageAction::Restore { target: second }.into_draft(EventId::new(), b);
        facts.push(TimelineFact {
            session_id: session,
            branch_id: branch,
            sequence: facts.len() as u64 + 1,
            draft: last,
        });
        assert_eq!(
            launcher_messages(&facts)
                .iter()
                .map(|m| m.event_id)
                .collect::<Vec<_>>(),
            vec![first, second, reply]
        );
    }
}
