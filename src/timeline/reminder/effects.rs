use crate::{
    identity::{CharacterId, EventId},
    timeline::domain::{CausalLink, CausalRelation, EventDraft, EventKind},
};

use crate::reminder_contract::*;

pub(crate) fn change_draft(
    change: &ReminderChange,
    caused_by: Option<EventId>,
    at: UtcInstant,
) -> Result<EventDraft, ReminderError> {
    let (kind, actor, character, payload_key, payload) = match change {
        ReminderChange::Scheduled(record) => (
            EventKind::ReminderScheduled,
            record.character,
            record.character,
            "reminder",
            serde_json::to_value(record).map_err(storage_error)?,
        ),
        ReminderChange::Updated(record) => (
            EventKind::ReminderUpdated,
            record.character,
            record.character,
            "reminder",
            serde_json::to_value(record).map_err(storage_error)?,
        ),
        ReminderChange::Deleted {
            id,
            number,
            character,
        } => (
            EventKind::ReminderDeleted,
            *character,
            *character,
            "deleted",
            serde_json::to_value(ReminderDeletion {
                reminder_id: *id,
                number: *number,
            })
            .map_err(storage_error)?,
        ),
    };
    let mut draft = EventDraft::new(kind);
    draft.actor = Some(actor.to_string());
    draft.observers.insert(character);
    draft.occurred_at_unix_ms = u64::try_from(at.unix_micros() / 1000).unwrap_or(0);
    draft.payload.insert(payload_key.into(), payload);
    if let Some(event_id) = caused_by {
        draft.links.push(CausalLink {
            relation: CausalRelation::CausedBy,
            event_id,
        });
    }
    Ok(draft)
}

pub(crate) fn tool_result_draft(
    character: CharacterId,
    content: &str,
    caused_by: Option<EventId>,
    at: UtcInstant,
) -> Result<EventDraft, ReminderError> {
    let mut draft = EventDraft::new(EventKind::ReminderToolResult);
    draft.actor = Some(character.to_string());
    draft.observers.insert(character);
    draft.occurred_at_unix_ms = u64::try_from(at.unix_micros() / 1000).unwrap_or(0);
    draft.payload.insert(
        "content".into(),
        serde_json::Value::String(content.to_owned()),
    );
    if let Some(event_id) = caused_by {
        draft.links.push(CausalLink {
            relation: CausalRelation::CausedBy,
            event_id,
        });
    }
    Ok(draft)
}

fn storage_error(error: serde_json::Error) -> ReminderError {
    ReminderError::Storage(error.to_string())
}

fn effect_draft(
    kind: EventKind,
    character: CharacterId,
    key: &str,
    value: serde_json::Value,
    at: UtcInstant,
) -> EventDraft {
    let mut draft = EventDraft::new(kind);
    draft.actor = Some(character.to_string());
    draft.observers.insert(character);
    draft.occurred_at_unix_ms = u64::try_from(at.unix_micros() / 1000).unwrap_or(0);
    draft.payload.insert(key.into(), value);
    draft
}

pub(crate) fn fired_draft(
    fired: &FiredOccurrence,
    at: UtcInstant,
) -> Result<EventDraft, ReminderError> {
    Ok(effect_draft(
        EventKind::ReminderFired,
        fired.character,
        "fired",
        serde_json::to_value(fired).map_err(storage_error)?,
        at,
    ))
}

pub(crate) fn failure_draft(
    failure: &DeliveryFailure,
    at: UtcInstant,
) -> Result<EventDraft, ReminderError> {
    Ok(effect_draft(
        EventKind::ReminderDeliveryFailed,
        failure.character,
        "failure",
        serde_json::to_value(failure).map_err(storage_error)?,
        at,
    ))
}

pub(crate) fn settlement_draft(
    settlement: &DeliverySettlement,
    at: UtcInstant,
) -> Result<EventDraft, ReminderError> {
    Ok(effect_draft(
        EventKind::ReminderDeliverySettled,
        settlement.character,
        "settlement",
        serde_json::to_value(settlement).map_err(storage_error)?,
        at,
    ))
}

pub(crate) fn retry_draft(
    retry: &DeliveryRetry,
    at: UtcInstant,
) -> Result<EventDraft, ReminderError> {
    Ok(effect_draft(
        EventKind::ReminderDeliveryRetried,
        retry.character,
        "retry",
        serde_json::to_value(retry).map_err(storage_error)?,
        at,
    ))
}
