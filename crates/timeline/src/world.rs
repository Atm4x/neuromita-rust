use std::collections::HashMap;

use serde_json::{Map, Value};

use neuromita_identity::{CharacterId, EventId, SessionId};

use super::{EventKind, InteractionRequest, KnownEvent, PlayerAction, interaction::RequestMarker};

/// A world fact which the character knows, in the order it was learned.
/// It is a read-model value, not another source of session truth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedWorldEvent {
    pub event_id: EventId,
    pub kind: EventKind,
    pub actor: Option<String>,
    pub sequence: u64,
    pub learned_at: u64,
    pub occurred_at_unix_ms: u64,
    pub payload: Map<String, Value>,
}

impl ProjectedWorldEvent {
    fn from_known(item: &KnownEvent) -> Option<Self> {
        let fact = &item.fact;
        if !matches!(
            fact.draft.kind,
            EventKind::UnityEvent
                | EventKind::GameStarted
                | EventKind::GameAction
                | EventKind::GameEnded
                | EventKind::PlayerInactive
                | EventKind::CharacterJoined
                | EventKind::CharacterLeft
        ) {
            return None;
        }
        Some(Self {
            event_id: fact.draft.id,
            kind: fact.draft.kind,
            actor: fact.draft.actor.clone(),
            sequence: fact.sequence,
            learned_at: item.learned_at,
            occurred_at_unix_ms: fact.draft.occurred_at_unix_ms,
            payload: fact.draft.payload.clone(),
        })
    }
}

#[derive(Debug, Clone)]
struct WorldEntry {
    event: ProjectedWorldEvent,
    request: Option<(SessionId, PlayerAction)>,
}

#[derive(Debug, Clone, Default)]
pub struct CharacterWorldProjection {
    positions: HashMap<EventId, usize>,
    events: Vec<WorldEntry>,
}

impl CharacterWorldProjection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.positions.clear();
        self.events.clear();
    }

    pub fn observe(&mut self, item: &KnownEvent) {
        self.observe_for(item, None);
    }

    pub(crate) fn observe_for(&mut self, item: &KnownEvent, observer: Option<CharacterId>) {
        let draft = &item.fact.draft;
        let request = match draft.request_marker() {
            RequestMarker::Absent => None,
            RequestMarker::Valid(recipient, action) if observer == Some(recipient) => {
                Some((item.fact.session_id, action))
            }
            _ => return,
        };
        if let std::collections::hash_map::Entry::Vacant(slot) = self.positions.entry(draft.id)
            && let Some(event) = ProjectedWorldEvent::from_known(item)
        {
            slot.insert(self.events.len());
            self.events.push(WorldEntry { event, request });
        }
    }

    pub(crate) fn interaction_request(&self, id: EventId) -> Option<InteractionRequest> {
        let entry = self.events.get(*self.positions.get(&id)?)?;
        let (session_id, action) = entry.request?;
        Some(InteractionRequest {
            session_id,
            sequence: entry.event.sequence,
            action,
        })
    }

    pub fn count(&self) -> usize {
        self.events.len()
    }

    pub fn events(&self) -> Vec<ProjectedWorldEvent> {
        self.events
            .iter()
            .map(|entry| entry.event.clone())
            .collect()
    }
}
