//! Captured identities and revision fences. Only the session workspace admits a live turn.
use neuromita_identity::{ActorId, BranchId, CharacterId, EventId, SessionId};
use serde::{Deserialize, Serialize};

/// Mutable-state key of one character instance inside a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ActorKey {
    pub session: SessionId,
    pub actor: ActorId,
}

impl ActorKey {
    pub fn new(session: SessionId, actor: ActorId) -> Self {
        Self { session, actor }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineSelection {
    pub branch_id: BranchId,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineAdmission {
    pub selection: TimelineSelection,
    pub context_epoch: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineTurn {
    pub selection: TimelineSelection,
    pub context_head: u64,
    pub character: CharacterId,
    /// Instance that captured this turn. The template alone cannot fence two
    /// live instances of the same character apart.
    pub owner: ActorKey,
    pub context_epoch: u64,
    pub trigger: Option<EventId>,
}

#[cfg(any(test, feature = "test-support"))]
impl TimelineTurn {
    /// Fixture turn that belongs to no live session. Production turns always
    /// come from a workspace capture and carry a bound instance key.
    pub fn fixture(
        selection: TimelineSelection,
        character: CharacterId,
        context_head: u64,
        context_epoch: u64,
        trigger: Option<EventId>,
    ) -> Self {
        Self {
            selection,
            context_head,
            character,
            owner: ActorKey::new(SessionId::new(), ActorId::new()),
            context_epoch,
            trigger,
        }
    }
}
