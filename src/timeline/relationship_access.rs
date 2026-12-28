//! Durable, branch-local reservations for the player's voluntary interactions.
use super::{
    SessionTimeline,
    domain::{ActorKey, AppendGuard, EventDraft, EventKind, TimelineError},
};
use crate::{
    identity::{CharacterId, EventId},
    relationships::{self, IslandSource, Permission, PlayerAccess, PlayerProjection},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Reserve,
    Confirm,
    Cancel,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Transition {
    owner: ActorKey,
    grant: EventId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    life_epoch: Option<u64>,
    interaction: String,
    operation: Uuid,
    phase: Phase,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum SocialResult {
    HandChain {
        leader: relationships::Peer,
        partner: relationships::Peer,
    },
    GameStarted {
        leader: relationships::Peer,
        partner: relationships::Peer,
        game: String,
    },
    ForcedAction {
        recipient: relationships::Peer,
        interaction: String,
    },
    ForcedFollow {
        follower: relationships::Peer,
    },
    SawFollow {
        follower: relationships::Peer,
    },
}

impl SocialResult {
    fn participants(&self) -> Vec<&relationships::Peer> {
        match self {
            Self::HandChain { leader, partner }
            | Self::GameStarted {
                leader, partner, ..
            } => vec![leader, partner],
            Self::ForcedAction { recipient, .. } => vec![recipient],
            Self::ForcedFollow { follower } | Self::SawFollow { follower } => vec![follower],
        }
    }

    fn observation(&self) -> String {
        fn name(p: &relationships::Peer) -> String {
            let life = p.epoch.map(|n| format!(", life={n}")).unwrap_or_default();
            format!("{} [actor_id={}{life}]", p.character, p.actor_id)
        }
        match self {
            Self::HandChain { leader, partner } => {
                format!("{} joined hands with {}.", name(leader), name(partner))
            }
            Self::GameStarted {
                leader,
                partner,
                game,
            } => format!(
                "{} started a game of {game} with {}.",
                name(leader),
                name(partner)
            ),
            Self::ForcedAction {
                recipient,
                interaction,
            } => format!(
                "The player compelled {} to participate in {interaction} under mind control. This implied no consent or affection.",
                name(recipient)
            ),
            Self::ForcedFollow { follower } => format!(
                "The player compelled {} to follow under mind control. This was not voluntary consent.",
                name(follower)
            ),
            Self::SawFollow { follower } => {
                format!("{} started following the player.", name(follower))
            }
        }
    }
}

#[derive(Deserialize)]
struct Request {
    session: Uuid,
    branch: Uuid,
    character: CharacterId,
    hardcore_actor_memory: Option<crate::identity::HardcoreTurnScope>,
    operation: Option<Uuid>,
    owner: Option<Uuid>,
    generation: Option<u64>,
    revision: Option<u64>,
    relationship_time_ms: Option<u64>,
    interaction: Option<String>,
    phase: Option<Phase>,
    outcome: Option<SocialResult>,
    occurred_ms: Option<u64>,
}

impl SessionTimeline {
    // Fulfilment is world history. Hiding and revealing a memory cannot refund a spent grant.
    fn transitions(&self, owner: ActorKey, through: u64) -> Result<Vec<Transition>, TimelineError> {
        let mut result = Vec::new();
        for fact in self.store.world(self.branch)? {
            if fact.sequence > through || fact.draft.kind != EventKind::PlayerPermissionTransition {
                continue;
            }
            let step: Transition = serde_json::from_value(
                fact.draft
                    .payload
                    .get("permission")
                    .cloned()
                    .ok_or(TimelineError::Invalid("missing permission transition"))?,
            )
            .map_err(|_| TimelineError::Invalid("invalid permission transition"))?;
            if step.owner == owner {
                result.push(step);
            }
        }
        Ok(result)
    }

    pub(crate) fn settle_player_projection(
        &self,
        projection: &mut PlayerProjection,
        owner: ActorKey,
        through: u64,
    ) -> Result<(), TimelineError> {
        if projection.grants.is_empty() {
            return Ok(());
        }
        let history = self.transitions(owner, through)?;
        for (action, grant) in &projection.grants {
            let last = history
                .iter()
                .rev()
                .find(|step| step.grant == *grant && step.interaction == *action);
            if last.is_some_and(|step| step.phase != Phase::Cancel) {
                if action == "carry" {
                    projection.state.carry = Some(Permission::Ask);
                } else {
                    projection
                        .state
                        .permissions
                        .insert(action.clone(), Permission::Ask);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn player_access_command(&mut self, wire: &Value) -> Result<Value, TimelineError> {
        let req: Request = serde_json::from_value(wire.clone())
            .map_err(|_| TimelineError::Invalid("invalid player access command"))?;
        if let Some(outcome) = &req.outcome {
            let participants = outcome.participants();
            if req.phase.is_some()
                || participants.iter().any(|p| !p.valid())
                || participants.len() == 2 && participants[0].actor_id == participants[1].actor_id
            {
                return Err(TimelineError::Invalid("invalid social outcome"));
            }
            let mut involved = false;
            for participant in participants {
                if let Some(scope) = &req.hardcore_actor_memory {
                    let stamp = crate::identity::HardcoreTurnScope {
                        actor_instance_id: participant.actor_id.clone(),
                        character_id: participant.character,
                        epoch: participant.epoch.ok_or(TimelineError::Conflict)?,
                        ..scope.clone()
                    };
                    self.for_game_scope(participant.character, Some(&stamp))?;
                    involved |= &stamp == scope;
                } else {
                    if participant.epoch.is_some() {
                        return Err(TimelineError::Conflict);
                    }
                    involved |= participant.character == req.character;
                }
            }
            match outcome {
                SocialResult::ForcedFollow { .. } | SocialResult::ForcedAction { .. }
                    if !involved =>
                {
                    return Err(TimelineError::Conflict);
                }
                SocialResult::ForcedAction { interaction, .. }
                    if !relationships::player_action(interaction)
                        && !relationships::PAIR_GAMES.contains(&interaction.as_str())
                        && interaction != "dance" =>
                {
                    return Err(TimelineError::Invalid("unknown controlled action"));
                }
                SocialResult::GameStarted { game, .. }
                    if !relationships::PAIR_GAMES.contains(&game.as_str()) =>
                {
                    return Err(TimelineError::Invalid("unknown pair game"));
                }
                _ => {}
            }
        }
        let stamp = &wire["hardcore_actor_memory"];
        if let Some(scope) = &req.hardcore_actor_memory {
            if let Some((_, mut private)) = self.for_game_scope(req.character, Some(scope))? {
                return private.bound_player_access(req, stamp);
            }
            self.assert_game_scope(req.character, Some(scope))?;
        } else {
            self.assert_sandbox_write()?;
        }
        self.bound_player_access(req, stamp)
    }

    fn bound_player_access(&mut self, req: Request, stamp: &Value) -> Result<Value, TimelineError> {
        self.assert_gameplay_ready()?;
        if req.character == CharacterId::GameMaster
            || req.session != self.session.0
            || req.branch != self.branch.0
        {
            return Err(TimelineError::Conflict);
        }
        let turn = self.current_primary_turn(req.character)?;
        let at = self.anchor();
        if turn.context_head != at.through || turn.selection != self.selection() {
            return Err(TimelineError::ConcurrentWrite);
        }
        let same_owner = req.owner == Some(turn.owner.actor.0)
            && req.generation == Some(turn.selection.generation);
        if let Some(outcome) = req.outcome {
            use super::ingress::{SemanticBatch, SemanticEvent, append_semantic_batch};
            let (Some(operation), Some(occurred)) = (req.operation, req.occurred_ms) else {
                return Err(TimelineError::Invalid("missing social operation"));
            };
            if !same_owner || operation.is_nil() || occurred == 0 || occurred > i64::MAX as u64 {
                return Err(TimelineError::Conflict);
            }
            // One receipt per observing actor. The exact repository also covers a same-template sibling.
            let mut event = SemanticEvent::new(EventKind::UnityEvent, [req.character]);
            event.id = EventId(operation);
            event.occurred_at_unix_ms = occurred;
            event
                .payload
                .insert("text".into(), json!(outcome.observation()));
            append_semantic_batch(
                self.store.as_mut(),
                self.branch,
                at.through,
                AppendGuard {
                    selection_generation: turn.selection.generation,
                    context: Some((req.character, turn.context_epoch, None)),
                    accepted_reply_revision: None,
                },
                SemanticBatch::new(format!("unity:react:{operation}"), vec![event]),
            )?;
            return Ok(json!({"operation":operation,"recorded":true}));
        }
        if req.phase.is_none() && same_owner && req.revision == Some(at.through) {
            return Ok(json!({"unchanged":true}));
        }
        let current = self
            .inspect_context_at(req.character, at)
            .map_err(TimelineError::Storage)?;
        let mut projection = super::relationship_events::project(
            &current.known,
            &current.view,
            turn.owner,
            IslandSource::active(&current.memories, super::memory_expiry::now_unix_ms()),
        )?;
        projection.time_ms = req.relationship_time_ms;
        projection.life = req.hardcore_actor_memory.clone();
        let Some(phase) = req.phase else {
            self.settle_player_projection(&mut projection, turn.owner, at.through)?;
            let access = PlayerAccess::accepted(
                turn.owner,
                turn.selection.branch_id,
                turn.selection.generation,
                at.through,
                projection,
                None,
            );
            let access = access.unity_receipt(stamp).ok_or(TimelineError::Conflict)?;
            return Ok(json!({"player_access":access}));
        };
        let (Some(operation), Some(interaction)) = (req.operation, req.interaction) else {
            return Err(TimelineError::Invalid("missing operation or interaction"));
        };
        if !same_owner || operation.is_nil() {
            return Err(TimelineError::Conflict);
        }
        let history = self.transitions(turn.owner, at.through)?;
        let previous = history.iter().rev().find(|s| s.operation == operation);
        if let Some(prior) = previous {
            if prior.interaction != interaction
                || prior.life_epoch != req.hardcore_actor_memory.as_ref().map(|s| s.epoch)
            {
                return Err(TimelineError::Conflict);
            }
            if prior.phase == phase {
                return Ok(json!({"operation":operation,"phase":phase,"duplicate":true}));
            }
        }
        let grant = match (phase, previous) {
            (Phase::Reserve, None) => {
                if req.revision != Some(at.through) {
                    return Err(TimelineError::ConcurrentWrite);
                }
                if projection.overridden(&interaction, req.relationship_time_ms) {
                    return Err(TimelineError::Conflict);
                }
                let grant = *projection
                    .grants
                    .get(&interaction)
                    .ok_or(TimelineError::Conflict)?;
                if history
                    .iter()
                    .rev()
                    .find(|s| s.grant == grant && s.interaction == interaction)
                    .is_some_and(|s| s.phase != Phase::Cancel)
                {
                    return Err(TimelineError::Conflict);
                }
                grant
            }
            (Phase::Confirm | Phase::Cancel, Some(prior)) if prior.phase == Phase::Reserve => {
                prior.grant
            }
            _ => return Err(TimelineError::Conflict),
        };
        let step = Transition {
            owner: turn.owner,
            life_epoch: req.hardcore_actor_memory.as_ref().map(|s| s.epoch),
            grant,
            interaction,
            operation,
            phase,
        };
        let mut draft = EventDraft::new(EventKind::PlayerPermissionTransition);
        draft.payload.insert("permission".into(), json!(step));
        if req.hardcore_actor_memory.is_some() {
            draft.actor = Some(req.character.to_string());
            draft.observers.insert(req.character);
        }
        let key = format!(
            "permission:{operation}:{}",
            if phase == Phase::Reserve {
                "reserve"
            } else {
                "finish"
            }
        );
        let guard = AppendGuard {
            selection_generation: turn.selection.generation,
            context: Some((req.character, turn.context_epoch, None)),
            accepted_reply_revision: None,
        };
        if req.hardcore_actor_memory.is_some() {
            self.store.append_guarded(
                self.branch,
                at.through,
                &key,
                json!(step),
                vec![draft],
                guard,
            )?;
        } else {
            self.store.append_sandbox(
                self.branch,
                at.through,
                &key,
                json!(step),
                vec![draft],
                guard,
            )?;
        }
        Ok(json!({"operation":operation,"phase":phase,"duplicate":false}))
    }
}

#[cfg(all(test, feature = "sqlite-system"))]
#[test]
fn player_access_preserves_each_hardcore_lease_uuid_format() {
    use crate::timeline::TimelineConfig;

    let dir = std::env::temp_dir().join(format!("access-stamp-{}", Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let mut timeline = SessionTimeline::from_config(TimelineConfig::Persistent {
        database: dir.join("timeline.sqlite3"),
    })
    .unwrap();
    let snapshot = |sha: &str| json!({"version":1,"snapshot_id":Uuid::new_v4(),"sha256":sha.repeat(64),"scene":"KindHouse"});
    let operation = Uuid::new_v4();
    let run = timeline
        .unity_session_command(
            "prepare",
            json!({
                "kind":"hardcore_new", "operation_id":operation,
                "expected_branch_id":timeline.selection().branch_id.0,
                "snapshot":snapshot("a"), "initial_world":snapshot("b")
            }),
        )
        .unwrap();
    for command in ["commit", "ack"] {
        timeline
            .unity_session_command(command, json!({"operation_id":operation}))
            .unwrap();
    }
    let session = &run["target_session_id"];
    let branch = &run["target_branch_id"];
    let mut owners = Vec::new();
    for actor in ["kind-1", "kind-2"] {
        let binding = timeline
            .unity_session_command(
                "hardcore_actor_bind",
                json!({"session_id":session,"expected_branch_id":branch,
                       "actor_id":actor,"template_id":"Kind"}),
            )
            .unwrap();
        let mut query = json!({
            "character":"Kind", "session":session, "branch":branch,
            "hardcore_actor_memory":{
                "session_id":binding["session_id"], "branch_id":binding["branch_id"],
                "actor_instance_id":actor, "character_id":"Kind", "epoch":binding["epoch"]
            }
        });
        let current = timeline.player_access_command(&query).unwrap();
        let access = &current["player_access"];
        assert_eq!(
            access["hardcore_actor_memory"],
            query["hardcore_actor_memory"]
        );
        owners.push(access["owner"].as_str().unwrap().to_owned());
        let scope =
            crate::identity::HardcoreTurnScope::deserialize(&query["hardcore_actor_memory"])
                .unwrap();
        query["hardcore_actor_memory"] = json!(scope);
        assert_ne!(
            access["hardcore_actor_memory"],
            query["hardcore_actor_memory"]
        );
        let legacy = timeline.player_access_command(&query).unwrap();
        assert_eq!(
            legacy["player_access"]["hardcore_actor_memory"],
            query["hardcore_actor_memory"]
        );
        assert_eq!(legacy["player_access"]["owner"], access["owner"]);
        query["hardcore_actor_memory"]["epoch"] = json!(scope.epoch + 1);
        assert!(timeline.player_access_command(&query).is_err());
    }
    assert_ne!(owners[0], owners[1]);
    drop(timeline);
    std::fs::remove_dir_all(dir).unwrap();
}
