use super::{BranchId, EventId, ReactRequest, ReminderError, ReminderProjection, SessionTimeline};
use crate::{
    game_context::{GameExecutor, GameRuntimeContext},
    timeline::{
        domain::{ActorKey, TimelineError},
        maintenance::{MaintenanceActor, MaintenanceTargets, PrivateProjections},
        reminder::ReminderIndex,
    },
};

pub(super) type DeliveryKey = (Option<ActorKey>, EventId);

#[derive(Clone)]
pub(super) struct Route {
    pub branch: BranchId,
    actor: Option<MaintenanceActor>,
}

impl Route {
    pub fn shared(branch: BranchId) -> Self {
        Self {
            branch,
            actor: None,
        }
    }

    pub fn key(&self, fired: EventId) -> DeliveryKey {
        let private = self
            .actor
            .as_ref()
            .filter(|actor| !actor.owner.is_primary());
        (private.map(|actor| actor.owner.key()), fired)
    }

    pub fn request(&self, request: ReactRequest) -> ReactRequest {
        match &self.actor {
            None => request,
            Some(actor) => request.with_game_context(
                GameRuntimeContext {
                    executor: GameExecutor::Unity,
                    hardcore_scope: Some(actor.scope.clone()),
                    ..Default::default()
                }
                .into(),
            ),
        }
    }

    pub fn open(
        &self,
        timeline: &SessionTimeline,
    ) -> Result<Option<SessionTimeline>, ReminderError> {
        match &self.actor {
            None => Ok(None),
            Some(actor) => actor.open(timeline).map_err(super::timeline_error),
        }
    }
}

pub(super) struct Schedule<'a> {
    pub route: Route,
    pub projection: &'a ReminderProjection,
    pub private_head: Option<u64>,
}

/// Only the scheduler sees private projections. Template-addressed tools,
/// lists and snapshots continue to read the primary index.
pub(super) fn schedules<'a>(
    timeline: &SessionTimeline,
    primary: &'a mut ReminderIndex,
    private: &'a mut PrivateProjections<ReminderProjection>,
) -> Result<(u64, Vec<Schedule<'a>>), ReminderError> {
    let targets = timeline
        .maintenance_targets()
        .map_err(super::timeline_error)?;
    let branch = timeline.selection().branch_id;
    let mut schedules = Vec::new();
    let private = private
        .refresh(timeline, &targets, |owner, facts| {
            ReminderProjection::from_facts(branch, owner.template(), facts)
                .map_err(|error| TimelineError::Storage(error.to_string()))
        })
        .map_err(super::timeline_error)?;
    if matches!(targets, MaintenanceTargets::Paused) {
        return Ok((0, schedules));
    }
    let (head, views) = primary.refresh(timeline)?;
    for (actor, projection) in private {
        schedules.push(Schedule {
            route: Route {
                branch,
                actor: Some(actor.clone()),
            },
            projection,
            private_head: Some(actor.private_head),
        });
    }
    for projection in views.values() {
        let mut route = Route::shared(branch);
        if let MaintenanceTargets::Hardcore(actors) = &targets {
            let Some(actor) = actors.iter().find(|actor| {
                actor.owner.is_primary() && actor.owner.template() == projection.character
            }) else {
                continue;
            };
            route.actor = Some(actor.clone());
        }
        schedules.push(Schedule {
            route,
            projection,
            private_head: None,
        });
    }
    Ok((head, schedules))
}
