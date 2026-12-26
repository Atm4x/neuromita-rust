use std::collections::BTreeMap;

use super::{
    SessionTimeline, TimelineSelection,
    domain::{ActorKey, CharacterOwner, TimelineError, TimelineFact},
};
use crate::identity::HardcoreTurnScope;

#[cfg_attr(not(feature = "sqlite-system"), allow(dead_code))]
pub(crate) enum MaintenanceTargets {
    Paused,
    Shared,
    Hardcore(Vec<MaintenanceActor>),
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MaintenanceActor {
    pub(crate) selection: TimelineSelection,
    pub(crate) owner: CharacterOwner,
    pub(crate) scope: HardcoreTurnScope,
    pub(crate) private_head: u64,
}

impl MaintenanceActor {
    /// Reopen the current journal for a guarded operation. The head can advance
    /// while a delivery is in flight, but the actor and life must stay the same.
    pub(crate) fn open(
        &self,
        timeline: &SessionTimeline,
    ) -> Result<Option<SessionTimeline>, TimelineError> {
        timeline.assert_selection(self.selection)?;
        match timeline.for_game_scope(self.owner.template(), Some(&self.scope))? {
            Some((owner, private)) if owner == self.owner => Ok(Some(private)),
            None if self.owner.is_primary() => Ok(None),
            _ => Err(TimelineError::Conflict),
        }
    }
}

/// Private journals are append-only and have independent heads even when
/// branch, template and external event IDs coincide.
pub(crate) struct PrivateProjections<T>(BTreeMap<ActorKey, (MaintenanceActor, T)>);

impl<T> Default for PrivateProjections<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T> PrivateProjections<T> {
    pub(crate) fn refresh<'a, F>(
        &'a mut self,
        timeline: &SessionTimeline,
        targets: &MaintenanceTargets,
        project: F,
    ) -> Result<impl Iterator<Item = &'a (MaintenanceActor, T)> + use<'a, T, F>, TimelineError>
    where
        F: Fn(CharacterOwner, &[TimelineFact]) -> Result<T, TimelineError>,
    {
        let MaintenanceTargets::Hardcore(actors) = targets else {
            self.0.clear();
            return Ok(self.0.values());
        };
        self.0.retain(|_, (old, _)| actors.contains(old));
        for actor in actors {
            if actor.owner.is_primary() || self.0.contains_key(&actor.owner.key()) {
                continue;
            }
            let private = actor.open(timeline)?.ok_or(TimelineError::Conflict)?;
            if private.anchor().through != actor.private_head {
                return Err(TimelineError::ConcurrentWrite);
            }
            let facts = private.store.world(private.branch)?;
            let view = project(actor.owner, &facts)?;
            self.0.insert(actor.owner.key(), (actor.clone(), view));
        }
        Ok(self.0.values())
    }
}

impl SessionTimeline {
    pub(crate) fn maintenance_targets(&self) -> Result<MaintenanceTargets, TimelineError> {
        #[cfg(feature = "sqlite-system")]
        if let Some(repo) = &self.selection_repository
            && !repo.is_sandbox_view()
        {
            return repo.maintenance_targets(self.session, self.selection());
        }
        Ok(MaintenanceTargets::Shared)
    }
}
