//! Adapter for the Unity consolidated wire format. Core still owns request
//! admission, response validation, history and the active Timeline.
use super::{ConnectionLease, GameLinkConfig, GameLinkServices, Receipt, SessionProtocol, error};
use crate::{
    character::{AcceptedResponse, CharacterId},
    game_context::{GameExecutor, GameRuntimeContext, GameSkills, HardcoreTurnScope},
    identity::EventId,
    request::{
        InitiateRequest, ReactRequest, ReplyRequest, RequestHandle, RequestOutcome,
        RequestSnapshot, RequestSource, RequestState, SubmitError, TimelineFence,
    },
    settings::SettingsSnapshot,
    timeline::{
        conversation::{ConversationAudience, ConversationMessage, ConversationSpeaker},
        domain::{EventKind, TimelineError},
        ingress::{SemanticBatch, SemanticEvent},
    },
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{io, sync::Arc};
use tokio::sync::mpsc;
use uuid::Uuid;

const PROTOCOL_VERSION: u64 = 1;
pub(super) const MAX_COMMAND_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct Header<'a> {
    action: &'a str,
}

pub(super) fn is_unity_frame(line: &str) -> bool {
    serde_json::from_str::<Header<'_>>(line).is_ok_and(|header| !header.action.is_empty())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Command {
    Hello {
        client_role: String,
    },
    GetSettings {},
    Timeline {
        req_id: String,
        protocol_version: u64,
        command: String,
    },
    CreateTask(Task),
}

#[derive(Debug, Deserialize)]
struct Task {
    req_id: Uuid,
    #[serde(rename = "type")]
    kind: String,
    character: CharacterId,
    sender: String,
    #[serde(default)]
    participants: Vec<String>,
    #[serde(default)]
    origin_message_id: Option<String>,
    #[serde(default)]
    data: Map<String, Value>,
    #[serde(default)]
    context: Map<String, Value>,
}

fn unity_id(id: Uuid) -> String {
    id.simple().to_string()
}

#[derive(Default)]
pub(super) struct Connection;

impl Connection {
    pub(super) async fn handle(
        &mut self,
        line: &str,
        lease: &mut ConnectionLease,
        api: &Arc<GameLinkServices>,
        config: &GameLinkConfig,
        tx: &mpsc::Sender<Value>,
    ) -> io::Result<()> {
        let wire: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error_value) => return send(tx, error(None, "invalid_command", error_value)).await,
        };
        let command = match Command::deserialize(&wire) {
            Ok(command) => command,
            Err(reason) => {
                if wire["action"] == "create_task" && wire["req_id"].is_string() {
                    let name = wire["character"].as_str().unwrap_or_default();
                    let kind = wire["type"].as_str().unwrap_or_default();
                    let data = TaskRoute::new(wire["req_id"].as_str().unwrap(), name, kind);
                    return send(tx, data.rejected(reason.to_string())).await;
                }
                return send(tx, error(None, "invalid_command", reason)).await;
            }
        };
        match command {
            Command::Hello { client_role } => {
                if client_role != "game" {
                    return send(tx, error(None, "invalid_role", "expected Unity game role")).await;
                }
                let session = match lease.session {
                    Some(session) => session,
                    None => match lease.sessions.create(
                        lease.connection,
                        tx.clone(),
                        lease.stop.clone(),
                        config.max_sessions,
                        config.disconnected_session_ttl,
                        SessionProtocol::Unity,
                    ) {
                        Ok((session, _)) => {
                            lease.session = Some(session);
                            session
                        }
                        Err(error_value) => {
                            return send(tx, error(None, "ownership_denied", error_value)).await;
                        }
                    },
                };
                send(tx, json!({
                    "type": "hello_ack", "protocol_version": PROTOCOL_VERSION,
                    "session_id": unity_id(session), "client_role": client_role, "owns_player_input": true,
                })).await
            }
            Command::GetSettings {} => {
                let snapshot = api.settings.snapshot_all().map_err(io::Error::other)?;
                send(tx, settings_frame(&snapshot)).await
            }
            Command::Timeline {
                req_id,
                protocol_version,
                command,
            } => {
                let result = if protocol_version != PROTOCOL_VERSION {
                    Err(TimelineError::Invalid("unsupported Unity session protocol"))
                } else {
                    let read_only = matches!(
                        command.as_str(),
                        "catalog" | "hardcore_readiness" | "status"
                    );
                    if !read_only && lease.session.is_none() {
                        Err(TimelineError::Invalid("Unity game hello is required"))
                    } else {
                        timeline_command(api, &command, wire)
                    }
                };
                let response = match result {
                    Ok(body) => json!({
                        "type": "timeline_result", "protocol_version": PROTOCOL_VERSION,
                        "req_id": req_id, "ok": true, "body": body,
                    }),
                    Err(error) => json!({
                        "type": "timeline_result", "protocol_version": PROTOCOL_VERSION,
                        "req_id": req_id, "ok": false, "error": "TimelineError", "message": error.to_string(),
                    }),
                };
                send(tx, response).await
            }
            Command::CreateTask(task) => self.create_task(task, wire, lease, api, config, tx).await,
        }
    }

    async fn create_task(
        &self,
        task: Task,
        wire: Value,
        lease: &ConnectionLease,
        api: &GameLinkServices,
        config: &GameLinkConfig,
        tx: &mpsc::Sender<Value>,
    ) -> io::Result<()> {
        let mut route = TaskRoute::new(
            wire["req_id"].as_str().expect("decoded task id"),
            task.character.as_str(),
            &task.kind,
        );
        let scope = match task.exact_scope() {
            Ok(scope) => scope,
            Err(error) => return send(tx, route.rejected(error)).await,
        };
        if scope.is_some() {
            route.data["hardcore_actor_memory"] = task.context["hardcore_actor_memory"].clone();
        }
        let Some(session) = lease.session else {
            return send(tx, route.rejected("Unity game hello is required")).await;
        };
        if let Some((fingerprint, Receipt::Request(handle))) =
            lease.sessions.receipt(session, task.req_id)
        {
            let frame = if wire == fingerprint {
                route.update(&handle.snapshot())
            } else {
                route.rejected("task request identity was reused for another turn")
            };
            return send(tx, frame).await;
        }
        if let Err(reason) = lease
            .sessions
            .can_record(session, config.max_requests_per_session)
        {
            return send(tx, route.rejected(reason)).await;
        }
        let handle = match task.submit(api, session, scope) {
            Ok(handle) => handle,
            Err(error) => return send(tx, route.rejected(error)).await,
        };
        if let Err(error) = lease.sessions.record(
            session,
            task.req_id,
            wire,
            Receipt::Request(handle.clone()),
            config.max_requests_per_session,
        ) {
            handle.cancel();
            return send(tx, route.rejected(error)).await;
        }
        let sessions = Arc::clone(&lease.sessions);
        let stop = lease.stop.clone();
        tokio::spawn(async move {
            let mut observer = handle.observe();
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    result = observer.next() => match result {
                        Ok(Some(snapshot)) => sessions.push(session, route.update(&snapshot)).await,
                        _ => break,
                    },
                }
            }
        });
        Ok(())
    }
}

async fn send(tx: &mpsc::Sender<Value>, frame: Value) -> io::Result<()> {
    tx.send(frame).await.map_err(io::Error::other)
}

pub(super) fn settings_frame(snapshot: &SettingsSnapshot) -> Value {
    json!({
        "type": "loaded_settings",
        "body": {
            "settings_revision": snapshot.revision,
            "IGNORE_GAME_REQUESTS": snapshot.values.game_link.ignore_requests,
            "ENABLE_IMAGE_ANALYSIS": false,
            "MIC_ACTIVE": false,
        },
    })
}

fn timeline_command(
    api: &GameLinkServices,
    command: &str,
    intent: Value,
) -> Result<Value, TimelineError> {
    api.timeline
        .lock()
        .map_err(|_| TimelineError::Storage("timeline poisoned".into()))?
        .unity_session_command(command, intent)
}

impl Task {
    fn audience(&self) -> ConversationAudience {
        let mut audience = ConversationAudience::player_to(self.character);
        for participant in &self.participants {
            if let Some(character) = CharacterId::parse(participant) {
                audience.seen_by.insert(character);
                audience
                    .participants
                    .insert(ConversationSpeaker::Character(character));
            }
        }
        audience
    }

    fn exact_scope(&self) -> Result<Option<HardcoreTurnScope>, String> {
        let Some(stamp) = self.context.get("hardcore_actor_memory") else {
            return Ok(None);
        };
        let scope = HardcoreTurnScope::deserialize(stamp)
            .map_err(|_| "invalid exact Hardcore actor scope")?;
        let dialogue = self.context.get("dialogue").ok_or("missing exact Hardcore recipient")?;
        let participants = dialogue["participants"].as_array().ok_or("missing exact Hardcore participant")?;
        if !matches!(self.kind.as_str(), "answer" | "react")
            || self.sender != "Player"
            || self.origin_message_id.is_some()
            || !self.participants.is_empty()
            || dialogue["speaker_actor_id"] != "Player"
            || dialogue["responder_actor_id"].as_str() != Some(&scope.actor_instance_id)
            || participants.len() != 1
            || participants[0]["actor_id"].as_str() != Some(&scope.actor_instance_id)
            || participants[0]["character_id"] != scope.character_id.as_str()
            || scope.character_id != self.character
            || self.context.get("image_base64_list").is_some_and(|images| images.as_array().is_none_or(|images| !images.is_empty()))
            || self.context.get("exact_gameplay_context").and_then(Value::as_str)
                .is_none_or(|value| value.trim().is_empty() || value.chars().count() > 131_072)
        {
            return Err("Hardcore dialogue does not match the exact recipient".into());
        }
        Ok(Some(scope))
    }

    fn game_context(&self, scope: Option<HardcoreTurnScope>) -> Result<Arc<GameRuntimeContext>, String> {
        let scene = self
            .context
            .get("worldMita")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let world = [
            "worldPlayer",
            "worldMita",
            "roomMita",
            "distance",
            "world_state",
            "runtime_rules",
            "runtime_static_catalog",
            "runtime_capabilities",
            "intent_rules",
            "runtime_events",
            "exact_gameplay_context",
        ]
        .into_iter()
        .filter_map(|name| {
            self.context
                .get(name)
                .map(|value| (name.to_owned(), value.clone()))
        })
        .collect();
        let context = GameRuntimeContext {
            revision: 1,
            scene,
            world,
            capabilities: Vec::new(),
            executor: GameExecutor::Unity,
            hardcore_scope: scope,
            skills: self
                .context
                .get("skills_catalog")
                .map(GameSkills::deserialize)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_default(),
        };
        context.validate().map_err(str::to_owned)?;
        Ok(Arc::new(context))
    }

    fn text(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|key| {
            self.data
                .get(*key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })
    }

    fn submit(
        &self, api: &GameLinkServices, session: Uuid, scope: Option<HardcoreTurnScope>,
    ) -> Result<RequestHandle, String> {
        let context = self.game_context(scope)?;
        let source = RequestSource::Game(session);
        let audience = self.audience();
        {
            let timeline = api.timeline.lock().map_err(|_| "timeline poisoned")?;
            timeline.assert_game_scope(self.character, context.hardcore_scope.as_ref()).map_err(|error| error.to_string())?;
            timeline.assert_gameplay_ready().map_err(|error| error.to_string())?;
        }
        match self.kind.as_str() {
            "answer" if self.sender.eq_ignore_ascii_case("Player") => {
                let text = self.text(&["message"]).ok_or("player message is empty")?;
                let mut message = ConversationMessage::new(
                    unity_id(self.req_id),
                    ConversationSpeaker::Player,
                    json!(text),
                    audience.seen_by.iter().copied(),
                );
                message.id = EventId(self.req_id);
                message.audience = audience.clone();
                let fence = {
                    let timeline = api.timeline.lock().map_err(|_| "timeline poisoned")?;
                    TimelineFence {
                        at: timeline.anchor(),
                        selection: timeline.selection(),
                    }
                };
                let reply = ReplyRequest::new(self.character, message.id, source)
                    .with_audience(audience)
                    .with_game_context(context);
                api.chat.reply_with_input(reply, message, fence)
            }
            "answer" => {
                let origin = self
                    .origin_message_id
                    .as_deref()
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .ok_or("character turn requires the original message id")?;
                api.chat.send(
                    ReplyRequest::new(self.character, EventId(origin), source)
                        .with_audience(audience)
                        .with_game_context(context),
                )
            }
            "react" => {
                let reason = self
                    .text(&["reason_content", "reason"])
                    .ok_or("reaction has no visible reason")?;
                let mut event =
                    SemanticEvent::new(EventKind::UnityEvent, audience.seen_by.iter().copied());
                event.id = EventId(self.req_id);
                event.payload.insert("text".into(), json!(reason));
                let event_id = event.id;
                {
                    let mut timeline = api.timeline.lock().map_err(|_| "timeline poisoned")?;
                    timeline.assert_game_scope(self.character, context.hardcore_scope.as_ref()).map_err(|error| error.to_string())?;
                    let expected = timeline.selection();
                    timeline
                        .ingest_semantic_events(
                            expected,
                            SemanticBatch::new(format!("unity:react:{}", self.req_id), vec![event]),
                        )
                        .map_err(|error| error.to_string())?;
                }
                api.chat.send(
                    ReactRequest::new(self.character, event_id, reason, source)
                        .with_audience(audience)
                        .with_game_context(context),
                )
            }
            "continue" | "idle_timeout" => {
                let instruction = self.text(&["message", "instruction"]).unwrap_or_else(|| {
                    if self.kind == "continue" {
                        "Continue your current thought naturally."
                    } else {
                        "The player has been silent for a while. React naturally to this silence."
                    }
                });
                api.chat.send(
                    InitiateRequest::new(self.character, instruction, source)
                        .with_audience(audience)
                        .with_game_context(context),
                )
            }
            _ => return Err(format!("unsupported Unity task type {}", self.kind)),
        }
        .map_err(|error| match error {
            SubmitError::GameRequestsDisabled => "Blocked by settings".to_owned(),
            error => error.to_string(),
        })
    }
}

struct TaskRoute {
    data: Value,
    kind: &'static str,
}

impl TaskRoute {
    fn new(req_id: &str, character: &str, event: &str) -> Self {
        Self {
            data: json!({"req_id": req_id, "character": character, "event_type": event}),
            kind: match event {
                "react" => "react",
                "idle_timeout" => "idle",
                _ => "chat",
            },
        }
    }

    fn rejected(&self, reason: impl AsRef<str>) -> Value {
        self.frame(
            Uuid::new_v4(),
            0,
            "ABORTED",
            json!({}),
            Some(reason.as_ref()),
        )
    }

    fn update(&self, snapshot: &RequestSnapshot) -> Value {
        let (status, mut result, mut error) = match &snapshot.state {
            RequestState::Pending | RequestState::Processing(_) => ("PENDING", json!({}), None),
            RequestState::Cancelled => ("CANCELLED", json!({}), None),
            RequestState::Finished(RequestOutcome::Success(response)) => {
                ("SUCCESS", accepted(response), None)
            }
            RequestState::Finished(RequestOutcome::VoiceGenerationFailed { response, error }) => (
                "FAILED_ON_VOICEOVER",
                accepted(response),
                Some(error.to_string()),
            ),
            RequestState::Finished(RequestOutcome::TextGenerationFailed(error)) => {
                ("FAILED_ON_GENERATION", json!({}), Some(error.to_string()))
            }
            RequestState::Finished(RequestOutcome::InternalError(error)) => {
                ("FAILED_ON_GENERATION", json!({}), Some(error.to_string()))
            }
        };
        if self.data["hardcore_actor_memory"].is_object() {
            if let Some(segments) = result.get_mut("segments").and_then(Value::as_array_mut) {
                for segment in segments {
                    if let Some(fields) = segment.as_object_mut() {
                        fields.remove("target");
                        fields.remove("commands");
                        fields.remove("start_game");
                        fields.remove("end_game");
                    }
                }
            }
            if matches!(snapshot.state, RequestState::Finished(RequestOutcome::TextGenerationFailed(_))) {
                result["hardcore_provider_failure"] = json!(true);
            }
            error = error.map(|_| "Hardcore dialogue could not finish".into());
        }
        self.frame(
            snapshot.metadata.id.0,
            snapshot.revision,
            status,
            result,
            error.as_deref(),
        )
    }

    fn frame(
        &self,
        uid: Uuid,
        revision: u64,
        status: &str,
        result: Value,
        error: Option<&str>,
    ) -> Value {
        json!({
            "type": "task_update", "uid": uid, "status": status,
            "body": { "uid": uid, "revision": revision, "status": status, "type": self.kind,
                      "data": self.data, "result": result, "error": error, "created_at": 0, "updated_at": 0 },
        })
    }
}

fn accepted(response: &AcceptedResponse) -> Value {
    json!({
        "response_protocol_version": crate::generation::RESPONSE_PROTOCOL_VERSION, "response": response.text.as_ref(),
        "segments": response.segments.as_ref(), "message_id": unity_id(response.event_id.0),
    })
}
