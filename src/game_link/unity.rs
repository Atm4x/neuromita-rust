//! Compatibility with the action-based Unity client. Replays may retrieve
//! the original text, but only the originating connection dispatches controls.
use super::*;
use crate::generation::cappie::{self, Direct};
use std::collections::VecDeque;
pub(super) mod camera;
pub(super) mod inspect;
mod lead;
pub(super) mod permits;
mod receipts;
mod replay;

// Native executes directives and animations in one plan immediately. Its
// subtitle presenter awaits each segment, including the first text bubble,
// before dispatching the next plan. A silent second segment has no extra line.
fn defer_outfit_motion(segments: &mut Value) {
    let Some(items) = segments.as_array_mut() else {
        return;
    };
    let [first] = items.as_mut_slice() else {
        return;
    };
    if first["clothes"][0].as_str().is_some()
        && first["text"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty())
        && let Some([clip]) = first["animations"].as_array().map(Vec::as_slice)
        && clip.as_str().is_some_and(|s| !s.is_empty())
        && let Some(animations) = first
            .as_object_mut()
            .and_then(|segment| segment.remove("animations"))
    {
        items.push(json!({"text": "", "animations": animations}));
    }
}

// Shy/VeryShy use Native's fading cheek overlay. HappyBlush instead
// occupies the face texture layer, and ClearBlush cannot remove it.
// Reuse the subtitle barrier without a timer, a second chat turn, or
// a second action dispatch for outfit + motion.
#[derive(Default)]
struct BlushCleanup {
    clear_shy: bool,
    reset_layer: bool,
}

impl BlushCleanup {
    fn from_scene(runtime: Option<&GameRuntimeContext>) -> Self {
        let has = |name: &str| {
            runtime.is_some_and(|scene| scene.capabilities.iter().any(|token| token == name))
        };
        Self {
            clear_shy: has("[[clearblush]]"),
            reset_layer: has("[[resetface]]"),
        }
    }

    fn apply(&self, segments: &mut Value) {
        let Some(items) = segments.as_array_mut() else {
            return;
        };
        let Some(first) = items.first() else { return };
        if !first["text"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty())
        {
            return;
        }
        let clear = match first["face_params"][0].as_str() {
            Some("Shy" | "VeryShy") if self.clear_shy => "ClearBlush",
            Some("HappyBlush") if self.reset_layer => "ResetFace",
            _ => return,
        };
        if items.len() == 1 {
            items.push(json!({"text":"","face_params":[clear]}));
        } else if items[1]["text"] == "" && items[1].get("face_params").is_none() {
            items[1]["face_params"] = json!([clear]);
        }
    }
}

#[derive(Default)]
pub(super) struct Client {
    desktop: Option<Arc<crate::panel::Hub>>,
    player: Option<Uuid>,
    room_walk: bool,
    console_ready: bool,
    console_expressions: bool,
    appearance: bool,
    sofa_multi: bool,
    poses: cappie::posture::Feed,
    face_shapes: std::collections::BTreeMap<CharacterId, String>,
    permits: permits::Peer,
    active: bool,
    force_silent: bool,
    local_shortcuts: bool,
    pocket_chat: bool,
    launch_id: Option<Uuid>,
    camera: camera::Camera,
    tasks: VecDeque<Arc<Task>>,
    cache: replay::Cache,
    peer: Option<Uuid>,
}

struct Task {
    destination: Option<i64>,
    console_ready: bool,
    console_expressions: bool,
    appearance: bool,
    sofa_multi: bool,
    focus: Option<cappie::context::Focus>,
    feedback_watch: Option<receipts::feedback::Watch>,
    blush: BlushCleanup,
    invitation: Option<permits::Pending>,
    pick: Option<permits::closet::Pick>,
    fitting: Option<cappie::fitting::Fitting>,
    receipt: bool,
    hug_reply: bool,
    simple_assent: bool,
    forced: Option<Direct>,
    audio: tokio::sync::OnceCell<Option<VoiceFile>>,
    entry: Arc<replay::Entry>,
    handle: Option<RequestHandle>,
    failure: Option<String>,
    created: f64,
}

fn actor_of(value: &Value) -> Option<CharacterId> {
    value["character"].as_str().and_then(CharacterId::native)
}

// Only the addressed actor can recognize an invitation or local shortcut.
// Keep the original sentence intact in the user's transcript.
fn control_input(request: &Value) -> Option<&str> {
    let text = request["data"]["message"]
        .as_str()
        .unwrap_or_default()
        .trim();
    let actor = actor_of(request)?;
    crate::panel::roles::address(actor, text)
}

fn native_turn(request: &Value) -> Option<GameRuntimeContext> {
    let actor = actor_of(request)?;
    if !matches!(
        request["type"].as_str(),
        Some("answer" | "camera_snapshot_result")
    ) {
        return None;
    }
    let runtime = cappie::scene_for(actor, &request["context"]);
    let who = crate::panel::model::label(actor);
    tracing::info!(%actor, pose=?runtime.world.get(&format!("{who}当前姿势")),outfit=?runtime.world.get("当前服装全名").or_else(||runtime.world.get("当前服装")),distance=?runtime.world.get(&format!("玩家与{who}距离_米")),available=runtime.capabilities.len(),"Unity actor scene");
    Some(runtime)
}

// Unity opens the WAV by absolute path. Keep it available for initial playback and
// release it when the task is evicted or its connection closes.
struct VoiceFile(std::path::PathBuf);

impl Drop for VoiceFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl VoiceFile {
    async fn publish(bytes: &[u8]) -> io::Result<Self> {
        use tokio::io::AsyncWriteExt;
        let path = std::env::temp_dir().join(format!("neuromita-{}.wav", Uuid::new_v4()));
        let mut file = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .await?;
        let asset = Self(path);
        file.write_all(bytes).await?;
        file.flush().await?;
        Ok(asset)
    }
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

impl Task {
    fn disconnect(&self) {
        self.entry.detach();
        if self.entry.complete() {
            return;
        }
        if let Some(p) = &self.invitation {
            p.abort();
        }
        let Some(handle) = &self.handle else {
            self.entry.disconnect(None);
            return;
        };
        let cancelled = handle.cancel();
        if matches!(cancelled, crate::request::CancelResult::TooLate)
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            // Core already owns the commit. Retrieve the accepted text but
            // never publish the lost connection's controls or renew a permit.
            let handle = handle.clone();
            let entry = self.entry.clone();
            runtime.spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(6), handle.wait()).await;
                Self::finish_detached(&entry, &handle);
            });
        } else {
            Self::finish_detached(&self.entry, handle);
        }
    }

    fn finish_detached(entry: &replay::Entry, handle: &RequestHandle) {
        let snap = handle.snapshot();
        let accepted = match &snap.state {
            RequestState::Finished(
                RequestOutcome::Success(r)
                | RequestOutcome::VoiceGenerationFailed { response: r, .. },
            ) => Some(r.text.as_ref()),
            _ => None,
        };
        entry.disconnect(accepted);
    }

    async fn body(&self) -> Value {
        let mut status = "ABORTED";
        let mut result = json!({});
        let mut error = self.failure.clone();
        let mut revision = 1;
        if self.receipt {
            status = "SUCCESS";
            result = json!({"response_protocol_version":crate::generation::RESPONSE_PROTOCOL_VERSION,
                "response":"","segments":[],"voiceover_path":"","audio_path":"","silero_connected":false});
        } else if let Some(handle) = &self.handle {
            let snapshot = handle.snapshot();
            revision = snapshot.revision;
            status = match &snapshot.state {
                RequestState::Pending | RequestState::Processing(_) => "PENDING",
                RequestState::Cancelled => "CANCELLED",
                RequestState::Finished(
                    RequestOutcome::Success(response)
                    | RequestOutcome::VoiceGenerationFailed { response, .. },
                ) => {
                    let path = if let Some(audio) = &response.audio {
                        self.audio
                            .get_or_init(|| async {
                                VoiceFile::publish(&audio.bytes)
                                    .await
                                    .map_err(|e| {
                                        tracing::warn!(%e,"Could not publish Unity audio");
                                    })
                                    .ok()
                            })
                            .await
                            .as_ref()
                            .map(|file| file.0.to_string_lossy())
                            .unwrap_or_default()
                    } else {
                        if let RequestState::Finished(RequestOutcome::VoiceGenerationFailed {
                            error,
                            ..
                        }) = &snapshot.state
                        {
                            tracing::warn!(%error,"Unity speech failed, delivering subtitles");
                        }
                        std::borrow::Cow::Borrowed("")
                    };
                    result = json!({
                        "response_protocol_version": crate::generation::RESPONSE_PROTOCOL_VERSION,
                        "response": response.text,
                        "segments": response.segments,
                        "voiceover_path": path,
                        "audio_path": path,
                        "silero_connected": false
                    });
                    // Closet acknowledgements arrive after dialogue and audio.
                    // Keep them diagnostic so subtitles match what was spoken.
                    if let Some(pick) = &self.pick
                        && let Some(reason) = pick.result().await
                    {
                        tracing::warn!(reason, "Native wardrobe exchange incomplete");
                    }
                    if let Some(order) = &self.forced
                        && self.fitting.as_ref().is_none_or(|a| a.accepted())
                    {
                        let mut segment = order.segment.clone();
                        segment.text = response.text.to_string();
                        // Native starts all cues in one segment together. Its
                        // subtitle boundary lets the seat exit run first.
                        result["segments"] =
                            if matches!(order.continuation, Some(cappie::Continuation::Follow)) {
                                json!([segment, cappie::follow_segment()])
                            } else {
                                json!([segment])
                            };
                    }
                    "SUCCESS"
                }
                RequestState::Finished(RequestOutcome::TextGenerationFailed(reason)) => {
                    let category = match reason {
                        crate::generation::GenerationError::Response(detail) => {
                            detail.split(':').next().unwrap_or("invalid response")
                        }
                        crate::generation::GenerationError::Http(code) => {
                            tracing::warn!(%code, "Unity model HTTP request failed");
                            "HTTP error"
                        }
                        crate::generation::GenerationError::Transport(_) => "transport error",
                        _ => "provider configuration error",
                    };
                    tracing::warn!(category, "Unity generation failed");
                    error = Some("Text generation failed".into());
                    "FAILED_ON_GENERATION"
                }
                RequestState::Finished(_) => {
                    error = Some("Text generation failed".into());
                    "FAILED_ON_GENERATION"
                }
            };
        }
        if status != "PENDING"
            && status != "SUCCESS"
            && let Some(invitation) = &self.invitation
        {
            invitation.abort();
        }
        json!({"uid":self.entry.uid,"type":if self.entry.data["event_type"]=="idle_timeout" {"idle"} else {"chat"},
            "data":self.entry.data,"status":status,"revision":revision,"created_at":self.created,
            "updated_at":now(),"result":result,"error":error})
    }

    fn expression_command(&self, segments: &mut Value) -> Option<Value> {
        if !self.console_expressions {
            return None;
        }
        let parts = segments.as_array_mut()?;
        let (first, rest) = parts.split_first_mut()?;
        if !self.appearance
            && ["commands", "clothes", "animations", "interactions"]
                .iter()
                .any(|k| first[*k].as_array().is_some_and(|a| !a.is_empty()))
        {
            return None;
        }
        let mut cues = ["face_params", "emotions"].into_iter().flat_map(|field| {
            first[field]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |v| (field, v))
        });
        let (field, id) = cues.next()?;
        if cues.next().is_some() {
            return None;
        }
        let id = id.as_str()?.to_owned();
        let kind = match (field, id.as_str()) {
            ("face_params", "Shy") => "blush",
            ("face_params", "VeryShy") => "blushmore",
            ("face_params", "ClearBlush") => "clearblush",
            ("face_params", "LoveEyesOn") => "hearts",
            ("face_params", "LoveEyesOff") => "clearhearts",
            ("emotions", "smile") => "smile",
            ("emotions", "smileteeth") => "smileteeth",
            ("emotions", "angry") => "angry",
            ("emotions", "shy") => "shy",
            ("emotions", "off") => "neutral",
            ("face_params", "HappyBlush") if self.appearance => "blushhappy",
            ("face_params", "GlassesOn" | "GlassesOff" | "ResetFace" | "SadMask")
                if self.appearance =>
            {
                "style"
            }
            ("emotions", _) if self.appearance => "emotion",
            _ => return None,
        };
        // Leave the normal end-of-subtitle fade in place. Composite plans
        // and older clients stay entirely on their original subtitle path.
        if !(self.appearance
            || rest.is_empty()
            || matches!(kind, "blush" | "blushmore")
                && rest == [json!({"text":"","face_params":["ClearBlush"]})])
            || !self.entry.trail.bind_console_expression(field)
        {
            return None;
        }
        first[field] = json!([]);
        let mut command = json!({"kind":kind});
        if self.appearance {
            if matches!(kind, "style" | "emotion") {
                command["name"] = id.into();
            }
            if matches!(kind, "blush" | "blushmore" | "blushhappy" | "shy") {
                command["seconds"] = self
                    .forced
                    .as_ref()
                    .and_then(|d| d.blush_seconds)
                    .unwrap_or(10)
                    .into();
            }
        }
        Some(command)
    }

    fn console_command(&self, frame: &mut Value) -> Option<Value> {
        if !self.console_ready || frame["status"] != "SUCCESS" {
            return None;
        }
        let mut command = if let Some(invitation) = &self.invitation {
            invitation.console_action()?
        } else if let Some(room) = self.destination
            && frame["body"]["result"]["response"]
                .as_str()
                .is_some_and(|line| lead::accepts(line, room))
            && self.entry.trail.bind_walk(room)
        {
            json!({"kind":"lead","room":room})
        } else if let Some(pose) = self.forced.as_ref().and_then(|d| d.end_pose) {
            json!({"kind":"exit_pose","name":pose.name,"instance":pose.instance})
        } else if self.sofa_multi
            && self
                .forced
                .as_ref()
                .is_some_and(|o| o.segment.interactions == ["Sofa lie"])
            && let Some([one]) = frame["body"]["result"]["segments"]
                .as_array_mut()
                .map(Vec::as_mut_slice)
            && one["interactions"] == json!(["Sofa lie"])
            && self.entry.trail.bind_sofa()
        {
            // Only a named, available sofa action can use the multi-seat
            // adapter. The subtitle must not try to reserve the sofa again.
            one["interactions"] = json!([]);
            json!({"kind":"sofa_lie"})
        } else if self.appearance
            && let Some(spec) = self
                .forced
                .as_ref()
                .and_then(|d| d.look.as_ref())
                .and_then(|look| look.command.as_ref())
        {
            let mut action = spec.clone();
            action["kind"] = "appearance".into();
            action
        } else if let Some(expr) = self.expression_command(&mut frame["body"]["result"]["segments"])
        {
            expr
        } else {
            let segments = &mut frame["body"]["result"]["segments"];
            let [segment] = segments.as_array_mut()?.as_mut_slice() else {
                return None;
            };
            let [outfit] = segment["clothes"].as_array()?.as_slice() else {
                return None;
            };
            let name = outfit.as_str()?;
            if !cappie::fitting::valid(&name.replace(", ", ","))
                || cappie::fitting::protected(name)
                || !cappie::fitting::supports(self.entry.actor, name)
                || !self.entry.trail.bind_console_outfit()
            {
                return None;
            }
            let action = json!({"kind":"wear","outfit":name});
            // The console owns this change. Do not execute it again when
            // decoding the subtitle. Multi-step plans stay native.
            segment["clothes"] = json!([]);
            action
        };
        command["session"] = json!(self.entry.connection);
        command["character"] = json!(self.entry.actor.wire());
        tracing::info!(action=?command["kind"], op=?command["op"].as_str(), outfit=?command["outfit"].as_str(), actor=%self.entry.actor, "Native AI console dispatched");
        Some(command)
    }

    async fn update(&self, tx: &mpsc::Sender<Value>) -> io::Result<Option<Value>> {
        let body = self.body().await;
        let slot = tx.reserve().await.map_err(io::Error::other)?;
        let Some(frame) = self.entry.publish(body, |result| {
            if actor_of(&self.entry.data).is_some() {
                if let Some(invitation) = &self.invitation
                    && !(self.console_ready && invitation.route_console()) {
                    invitation.present(result, &self.entry.trail);
                }
                defer_outfit_motion(&mut result["segments"]);
                if !self.appearance {
                    self.blush.apply(&mut result["segments"]);
                } else if self.forced.as_ref().is_some_and(|d|d.end_pose.is_some()) {
                    self.entry.trail.bind_control("posture","结束保持姿势");
                } else if let Some(look)=self.forced.as_ref().and_then(|d|d.look.as_ref())
                    && look.command.is_some() {
                    self.entry.trail.bind_control("appearance",look.label);
                }
            }
        }, |body| {
            let mut frame = json!({"type":"task_update","uid":self.entry.uid,"status":body["status"],"body":body});
            // Only decorate the first successful push. Polls and reconnects
            // read the effect-free snapshot saved by Entry::publish.
            if let Some(command)=self.console_command(&mut frame) {
                frame["ai_console"]=command;
            }
            slot.send(frame.clone());
            frame
        }) else {return Ok(None)};
        let body = &frame["body"];
        if body["status"] == "SUCCESS" && actor_of(&self.entry.data).is_some() {
            let clip = body["result"]["segments"]
                .as_array()
                .and_then(|segments| segments.iter().find_map(|s| s["animations"][0].as_str()))
                .unwrap_or("none");
            let segments = &body["result"]["segments"];
            let selection = match &self.forced {
                _ if self.receipt => "native_receipt",
                _ if self.invitation.is_some() => "native_invitation",
                Some(order) if order.look.is_some() => "appearance",
                Some(order) if !order.segment.interactions.is_empty() => "interaction",
                Some(order) if !order.segment.commands.is_empty() => "camera_snapshot",
                Some(order)
                    if !order.segment.face_params.is_empty()
                        || !order.segment.emotions.is_empty() =>
                {
                    "expression"
                }
                Some(_) if self.entry.data["event_type"] == "camera_snapshot_result" => {
                    "camera_result"
                }
                Some(order) if order.request.is_some() => "shortcut",
                Some(order) if order.local_reply.is_some() => "local",
                Some(_) => "text_only",
                None => "dialogue",
            };
            let animations: Vec<_> = segments
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|segment| segment["animations"].as_array())
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            tracing::info!(face_params=?segments[0]["face_params"],face_cleanup=?segments[1]["face_params"][0].as_str(),emotions=?segments[0]["emotions"],?animations,interaction=?segments[0]["interactions"][0].as_str(),segment_count=segments.as_array().map_or(0, Vec::len),task_uid=%self.entry.uid, clip, selection,outfit=?body["result"]["segments"][0]["clothes"][0].as_str(), "Unity gesture result");
        }
        Ok(Some(frame))
    }
}

fn submit(
    api: &ApiBindings,
    session: Uuid,
    request: &Value,
    runtime: Option<GameRuntimeContext>,
    forced: Option<&Direct>,
) -> Result<RequestHandle, String> {
    let name = request["character"].as_str().ok_or("Missing actor")?;
    let character = if name == "GameMaster" {
        CharacterId::GameMaster
    } else {
        CharacterId::native(name).ok_or("Unsupported native actor")?
    };
    let source = RequestSource::Game(session);
    let data = &request["data"];
    let text = data["message"].as_str().unwrap_or("").trim();
    let text = forced
        .and_then(|order| order.request.as_deref())
        .unwrap_or(text);
    match request["type"].as_str().unwrap_or("answer") {
        "system_info_flush" if character.in_native_scene() && runtime.is_some() => {
            let runtime = runtime.ok_or("Missing wardrobe decision")?;
            api.chat.send(
                InitiateRequest::new(
                    character,
                    "游戏衣柜刚刚传来一次挑衣事件。只处理这一次选择，不触发其他动作。",
                    source,
                )
                .with_game_context(Arc::new(runtime)),
            )
        }
        "camera_snapshot_result" if character.in_native_scene() => {
            let runtime = runtime.ok_or("Missing camera context")?;
            let instruction = if runtime.native.camera.is_some() {
                "游戏内镜头回传。结合刚收到的画面回答上一条玩家的看图问题，不发起其他动作。"
            } else {
                "本次游戏内镜头没有回传可用画面。按实际情况回应玩家，不臆测画面内容。"
            };
            api.chat.send(
                InitiateRequest::new(character, instruction, source)
                    .with_game_context(Arc::new(runtime)),
            )
        }
        "answer" if !text.is_empty() => {
            return game_reply(api, character, text, source, runtime);
        }
        "idle" | "idle_timeout" | "initiate" => {
            api.chat.send(InitiateRequest::new(character, text, source))
        }
        "react" => {
            let reason = data["reason_content"]
                .as_str()
                .or(data["reason"].as_str())
                .unwrap_or(text);
            if reason.is_empty() {
                return Err("Missing reaction reason".into());
            }
            api.chat
                .send(InitiateRequest::new(character, reason, source))
        }
        _ => return Err("Unsupported task or missing player message".into()),
    }
    .map_err(|e| e.to_string())
}

impl Drop for Client {
    fn drop(&mut self) {
        if let (Some(d), Some(s)) = (&self.desktop, self.player) {
            d.detach(s);
        }
        self.close_tasks();
    }
}

impl Client {
    fn previous_actions(&self, entry: &replay::Entry) -> Option<receipts::feedback::Reading> {
        if self.player != Some(entry.connection) || entry.data["event_type"] != "answer" {
            return None;
        }
        // Stop at the first other conversation or ordinary player turn.
        // A status query has no new action, and a cancellation belongs to
        // the invitation it withdrew. Neither grants permission to repeat it.
        let mut recent = self
            .tasks
            .iter()
            .rev()
            .filter(|t| t.entry.data["event_type"] == "answer")
            .take_while(|t| t.entry.can_inform(entry));
        let last = recent.find(|t| t.forced.as_ref().and_then(|d| d.permit_update).is_none())?;
        // An optional suggestion that the character never made is not a
        // player request. Do not invent a declined interaction on that turn.
        if last
            .invitation
            .as_ref()
            .is_some_and(|p| p.unspoken_suggestion())
        {
            return None;
        }
        let explicit = last.forced.is_some() || last.focus.is_some_and(|f| f.performance);
        if let Some(reading) = last.entry.trail.read_feedback(explicit, None) {
            return Some(reading);
        }
        // A question can arrive between "queued" and "executed". Carry
        // forward just the IDs and phases already shown, through ordinary
        // conversation only. A subsequent control or a new offer wins.
        let watch = last.feedback_watch.as_ref()?;
        // Direct::default() also suppresses accidental effects for questions
        // containing "停止". That empty guard is not a new player order.
        if last
            .forced
            .as_ref()
            .is_some_and(|o| o.local_reply.is_some() || o.request.is_some())
            || last.invitation.is_some()
            || last.fitting.is_some()
            || last.destination.is_some()
            || !last.entry.successful()
        {
            return None;
        }
        let source = recent.find(|t| t.entry.uid == watch.task)?;
        source.entry.trail.read_feedback(true, Some(watch))
    }

    fn create(
        &mut self,
        request: &Value,
        api: &ApiBindings,
        session: Uuid,
        before: receipts::Scene,
    ) -> Result<replay::Admission, &'static str> {
        let actor = match request["character"].as_str() {
            Some("GameMaster") => CharacterId::GameMaster,
            _ => actor_of(request).ok_or("missing_actor")?,
        };
        if request["character"].as_str().is_none_or(|v| v.len() > 128)
            || request
                .get("type")
                .is_some_and(|v| !v.is_null() && v.as_str().is_none_or(|s| s.len() > 96))
        {
            return Err("unknown_event");
        }
        let owner = replay::Owner {
            actor,
            peer: self.peer.unwrap_or(session),
            connection: session,
            panel: self
                .desktop
                .as_ref()
                .filter(|_| self.player == Some(session)),
            fence: replay::Fence::capture(api, actor)?,
        };
        self.cache.begin(owner, request, before)
    }

    fn saved(&self, req: &Value, session: Uuid) -> Option<Arc<replay::Entry>> {
        let uid = Uuid::parse_str(req["task_uid"].as_str()?).ok()?;
        self.cache.find(self.peer.unwrap_or(session), uid)
    }

    fn close_tasks(&mut self) {
        self.camera.cancel_for(None);
        for task in self.tasks.drain(..) {
            task.disconnect();
        }
    }

    fn cancel_pending(&mut self, actor: Option<CharacterId>) {
        self.camera.cancel_for(actor);
        for task in &self.tasks {
            if actor.is_none_or(|who| actor_of(&task.entry.data) == Some(who))
                && let Some(handle) = &task.handle
                && !handle.snapshot().state.is_terminal()
            {
                let _ = handle.cancel();
            }
        }
    }

    pub(super) fn new(config: &GameLinkConfig) -> Self {
        Self {
            desktop: config.desktop.clone(),
            player: None,
            console_ready: false,
            room_walk: false,
            console_expressions: false,
            appearance: false,
            sofa_multi: false,
            poses: Default::default(),
            face_shapes: Default::default(),
            permits: permits::Peer::new(config.native_transfer.clone()),
            camera: camera::Camera::new(config.native_camera),
            force_silent: config.force_silent,
            launch_id: config.launch_id,
            local_shortcuts: config.local_shortcuts,
            pocket_chat: home::configuration(config).is_some(),
            active: false,
            tasks: VecDeque::new(),
            cache: config
                .native_transfer
                .as_ref()
                .map(|t| t.cache.clone())
                .unwrap_or_default(),
            peer: None,
        }
    }

    pub(super) fn connected(&self) -> bool {
        self.active
    }

    pub(super) fn input_limit(&self, base: usize) -> usize {
        // Settings can change during a pending read. Accept three 2 MiB
        // base64 images plus scene metadata only on a confirmed Native
        // player's connection. read_bounded_line grows on demand.
        if self.player.is_some() && self.camera.enabled {
            base.max(3 * camera::MAX_ENCODED + 768 * 1024)
        } else {
            base
        }
    }

    pub(super) async fn receive(
        &mut self,
        line: &str,
        api: &ApiBindings,
        tx: &mpsc::Sender<Value>,
        session: Uuid,
        limit: usize,
    ) -> io::Result<bool> {
        let Ok(request) = serde_json::from_str::<Value>(line) else {
            return Ok(false);
        };
        let Some(action) = request["action"].as_str() else {
            return Ok(self.active);
        };
        if action == "desktop" {
            let reply = match &self.desktop {
                Some(d) if self.player.is_none() => d.dispatch(request, api).await,
                _ => crate::panel::model::Reply::err("未启用面板。"),
            };
            self.active = true;
            tx.send(json!(reply)).await.map_err(io::Error::other)?;
            return Ok(true);
        }
        if action == "panel_receipt" {
            if let Some(d) = &self.desktop
                && self.player == Some(session)
            {
                d.receipt(session, &request, self.appearance);
            }
            return Ok(true);
        }
        if matches!(action, "console_pose" | "console_shapes") {
            if self.appearance
                && self.player == Some(session)
                && request["session"] == session.to_string()
                && let Some(actor) = actor_of(&request)
            {
                if action == "console_pose" {
                    self.poses.update(actor, &request);
                } else if let Some(names) = request["names"].as_str().filter(|v| {
                    v.len() <= 1024
                        && v.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b','))
                }) {
                    tracing::info!(%actor, count=names.split(',').filter(|s|!s.is_empty()).count(),"Native mesh controls");
                    self.face_shapes.insert(actor, names.to_owned());
                }
            }
            return Ok(true);
        }
        tracing::info!(action, %session, "Unity request");
        if matches!(action, "console_ready" | "console_result") {
            if self.player == Some(session) && request["session"] == session.to_string() {
                if action == "console_ready" {
                    self.console_ready = request["version"] == 1;
                    self.room_walk = self.console_ready && request["room_walk"] == true;
                    self.console_expressions = self.console_ready && request["expressions"] == true;
                    self.appearance = self.console_expressions && request["appearance"] == 1;
                    self.sofa_multi = self.console_ready && request["sofa_multi"] == 1;
                    self.poses.reset(self.appearance && request["poses"] == 1);
                    tracing::info!(
                        enabled = self.console_ready,
                        expressions = self.console_expressions,
                        appearance = self.appearance,
                        "Native AI console connected"
                    );
                } else if self.console_ready
                    && let Some(entry) = self.saved(&request, session)
                    && entry.connection == session
                    && entry.current()
                    && entry.complete()
                    && let Some(ok) = request["ok"].as_bool()
                {
                    let stage = request["stage"].as_str().unwrap_or("queued");
                    if entry.trail.console_result(stage, ok) {
                        tracing::info!(actor=%entry.actor, channel=?entry.trail.console_channel(), stage, ok, "Native AI console result");
                    } else if !ok
                        && stage == "rejected"
                        && let Some(p) = self
                            .tasks
                            .iter()
                            .find(|t| t.entry.uid == entry.uid)
                            .and_then(|t| t.invitation.as_ref())
                    {
                        p.console_rejected(&entry.trail);
                    }
                }
            }
            return Ok(true);
        }
        let frame = match action {
            "hello" => {
                self.console_ready = false;
                self.console_expressions = false;
                self.appearance = false;
                self.sofa_multi = false;
                self.poses.reset(false);
                self.face_shapes.clear();
                self.room_walk = false;
                self.active = true;
                let role = request["client_role"].as_str().unwrap_or("game");
                let mut ack = json!({"type":"hello_ack","protocol_version":1,"session_id":session,"client_role":role,"owns_player_input":role=="game"});
                let announced = request["nm_session"]
                    .as_str()
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .filter(|s| !s.is_nil() && role == "game");
                if self.peer != announced {
                    self.permits.end_peer();
                }
                self.permits.hello(&request, &mut ack);
                let next = announced
                    .filter(|_| ack["owns_player_input"] == true && ack["nm_root"].is_string());
                if self.peer != next {
                    self.close_tasks();
                    self.peer = next;
                }
                if let Some(d) = &self.desktop {
                    if role == "game"
                        && ack["nm_root"].is_string()
                        && ack["owns_player_input"] == true
                    {
                        d.attach(session, tx.clone());
                        #[cfg(feature = "sqlite-system")]
                        d.preload_game_recall();
                        ack["ai_console"] = json!(1);
                        self.player = Some(session);
                    } else if let Some(old) = self.player.take() {
                        d.detach(old);
                    }
                    if role == "launcher" {
                        ack["desktop_panel"] = json!(true);
                        ack["desktop_speech"] = json!(d.speech_configured());
                        ack["roster_version"] = json!(1);
                        ack["preset_editor"] = json!(true);
                        ack["pocket_chat"] = json!(self.pocket_chat);
                        ack["city_districts"] = json!(true);
                        ack["panel_idle"] = json!(d.idle());
                    }
                }
                if role == "launcher"
                    && let Some(id) = self.launch_id
                {
                    ack["launch_id"] = json!(id);
                }
                ack
            }
            "get_settings" => {
                self.active = true;
                match api.settings.snapshot_all() {
                    Ok(snapshot) => {
                        if let Some(d) = &self.desktop {
                            d.live_settings(json!(snapshot.revision))
                        } else {
                            crate::panel::settings(
                                &crate::panel::model::Options {
                                    camera: self.camera.enabled,
                                    buffer: 1,
                                    ..Default::default()
                                },
                                json!(snapshot.revision),
                                snapshot.values.voice.in_game && !self.force_silent,
                            )
                        }
                    }
                    Err(e) => error(None, "settings_unavailable", e),
                }
            }
            _ if !self.active => error(None, "hello_required", "Send hello first"),
            "create_task" | "console_invite"
                if self.desktop.is_some() && self.player != Some(session) =>
            {
                tracing::warn!(
                    code = "player_required",
                    "Native request rejected before submission"
                );
                error(
                    None,
                    "player_required",
                    "Request not sent by the connected Native player",
                )
            }
            "console_invite" if request.get("task_uid").is_some() => {
                let grant = self
                    .tasks
                    .iter()
                    .filter(|t| {
                        self.console_ready
                            && t.entry.connection == session
                            && request["task_uid"] == t.entry.uid.to_string()
                            && t.entry.current()
                            && t.entry.complete()
                    })
                    .find_map(|t| {
                        t.invitation
                            .as_ref()?
                            .confirm_console(&request, &t.entry.trail)
                    });
                tracing::info!(ok = grant.is_some(), "Native AI console invitation result");
                permits::ConsoleGrant::reply(
                    request["id"].as_str(),
                    grant.ok_or("本轮互动已失效，请重新邀请。"),
                )
            }
            "console_invite" => {
                self.permits
                    .console_invite(&request, session, self.desktop.as_ref())
            }
            "speech_state" | "asr_ptt_state" => return Ok(true),
            "create_task" => {
                // Keep the untouched wire request for deduplication. A later
                // poll or replay must not depend on files changing under it.
                let companion = (self.player == Some(session))
                    .then(|| self.permits.carried_companion(&request))
                    .flatten();
                let view = companion.as_ref().unwrap_or(&request);
                let mut runtime = native_turn(view);
                if let Some(scene) = runtime.as_mut() {
                    scene.native.carried_outing = companion.is_some();
                }
                let before = receipts::Scene::read(&view["context"], runtime.as_ref());
                let entry = match self.create(&request, api, session, before) {
                    Ok(replay::Admission::First(t)) => t,
                    Ok(replay::Admission::Existing(t)) => {
                        if t.connection != session {
                            t.wait_detached().await;
                        }
                        tx.send(t.repeat()).await.map_err(io::Error::other)?;
                        return Ok(true);
                    }
                    Err(code) => {
                        tracing::info!(code, "Native request rejected before submission");
                        tx.send(error(
                            None,
                            code,
                            "Request identity or timeline is unavailable",
                        ))
                        .await
                        .map_err(io::Error::other)?;
                        return Ok(true);
                    }
                };
                let mut request = companion.unwrap_or(request);
                // Use only this session's actor-specific mesh for controls.
                // Do not add the extra inventory to prompt text or replay IDs.
                if self.appearance
                    && request["context"].is_object()
                    && let Some(shapes) = self.face_shapes.get(&entry.actor)
                {
                    request["context"]["face_shapes"] = shapes.as_str().into();
                }
                if request["type"] == "answer" && runtime.is_some() {
                    let mut observed = receipts::Observed::default();
                    for prev in self
                        .tasks
                        .iter()
                        .rev()
                        .filter(|t| t.entry.actor == entry.actor && t.entry.current())
                    {
                        prev.entry
                            .trail
                            .observe(entry.trail.before(), &mut observed);
                    }
                }
                let linked = self
                    .desktop
                    .clone()
                    .filter(|_| self.player == Some(session));
                if let Some(d) = &linked {
                    d.capture(session, &request, self.appearance);
                }
                self.permits.observe(&request);
                if let Some(actor) = actor_of(&request)
                    && request["type"] == "answer"
                    && (permits::Peer::cancelling(&request)
                        || cappie::restricted(&request["context"]))
                {
                    self.cancel_pending(Some(actor));
                    if cappie::restricted(&request["context"])
                        && !request["context"]["world_state"]
                            .as_str()
                            .is_some_and(|s| s.contains("Hug state: an invitation is active"))
                    {
                        self.permits.revoke(actor);
                    }
                }
                let limit = limit.min(256);
                if self.tasks.len() >= limit
                    && let Some(index) = self.tasks.iter().position(|t| {
                        t.handle
                            .as_ref()
                            .is_none_or(|h| h.snapshot().state.is_terminal())
                    })
                {
                    self.tasks.remove(index);
                }
                let mut pick = None;
                let mut fitting = None;
                runtime = runtime.or_else(|| self.permits.closet(&request, &mut pick));
                let blush = BlushCleanup::from_scene(runtime.as_ref());
                let mut forced = None;
                let mut invitation = None;
                let mut focus = None;
                let mut feedback_watch = None;
                let recent_answer = |t: &Task| {
                    self.local_shortcuts
                        && t.entry.data["event_type"] == "answer"
                        && t.entry.actor == entry.actor
                        && t.entry.current()
                        && t.entry.complete()
                        && (0.0..=90.0).contains(&(now() - t.created))
                        && t.entry.trail.before().same_place(entry.trail.before())
                };
                let previous = self
                    .tasks
                    .iter()
                    .rev()
                    .find(|t| t.entry.data["event_type"] == "answer")
                    .filter(|t| recent_answer(t));
                let ctx = &request["context"];
                let destination = if self.room_walk
                    && self.local_shortcuts
                    && request["type"] == "answer"
                    && runtime.is_some()
                    && !cappie::restricted(ctx)
                    && !cappie::interacting(ctx)
                    && ctx["worldMita"] == ctx["worldPlayer"]
                    && ctx["worldMita"]
                        .as_str()
                        .is_some_and(|w| w.ends_with("House"))
                    && ctx["roomMita"]
                        .as_i64()
                        .is_some_and(|n| (0..=3).contains(&n))
                {
                    control_input(&request)
                        .and_then(|s| {
                            lead::destination(s, previous.and_then(|t| t.destination)).or_else(
                                || {
                                    previous
                                        .filter(|t| {
                                            t.destination.is_none() && t.invitation.is_none()
                                        })?
                                        .entry
                                        .recent_offer(s)
                                },
                            )
                        })
                        .filter(|room| ctx["roomMita"] != *room)
                } else {
                    None
                };
                if let Some(name) = destination.and_then(lead::name)
                    && let Some(scene) = runtime.as_mut()
                {
                    scene.world.insert("本轮带路请求".into(), json!(format!("玩家希望你领路到{name}。如果同意，请自然地说「跟我来」或「我带你去{name}」。不愿意就直接拒绝。由游戏尝试行走，不能声称已经到达。")));
                }
                let input = (request["type"] == "answer")
                    .then(|| control_input(&request))
                    .flatten();
                let simple_assent = input.is_some_and(cappie::social::affirmative);
                let reinvite = input.is_some_and(|line| {
                    line.contains("邀请")
                        && matches!(
                            cappie::social::intent(line),
                            Some(
                                cappie::social::Intent::Reinvite
                                    | cappie::social::Intent::Different
                            )
                        )
                });
                let delegate = input.is_some_and(cappie::social::delegate_again);
                let prior = if reinvite
                    || delegate
                    || input.is_some_and(cappie::social::repeat_touch)
                {
                    // The player can spend more than 90s in the menu. Only
                    // an explicit re-invitation can use the last proposal in
                    // the current replay window. Never bridge a topic change.
                    let mut turns = self
                        .tasks
                        .iter()
                        .rev()
                        .take_while(|t| {
                            t.entry.actor == entry.actor && t.entry.connection == entry.connection
                        })
                        .filter(|t| !t.receipt && !((reinvite || delegate) && t.hug_reply))
                        .take_while(|t| {
                            t.entry.can_inform(&entry)
                                && (recent_answer(t)
                                    || (reinvite
                                        && self.local_shortcuts
                                        && t.entry.data["event_type"] == "answer"
                                        && t.entry.trail.before().same_place(entry.trail.before())))
                        })
                        .filter(|t| {
                            !matches!(
                                t.forced.as_ref().and_then(|o| o.permit_update),
                                Some(
                                    cappie::PermitUpdate::Waiting(_) | cappie::PermitUpdate::Status
                                )
                            )
                        });
                    match turns.next() {
                        Some(t) if t.simple_assent => turns.next(),
                        last => last,
                    }
                } else {
                    previous.filter(|t| self.tasks.back().is_some_and(|last| Arc::ptr_eq(last, t)))
                }
                .map(AsRef::as_ref);
                let previous_focus = previous.and_then(|t| t.focus);
                let receipt = self.permits.acknowledge(&request);
                let submitted = if receipt {
                    Ok(None)
                } else if self.tasks.len() >= limit {
                    Err("Too many active tasks".into())
                } else {
                    let prepared = if request["type"] == "system_info_flush" {
                        Ok(())
                    } else if let Some(scene) = &mut runtime {
                        let item_order = if request["type"] == "answer" {
                            match control_input(&request) {
                                Some(text)
                                    if previous.is_some_and(|t| t.entry.trail.last_smile())
                                        && matches!(
                                            text.trim_end_matches(['。', '！', '!', '？', '?']),
                                            "能更灿烂一点吗"
                                                | "再灿烂一点"
                                                | "更灿烂一点"
                                                | "更明显一点"
                                                | "我想看更明显一点的"
                                                | "我想看更明显的"
                                                | "再明显一点"
                                                | "笑得再明显点"
                                                | "感觉还不够，你一直闭着嘴的"
                                                | "你一直闭着嘴的"
                                                | "你怎么还闭着嘴"
                                                | "你一直闭着嘴"
                                                | "露出牙齿来"
                                                | "再明显一点吧"
                                        ) =>
                                {
                                    cappie::direct("灿烂笑", scene)
                                }
                                Some(text) => {
                                    let look = if self.local_shortcuts && linked.is_some() {
                                        let prior = prior.filter(|t| t.entry.successful());
                                        let recent =
                                            prior.and_then(|t| t.forced.as_ref()?.look.as_ref());
                                        self.poses
                                            .plan(entry.actor, ctx, text)
                                            .or_else(|| {
                                                cappie::appearance::plan(
                                                    text,
                                                    ctx,
                                                    recent,
                                                    self.appearance,
                                                )
                                            })
                                            .or_else(|| {
                                                cappie::appearance::extend_blush(
                                                    text,
                                                    scene,
                                                    prior.and_then(|t| t.forced.as_ref()),
                                                    self.appearance,
                                                )
                                            })
                                    } else {
                                        None
                                    };
                                    look.or_else(|| {
                                        cappie::objects::plan(text, &request["context"])
                                    })
                                }
                                None => Some(Direct::explain(
                                    "这句话像是说给另一位米塔的，请先确认当前对话角色。",
                                )),
                            }
                        } else {
                            None
                        };
                        let order = item_order
                            .or_else(|| {
                                self.permits
                                    .prepare(&request, scene, &mut invitation, prior)
                            })
                            .or_else(|| {
                                if self.local_shortcuts
                                    && linked.is_some()
                                    && destination.is_none()
                                    && request["type"] == "answer"
                                {
                                    cappie::walking(control_input(&request)?, ctx, scene, |actor| {
                                        self.permits.stand(actor, ctx, Some("坐着"))
                                    })
                                } else {
                                    None
                                }
                            });
                        let plan = if let Some(order) = order {
                            self.camera.cancel_for(scene.native.actor);
                            Ok(Some(order))
                        } else {
                            self.camera
                                .prepare_game(&request, scene, linked.as_ref())
                                .await
                        };
                        plan.map(|mut order| {
                            scene.native.local_reply = order
                                .as_ref()
                                .filter(|o| o.request.is_none() || self.local_shortcuts)
                                .and_then(|o| o.local_reply.clone());
                            if self.local_shortcuts
                                && matches!(
                                    request["type"].as_str(),
                                    Some("answer" | "camera_snapshot_result")
                                )
                                && scene.native.invitation.is_none()
                                && let Some(brief) = order.as_ref().and_then(|o| {
                                    let input = if request["type"] == "camera_snapshot_result" {
                                        ""
                                    } else {
                                        control_input(&request)?
                                    };
                                    o.action_brief(input, entry.actor)
                                })
                            {
                                scene.native.action_brief =
                                    Some(if order.as_ref().is_some_and(|o| o.invitation_blocked) {
                                        format!("{brief}\n本轮没有新邀请，按实际情况自然回应。")
                                    } else {
                                        brief
                                    });
                                scene.capabilities.clear();
                                scene.world.remove("换装选项");
                            }
                            if scene.native.actor == Some(CharacterId::Crazy)
                                && let Some(clothes) =
                                    order.as_ref().and_then(|o| o.segment.clothes.first())
                            {
                                fitting = cappie::fitting::Fitting::new(clothes);
                                scene.native.fitting = fitting.clone();
                                scene.native.action_brief = None;
                                scene.native.local_reply = None;
                                if fitting.is_none() {
                                    order = None;
                                    scene.native.action_brief =
                                        Some("本轮未找到可用的换装选项。".into());
                                }
                                scene.capabilities.clear();
                                scene.world.remove("换装选项");
                            }
                            forced = order;
                        })
                    } else {
                        Ok(())
                    };
                    prepared.map_err(str::to_owned).and_then(|()| {
                        if self.local_shortcuts
                            && let Some(scene) = runtime.as_mut()
                        {
                            if input.is_some_and(cappie::movement_question)
                                && scene.native.remote.is_none()
                                && scene.native.camera.is_none()
                            {
                                scene.world.insert(
                                    "当前移动模式".into(),
                                    json!(entry.trail.before().movement_status()),
                                );
                            }
                            cappie::context::focus(
                                scene,
                                control_input(&request).unwrap_or_default(),
                                previous_focus,
                            );
                            focus = scene.native.focus;
                            if input.is_some()
                                && scene.native.actor == Some(entry.actor)
                                && scene.native.remote.is_none()
                                && scene.native.camera.is_none()
                                && (scene.native.local_reply.is_none()
                                    || scene.native.action_brief.is_some())
                                && let Some(reading) = self.previous_actions(&entry)
                            {
                                scene.native.previous_actions = reading.note;
                                feedback_watch = reading.watch;
                            }
                        }
                        submit(api, session, &request, runtime, forced.as_ref()).map(Some)
                    })
                };
                if submitted.is_err()
                    && forced
                        .as_ref()
                        .is_some_and(|o| !o.segment.commands.is_empty())
                {
                    self.camera.cancel_for(actor_of(&request));
                }
                let (handle, failure) = match submitted {
                    Ok(handle) => (handle, None),
                    Err(reason) => (None, Some(reason)),
                };
                let task = Arc::new(Task {
                    destination,
                    console_ready: self.console_ready && request["type"] == "answer",
                    console_expressions: self.console_expressions,
                    appearance: self.appearance && request["type"] == "answer",
                    sofa_multi: self.sofa_multi && request["type"] == "answer",
                    focus,
                    feedback_watch,
                    pick,
                    fitting,
                    blush,
                    invitation,
                    receipt,
                    hug_reply: permits::hug_choice(&request).is_some(),
                    simple_assent,
                    forced,
                    audio: tokio::sync::OnceCell::new(),
                    entry,
                    created: now(),
                    handle,
                    failure,
                });
                if task.handle.is_some() || (receipt && self.tasks.len() < limit) {
                    self.tasks.push_back(task.clone());
                }
                let Some(first) = task.update(tx).await? else {
                    return Ok(true);
                };
                if first["status"] != "PENDING"
                    && let Some(d) = &linked
                {
                    d.result(session, request["character"].as_str().unwrap_or(""), &first);
                }
                tracing::info!(event=?request["type"], character=?request["character"], status=?first["status"], failure=?task.failure, "Unity task");
                if let Some(handle) = &task.handle
                    && first["status"] == "PENDING"
                {
                    let pending = task.clone();
                    let sender = tx.clone();
                    let handle = handle.clone();
                    tokio::spawn(async move {
                        tokio::select! {
                            _ = sender.closed() => {},
                            Ok(_) = handle.wait() => {
                                let Ok(Some(update)) = pending.update(&sender).await else {return};
                                if let Some(d)=&linked{d.result(session,pending.entry.data["character"].as_str().unwrap_or(""),&update);}
                                tracing::info!(status=?update["status"], "Unity task finished");
                            }
                        }
                    });
                }
                return Ok(true);
            }
            "get_task_status" => match self.saved(&request, session) {
                Some(entry) => entry.read(),
                None => error(None, "missing_task", "Task not found"),
            },
            "action_receipt" if self.player == Some(session) => match self.saved(&request, session)
            {
                Some(entry) => entry
                    .acknowledge(session, &request)
                    .unwrap_or_else(|code| error(None, code, "Action receipt not accepted")),
                None => error(None, "missing_task", "Task not found"),
            },
            _ => error(None, "unknown_action", "Unsupported Unity action"),
        };
        let kind = frame["type"].as_str().unwrap_or_default().to_owned();
        tx.send(frame).await.map_err(io::Error::other)?;
        tracing::info!(%session, %kind, "Unity response queued");
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cappie_finish_blush_preserves_accessories_and_deferred_motion() {
        let ctx = json!({"world_state": "Posture: standing.\nFace/Eye controls v4\nface_params: \"VeryShy\" \"ClearBlush\" \"GlassesOn\""});
        let scene = cappie::player_scene(&ctx);
        let cleanup = BlushCleanup::from_scene(Some(&scene));
        let mut lines = json!([{"text":"好，等我一下。","face_params":["VeryShy"],
            "clothes":["SchoolClothes, white"],"animations":["Mita FingersGesture"]}]);
        defer_outfit_motion(&mut lines);
        cleanup.apply(&mut lines);
        assert_eq!(
            lines[1],
            json!({"text":"","face_params":["ClearBlush"],"animations":["Mita FingersGesture"]})
        );
        assert_eq!(lines.as_array().unwrap().len(), 2);
        let glasses = json!([{"text":"戴上啦。","face_params":["GlassesOn"]}]);
        let mut intact = glasses.clone();
        cleanup.apply(&mut intact);
        assert_eq!(intact, glasses);
        let partial =
            json!({"world_state":"Posture: standing.\nface_params: \"HappyBlush\" \"Shy\""});
        let unsupported = cappie::player_scene(&partial);
        assert!(
            !unsupported
                .capabilities
                .iter()
                .any(|t| t.starts_with("[[blush"))
        );
    }

    #[test]
    fn cappie_outfit_then_wave_waits_for_the_first_subtitle() {
        let wave = cappie::WAVE.clip();
        let mut segments = json!([{"text":"好呀！","clothes":["CatMelody"],"animations":[wave]}]);
        let expected = json!([
            {"text":"好呀！","clothes":["CatMelody"]},
            {"text":"","animations":[wave]}
        ]);
        for _ in 0..2 {
            defer_outfit_motion(&mut segments);
            assert_eq!(segments, expected);
        }
        for mut ordinary in [
            json!([{"text":"你好","animations":[wave,cappie::CLAP.clip()]}]),
            json!([{"text":"嗨","animations":[wave]}]),
            json!([{"text":"好呀","clothes":["base"]}]),
        ] {
            let original = ordinary.clone();
            defer_outfit_motion(&mut ordinary);
            assert_eq!(ordinary, original);
        }
    }

    #[test]
    fn wave_is_scoped_to_explicit_cappie_player_turns() {
        let request = |character: &str, kind: &str, text: &str| {
            json!({
                "character":character, "type":kind, "data":{"message":text}
            })
        };
        let forced = |req: Value| {
            let scene = native_turn(&req)?;
            let order = cappie::direct(req["data"]["message"].as_str()?, &scene)?;
            cappie::available(CharacterId::Cappie, Some(&scene))
                .into_iter()
                .find(|g| {
                    order
                        .segment
                        .animations
                        .first()
                        .is_some_and(|s| s == g.clip())
                })
        };
        for input in [" /动作 4 ", "/动作4", "/动作挥手！"] {
            assert_eq!(
                forced(request("Cappie", "answer", input)),
                Some(cappie::WAVE)
            );
        }
        assert_eq!(
            forced(request("Cappie", "answer", "/动作 拍手")),
            Some(cappie::CLAP)
        );
        assert_eq!(
            forced(request("Cappie", "answer", "/动作开心跳")),
            Some(cappie::JUMP)
        );
        for input in ["4", "别挥挥手", "/动作 4; jump", "卡皮，挥挥手"] {
            assert_eq!(forced(request("Cappie", "answer", input)), None);
        }
        assert_eq!(forced(request("Kind", "answer", "/动作 4")), None);
        assert_eq!(forced(request("Cappie", "react", "/动作 4")), None);
    }
}
