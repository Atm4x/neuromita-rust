//! Connection-bound bridge to the shipped Native20 interaction controllers.
//! A shortcut or a model decision is a proposal. Only a successful turn can
//! publish a ticket. The Unity player still chooses the actual interaction.
use super::receipts::{Action, Phase, Trail};
use super::{Direct, GameRuntimeContext, Value, cappie};
use crate::character::CharacterId;
use crate::generation::cappie::social::{
    self, Choices, Decision, Intent,
    Interaction::{self, *},
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use uuid::Uuid;
pub(super) mod closet;
mod console;
pub(super) use console::ConsoleGrant;
#[cfg(test)]
mod tests;
mod wire;
use wire::{CHANGED, NOT_READY, Offer, Progress, Proof, STORAGE};

fn now() -> u64 {
    super::now() as u64
}

#[derive(Debug, Clone)]
pub struct NativeTransfer {
    root: Arc<Path>,
    busy: Arc<AtomicBool>,
    pub(super) cache: super::replay::Cache,
    clicks: Arc<Mutex<std::collections::VecDeque<Click>>>,
}

impl NativeTransfer {
    pub(in crate::game_link) fn directory(&self) -> &Path {
        &self.root
    }
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        if !dir.is_absolute()
            || dir.file_name().and_then(|s| s.to_str()) != Some("GameTransfer")
            || dir
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || dir.to_str().is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected an absolute local GameTransfer directory",
            ));
        }
        Ok(Self {
            root: dir.into(),
            busy: Arc::default(),
            cache: Default::default(),
            clicks: Default::default(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    Console,
    Closet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Click {
    peer: Uuid,
    channel: Channel,
    id: Uuid,
}

#[derive(Default)]
pub(super) struct Peer {
    transfer: Option<NativeTransfer>,
    link: Option<Arc<Mutex<Session>>>,
    instance: Uuid,
}

// The Native reaction consumes the menu ticket. Only retain evidence
// briefly to associate the next active animation with that accepted offer.
struct Accepted {
    actor: CharacterId,
    kind: Interaction,
    evidence: Action,
    at: std::time::Instant,
}

struct Session {
    automatic: std::collections::HashMap<CharacterId, Option<std::time::Instant>>,
    accepted: Option<Accepted>,
    transfer: NativeTransfer,
    initial: Option<String>,
    bound: Option<String>,
    focus: Option<CharacterId>,
    // The most recent lift issued to this peer. Its .done file must still
    // name this exact offer. Never treat it as permission for another lift.
    last_lift: Option<(CharacterId, String)>,
    pending: Option<Proposal>,
    offer: Option<Offer>,
    last: Option<String>,
}

struct Proposal {
    id: Uuid,
    automatic: bool,
}

impl Session {
    fn is_pending(&self, id: Uuid) -> bool {
        self.pending.as_ref().is_some_and(|p| p.id == id)
    }

    fn set_automatic(&mut self, actor: CharacterId, enabled: bool) {
        if enabled {
            self.automatic.entry(actor).or_default();
        } else {
            self.automatic.remove(&actor);
            if self.focus == Some(actor) && self.pending.as_ref().is_some_and(|p| p.automatic) {
                self.pending = None;
            }
        }
    }

    fn can_suggest(&self, actor: CharacterId) -> bool {
        self.pending.is_none()
            && self.offer.is_none()
            && self.accepted.is_none()
            && self
                .automatic
                .get(&actor)
                .is_some_and(|last| last.is_none_or(|at| at.elapsed() >= Duration::from_secs(90)))
    }

    fn publish(&mut self, offer: Offer, weak: Weak<Mutex<Session>>, source: &'static str) {
        self.accepted = None;
        let key = offer.id.clone();
        if offer.kind == Carry {
            self.last_lift = Some((offer.actor, key.clone()));
        }
        tracing::info!(action = offer.kind.label(), actor = %offer.actor, source, "Native invitation published");
        self.focus = Some(offer.actor);
        self.offer = Some(offer);
        tokio::spawn(async move {
            // Also enforce expiry for menu actions whose native version
            // checks the GUID but does not check the lower time bound.
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let Some(link) = weak.upgrade() else {
                    break;
                };
                let Ok(mut s) = link.lock() else {
                    break;
                };
                if s.offer.as_ref().is_none_or(|o| o.id != key) {
                    break;
                }
                if s.refresh().is_err() {
                    tracing::warn!("Native offer cleanup deferred");
                }
                if s.offer
                    .as_ref()
                    .is_none_or(|o| o.consumed && o.kind != Hold)
                {
                    break;
                }
            }
        });
    }

    fn bind(&mut self) -> Result<&str, &'static str> {
        let marker = wire::marker(&self.transfer.root).ok_or(NOT_READY)?;
        if Some(&marker) == self.initial.as_ref()
            || self.bound.as_ref().is_some_and(|old| old != &marker)
        {
            return Err(NOT_READY);
        }
        Ok(self.bound.get_or_insert(marker))
    }

    fn withdraw(&mut self) -> Result<(), &'static str> {
        if let (Some(s), Some(offer)) = (&self.bound, &self.offer) {
            offer
                .withdraw(&self.transfer.root, s, now())
                .map_err(|e| {
                    tracing::warn!(action = offer.kind.label(), code = ?e.raw_os_error(), "Native invitation withdrawal failed");
                    STORAGE
                })?;
            offer.report(if offer.consumed {
                Phase::Unconfirmed
            } else {
                Phase::Cancelled
            });
            tracing::info!(action = offer.kind.label(), "Native invitation withdrawn");
        }
        self.offer = None;
        Ok(())
    }

    fn cancel(&mut self) -> Result<bool, &'static str> {
        self.accepted = None;
        let changed = self.pending.take().is_some() || self.offer.is_some();
        self.withdraw()?;
        self.last = None;
        Ok(changed)
    }

    fn refresh(&mut self) -> Result<(), &'static str> {
        let (Some(s), Some(offer)) = (&self.bound, &mut self.offer) else {
            return Ok(());
        };
        let time = now();
        let progress = offer.progress(&self.transfer.root, s, time);
        let kind = offer.kind;
        let label = kind.label();
        match progress {
            Progress::Waiting if time < offer.expires => return Ok(()),
            Progress::Waiting => offer.report(Phase::Expired),
            Progress::Taken => offer.report(Phase::Received),
            Progress::Holding => offer.report(Phase::Started),
            Progress::Completed => offer.report(Phase::Completed),
            Progress::Released => offer.report(Phase::Released),
            Progress::Cancelled => offer.report(Phase::Cancelled),
            Progress::Rejected if offer.consumed => offer.report(Phase::Cancelled),
            Progress::Rejected => offer.report(Phase::Declined),
            Progress::Lost => offer.report(Phase::Unconfirmed),
        }
        let message = match progress {
            Progress::Waiting => "邀请已过期。",
            Progress::Taken | Progress::Holding => {
                if !offer.consumed {
                    tracing::info!(action = label, ?progress, "Native interaction acknowledged");
                    offer.consumed = true;
                }
                self.last = Some(if progress == Progress::Holding {
                    "正在牵手，按 E 可以松手。".into()
                } else {
                    format!("游戏已接收「{label}」，请看游戏内的操作提示。")
                });
                return Ok(());
            }
            Progress::Completed => "已收到游戏回执。",
            Progress::Released => "已经松手。",
            Progress::Rejected => "已拒绝。",
            Progress::Cancelled => "已取消。",
            Progress::Lost => "邀请已失效。",
        };
        tracing::info!(action = label, ?progress, "Native invitation closed");
        self.last = Some(format!("「{label}」{message}"));
        self.withdraw()
    }

    fn status(&mut self, actor: CharacterId) -> Result<String, &'static str> {
        self.bind()?;
        self.refresh()?;
        if self.focus.is_some_and(|a| a != actor) {
            return Ok("这位角色当前没有待选的邀请。".to_owned());
        }
        if self.pending.is_some() {
            return Ok("上一项邀请正在确认。".into());
        }
        if let Some(offer) = &self.offer
            && !offer.consumed
        {
            return Ok(format!(
                "「{}」已邀请，剩余约 {} 秒。{}",
                offer.kind.label(),
                offer.expires.saturating_sub(now()),
                offer.kind.hint()
            ));
        }
        Ok(self
            .last
            .clone()
            .unwrap_or_else(|| "互动连接已就绪，目前没有待选的许可。".into()))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // A matching file may arrive just before the socket closes.
        let _ = self.refresh();
        if self.withdraw().is_err() {
            tracing::warn!("Native invitation cleanup failed");
        }
        self.transfer.busy.store(false, Ordering::Release);
    }
}

pub(super) fn hug_choice(req: &Value) -> Option<bool> {
    if req["type"] != "react" {
        return None;
    }
    let reason = ["reason_content", "reason", "message"]
        .into_iter()
        .find_map(|key| req["data"][key].as_str())?;
    match reason.trim() {
        "Player action: accept the hug" => Some(true),
        "Player action: decline the hug" => Some(false),
        _ => None,
    }
}

impl Peer {
    pub fn cancelling(req: &Value) -> bool {
        let text = super::control_input(req).unwrap_or_default();
        cappie::halt(text)
            || matches!(
                social::intent(text),
                Some(Intent::Cancel | Intent::EndCurrent)
            )
    }

    pub fn new(transfer: Option<NativeTransfer>) -> Self {
        Self {
            transfer,
            link: None,
            instance: Uuid::new_v4(),
        }
    }

    pub fn end_peer(&mut self) {
        self.link = None;
        self.instance = Uuid::new_v4();
    }

    // Native console and closet IDs are distinct from create_task.req_id.
    // Keep only opaque click IDs across TCP reconnects, never active grants.
    fn first_click(&self, channel: Channel, id: Uuid) -> bool {
        let Some(transfer) = &self.transfer else {
            return false;
        };
        let Ok(mut clicks) = transfer.clicks.lock() else {
            return false;
        };
        let click = Click {
            peer: self.instance,
            channel,
            id,
        };
        if clicks.contains(&click) {
            return false;
        }
        if clicks.len() >= 1024 {
            clicks.pop_front();
        }
        clicks.push_back(click);
        true
    }

    // Compare the announced root with the launcher's trusted directory. The
    // packet's nm_session belongs to SleepRhythm, not to HeadPat/HandHold.
    pub fn hello(&mut self, req: &Value, ack: &mut Value) {
        let Some(t) = &self.transfer else {
            return;
        };
        if req["client_role"] == "launcher" {
            ack["native_interactions"] = true.into();
            ack["console_invites"] = true.into();
        }
        if req["client_role"] != "game" {
            self.link = None;
            return;
        }
        let expected = t.root.to_string_lossy();
        let canon = |s: &str| s.trim_end_matches(['/', '\\']).replace('\\', "/");
        if !req["nm_root"]
            .as_str()
            .is_some_and(|s| canon(s).eq_ignore_ascii_case(&canon(&expected)))
        {
            self.link = None;
            tracing::warn!("Native player handshake rejected: transfer root mismatch or missing");
            if req.get("nm_root").is_some() {
                ack["owns_player_input"] = false.into();
            }
            return;
        }
        if self.link.is_none() {
            if t.busy
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                .is_err()
            {
                tracing::warn!("Native player handshake rejected: another player is connected");
                ack["owns_player_input"] = false.into();
                return;
            }
            self.instance = req["nm_session"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .filter(|id| !id.is_nil())
                .unwrap_or_else(Uuid::new_v4);
            self.link = Some(Arc::new(Mutex::new(Session {
                automatic: Default::default(),
                accepted: None,
                transfer: t.clone(),
                initial: wire::marker(&t.root),
                bound: None,
                focus: None,
                last_lift: None,
                pending: None,
                offer: None,
                last: None,
            })));
        }
        ack["nm_root"] = Value::String(expected.into_owned());
        tracing::info!("Native interaction peer matched");
    }
    // Native's solo DateWalk overlays only worldPlayer. A carried actor
    // really crosses the seam with the player but keeps the resident world.
    // Resolve only this exact shape, after the actor is back on foot.
    pub(super) fn carried_companion(&self, req: &Value) -> Option<Value> {
        let ctx = &req["context"];
        let actor = super::actor_of(req)?;
        if req["type"] != "answer" || !cappie::outing::carried_nearby(ctx) {
            return None;
        }
        let s = self.link.as_ref()?.lock().ok()?;
        let (who, offer) = s.last_lift.as_ref()?;
        let peer = s.bound.as_deref()?;
        let root = &s.transfer.root;
        if *who != actor
            || s.focus != Some(actor)
            || wire::marker(root).as_deref() != Some(peer)
            || !wire::touch_receipt(root, peer, actor, Carry, offer)
            || wire::hands_for(root, peer, actor, now())?.mode != "walk"
        {
            return None;
        }
        let mut corrected = req.clone();
        corrected["context"]["worldMita"] = ctx["worldPlayer"].clone();
        corrected["context"]["outingHolding"] = false.into();
        if cappie::restricted(&corrected["context"]) {
            return None;
        }
        tracing::info!(%actor, venue=?ctx["worldPlayer"], "Verified nearby carried companion");
        Some(corrected)
    }

    pub fn revoke(&self, actor: CharacterId) {
        let Some(link) = &self.link else {
            return;
        };
        let Ok(mut s) = link.lock() else {
            return;
        };
        if s.focus.is_some_and(|a| a != actor) {
            return;
        }
        // A busy snapshot invalidates an unused proposal. A consumed Carry
        // still depends on its ticket, and the player ends it in the client.
        // Refresh first in case the receipt arrived between timer ticks.
        if let Err(reason) = s.refresh() {
            tracing::warn!(
                reason,
                "Could not refresh Native invitation during restriction"
            );
        }
        s.pending = None;
        if s.offer.as_ref().is_some_and(|offer| !offer.consumed) && s.withdraw().is_err() {
            tracing::warn!("Could not withdraw Native invitation");
        }
    }

    pub fn observe(&self, req: &Value) {
        let Some(link) = &self.link else {
            return;
        };
        let Ok(mut s) = link.lock() else {
            return;
        };
        let Some(actor) = super::actor_of(req) else {
            return;
        };
        let active = req["type"] == "answer"
            && req["context"]["world_state"].as_str().is_some_and(|state| {
                state.lines().any(|line| {
                    line.trim_start()
                        .starts_with("Exclusive sequence: 'hug' is active")
                })
            });
        if req["type"] == "answer"
            && let Some(pair) = s.accepted.take()
            && pair.actor == actor
            && s.focus == Some(actor)
            && pair.at.elapsed() <= Duration::from_secs(30)
            && active
            && s.bind().is_ok()
        {
            pair.evidence.advance(Phase::Started);
            s.last = Some(format!("游戏已开始「{}」互动。", pair.kind.label()));
            return;
        }
        if req["type"] == "answer" && s.focus.is_some_and(|a| a != actor) {
            // Don't remove the active avatar's hand or carry ticket when another
            // participant speaks. Only retire an unconsumed proposal.
            if s.refresh().is_ok() && !s.offer.as_ref().is_some_and(|o| o.consumed) {
                let _ = s.cancel();
            }
        } else if s.focus == Some(actor)
            && let Some(kind @ (Hug | Gaze)) = s.offer.as_ref().map(|offer| offer.kind)
        {
            // Native can complete a menu selection without sending a QTE
            // reaction. Both choices share one invitation id. Retire a stale
            // entry without writing a hugdeny for a future paired action.
            if s.refresh().is_err() || s.offer.is_none() {
                return;
            }
            if active {
                if let Some(old) = s.offer.take() {
                    old.report(Phase::Started);
                }
                s.last = Some(format!("游戏已开始「{}」互动。", kind.label()));
                tracing::info!(action = kind.label(), "Native paired sequence active");
                return;
            }
            if req["type"] == "answer"
                && req["context"]["world_state"].as_str().is_some_and(|state| {
                    state.contains("Primary action: free.")
                        && !state.contains("Hug state: an invitation is active")
                })
                && !cappie::restricted(&req["context"])
                && !Self::cancelling(req)
            {
                if let Some(old) = s.offer.take() {
                    old.report(Phase::Unconfirmed);
                }
                s.last = Some(format!("「{}」已不在待选菜单中。", kind.label()));
                tracing::info!(action = kind.label(), "Native invitation no longer active");
                return;
            }
            let Some(accepted) = hug_choice(req) else {
                return;
            };
            let result = if accepted {
                format!("已收到接受「{}」的回执。", kind.label())
            } else {
                format!("「{}」邀请已被拒绝。", kind.label())
            };
            if let Some(old) = s.offer.take() {
                if accepted {
                    old.report(Phase::Received);
                    s.accepted = old.evidence.map(|evidence| Accepted {
                        actor,
                        kind,
                        evidence,
                        at: std::time::Instant::now(),
                    });
                } else {
                    old.report(Phase::Declined);
                }
            }
            tracing::info!(result, "Native hug reply");
            s.last = Some(result);
        } else if req["type"] == "answer"
            && s.focus == Some(actor)
            && s.offer
                .as_ref()
                .is_some_and(|o| !o.consumed || o.kind == Hold)
            && s.refresh().is_err()
        {
            // A touch can finish between the last poll and the player's
            // follow-up. Leave failed cleanup to the existing poller.
            tracing::warn!("Native offer cleanup deferred at turn boundary");
        }
    }

    pub fn acknowledge(&self, req: &Value) -> bool {
        if req["type"] != "system_info_flush" {
            return false;
        }
        let Some(text) = req["data"]["message"].as_str() else {
            return false;
        };
        if text.len() > 180
            || !text.ends_with(']')
            || !(text.starts_with("[PatResult:") || text.starts_with("[KissResult:"))
        {
            return false;
        }
        let Some(link) = &self.link else {
            return false;
        };
        if let Ok(mut s) = link.lock() {
            if s.focus.is_none() || super::actor_of(req) != s.focus {
                return false;
            }
            // The chat event is only a notification. The local receipt must
            // match the session and offer before we report any progress.
            let _ = s.refresh();
        }
        true
    }

    pub(super) fn stand(&self, actor: CharacterId, ctx: &Value, pose: Option<&str>) -> Direct {
        if cappie::restricted(ctx) {
            return Direct::explain("当前游戏状态不支持起身。");
        }
        match pose {
            Some("站着") => return Direct::explain("角色已经站立。"),
            value if cappie::on_furniture(value) => {}
            _ => return Direct::explain("当前坐姿尚未确认。"),
        }
        if let Some(link) = &self.link {
            let Ok(mut s) = link.lock() else {
                return Direct::explain(STORAGE);
            };
            if s.bind().is_err() || s.refresh().is_err() {
                return Direct::explain("等待当前连接同步姿势。");
            }
            if s.pending.is_some() {
                return Direct::explain("上一次邀请正在确认。");
            }
            if s.bound
                .as_deref()
                .and_then(|id| wire::hands_for(&s.transfer.root, id, actor, now()))
                .is_some_and(|h| {
                    matches!(h.mode.as_str(), "pending" | "holding_seat" | "holding_walk")
                })
            {
                return Direct::explain("牵手中，按 E 松手后可起身。");
            }
            if s.focus.is_some_and(|a| a != actor) && s.offer.is_some() {
                return Direct::explain("另一位角色正在互动。");
            }
            if s.cancel().is_err() {
                return Direct::explain("目前没有退出互动。");
            }
        }
        // Native decodes this as an exit, binding its own current seat.
        // It is not an animation and does not require a standing avatar.
        let mut order = Direct::explain("起身请求已提交。");
        order.segment.interactions.push("Stand Up".into());
        order
    }

    // A consumed offer may still be read by the game's paired controller.
    // Give the player the correct exit action instead of revoking its ticket.
    fn finish_current(&self, actor: CharacterId, ctx: &Value, pose: Option<&str>) -> Direct {
        // Carry/face receipts survive the end of playback. A current seat
        // takes priority over them. stand() checks the live hand pairing.
        if cappie::on_furniture(pose)
            && ctx["worldMita"]
                .as_str()
                .is_some_and(|w| w.ends_with("House") && ctx["worldPlayer"] == w)
        {
            return self.stand(actor, ctx, pose);
        }
        if let Some(link) = &self.link {
            let Ok(mut session) = link.lock() else {
                return Direct::explain(STORAGE);
            };
            if session.refresh().is_err() {
                return Direct::explain("游戏未确认上一动作。");
            }
            if let Some(offer) = &session.offer {
                if offer.actor != actor {
                    return Direct::explain("当前互动对象是另一位角色。");
                }
                if offer.consumed {
                    return Direct::explain(match offer.kind {
                        Carry => "公主抱中需在平地按空格放下。",
                        Hold => "E 键松手。",
                        Face => "点击可结束摸脸。",
                        _ => "当前动作由游戏控制结束。",
                    });
                }
            }
            if session.pending.is_some() || session.offer.is_some() {
                if session.focus != Some(actor) || session.cancel().is_err() {
                    return Direct::explain("撤回未确认，可在游戏内取消。");
                }
                return Direct::explain("待选邀请已撤回。");
            }
        }
        Direct::explain(if cappie::restricted(ctx) || cappie::interacting(ctx) {
            "当前动作由游戏控制结束。"
        } else {
            "没有待选邀请。"
        })
    }

    pub fn prepare(
        &self,
        req: &Value,
        scene: &mut GameRuntimeContext,
        pending: &mut Option<Pending>,
        prior: Option<&super::Task>,
    ) -> Option<Direct> {
        if req["type"] != "answer" {
            return None;
        }
        let actor = scene.native.actor?;
        if super::actor_of(req) != Some(actor) {
            return None;
        }
        let who = crate::panel::model::label(actor);
        let text = super::control_input(req)?;
        let conversational = !text.starts_with(['/', '／']);
        // A vocative is not an object ("卡皮，我能牵你的手吗").
        let addressed = text
            .strip_prefix(who)
            .and_then(|rest| rest.strip_prefix(['，', ',', '！', '!']))
            .unwrap_or(text);
        let spoken = addressed.replace(who, "你");
        let text = spoken.as_str();
        let retry = prior.and_then(|t| t.invitation.as_ref()?.retry_kind());
        let mut followup = false;
        let reply = prior.filter(|t| {
            t.destination.is_none() && t.fitting.is_none() && t.pick.is_none() && t.entry.current()
        });
        let yes = social::affirmative(text);
        let no = matches!(
            text.trim_end_matches(['。', '！', '!']),
            "不了" | "先不了" | "不愿意" | "下次吧" | "不用了" | "不要" | "不行"
        );
        if (yes || no)
            && let Some(p) = reply.and_then(|t| t.invitation.as_ref())
            && let Some(selected) = p.decision.selected()
            && p.decision.proactive
            && let Some(link) = p.link.upgrade()
            && let Ok(mut s) = link.lock()
            && s.bind().is_ok()
            && s.refresh().is_ok()
            && s.offer.as_ref().is_some_and(|o| {
                o.actor == actor && !o.consumed && p.published.get() == Some(&o.id)
            })
        {
            // The game already has a pending choice. Do not renew, replay
            // or auto-accept it on the player's behalf.
            let change = if yes {
                cappie::PermitUpdate::Status
            } else {
                cappie::PermitUpdate::Cancel
            };
            return Some(Direct::permit_update(
                change,
                if yes {
                    selected.hint()
                } else if s.cancel().is_ok() {
                    "玩家拒绝了上次邀请，邀请已撤回。"
                } else {
                    "撤回未确认，可在游戏里取消。"
                },
            ));
        }
        let mut automatic = false;
        let resume = reply
            .and_then(|t| t.forced.as_ref()?.continuation)
            .and_then(|next| {
                use cappie::Continuation;
                match next {
                    Continuation::Ask(k) => Some(Intent::Ask(k)),
                    Continuation::Suggest(k) => Some(Intent::Suggest(k)),
                    Continuation::Choose(set) => Some(Intent::Choose(set)),
                    Continuation::Follow => None,
                }
            });
        let mut resumed = false;
        let intent = if cappie::halt(text) {
            Intent::Cancel
        } else if let Some(next) = resume
            && matches!(
                text.trim_end_matches(['？', '?', '。', '！', '!']),
                "现在呢"
                    | "那现在呢"
                    | "现在可以吗"
                    | "现在可以了吗"
                    | "那现在可以了吗"
                    | "现在行了吗"
                    | "继续刚才的邀请"
            )
        {
            resumed = true;
            next
        } else if let Some(kind) = retry
            && matches!(
                text.trim().trim_end_matches(['？', '?', '。']),
                "现在可以了吗" | "那现在可以了吗" | "那现在呢" | "现在可以吗" | "再试一次吧"
            )
        {
            // Only a failed parse in the immediately preceding turn can
            // prompt another decision. No offer is inherited.
            Intent::Ask(kind)
        } else if social::carry_clarification(text)
            && reply
                .and_then(|t| t.invitation.as_ref())
                .is_some_and(|p| p.kind() == Some(Carry))
        {
            // Only the immediately preceding request supplies the referent.
            // The invitation still needs its own model decision and ticket.
            Intent::Ask(Carry)
        } else if let Some(intent) = social::intent(text) {
            intent
        } else if social::delegate_again(text)
            && let Some(p) = reply.and_then(|t| t.invitation.as_ref())
            && !p.automatic
            && p.decision.proactive
            && p.decision.choices.only().is_none()
            && (p.decision.approved() || p.decision.unresolved_choice().is_some())
            && p.same_peer(actor, self.link.as_ref())
        {
            Intent::Choose(p.decision.choices)
        } else if social::repeat_touch(text) {
            // Only infer the object of the new request. This is a fresh
            // decision, never a renewal or replay of the consumed ticket.
            let state = reply.and_then(|t| {
                t.invitation
                    .as_ref()?
                    .touch_state(actor, self.link.as_ref()?)
            });
            match state {
                Some(TouchState::Used(kind)) => Intent::Ask(kind),
                Some(TouchState::Waiting(kind)) => return Some(Direct::waiting_for_touch(kind)),
                None => {
                    return Some(Direct::blocked_invitation(
                        "没有可确认的接触记录，暂时无法分辨玩家指摸头还是摸脸。",
                    ));
                }
            }
        } else if yes
            && let Some(kind) = reply
                .filter(|t| t.invitation.is_none() && t.forced.is_none())
                .and_then(|t| t.entry.with_reply(social::offered))
        {
            followup = true;
            Intent::Ask(kind)
        } else {
            let kind = social::opportunity(text)?;
            if !self.link.as_ref()?.lock().ok()?.can_suggest(actor) {
                return None;
            }
            automatic = true;
            Intent::Suggest(kind)
        };
        use Intent::*;
        let reinvited = intent == Reinvite;
        let different = intent == Different;
        let intent = if different {
            let previous = reply
                .and_then(|t| t.invitation.as_ref())
                .filter(|p| p.same_peer(actor, self.link.as_ref()))
                .and_then(|p| p.decision.selected());
            Choose(Choices::other_than(previous))
        } else if reinvited {
            // An explicit new request may refer back to the proposed action.
            // Neither the wording nor the previous consent is reusable.
            let original = reply
                .and_then(|t| t.invitation.as_ref())
                .filter(|p| p.same_peer(actor, self.link.as_ref()));
            match original.and_then(|p| p.decision.selected()) {
                Some(kind @ (Hug | Gaze | Kiss | Carry | Head | Face | Hold)) => Suggest(kind),
                _ if let Some(options) = original
                    .filter(|p| !p.automatic)
                    .and_then(|p| p.decision.unresolved_choice()) =>
                {
                    Choose(options)
                }
                _ if matches!(resume, Some(Suggest(_) | Choose(_))) => {
                    resumed = true;
                    resume?
                }
                _ => {
                    return Some(Direct::blocked_invitation(
                        "没有同一角色在当前位置的上次邀请，需了解玩家想做什么。",
                    ));
                }
            }
        } else {
            intent
        };
        let ctx = &req["context"];
        let pose = scene
            .world
            .get(&format!("{who}当前姿势"))
            .and_then(Value::as_str);
        if scene.world.contains_key("外出地点") {
            match intent {
                Stand | EndCurrent => {
                    return Some(Direct::explain(
                        "外出时由当前场景控制起身，请先结束乘坐或同行。",
                    ));
                }
                List => {
                    return Some(Direct::explain(
                        cappie::outing::restriction(scene, true).unwrap_or(
                            if scene.native.carried_outing {
                                "当前可申请牵手、公主抱、跟随或原地等待。"
                            } else {
                                "外出同行时可以申请牵手。靠近后用 /许可 牵手，其他互动请回家再试。"
                            },
                        ),
                    ));
                }
                _ => {}
            }
        }
        let requested = match intent {
            Automatic(enabled) => {
                let mut session = self.link.as_ref()?.lock().ok()?;
                session.set_automatic(actor, enabled);
                return Some(Direct::explain(if enabled {
                    "已开启本次连接的自动邀请，可在散步或安慰时提议牵手或拥抱。发送 /自动邀请 关 可关闭。"
                } else {
                    "自动邀请已关闭。"
                }));
            }
            EndCurrent => return Some(self.finish_current(actor, ctx, pose)),
            Stand => return Some(self.stand(actor, ctx, pose)),
            Posture => {
                return Some(Direct::explain(match pose {
                    Some("站着") => "当前姿势为站立。".to_owned(),
                    Some("坐着") => "当前姿势为坐着。".to_owned(),
                    Some("未知") | None => "当前姿势未知。".to_owned(),
                    Some(other) => format!("当前姿势为{other}。"),
                }));
            }
            List => {
                if actor != CharacterId::Cappie {
                    return Some(Direct::explain(
                        "可邀请拥抱、深情对视、亲吻、公主抱（抱起）、摸头、摸脸和牵手。每次一项。/许可状态 查询进度，/取消许可 撤回待选邀请。",
                    ));
                }
                return Some(Direct::explain(
                    "可邀请拥抱、深情对视、亲吻、公主抱（抱起）、摸头、摸脸、牵手、摘帽、戴帽。每次一项，如 /许可 牵手。等对话结束再看互动菜单。/许可状态 查操作和进度，/取消许可 撤回。",
                ));
            }
            Help(k) => {
                if let Some(reason) = cappie::outing::restriction(
                    scene,
                    k == Hold || k == Carry && scene.native.carried_outing,
                ) {
                    return Some(Direct::explain(reason));
                }
                let line = match k {
                    Carry => "公主抱由玩家抱起角色，区别于原地拥抱。".to_owned(),
                    Hold => "可以申请牵手，需要双方空出手。".to_owned(),
                    _ => format!("可以申请「{}」。", k.label()),
                };
                return Some(Direct::explain(line));
            }
            Usage => {
                return Some(Direct::explain(
                    "每次请只选一项，如 /许可 摸头。用 /许可列表 查看全部互动。",
                ));
            }
            Reverse => {
                return Some(Direct::blocked_invitation(
                    "游戏的摸头、摸脸与抱起均由玩家发起接触，角色是被触碰的一方。",
                ));
            }
            Status => {
                return Some(Direct::permit_update(
                    cappie::PermitUpdate::Status,
                    self.link
                        .as_ref()
                        .and_then(|link| link.lock().ok())
                        .map_or(Err(NOT_READY), |mut s| s.status(actor))
                        .unwrap_or_else(str::to_owned),
                ));
            }
            Cancel => {
                let result = self.link.as_ref().and_then(|link| link.lock().ok()).map_or(
                    Ok(false),
                    |mut s| {
                        if s.focus.is_some_and(|a| a != actor) {
                            Ok(false)
                        } else {
                            s.cancel()
                        }
                    },
                );
                return Some(Direct::permit_update(
                    cappie::PermitUpdate::Cancel,
                    match result {
                        Ok(true) => "待选邀请已撤回。牵手中按 E 松手，抱起后在平地按空格放下。",
                        Ok(false) => "没有待撤回的邀请。",
                        Err(_) => "邀请撤回未确认，可在游戏内取消。",
                    },
                ));
            }
            Ask(k) | Shortcut(k) | Suggest(k) => Choices::one(k),
            Choose(options) => options,
            Reinvite | Different => {
                unreachable!("the previous action must be resolved before checking availability")
            }
        };
        let blocked = |s: &'static str| {
            if automatic {
                None
            } else if conversational {
                tracing::info!(%actor, action=%requested.names(), reason=s, "Spoken interaction unavailable");
                Some(Direct::blocked_invitation(s))
            } else {
                Some(Direct::blocked_invitation(s))
            }
        };
        let eligible = |kind| {
            cappie::outing::restriction(
                scene,
                kind == Hold || (kind == Carry && scene.native.carried_outing && !automatic),
            )
        };
        let Some(options) =
            Choices::from_actions(requested.iter().filter(|&k| eligible(k).is_none()))
        else {
            if conversational
                && scene.world.get("牵手状态").and_then(Value::as_str) == Some("正在牵手")
            {
                return blocked(wire::IN_HAND);
            }
            return blocked(eligible(requested.iter().next()?)?);
        };
        let kind = options.only();
        let proactive = matches!(intent, Suggest(_) | Choose(_));
        if matches!(kind, Some(CapOff | CapOn)) && actor != CharacterId::Cappie {
            return blocked("摘帽和戴帽只适用于卡皮。");
        }
        let Some(link) = self.link.as_ref() else {
            return blocked(NOT_READY);
        };
        // A live paired invitation is itself a restriction. Asking for it
        // again must leave the existing choice available, not demand an exit.
        if ctx["world_state"]
            .as_str()
            .is_some_and(|v| v.contains("Hug state: an invitation is active"))
            && let Ok(mut session) = link.lock()
            && session.focus == Some(actor)
            && session.bind().is_ok()
            && session.refresh().is_ok()
            && let Some(active) = session.offer.as_ref()
            && active.actor == actor
            && !active.consumed
            && matches!(active.kind, Hug | Gaze)
            && options.contains(active.kind)
        {
            return Some(Direct::waiting_for_invitation(active.kind));
        }
        // Remember only what was asked. A later explicit retry still goes
        // through the current actor, place, posture, session and model checks.
        let retryable = !automatic
            && !scene.world.contains_key("外出地点")
            && !scene.world.contains_key("位置")
            && ctx["worldMita"]
                .as_str()
                .is_some_and(|w| w.ends_with("House") && ctx["worldPlayer"] == w)
            && !matches!(kind, Some(CapOff | CapOn));
        let continuation = retryable.then_some(match kind {
            None => cappie::Continuation::Choose(options),
            Some(k) if proactive => cappie::Continuation::Suggest(k),
            Some(k) => cappie::Continuation::Ask(k),
        });
        let seated_hold = pose == Some("坐着") && options.contains(Hold);
        if cappie::on_furniture(pose) && !seated_hold && retryable && !cappie::restricted(ctx) {
            let mut order = self.stand(actor, ctx, pose);
            order.invitation_blocked = true;
            if order.segment.interactions == ["Stand Up"] {
                order.local_reply = Some("离座后可继续申请互动。".into());
                order.continuation = continuation;
            }
            return Some(order);
        }
        if cappie::restricted(ctx)
            || !(pose == Some("站着") && !cappie::interacting(ctx) || seated_hold)
        {
            if conversational {
                if continuation.is_some() {
                    let mut order = blocked("当前姿势或动作暂时阻止互动。")?;
                    order.continuation = continuation;
                    return Some(order);
                }
                return blocked(match pose {
                    Some("坐着") => "当前角色坐着。",
                    Some("正在改变姿势") => "正在变化姿势。",
                    _ if scene.world.get("位置").is_some() => "角色和玩家未处于同一地点。",
                    _ => "当前互动条件未满足。",
                });
            }
            return blocked("互动需要在同一场景站稳，牵手也可并排坐稳后邀请。");
        }
        let Ok(mut s) = link.lock() else {
            return blocked(STORAGE);
        };
        let Ok(session) = s.bind().map(str::to_owned) else {
            return blocked(NOT_READY);
        };
        if let Err(msg) = s.refresh() {
            return blocked(msg);
        }
        if followup && (s.pending.is_some() || s.offer.is_some() || s.accepted.is_some()) {
            return None;
        }
        if automatic && !s.can_suggest(actor) {
            return None;
        }
        if s.pending.is_some() {
            return blocked("上一项邀请还在确认中，请稍等。");
        }
        if let Some(active) = &s.offer {
            if active.actor != actor {
                return blocked(if conversational {
                    "另一位角色正在互动。"
                } else {
                    "请先结束另一位角色的互动。"
                });
            }
            if active.consumed && active.kind == Hold {
                return blocked(if conversational {
                    wire::IN_HAND
                } else {
                    "正在牵手，按 E 可松手。"
                });
            }
            if !active.consumed && options.contains(active.kind) {
                return Some(Direct::waiting_for_invitation(active.kind));
            }
        }
        // Validate each candidate before giving the model a choice. Keep
        // matching proofs, including the exact hand ticket, for commit.
        let mut reason = NOT_READY;
        let mut proofs = Vec::new();
        for candidate in options.iter().filter(|&k| !seated_hold || k == Hold) {
            match wire::verify_for(&s.transfer.root, &session, actor, candidate, now()) {
                Ok(proof)
                    if proof
                        .hand
                        .as_ref()
                        .is_some_and(|hand| (hand.mode == "ready") != seated_hold) =>
                {
                    reason = wire::HANDS;
                }
                Ok(proof) => proofs.push((candidate, proof)),
                Err(msg) => reason = msg,
            }
        }
        let Some(verified) = Choices::from_actions(proofs.iter().map(|(k, _)| *k)) else {
            return blocked(reason);
        };
        // The next standalone interaction supersedes the previous permission.
        // Never offer a queue of touching actions or mix them with camera cues.
        if s.cancel().is_err() {
            return blocked(STORAGE);
        }
        let id = Uuid::new_v4();
        s.focus = Some(actor);
        s.pending = Some(Proposal { id, automatic });
        scene.capabilities.clear();
        scene.world.remove("换装选项");
        // The panel submits /许可 commands through the same player channel.
        // A shortcut selects an action, never the character's answer.
        let mut decision = verified
            .only()
            .map_or_else(|| Decision::for_choices(verified), Decision::new);
        decision.shortcut = matches!(intent, Shortcut(_));
        decision.proactive = proactive;
        decision.reinvited = reinvited;
        decision.followup = followup;
        decision.resumed = resumed;
        if let Some(last) = s.automatic.get_mut(&actor) {
            *last = Some(std::time::Instant::now());
        }
        scene.native.invitation = Some(decision.clone());
        *pending = Some(Pending {
            id,
            actor,
            automatic,
            decision,
            link: Arc::downgrade(link),
            proofs,
            session,
            dispatch: OnceLock::new(),
            published: OnceLock::new(),
            result: OnceLock::new(),
        });
        Some(Direct::default())
    }
}

pub(super) struct Pending {
    id: Uuid,
    actor: CharacterId,
    automatic: bool,
    decision: Decision,
    link: Weak<Mutex<Session>>,
    proofs: Vec<(Interaction, Proof)>,
    session: String,
    dispatch: OnceLock<std::time::Instant>,
    published: OnceLock<String>,
    result: OnceLock<Result<bool, &'static str>>,
}

enum TouchState {
    Used(Interaction),
    Waiting(Interaction),
}

impl Pending {
    fn kind(&self) -> Option<Interaction> {
        self.decision
            .selected()
            .or_else(|| self.decision.choices.only())
    }

    fn label(&self) -> &'static str {
        self.kind().map_or("互动", Interaction::label)
    }

    fn selected(&self) -> Option<(Interaction, &Proof)> {
        let choice = self.decision.selected()?;
        self.proofs
            .iter()
            .find(|(k, proof)| *k == choice && proof.actor == self.actor)
            .map(|(k, proof)| (*k, proof))
    }

    fn same_peer(&self, actor: CharacterId, current: Option<&Arc<Mutex<Session>>>) -> bool {
        self.actor == actor
            && current.is_some_and(|link| {
                self.link
                    .upgrade()
                    .is_some_and(|old| Arc::ptr_eq(&old, link))
                    && link.lock().is_ok_and(|mut s| {
                        s.focus == Some(actor)
                            && s.bind().is_ok_and(|session| session == self.session)
                    })
            })
    }

    pub(super) fn unspoken_suggestion(&self) -> bool {
        self.automatic && !self.decision.approved()
    }

    fn touch_state(&self, actor: CharacterId, link: &Arc<Mutex<Session>>) -> Option<TouchState> {
        let (kind, _) = self.selected()?;
        if !matches!(kind, Head | Face)
            || self.actor != actor
            || !Arc::ptr_eq(&self.link.upgrade()?, link)
        {
            return None;
        }
        let id = self.published.get()?;
        let mut session = link.lock().ok()?;
        if session.bind().ok()? != self.session || session.focus != Some(actor) {
            return None;
        }
        session.refresh().ok()?;
        if wire::touch_receipt(&session.transfer.root, &self.session, actor, kind, id) {
            return Some(TouchState::Used(kind));
        }
        session
            .offer
            .as_ref()
            .filter(|o| o.actor == actor && o.kind == kind && o.id == *id && !o.consumed)
            .map(|_| TouchState::Waiting(kind))
    }

    // Only an approved, current turn may ask the Native console to run its
    // own actor/pose checks. Until its button callback arrives no permit exists.
    pub(super) fn route_console(&self) -> bool {
        if !matches!(
            self.decision.selected(),
            Some(Gaze | Carry | Hold | Kiss | Head | Face)
        ) {
            return false;
        }
        if self.dispatch.set(std::time::Instant::now()).is_ok() {
            let link = self.link.clone();
            let id = self.id;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(8)).await;
                if let Some(link) = link.upgrade()
                    && let Ok(mut s) = link.lock()
                    && s.is_pending(id)
                {
                    s.pending = None;
                    s.last = Some("游戏没有确认这次邀请，请重试。".into());
                    tracing::warn!("Native console invitation timed out");
                }
            });
        }
        true
    }

    pub(super) fn console_action(&self) -> Option<Value> {
        self.dispatch.get()?;
        if !self.link.upgrade()?.lock().ok()?.is_pending(self.id) {
            return None;
        }
        Some(
            serde_json::json!({"kind":self.decision.selected()?.code(),"permit_session":self.session}),
        )
    }

    pub(super) fn confirm_console(&self, req: &Value, trail: &Trail) -> Option<ConsoleGrant> {
        let (kind, proof) = self.selected()?;
        if !self
            .dispatch
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(8))
            || self.result.get().is_some()
            || req["interaction"] != kind.code()
            || req["permit_session"] != self.session
            || req["character"] != proof.actor.wire()
            || req["ready"] != true
            || !(req["pose"] == "standing" || (kind == Hold && req["pose"] == "sitting"))
            || proof
                .hand
                .as_ref()
                .is_some_and(|hand| (hand.mode == "ready") != (req["pose"] == "sitting"))
        {
            return None;
        }
        let result = self.result.get_or_init(|| self.commit(trail));
        if !matches!(result, Ok(true)) {
            trail.not_issued(kind.label());
            return None;
        }
        Some(ConsoleGrant::issued(
            proof.actor,
            kind,
            self.published.get()?,
        ))
    }

    pub(super) fn retry_kind(&self) -> Option<Interaction> {
        self.decision.retry_kind()
    }

    pub(super) fn console_rejected(&self, trail: &Trail) {
        if self.dispatch.get().is_some()
            && let Some(link) = self.link.upgrade()
            && let Ok(mut s) = link.lock()
            && s.is_pending(self.id)
            && self.result.set(Ok(false)).is_ok()
        {
            s.pending = None;
            s.last = Some(format!(
                "游戏未接受「{}」请求，请等动作结束后再试。",
                self.label()
            ));
            trail.not_issued(self.label());
        }
    }

    pub fn abort(&self) {
        if let Some(link) = self.link.upgrade()
            && let Ok(mut s) = link.lock()
            && s.is_pending(self.id)
        {
            s.pending = None;
        }
    }

    fn commit(&self, trail: &Trail) -> Result<bool, &'static str> {
        let link = self.link.upgrade().ok_or(CHANGED)?;
        let mut s = link.lock().map_err(|_| STORAGE)?;
        if !s.is_pending(self.id) || s.focus != Some(self.actor) {
            return Err(CHANGED);
        }
        s.pending = None;
        let Some((kind, proof)) = self.selected() else {
            s.last = Some(format!("这次未发出「{}」邀请。", self.label()));
            return Ok(false);
        };
        let mut offer = Offer::create(&s.transfer.root, &self.session, kind, proof, now())?;
        offer.evidence = Some(trail.offer(kind.label(), &offer.id));
        let _ = self.published.set(offer.id.clone());
        s.publish(
            offer,
            self.link.clone(),
            if self.dispatch.get().is_some() {
                "ai_console"
            } else {
                "dialogue"
            },
        );
        Ok(true)
    }

    // A status poll can observe a completed request before the update task
    // gets CPU time. It must never emit a duplicate invitation or renew a file.
    pub(super) fn present(&self, frame: &mut Value, trail: &Trail) {
        match self.result.get_or_init(|| self.commit(trail)) {
            Ok(true) if matches!(self.decision.selected(), Some(Hug | Gaze)) => {
                let command = if self.decision.selected() == Some(Gaze) {
                    "深情对视"
                } else {
                    "hug"
                };
                frame["segments"][0]["animations"] = serde_json::json!([command]);
            }
            Ok(false) => trail.not_issued(self.label()),
            Err(reason) => {
                trail.not_issued(self.label());
                tracing::warn!(reason = *reason, "Interaction not published");
            }
            _ => {}
        }
    }
}
