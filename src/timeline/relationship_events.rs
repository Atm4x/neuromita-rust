//! Encode relationship effects and verify their causal history before replay.
use super::{
    domain::{
        ActorKey, CausalLink, CausalRelation, EventDraft, EventKind, KnownEvent, MessageRole,
        TimelineError, accepted_reply_request,
    },
    selection::TimelineTurn,
    view::MitaView,
};
use crate::{
    identity::EventId,
    interaction::TurnIntent,
    relationships::{IslandSource, PlayerProjection, RelationshipChange},
};
use serde_json::json;

pub(super) fn valid_cause(
    intent: TurnIntent,
    draft: &EventDraft,
    character: crate::identity::CharacterId,
) -> bool {
    match intent {
        TurnIntent::Reply(id) => draft.id == id && draft.kind == EventKind::PlayerMessage,
        TurnIntent::React(id) => draft.id == id && draft.interaction_recipient() == Some(character),
        TurnIntent::Initiate => false,
    }
}

pub(crate) fn player_cause(
    view: &MitaView,
    intent: TurnIntent,
    expected_action: Option<&str>,
) -> Option<EventId> {
    match intent {
        TurnIntent::Reply(id) => view
            .message_by_event(id)
            .filter(|message| message.kind == EventKind::PlayerMessage)
            .map(|_| id),
        TurnIntent::React(id) => {
            let event = view.interaction_request(id)?;
            let action = event.payload.get("relationship_ask")?.as_str()?;
            (Some(action) == expected_action).then_some(id)
        }
        TurnIntent::Initiate => None,
    }
}

pub(super) fn draft(
    change: &RelationshipChange,
    turn: TimelineTurn,
    reply: EventId,
) -> Result<EventDraft, TimelineError> {
    change.validate().map_err(TimelineError::Invalid)?;
    if change.owner != turn.owner || turn.trigger != Some(change.cause) {
        return Err(TimelineError::Invalid("relationship scope mismatch"));
    }
    let mut draft = EventDraft::new(EventKind::CharacterRelationshipChanged);
    draft.actor = Some(turn.character.to_string());
    draft.observers.insert(turn.character);
    draft.links.push(CausalLink {
        relation: CausalRelation::CausedBy,
        event_id: reply,
    });
    draft.payload.insert("relationship".into(), json!(change));
    Ok(draft)
}

pub(crate) fn project(
    known: &[KnownEvent],
    view: &MitaView,
    owner: ActorKey,
    source: Option<IslandSource>,
) -> Result<PlayerProjection, TimelineError> {
    let mut changes = Vec::new();
    if !known
        .iter()
        .any(|e| e.fact.draft.kind == EventKind::CharacterRelationshipChanged)
    {
        return Ok(PlayerProjection::from_changes(source, []));
    }
    let mut receipts = std::collections::HashMap::new();
    let mut private_asks = std::collections::HashMap::new();
    for item in known {
        let draft = &item.fact.draft;
        if item.fact.session_id != owner.session {
            continue;
        }
        if valid_cause(TurnIntent::React(draft.id), draft, view.character()) {
            private_asks.insert(draft.id, item.fact.sequence);
        }
        if draft.kind == EventKind::CharacterMessage
            && accepted_reply_request(&item.fact, view.character()).is_some()
            && let Some(link) = draft.links.iter().find(|l| {
                matches!(
                    l.relation,
                    CausalRelation::ReplyTo | CausalRelation::ReactTo
                )
            })
        {
            receipts.insert(draft.id, link);
        }
    }
    for item in known {
        let draft = &item.fact.draft;
        if draft.kind != EventKind::CharacterRelationshipChanged
            || draft.actor.as_deref() != Some(view.character().as_str())
            || item.fact.session_id != owner.session
        {
            continue;
        }
        let change: RelationshipChange = serde_json::from_value(
            draft
                .payload
                .get("relationship")
                .cloned()
                .ok_or(TimelineError::Invalid("missing relationship"))?,
        )
        .map_err(|_| TimelineError::Invalid("malformed relationship"))?;
        change.validate().map_err(TimelineError::Invalid)?;
        if change.owner != owner {
            continue;
        }
        let [link] = draft.links.as_slice() else {
            return Err(TimelineError::Invalid("relationship reply required"));
        };
        if link.relation != CausalRelation::CausedBy {
            return Err(TimelineError::Invalid("invalid relationship link"));
        }
        let Some(reply) = view.message_by_event(link.event_id) else {
            continue;
        };
        let Some(receipt) = receipts
            .get(&link.event_id)
            .filter(|r| r.event_id == change.cause)
        else {
            continue;
        };
        let cause_sequence = match receipt.relation {
            CausalRelation::ReplyTo => view
                .message_by_event(change.cause)
                .filter(|cause| cause.kind == EventKind::PlayerMessage)
                .map(|cause| cause.sequence),
            CausalRelation::ReactTo => private_asks.get(&change.cause).copied(),
            _ => None,
        };
        if reply.role == MessageRole::Assistant
            && reply.request_id.is_some()
            && cause_sequence.is_some_and(|seq| seq < reply.sequence)
            && reply.sequence < item.fact.sequence
        {
            changes.push((item.fact.sequence, draft.id, change));
        }
    }
    changes.sort_unstable_by_key(|(sequence, ..)| *sequence);
    Ok(PlayerProjection::from_changes(
        source,
        changes
            .into_iter()
            .map(|(_, grant, change)| (grant, change)),
    ))
}
