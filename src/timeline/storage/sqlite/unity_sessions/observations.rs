use super::*;
use crate::timeline::session_command::ObservationBatch;
use crate::timeline::{
    domain::{CausalLink, CausalRelation, MemoryChange, WorldLookup},
    memory_operations::memory_draft,
};

pub(super) fn publish(
    db: &Connection,
    batch: ObservationBatch,
) -> Result<(Value, bool), TimelineError> {
    // Both the first write and a receipt replay must still own the active Sandbox.
    guard_sandbox_write(db)?;
    let active = current_selection(db)?;
    let branch = branch_info(db, active.branch_id)?;
    if branch.id.0 != batch.expected_branch_id || branch.session_id.0 != batch.session_id {
        return Err(TimelineError::ConcurrentWrite);
    }

    // Keep the original receipt namespace and command discriminator across wire upgrades.
    let key = format!("unity:sandbox_observations:{}", batch.operation_id);
    let observer = batch.observer_character_id;
    let mut drafts = Vec::with_capacity(batch.events.len());
    let mut milestones = Vec::new();
    for event in batch.events {
        let mut draft = EventDraft::new(EventKind::UnityEvent);
        draft.id = EventId(event.event_id);
        draft.occurred_at_unix_ms = event.occurred_at_unix_ms;
        draft.observers.insert(observer);
        draft
            .payload
            .insert("text".into(), Value::String(event.text));
        if let Some(activity) = event.activity {
            if let Some(memory) = activity.milestone() {
                milestones.push((draft.id, memory));
            }
            draft
                .payload
                .insert("unity_activity".into(), json!(activity));
        }
        drafts.push(draft);
    }
    let ack = json!({
        "operation_id": id(batch.operation_id),
        "branch_id": id(branch.id.0),
        "session_id": id(branch.session_id.0),
        "observer_character_id": observer.as_str(),
        "event_ids": drafts.iter().map(|d| id(d.id.0)).collect::<Vec<_>>(),
    });
    // Receipt::matches normally ignores server-assigned timestamps. Here the
    // source time is part of the immutable client intent.
    let command = json!({
        "kind": "sandbox_observations",
        "source_times": drafts.iter().map(|d| d.occurred_at_unix_ms).collect::<Vec<_>>(),
    });
    if let Some(receipt) = append_receipt(db, branch.id, &key)? {
        // Reuse only the server-generated suffix. Never re-evaluate memory on redelivery.
        let effects = receipt
            .drafts
            .iter()
            .skip(drafts.len())
            .filter(|d| d.kind == EventKind::CharacterMemoryChanged);
        drafts.extend(effects.cloned());
        return if receipt.matches(&command, &drafts) {
            Ok((ack, false))
        } else {
            Err(TimelineError::Conflict)
        };
    }
    let world = IndexedWorld::new(db, branch.id)?;
    if !milestones.is_empty() {
        let mut book = world.memories(observer)?;
        for (cause, memory) in milestones {
            if book.contains_retained_content(&memory.content) {
                continue;
            }
            let change = MemoryChange::Upsert(memory);
            book.apply_committed(&change)
                .map_err(TimelineError::Invalid)?;
            let mut effect = memory_draft(observer, &change)?;
            effect.links.push(CausalLink {
                relation: CausalRelation::CausedBy,
                event_id: cause,
            });
            drafts.push(effect);
        }
    }
    let facts = TimelineStore::validate_batch(branch, branch.head_sequence, &drafts, &world)?;
    let receipt = Receipt::new(command, drafts, facts);
    save_indexed_append(db, branch.id, branch.head_sequence, &key, &receipt)?;
    Ok((ack, true))
}
