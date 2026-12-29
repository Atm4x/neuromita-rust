//! Only the original producer may publish a control. Duplicate requests and
//! status polls read non-executable snapshots, including across a short TCP
//! reconnect from the same verified Native game instance.
use super::{
    ApiBindings, CharacterId, Value, actor_of, error, json,
    receipts::{Scene, Trail},
};
use crate::timeline::selection::{TimelineAdmission, TimelineSelection};
use ring::digest::{Context, SHA256, digest};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use uuid::Uuid;

const KEEP: Duration = Duration::from_secs(10 * 60);
const RECENT: usize = 256;
const TOMBSTONES: usize = 4096;

// Only digests are kept for identity. Stream canonical JSON from the parsed
// map so a camera request doesn't allocate another full base64 frame.
type Digest = [u8; 32];
struct Fingerprint(Context);
impl io::Write for Fingerprint {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn content(request: &Value) -> Digest {
    let mut h = Fingerprint(Context::new(&SHA256));
    for (key, value) in request.as_object().into_iter().flatten() {
        if !matches!(key.as_str(), "session_id" | "client_role") {
            serde_json::to_writer(&mut h, &(key, value)).expect("infallible JSON digest");
        }
    }
    h.0.finish().as_ref().try_into().expect("sha256")
}
fn key(id: &Value) -> Result<Option<Digest>, &'static str> {
    match id {
        Value::Null => Ok(None),
        Value::String(v) if v.trim().is_empty() => Ok(None),
        Value::String(s) if s.len() > 256 => Err("invalid_req_id"),
        Value::String(_) | Value::Number(_) => Ok(Some(
            digest(&SHA256, id.to_string().as_bytes())
                .as_ref()
                .try_into()
                .expect("sha256"),
        )),
        _ => Err("invalid_req_id"),
    }
}

#[derive(Clone)]
pub(super) struct Fence {
    selection: watch::Receiver<TimelineSelection>,
    epochs: watch::Receiver<u64>,
    admission: TimelineAdmission,
}
impl Fence {
    pub(super) fn capture(api: &ApiBindings, actor: CharacterId) -> Result<Self, &'static str> {
        let timeline = api.timeline.lock().map_err(|_| "timeline_busy")?;
        let admission = timeline
            .admission(actor, timeline.selection())
            .map_err(|_| "timeline_changed")?;
        Ok(Self {
            selection: timeline.observe_selection(),
            epochs: timeline.observe_context_epoch(actor),
            admission,
        })
    }
    fn current(&self) -> bool {
        *self.selection.borrow() == self.admission.selection
            && *self.epochs.borrow() == self.admission.context_epoch
    }
}

#[derive(Default)]
struct Recent {
    tasks: VecDeque<Arc<Entry>>,
    retired: VecDeque<(Uuid, Digest)>,
}
#[derive(Default, Clone)]
pub(in crate::game_link) struct Cache(Arc<Mutex<Recent>>);
impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NativeReceipts")
    }
}

pub(super) struct Entry {
    pub(super) uid: Uuid,
    pub(super) data: Value,
    pub(super) trail: Trail,
    pub(super) actor: CharacterId,
    pub(super) connection: Uuid,
    pub(super) peer: Uuid,
    fence: Fence,
    key: Option<Digest>,
    fingerprint: Digest,
    born: Instant,
    // The cache never retains live handles, permits, image bytes, or a path
    // to an audio file. Final replies are stored as plain text only.
    finished: Mutex<Option<Value>>,
    detached: std::sync::atomic::AtomicBool,
    closed: tokio::sync::Notify,
}

pub(super) enum Admission {
    First(Arc<Entry>),
    Existing(Arc<Entry>),
}

pub(super) struct Owner<'a> {
    pub(super) peer: Uuid,
    pub(super) connection: Uuid,
    pub(super) actor: CharacterId,
    pub(super) panel: Option<&'a Arc<crate::panel::Hub>>,
    pub(super) fence: Fence,
}

impl Cache {
    pub(super) fn begin(
        &self,
        owner: Owner<'_>,
        request: &Value,
        before: Scene,
    ) -> Result<Admission, &'static str> {
        let id = key(&request["req_id"])?;
        let fingerprint = content(request);
        let mut recent = self.0.lock().map_err(|_| "receipt_unavailable")?;
        if let Some(id) = id {
            if recent.retired.contains(&(owner.peer, id)) {
                return Err("request_retired");
            }
            if let Some(old) = recent
                .tasks
                .iter()
                .find(|e| e.peer == owner.peer && e.key == Some(id))
            {
                if old.actor != owner.actor || old.fingerprint != fingerprint {
                    return Err("request_conflict");
                }
                if !old.current() || old.fence.admission != owner.fence.admission {
                    return Err("request_retired");
                }
                tracing::info!(task_uid=%old.uid,actor=%old.actor,reconnected=owner.connection!=old.connection,"Native replay read only");
                return Ok(Admission::Existing(old.clone()));
            }
        }
        // An expired but still running entry must not evict every newer
        // result. Release expired replies first, then one completed slot
        // when the bounded cache is full. Never discard a running task.
        while let Some(index) = recent
            .tasks
            .iter()
            .position(|v| v.born.elapsed() > KEEP && v.complete())
            .or_else(|| {
                (recent.tasks.len() >= RECENT)
                    .then(|| recent.tasks.iter().position(|v| v.complete()))
                    .flatten()
            })
        {
            let old = recent.tasks.remove(index).expect("known position");
            if let Some(key) = old.key {
                if recent.retired.len() >= TOMBSTONES {
                    recent.retired.pop_front();
                }
                recent.retired.push_back((old.peer, key));
            }
        }
        if recent.tasks.len() >= RECENT {
            return Err("receipt_capacity");
        }
        let uid = Uuid::new_v4();
        let Owner {
            actor,
            connection,
            peer,
            panel,
            fence,
        } = owner;
        let entry = Arc::new(Entry {
            uid,
            actor,
            connection,
            peer,
            fence,
            key: id,
            fingerprint,
            born: Instant::now(),
            data: json!({"character":request["character"],"event_type":request["type"],"req_id":request["req_id"]}),
            trail: Trail::new(uid, actor, connection, panel, before),
            finished: Mutex::default(),
            detached: Default::default(),
            closed: Default::default(),
        });
        tracing::info!(task_uid=%uid, %actor, %connection, branch=%entry.fence.admission.selection.branch_id.0,
            generation=entry.fence.admission.selection.generation,req_tag=?id.map(|k|u64::from_be_bytes(k[..8].try_into().unwrap())), "Native request admitted");
        recent.tasks.push_back(entry.clone());
        Ok(Admission::First(entry))
    }
    pub(super) fn find(&self, peer: Uuid, uid: Uuid) -> Option<Arc<Entry>> {
        self.0
            .lock()
            .ok()?
            .tasks
            .iter()
            .find(|e| e.peer == peer && e.uid == uid && e.current())
            .cloned()
    }
}

fn strip_effects(body: &mut Value) {
    if let Some(result) = body["result"].as_object_mut() {
        // Allow-list instead of trying to enumerate all present and future
        // side effects (including camera, outfits, auto-replies and sounds).
        let text = result
            .get("response")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let protocol = result.get("response_protocol_version").cloned();
        result.clear();
        if let Some(version) = protocol {
            result.insert("response_protocol_version".into(), version);
            let segments = if text.is_empty() {
                json!([])
            } else {
                json!([{"text":text}])
            };
            result.insert("segments".into(), segments);
            result.insert("response".into(), text.into());
            result.insert("audio_path".into(), json!(""));
            result.insert("voiceover_path".into(), json!(""));
            result.insert("silero_connected".into(), false.into());
        }
    }
}
impl Entry {
    pub(super) fn current(&self) -> bool {
        self.born.elapsed() <= KEEP && self.fence.current()
    }
    pub(super) fn complete(&self) -> bool {
        self.finished.lock().expect("receipt").is_some()
    }

    /// A replay from an earlier socket may still return the original text.
    /// Its effects are never evidence for a different live conversation.
    pub(super) fn can_inform(&self, next: &Entry) -> bool {
        self.connection == next.connection
            && self.peer == next.peer
            && self.actor == next.actor
            && !self.detached.load(std::sync::atomic::Ordering::Acquire)
            && self.current()
            && next.current()
            && self.complete()
            && self.trail.feedback_reaches(&next.trail)
    }
    pub(super) fn successful(&self) -> bool {
        self.finished
            .lock()
            .expect("receipt")
            .as_ref()
            .is_some_and(|body| body["status"] == "SUCCESS")
            && self.trail.console_succeeded()
    }
    fn minimal(&self, status: &str) -> Value {
        json!({"uid":self.uid,"type":if self.data["event_type"]=="idle_timeout" {"idle"}else{"chat"},
             "data":self.data,"status":status,"revision":1,"created_at":super::now()-self.born.elapsed().as_secs_f64(),
             "updated_at":super::now(),"result":{},"error":null})
    }

    // This is also the fence between teardown and the asynchronous producer.
    // Prepare paired offers only while the current connection owns delivery.
    pub(super) fn publish<T>(
        &self,
        mut body: Value,
        decorate: impl FnOnce(&mut Value),
        enqueue: impl FnOnce(Value) -> T,
    ) -> Option<T> {
        let mut saved = self.finished.lock().expect("receipt");
        if saved.is_some() || self.detached.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        if !self.current() {
            body = self.minimal("CANCELLED");
        }
        if body["status"] != "PENDING" {
            if body["status"] == "SUCCESS" {
                decorate(&mut body["result"]);
                self.trail.controls(&body["result"]["segments"]);
            }
            let mut plain = body.clone();
            strip_effects(&mut plain);
            *saved = Some(plain);
            self.trail.decorate(&mut body);
        }
        // Use a previously reserved channel slot. Never await while holding
        // this lock, and never expose SUCCESS to polls ahead of the original.
        Some(enqueue(body))
    }

    pub(super) fn detach(&self) {
        self.detached
            .store(true, std::sync::atomic::Ordering::Release);
    }
    pub(super) async fn wait_detached(&self) {
        if self.detached.load(std::sync::atomic::Ordering::Acquire) && !self.complete() {
            let _ = tokio::time::timeout(Duration::from_secs(7), self.closed.notified()).await;
        }
    }

    pub(super) fn disconnect(&self, accepted: Option<&str>) {
        let mut state = self.finished.lock().expect("receipt");
        if state.is_some() {
            return;
        }
        let mut body = self.minimal("CANCELLED");
        if let Some(text) = accepted
            && self.current()
        {
            body["status"] = json!("SUCCESS");
            body["result"] = json!({"response_protocol_version":crate::generation::RESPONSE_PROTOCOL_VERSION,
                "response":text,"segments":[{"text":text}],"voiceover_path":"","audio_path":"","silero_connected":false});
        }
        *state = Some(body);
        self.closed.notify_one();
    }

    pub(super) fn recent_offer(&self, text: &str) -> Option<i64> {
        self.with_reply(|line| super::lead::reply_to_offer(text, line))
    }

    pub(super) fn with_reply<T>(&self, check: impl FnOnce(&str) -> Option<T>) -> Option<T> {
        if !self.current() {
            return None;
        }
        let finished = self.finished.lock().expect("receipt");
        let frame = finished.as_ref()?;
        if frame["status"] != "SUCCESS" {
            return None;
        }
        check(frame["result"]["response"].as_str()?)
    }

    pub(super) fn read(&self) -> Value {
        if !self.current() {
            return error(None, "request_retired", "Task is no longer available");
        }
        let mut body = self
            .finished
            .lock()
            .expect("receipt")
            .clone()
            .unwrap_or_else(|| self.minimal("PENDING"));
        if !self.current() {
            return error(None, "request_retired", "Task is no longer available");
        }
        self.trail.decorate(&mut body);
        body["replayed"] = true.into();
        body
    }

    pub(super) fn repeat(&self) -> Value {
        let body = self.read();
        if body["status"].is_null() {
            return body;
        }
        json!({"type":"task_update","uid":self.uid,"status":body["status"],"body":body})
    }

    pub(super) fn acknowledge(&self, connection: Uuid, req: &Value) -> Result<Value, &'static str> {
        if !self.current()
            || self.detached.load(std::sync::atomic::Ordering::Acquire)
            || self.connection != connection
            || !self.complete()
            || actor_of(req) != Some(self.actor)
            || req["task_uid"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                != Some(self.uid)
            || req["req_id"] != self.data["req_id"]
            || req["session_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                != Some(connection)
        {
            return Err("wrong_action_owner");
        }
        let id = req["action_id"]
            .as_str()
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or("bad_action_id")?;
        let phase = self
            .trail
            .acknowledge(id, req["phase"].as_str().unwrap_or(""))?;
        Ok(
            json!({"type":"action_receipt_ack","ok":true,"task_uid":self.uid,"action_id":id,"phase":phase}),
        )
    }
}

#[cfg(test)]
mod tests;
