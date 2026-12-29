//! Authenticated local desktop presenter on the existing loopback game link.
//! No search path provided by a peer is ever read. Preset changes carry only
//! the local revision. Provider credentials do not cross this wire.
mod activity;
pub mod combo;
pub mod model;
mod operations;
pub mod presets;
#[cfg(windows)]
pub mod preview;
#[cfg(feature = "sqlite-system")]
pub mod recall;
pub mod roles;
#[cfg(test)]
mod roster_tests;
pub mod speech;

// The reference game treats an interpreter under its own tree as an active
// backend. Resolve both the interpreter and its assets from the Rust install,
// independently of the settings path or the presence of another application.
fn private_runtime(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = exe.parent()?;
    let base = if dir.file_name()? == "Core" {
        dir.parent()?.parent()?
    } else {
        // Standalone cargo build, <workspace>/<repo>/target/<profile>.
        dir.parent()?.parent()?.parent()?
    };
    Some(base.join("Rust-Model-Python312"))
}

fn model_python() -> Option<std::path::PathBuf> {
    let file = private_runtime(&std::env::current_exe().ok()?)?.join("python.exe");
    file.is_file().then_some(file)
}

fn local_models() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| "无法定位 Rust 程序目录")?;
    let runtime = private_runtime(&exe).ok_or("无法定位本机推理目录")?;
    // Missing optional weights must not block chat or system speech.
    Ok(runtime.join("Resources"))
}

#[test]
fn inference_assets_do_not_follow_the_reference_game() {
    use std::path::Path;
    for exe in [
        "F/work/Cappie-Native/Core/CappieBackend.exe",
        "F/work/repo/target/release/neuromita.exe",
    ] {
        assert_eq!(
            private_runtime(Path::new(exe)).as_deref(),
            Some(Path::new("F/work/Rust-Model-Python312"))
        );
    }
    assert!(private_runtime(Path::new("backend.exe")).is_none());
}
pub(crate) use operations::settings;
mod lens;
pub use crate::generation::cappie::desktop::{reference, reference_for};
pub(crate) use lens::Trace;

use crate::{
    character::CharacterId,
    generation::{
        cappie::desktop,
        openai::{NativeVision, OpenAiTemplate},
    },
    runtime::ApiBindings,
};
use model::{Lens, Options, Query, Reply, Scene, Snapshot, Turn, epoch_ms};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

struct Pending {
    sync: bool,
    instance: Option<i32>,
    actor: Option<CharacterId>,
    reply: oneshot::Sender<Reply>,
}

struct Player {
    instance: Option<i32>,
    session: Uuid,
    sender: mpsc::Sender<Value>,
    pending: BTreeMap<String, Pending>,
    seen: Option<Instant>,
}

pub struct Hub {
    speech: std::sync::OnceLock<Arc<speech::Speech>>,
    #[cfg(feature = "sqlite-system")]
    recall: std::sync::OnceLock<Arc<recall::Recall>>,
    secret: Uuid,
    path: PathBuf,
    inner: Mutex<Desk>,
    remote: Arc<tokio::sync::RwLock<()>>,
    saving: tokio::sync::Mutex<()>,
    charging: tokio::sync::Mutex<()>,
}
impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DesktopHub")
    }
}
struct Desk {
    chat: OpenAiTemplate,
    route: NativeVision,
    player: Option<Player>,
    snapshot: Snapshot,
    lens: Lens,
    subscription: Option<Instant>,
    preview_epoch: u64,
    revision: u64,
}

impl Desk {
    fn changed(&mut self) {
        self.snapshot.seq = self.snapshot.seq.wrapping_add(1).max(1)
    }
    fn note(&mut self, text: impl Into<String>) {
        self.snapshot
            .diagnostics
            .push(format!("{}|{}", epoch_ms(), text.into()));
        if self.snapshot.diagnostics.len() > 48 {
            self.snapshot.diagnostics.remove(0);
        }
        self.changed();
    }
    fn turn(&mut self, actor: Option<CharacterId>, who: &str, body: &str, player: bool) {
        if body.trim().is_empty() {
            return;
        }
        self.snapshot.chat.push(Turn {
            actor,
            who: who.to_owned(),
            body: body.trim().chars().take(1600).collect(),
            player,
            time: epoch_ms(),
        });
        if self
            .snapshot
            .chat
            .iter()
            .filter(|m| m.actor == actor)
            .count()
            > 64
            && let Some(first) = self.snapshot.chat.iter().position(|m| m.actor == actor)
        {
            self.snapshot.chat.remove(first);
        }
        self.changed();
    }
    fn owner(&self, session: Uuid) -> bool {
        self.player.as_ref().is_some_and(|p| p.session == session)
    }
}

impl Hub {
    pub fn open(
        secret: Uuid,
        path: PathBuf,
        chat: OpenAiTemplate,
        route: NativeVision,
    ) -> Result<Arc<Self>, String> {
        Self::open_desktop(secret, path, chat, route, None)
    }
    pub fn open_desktop(
        secret: Uuid,
        path: PathBuf,
        chat: OpenAiTemplate,
        route: NativeVision,
        preset_revision: Option<Uuid>,
    ) -> Result<Arc<Self>, String> {
        if secret.is_nil() || !path.is_absolute() {
            return Err("面板实例配置不完整。".into());
        }
        let mode = match route {
            NativeVision::Off => "off",
            NativeVision::Dialogue => "deepseek",
            NativeVision::Describe(_) => "gemini",
        };
        let mut options: Options = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data)
                .map_err(|_| format!("面板设置文件无法读取，请检查 {}。", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Options::default(),
            Err(_) => return Err("无法读取面板设置。".into()),
        };
        options.validate()?;
        if mode == "off" {
            options.camera = false;
            options.continuous = false
        }
        if mode == "deepseek" {
            options.direct = true
        }
        let mut inner = Desk {
            player: None,
            snapshot: Snapshot {
                model: chat.model().to_string(),
                preset_revision,
                vision: mode.into(),
                scene: reference(),
                options,
                detail: "后端已就绪，等待进入游戏。".into(),
                ..Default::default()
            },
            chat,
            route,
            lens: Lens::default(),
            subscription: None,
            preview_epoch: 0,
            revision: 1,
        };
        inner.note("桌面面板就绪");
        Ok(Arc::new(Self {
            #[cfg(feature = "sqlite-system")]
            recall: std::sync::OnceLock::new(),
            speech: std::sync::OnceLock::new(),
            secret,
            path,
            inner: Mutex::new(inner),
            remote: Arc::new(tokio::sync::RwLock::new(())),
            saving: tokio::sync::Mutex::new(()),
            charging: tokio::sync::Mutex::new(()),
        }))
    }
    fn lock(&self) -> MutexGuard<'_, Desk> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Mark an isolated desktop session before any services are configured.
    pub fn enable_trial(&self) -> Result<(), String> {
        #[cfg(feature = "sqlite-system")]
        if self.recall.get().is_some() {
            return Err("检索已经初始化，不能切换存档。".into());
        }
        let mut desk = self.lock();
        desk.snapshot.trial = true;
        desk.snapshot.detail = "独立测试档 · 已隔离正式记忆与旧档案。".into();
        Ok(())
    }
    pub(crate) fn options(&self) -> Options {
        self.lock().snapshot.options.clone()
    }
    #[cfg(windows)]
    pub(crate) fn uses_native_preview(&self) -> bool {
        self.lock().snapshot.preset_revision.is_some()
    }
    #[cfg(windows)]
    pub(crate) fn native_camera_revision(&self, actor: CharacterId) -> Option<u64> {
        let d = self.lock();
        let s = &d.snapshot;
        // Only the packaged game and its selected preset pair use the F
        // mapping. Other socket clients retain the existing two-turn protocol.
        (s.preset_revision.is_some()
            && s.connected
            && s.scene.actor == Some(actor)
            && s.options.on_demand
            && s.options.camera)
            .then_some(d.revision)
    }
    /// Keep idle shutdown from interrupting a queued phone/PC turn.
    pub(crate) fn remote_turn(&self) -> Option<tokio::sync::OwnedRwLockReadGuard<()>> {
        self.remote.clone().try_read_owned().ok()
    }
    pub(crate) fn idle(&self) -> bool {
        let d = self.lock();
        d.player.is_none()
            && d.snapshot
                .activity
                .values()
                .all(|a| a.requests_in_flight == 0)
            && self.remote.try_write().is_ok()
            && self.charging.try_lock().is_ok()
    }
    pub(crate) fn attach(&self, session: Uuid, sender: mpsc::Sender<Value>) {
        let mut desk = self.lock();
        if desk.owner(session) {
            return;
        }
        desk.lens = Lens::default();
        desk.subscription = None;
        desk.player = Some(Player {
            instance: None,
            session,
            sender,
            pending: Default::default(),
            seen: None,
        });
        desk.snapshot.pinned = None;
        desk.snapshot.primary = None;
        desk.snapshot.actors.clear();
        desk.snapshot.connected = true;
        desk.snapshot.controls = false;
        desk.snapshot.scene = reference();
        desk.snapshot.detail = "已连接游戏，正在等待场景。".into();
        desk.note("Native 客户端已连接");
    }
    pub(crate) fn detach(&self, session: Uuid) {
        let mut desk = self.lock();
        if desk.owner(session) {
            desk.player = None;
            desk.snapshot.scene = reference();
            desk.snapshot.pinned = None;
            desk.snapshot.primary = None;
            desk.snapshot.actors.clear();
            desk.snapshot.connected = false;
            desk.snapshot.controls = false;
            desk.snapshot.detail = "游戏已断开，已清除场景与预览。".into();
            desk.lens = Lens::default();
            desk.subscription = None;
            desk.note("游戏断开，未完成的操作已取消");
        }
    }
    pub(crate) fn capture(&self, session: Uuid, req: &Value, appearance: bool) {
        if req["type"] != "answer" || !self.lock().owner(session) {
            return;
        }
        let who = req["character"].as_str().and_then(CharacterId::native);
        let scene = desktop::connected(who, &req["context"], appearance);
        let mut desk = self.lock();
        if !desk.owner(session) {
            return;
        }
        if who.is_some() && (desk.snapshot.pinned.is_none() || desk.snapshot.pinned == who) {
            let verified = who == desk.snapshot.scene.actor
                && desk.player.as_ref().is_some_and(|p| p.instance.is_some());
            desk.scene(scene, verified);
        }
        if let Some(text) = req["data"]["message"].as_str() {
            desk.turn(
                who.or_else(|| {
                    CharacterId::parse(req["character"].as_str()?)
                        .filter(|a| *a == CharacterId::GameMaster)
                }),
                "我",
                text,
                true,
            );
        }
    }
    /// Action evidence is operational data, not character dialogue or history.
    pub(crate) fn action_progress(
        &self,
        session: Uuid,
        actor: CharacterId,
        action: &str,
        phase: &str,
    ) {
        let mut desk = self.lock();
        if desk.owner(session) {
            desk.note(format!("{} · {} · {}", model::label(actor), action, phase));
        }
    }

    pub(crate) fn result(&self, session: Uuid, actor: &str, frame: &Value) {
        let mut desk = self.lock();
        if !desk.owner(session) {
            return;
        }
        let update = if frame["type"] == "task_update" {
            &frame["body"]
        } else {
            frame
        };
        let status = update["status"].as_str().unwrap_or("");
        let who = CharacterId::native(actor).or_else(|| CharacterId::parse(actor));
        if status == "SUCCESS" {
            let result = &update["result"];
            if let Some(text) = result["response"].as_str() {
                desk.turn(who, who.map(model::label).unwrap_or("米塔"), text, false);
            }
            let cues = result["segments"].as_array().map_or(0, |s| {
                s.iter()
                    .filter(|item| {
                        [
                            "animations",
                            "emotions",
                            "interactions",
                            "face_params",
                            "clothes",
                            "commands",
                        ]
                        .iter()
                        .any(|k| item[*k].as_array().is_some_and(|l| !l.is_empty()))
                    })
                    .count()
            });
            if cues > 0 {
                desk.note(format!("已向游戏发送 {cues} 段控制内容"));
            }
        } else if !status.is_empty() && status != "PENDING" {
            let reason = match status {
                "FAILED_ON_GENERATION" => "对话服务未能生成回复。请检查网络和当前模型预设。",
                "ABORTED" => "游戏请求未被处理。请核对角色与当前场景。",
                "CANCELLED" => "本轮已取消。",
                _ => "本轮未完成。",
            };
            desk.note(reason);
            if matches!(update["type"].as_str(), Some("chat")) {
                desk.turn(who, "系统", reason, false);
            }
        }
    }
    pub(crate) fn receipt(&self, session: Uuid, req: &Value, appearance: bool) {
        let Some(id) = req["id"].as_str() else { return };
        let mut desk = self.lock();
        if !desk.owner(session) {
            return;
        }
        let Some(ticket) = desk.player.as_mut().and_then(|p| p.pending.remove(id)) else {
            return;
        };
        let actor = req["character"].as_str().and_then(CharacterId::native);
        let sync = ticket.sync;
        let ok = req["ok"] == true;
        let instance = req["instance"]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .filter(|n| *n != 0);
        let mut actors = Vec::new();
        for value in req["actors"].as_array().into_iter().flatten().take(16) {
            if let Some(id) = value.as_str().and_then(CharacterId::native)
                && !actors.contains(&id)
            {
                actors.push(id);
            }
        }
        let scene_present = req["scene"]["world_state"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty());
        let primary = req["primary"].as_str().and_then(CharacterId::native);
        let expected = if sync && ticket.actor.is_none() {
            primary
        } else {
            ticket.actor
        };
        if ok
            && (actor.is_none_or(|id| !actors.contains(&id))
                || instance.is_none()
                || actor != expected
                || (sync && !scene_present)
                || (!sync && (instance != ticket.instance || actor != desk.snapshot.scene.actor)))
        {
            desk.scene(reference(), false);
            desk.snapshot.detail = "游戏回执与目标不一致。请同步角色后再操作。".into();
            let _ = ticket.reply.send(Reply::err(&desk.snapshot.detail));
            return;
        }
        let text = req["detail"]
            .as_str()
            .unwrap_or(if ok {
                if sync {
                    "已同步当前场景。"
                } else {
                    "已交给游戏。"
                }
            } else {
                "游戏未接受操作。"
            })
            .chars()
            .take(200)
            .collect::<String>();
        if sync || !ok {
            desk.snapshot.actors = actors;
            desk.snapshot.primary = primary;
        }
        if ok && sync {
            desk.snapshot.pinned = ticket.actor;
            if desk.player.as_ref().is_some_and(|p| p.instance != instance) {
                desk.lens = Lens::default();
                desk.subscription = None;
            }
            if let Some(p) = desk.player.as_mut() {
                p.instance = instance;
            }
            desk.scene(desktop::connected(actor, &req["scene"], appearance), true);
        } else if !ok && (sync || actor != desk.snapshot.scene.actor || instance != ticket.instance)
        {
            desk.scene(reference(), false);
            desk.snapshot.detail = text.clone();
        }
        let _ = ticket.reply.send(if ok {
            Reply::ok(text)
        } else {
            Reply::err(text)
        });
    }
    async fn player(&self, kind: &str, target: Option<CharacterId>, text: &str) -> Reply {
        let id = Uuid::new_v4().simple().to_string();
        let (tx, rx) = oneshot::channel();
        let sync = kind != "submit";
        let session = {
            let mut d = self.lock();
            let pin = if kind == "target" {
                target
            } else {
                d.snapshot.pinned
            };
            let actor = if sync { pin } else { target };
            if kind == "target"
                && target.is_some_and(|t| !t.in_native_scene() || !d.snapshot.actors.contains(&t))
            {
                return Reply::err("请先同步游戏，只能选择当前在场的角色。");
            }
            if !sync
                && (!d.snapshot.controls
                    || actor != d.snapshot.scene.actor
                    || actor.is_none()
                    || pin.is_some() && pin != actor
                    || d.player
                        .as_ref()
                        .and_then(|p| p.seen)
                        .is_none_or(|t| t.elapsed() > Duration::from_secs(25)))
            {
                return Reply::err("请先同步当前角色，再发送。");
            }
            let Some(player) = d.player.as_mut() else {
                return Reply::err("还没有连接游戏。");
            };
            if !player.pending.is_empty() {
                return Reply::err("上一项游戏操作还在等待回执。");
            }
            let instance = player.instance;
            if !sync && instance.is_none() {
                return Reply::err("请先同步角色实例。");
            }
            let session = player.session;
            let packet = json!({"type":"cappie_panel","session":session,"id":id,"kind":if sync{"scene"}else{"submit"},"character":actor.map(CharacterId::wire),"pinned":pin.is_some(),"instance":instance,"text":text});
            if player.sender.try_send(packet).is_err() {
                return Reply::err("游戏连接繁忙。");
            }
            player.pending.insert(
                id.clone(),
                Pending {
                    actor,
                    instance,
                    sync,
                    reply: tx,
                },
            );
            session
        };
        match tokio::time::timeout(Duration::from_secs(4), rx).await {
            Ok(Ok(response)) => response,
            _ => {
                let mut d = self.lock();
                if let Some(p) = d.player.as_mut().filter(|p| p.session == session) {
                    p.pending.remove(&id);
                }
                if sync && d.owner(session) {
                    d.scene(reference(), false);
                    d.snapshot.detail = "场景同步超时，检查游戏暂停状态。".into();
                    d.changed();
                }
                Reply::err("未收到游戏回执，本次操作不会自动重发。")
            }
        }
    }
}
impl Desk {
    fn scene(&mut self, scene: Scene, controls: bool) {
        if self.snapshot.scene.actor != scene.actor {
            self.lens = Lens::default();
            self.subscription = None;
            if let Some(actor) = scene.actor {
                self.note(format!("当前角色 · {}", model::label(actor)));
            }
        } else if controls
            && self.snapshot.controls
            && self.snapshot.scene.wardrobe != scene.wardrobe
            && !scene.wardrobe.is_empty()
            && scene.wardrobe != "未回报"
        {
            self.note(format!("游戏回报服装 · {}", scene.wardrobe));
        }
        if controls
            && self.snapshot.controls
            && self.snapshot.scene.actor == scene.actor
            && self.snapshot.scene.pose != scene.pose
            && matches!(scene.pose.as_str(), "坐着" | "站着" | "躺着" | "睡着")
        {
            self.note(format!("游戏回报姿势 · {}", scene.pose));
        }
        self.snapshot.detail = if controls {
            "游戏已同步"
        } else {
            "等待进入场景"
        }
        .into();
        self.snapshot.controls = controls;
        self.snapshot.scene = scene;
        if let Some(player) = &mut self.player {
            if !controls {
                player.instance = None;
            }
            player.seen = Some(Instant::now());
        }
        self.changed();
    }
}
