use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use super::{
    ContextAnchor, SessionTimeline,
    character_projection::{character_memories_at, extend_memories},
    domain::{ActorKey, EventKind, TimelineError, TimelineFact},
    maintenance::{MaintenanceTargets, PrivateProjections},
    prefix::CommittedPrefix,
    selection::TimelineTurn,
};
use crate::{
    identity::CharacterId,
    memory::{CharacterMemories, MemoryRecord},
};

pub(crate) fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

/// One per character registry. Callers hold the owning timeline before entering
/// either operation. The projection lock never spans a retrieval cache update.
#[derive(Clone, Default)]
pub(crate) struct SharedMemoryProjection(Arc<Mutex<MemoryProjection>>);

impl SharedMemoryProjection {
    pub(crate) fn expire(
        &self,
        timeline: &mut SessionTimeline,
        now: u64,
    ) -> Result<usize, TimelineError> {
        self.0
            .lock()
            .map_err(|_| TimelineError::Invalid("memory projection poisoned"))?
            .run(timeline, now)
    }

    pub(crate) fn snapshot(
        &self,
        timeline: &SessionTimeline,
        turn: TimelineTurn,
    ) -> Result<Vec<MemoryRecord>, TimelineError> {
        self.0
            .lock()
            .map_err(|_| TimelineError::Invalid("memory projection poisoned"))?
            .snapshot(timeline, turn)
    }
}

#[derive(Default)]
pub(super) struct MemoryProjection {
    prefix: Option<CommittedPrefix>,
    private_owner: Option<ActorKey>,
    books: BTreeMap<CharacterId, CharacterMemories>,
    private: PrivateProjections<CharacterMemories>,
    #[cfg(test)]
    pub(super) replayed: usize,
}

impl MemoryProjection {
    pub(super) fn snapshot(
        &mut self,
        timeline: &SessionTimeline,
        turn: TimelineTurn,
    ) -> Result<Vec<MemoryRecord>, TimelineError> {
        timeline.assert_selection(turn.selection)?;
        let at = timeline.anchor();
        if at.through != turn.context_head {
            return Err(TimelineError::ConcurrentWrite);
        }
        self.update(timeline, at)?;
        let current = if turn.trigger.is_none() {
            timeline.current_primary_turn(turn.character)?
        } else {
            timeline.capture_turn(turn.character, turn.trigger, timeline.anchor())?
        };
        if current != turn {
            return Err(TimelineError::ConcurrentWrite);
        }
        Ok(self
            .books
            .get(&turn.character)
            .map(CharacterMemories::all)
            .unwrap_or_default())
    }

    fn update(
        &mut self,
        timeline: &SessionTimeline,
        at: ContextAnchor,
    ) -> Result<(), TimelineError> {
        // Private journals share the branch and may reuse external event IDs.
        let owner = timeline
            .store
            .instance_binding()
            .map(|(owner, _, _)| owner.key());
        let previous = self.prefix.filter(|_| self.private_owner == owner);
        let read = timeline.read_projection_prefix(at, previous)?;
        if !read.extends {
            self.books.clear();
        }
        // A failed replay must never leave partially applied changes certified.
        self.prefix = None;
        for fact in &read.facts {
            self.observe(fact)?;
        }
        #[cfg(test)]
        {
            self.replayed = read.facts.len();
        }
        self.private_owner = owner;
        self.prefix = Some(read.prefix);

        Ok(())
    }

    pub(crate) fn run(
        &mut self,
        timeline: &mut SessionTimeline,
        now: u64,
    ) -> Result<usize, TimelineError> {
        if !timeline.prepare_memory_maintenance()? {
            *self = Self::default();
            return Ok(0);
        }
        let selected = timeline.selection();
        timeline.assert_selection(selected)?;
        let targets = timeline.maintenance_targets()?;
        if matches!(targets, MaintenanceTargets::Paused) {
            return Ok(0);
        }
        let at = timeline.anchor();
        self.update(timeline, at)?;

        // Only our own committed drafts may advance the expected head. A concurrent
        // writer invalidates the append and its facts are replayed on the next pass.
        let mut head = at.through;
        let mut total = 0;
        for character in CharacterId::ALL {
            if let Some(book) = self.books.get(&character) {
                let count = timeline.commit_expirations(
                    selected,
                    head,
                    character,
                    now,
                    book.resolve_expirations(now),
                )?;
                head += count as u64;
                total += count;
            }
        }
        let private = self.private.refresh(timeline, &targets, |owner, facts| {
            character_memories_at(facts, owner.template())
        })?;
        for (actor, book) in private {
            let changes = book.resolve_expirations(now);
            if changes.is_empty() {
                continue;
            }
            let mut journal = actor.open(timeline)?.ok_or(TimelineError::Conflict)?;
            total += journal.commit_expirations(
                selected,
                actor.private_head,
                actor.owner.template(),
                now,
                changes,
            )?;
        }
        Ok(total)
    }

    fn observe(&mut self, fact: &TimelineFact) -> Result<(), TimelineError> {
        match fact.draft.kind {
            EventKind::CharacterContextReset => {
                for &character in &fact.draft.observers {
                    if let Some(book) = self.books.get_mut(&character) {
                        extend_memories(book, std::slice::from_ref(fact), character)?;
                    }
                }
            }
            EventKind::CharacterMemoryChanged | EventKind::CharacterMessage => {
                if let Some(character) = fact.draft.actor.as_deref().and_then(CharacterId::parse) {
                    extend_memories(
                        self.books.entry(character).or_default(),
                        std::slice::from_ref(fact),
                        character,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
