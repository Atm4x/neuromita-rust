//! Evidence of what Unity saw. A generated sentence, queued control segment
//! or permission on its own is never proof of animation playback.
use super::{CharacterId, GameRuntimeContext, Value, cappie, json};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(super) mod feedback;

const OBSERVE_FOR: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    NotIssued,
    Issued,
    Received,
    Started,
    Observed,
    Completed,
    Released,
    Declined,
    Cancelled,
    Expired,
    Unconfirmed,
    Failed,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::NotIssued => "未发出邀请",
            Self::Issued => "已发出，等待确认",
            Self::Received => "游戏已接收",
            Self::Started => "已开始",
            Self::Observed => "场景已符合目标",
            Self::Completed => "已收到完成回执",
            Self::Released => "已经松手",
            Self::Declined => "已拒绝",
            Self::Cancelled => "已取消",
            Self::Expired => "邀请过期",
            Self::Unconfirmed => "未确认结果",
            Self::Failed => "执行失败",
        }
    }
    fn terminal(self) -> bool {
        !matches!(self, Self::Issued | Self::Received | Self::Started)
    }
    fn accepts(self, next: Self) -> bool {
        // An observation establishes only state. A later, explicit final
        // receipt for this very step is stronger evidence.
        if self == Self::Observed {
            return matches!(next, Self::Completed | Self::Failed | Self::Cancelled);
        }
        if self.terminal() || self == next {
            return false;
        }
        match next {
            Self::NotIssued | Self::Issued => false,
            Self::Received => self == Self::Issued,
            Self::Started => matches!(self, Self::Issued | Self::Received),
            Self::Declined | Self::Expired => self == Self::Issued,
            _ => true,
        }
    }
}

#[derive(Debug)]
struct Origin {
    uid: Uuid,
    actor: CharacterId,
    connection: Uuid,
    panel: Option<Weak<crate::panel::Hub>>,
}

#[derive(Debug, Clone, Default)]
struct Place {
    world: Option<String>,
    room: Option<i64>,
}
impl Place {
    fn read(context: &Value) -> Self {
        let world = context
            .get("worldMita")
            .filter(|id| !id.is_null())
            .and_then(|v| match v {
                Value::String(s) if !s.trim().is_empty() && s.len() <= 128 => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
        Self {
            world,
            room: context["roomMita"].as_i64(),
        }
    }
    fn same(&self, other: &Self) -> bool {
        self.world.is_some()
            && self.world == other.world
            && self.room.is_some()
            && self.room == other.room
    }
}

#[derive(Debug, Default)]
pub(super) struct Scene {
    place: Place,
    feedback_site: Option<feedback::Site>,
    movement: Option<Movement>,
    outfit: Option<String>,
    pose: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Movement {
    Follow,
    Stay,
}

impl Movement {
    // Only accept a single Native state line. A movement request, a nearby
    // avatar or a phrase in dialogue is not evidence of the active mode.
    fn read(context: &Value) -> Option<Self> {
        let mut lines = context["world_state"]
            .as_str()?
            .lines()
            .filter_map(|s| s.trim().strip_prefix("Movement mode: "));
        let line = lines.next()?;
        if lines.next().is_some() {
            return None;
        }
        let (mode, rest) = line.split_once('.')?;
        if !rest.is_empty() {
            let distance = rest
                .strip_prefix(" Distance to player: ")?
                .strip_suffix(" m.")?
                .trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()?;
            if !(0.0..=10000.0).contains(&distance) {
                return None;
            }
        }
        match mode {
            "follow" | "follow_player" => Some(Self::Follow),
            "stay" => Some(Self::Stay),
            _ => None,
        }
    }
}

impl Scene {
    pub(super) fn movement_status(&self) -> &'static str {
        match self.movement {
            Some(Movement::Follow) => "跟随玩家（只确认模式，未确认是否跟到）",
            Some(Movement::Stay) => "原地等候（只确认模式）",
            None => "现场未提供可靠的移动模式，不能断言已跟上或已停止",
        }
    }

    fn same_feedback_site(&self, next: &Self) -> bool {
        self.feedback_site.is_some()
            && self.feedback_site == next.feedback_site
            && (!matches!(self.feedback_site, Some(feedback::Site::House { .. }))
                || self.same_place(next))
    }

    pub(super) fn same_place(&self, other: &Self) -> bool {
        self.place.same(&other.place)
    }

    pub(super) fn read(context: &Value, scene: Option<&GameRuntimeContext>) -> Self {
        let Some(scene) = scene else {
            return Self::default();
        };
        let Some(who) = scene.native.actor else {
            return Self::default();
        };
        if scene.native.remote.is_some() {
            return Self::default();
        }
        let feedback_site = feedback::Site::read(context, scene.native.carried_outing);
        let movement = match feedback_site.as_ref() {
            Some(feedback::Site::House { .. })
                if context["worldMita"]
                    .as_str()
                    .is_some_and(|w| w.ends_with("House")) =>
            {
                Movement::read(context)
            }
            Some(feedback::Site::Companion(_)) => Movement::read(context),
            _ => None,
        };
        if scene.world.contains_key("位置") || scene.world.contains_key("外出地点") {
            // The dialogue can remember a verified shared outing stop, but
            // no DateWalk overlay may validate a house action or permit.
            return Self {
                feedback_site,
                movement,
                ..Self::default()
            };
        }
        let field = |key: &str| {
            scene
                .world
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let outfit = field("当前服装全名").or_else(|| field("当前服装"));
        let pose = field(&format!("{}当前姿势", crate::panel::model::label(who)));
        Self {
            place: Place::read(context),
            feedback_site,
            movement,
            outfit,
            pose,
        }
    }
}

#[derive(Debug)]
enum Target {
    Room(i64),
    Movement(Movement),
    Outfit { goal: String, localized: bool },
    SofaLie,
    Stand,
    Other,
}

#[derive(Debug)]
struct Evidence {
    phase: Phase,
    // Closing a permit may leave the ending unknown. It cannot undo a
    // matched admission or start that already happened on this same step.
    progress: Option<Phase>,
}

#[derive(Debug)]
struct Step {
    origin: Arc<Origin>,
    id: Uuid,
    index: usize,
    kind: &'static str,
    label: String,
    issued: Instant,
    evidence: Mutex<Evidence>,
    target: Target,
}

#[derive(Clone, Debug)]
pub(super) struct Action(Arc<Step>);

impl Action {
    fn current(&self) -> Phase {
        self.0.evidence.lock().expect("step state").phase
    }
    pub(super) fn advance(&self, next: Phase) -> bool {
        let mut evidence = self.0.evidence.lock().expect("step state");
        if !evidence.phase.accepts(next) {
            return false;
        }
        if matches!(next, Phase::Received | Phase::Started) {
            evidence.progress = Some(next);
        }
        evidence.phase = next;
        self.report(next);
        true
    }

    fn report(&self, phase: Phase) {
        let a = &self.0;
        let origin = &a.origin;
        tracing::info!(task_uid=%origin.uid,connection=%origin.connection,actor=%origin.actor,action_id=%a.id,
            step=a.index,kind=a.kind,?phase,elapsed_ms=a.issued.elapsed().as_millis() as u64,
            "Native action progress");
        if let Some(hub) = origin.panel.as_ref().and_then(Weak::upgrade) {
            hub.action_progress(origin.connection, origin.actor, &a.label, phase.label());
        }
    }
}

pub(super) struct Trail {
    origin: Arc<Origin>,
    console_action: std::sync::OnceLock<Action>,
    steps: Mutex<Vec<Action>>,
    before: Scene,
}

impl Trail {
    pub(super) fn new(
        uid: Uuid,
        actor: CharacterId,
        connection: Uuid,
        panel: Option<&Arc<crate::panel::Hub>>,
        before: Scene,
    ) -> Self {
        Self {
            origin: Arc::new(Origin {
                uid,
                actor,
                connection,
                panel: panel.map(Arc::downgrade),
            }),
            steps: Mutex::default(),
            console_action: Default::default(),
            before,
        }
    }

    fn push(&self, kind: &'static str, label: String, target: Target, initial: Phase) -> Action {
        let mut steps = self.steps.lock().expect("step list");
        let step = Action(Arc::new(Step {
            origin: self.origin.clone(),
            id: Uuid::new_v4(),
            index: steps.len() + 1,
            kind,
            label,
            issued: Instant::now(),
            evidence: Mutex::new(Evidence {
                phase: initial,
                progress: None,
            }),
            target,
        }));
        step.report(initial);
        steps.push(step.clone());
        step
    }

    pub(super) fn not_issued(&self, name: &'static str) {
        self.push(
            "invitation",
            name.to_owned(),
            Target::Other,
            Phase::NotIssued,
        );
    }

    pub(super) fn offer(&self, name: &'static str, id: &str) -> Action {
        // The native ticket stays private. Its identity is shared only in
        // local diagnostics so a late .done can be matched to its own turn.
        let action = self.push("invitation", name.to_owned(), Target::Other, Phase::Issued);
        tracing::info!(task_uid=%self.origin.uid,action_id=%action.0.id,offer_prefix=%id.get(..8).unwrap_or("unknown"),"Native invitation linked");
        action
    }

    pub(super) fn before(&self) -> &Scene {
        &self.before
    }

    pub(super) fn last_smile(&self) -> bool {
        let steps = self.steps.lock().expect("step list");
        matches!(steps.as_slice(),[a] if a.0.kind=="emotions" &&
            ["smile","smileteeth"].iter().any(|id| a.0.label==cappie::cue_title("emotions",id)) &&
            matches!(a.current(),Phase::Issued|Phase::Completed))
    }

    pub(super) fn controls(&self, segments: &Value) {
        // A paired sequence may also have a "hug" animation in the legacy
        // frame. It is the same action as the invitation, never a second one.
        if !self.steps.lock().expect("step list").is_empty() {
            return;
        }
        for s in segments.as_array().into_iter().flatten() {
            for command in s["intents"].as_array().into_iter().flatten() {
                if command["type"] == "actor.set_movement_mode" {
                    let (name, mode) = match command["payload"]["mode"].as_str() {
                        Some("follow_player") => ("紧跟玩家", Movement::Follow),
                        Some("stay") => ("停止跟随", Movement::Stay),
                        _ => continue,
                    };
                    self.push(
                        "movement",
                        name.into(),
                        Target::Movement(mode),
                        Phase::Issued,
                    );
                } else if let Some(label) = match command["type"].as_str() {
                    Some("appearance.hair.recolor") => Some("头发染色"),
                    Some("appearance.hair.reset") => Some("恢复发色"),
                    Some("appearance.hair.glow") => Some("头发发光"),
                    Some("appearance.clothes.recolor") => Some("衣服染色"),
                    Some("appearance.clothes.reset") => Some("恢复衣服颜色"),
                    _ => None,
                } {
                    self.push("appearance", label.into(), Target::Other, Phase::Issued);
                }
            }
            for key in [
                "clothes",
                "face_params",
                "emotions",
                "animations",
                "interactions",
                "commands",
            ] {
                for raw in s[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let (label, target) = match (key, raw) {
                        ("clothes", raw) => {
                            let name = cappie::outfit_title(self.origin.actor, raw);
                            (
                                format!("换装·{name}"),
                                Target::Outfit {
                                    goal: name.to_owned(),
                                    localized: cappie::known_outfit(raw),
                                },
                            )
                        }
                        ("interactions", "Stand Up") => ("起身".to_owned(), Target::Stand),
                        ("interactions", "Sofa lie") => ("躺在沙发上".to_owned(), Target::SofaLie),
                        ("interactions", _) => {
                            (cappie::objects::interaction_title(raw), Target::Other)
                        }
                        ("commands", "camera_snapshot") => ("镜头取景".to_owned(), Target::Other),
                        ("commands", _) => ("游戏指令".to_owned(), Target::Other),
                        _ => (cappie::cue_title(key, raw).to_owned(), Target::Other),
                    };
                    self.push(key, label, target, Phase::Issued);
                }
            }
        }
    }

    pub(super) fn bind_walk(&self, room: i64) -> bool {
        let Some(name) = super::lead::name(room) else {
            return false;
        };
        let action = self.push(
            "walk",
            format!("带路·{name}"),
            Target::Room(room),
            Phase::Issued,
        );
        self.console_action.set(action).is_ok()
    }
    pub(super) fn bind_console_outfit(&self) -> bool {
        let steps = self.steps.lock().expect("step list");
        let mut outfits = steps
            .iter()
            .filter(|s| matches!(s.0.target, Target::Outfit { .. }));
        let Some(action) = outfits.next() else {
            return false;
        };
        outfits.next().is_none() && self.console_action.set(action.clone()).is_ok()
    }

    pub(super) fn bind_console_expression(&self, field: &str) -> bool {
        let steps = self.steps.lock().expect("step list");
        let Some(first) = steps.iter().find(|a| a.0.kind == field) else {
            return false;
        };
        matches!(field, "face_params" | "emotions")
            && first.0.kind == field
            && self.console_action.set(first.clone()).is_ok()
    }

    pub(super) fn bind_sofa(&self) -> bool {
        let steps = self.steps.lock().expect("step list");
        matches!(steps.as_slice(), [only] if matches!(only.0.target, Target::SofaLie)
            && self.console_action.set(only.clone()).is_ok())
    }

    pub(super) fn bind_control(&self, kind: &'static str, name: &'static str) {
        let action = self.push(kind, name.into(), Target::Other, Phase::Issued);
        let _ = self.console_action.set(action);
    }

    pub(super) fn console_channel(&self) -> Option<&'static str> {
        self.console_action.get().map(|a| a.0.kind)
    }

    pub(super) fn console_succeeded(&self) -> bool {
        self.console_action
            .get()
            .is_none_or(|a| a.current() == Phase::Completed)
    }

    // TryExecute returning true only means that Unity queued the gesture.
    // Only the per-request onExecuted callback reports the command result.
    pub(super) fn console_result(&self, stage: &str, ok: bool) -> bool {
        let Some(action) = self.console_action.get() else {
            return false;
        };
        if action.0.issued.elapsed() > OBSERVE_FOR {
            return false;
        }
        let next = match (stage, ok) {
            ("queued", _) if !matches!(action.0.kind, "clothes" | "walk" | "interactions") => {
                return false;
            }
            ("executed", true) => Phase::Completed,
            ("executed", false) => Phase::Failed,
            ("queued", true) => Phase::Received,
            ("queued" | "rejected", false) if action.current() == Phase::Issued => Phase::Failed,
            _ => return false,
        };
        action.advance(next)
    }

    pub(super) fn decorate(&self, body: &mut Value) {
        let steps = self.steps.lock().expect("step list");
        if steps.is_empty() {
            return;
        }
        body["action_receipts"] = Value::Array(
            steps
                .iter()
                .map(|a| {
                    json!({"action_id":a.0.id,"step":a.0.index,"kind":a.0.kind,
                "label":a.0.label,"phase":a.current()})
                })
                .collect(),
        );
    }

    // Only a matched, recent, ordinary control may be acknowledged this
    // way. Invitation progress always comes from existing Native evidence.
    pub(super) fn acknowledge(&self, id: Uuid, phase: &str) -> Result<Phase, &'static str> {
        let phase = match phase {
            "received" => Phase::Received,
            "started" => Phase::Started,
            "completed" => Phase::Completed,
            "failed" => Phase::Failed,
            "cancelled" => Phase::Cancelled,
            _ => return Err("bad_phase"),
        };
        let steps = self.steps.lock().expect("step list");
        let action = steps
            .iter()
            .find(|a| a.0.id == id)
            .ok_or("unknown_action_id")?;
        if action.0.kind == "invitation" || action.0.issued.elapsed() > OBSERVE_FOR {
            return Err("inactive_action");
        }
        if action.current() == phase || action.advance(phase) {
            Ok(phase)
        } else {
            Err("stale_receipt")
        }
    }

    // Scan from newest to oldest. A changed scene, ambiguity, timeout or
    // superseding intent can never make an earlier command look successful.
    pub(super) fn observe(&self, now: &Scene, latest: &mut Observed) {
        let steps = self.steps.lock().expect("step list");
        for a in steps.iter().rev() {
            let (seen, matched) = match &a.0.target {
                Target::Room(goal) => {
                    let newer = std::mem::replace(&mut latest.walk, true);
                    if !a.current().terminal() {
                        if newer
                            || a.0.issued.elapsed() > OBSERVE_FOR
                            || self.before.place.world != now.place.world
                        {
                            a.advance(Phase::Unconfirmed);
                        } else if now.place.room == Some(*goal) && a.current() == Phase::Received {
                            a.advance(Phase::Observed);
                        }
                    }
                    continue;
                }
                Target::Movement(goal) => (
                    &mut latest.movement,
                    self.before.movement.is_some_and(|old| old != *goal)
                        && now.movement == Some(*goal),
                ),
                Target::Outfit { goal, .. } => (
                    &mut latest.outfit,
                    self.before.outfit.is_some()
                        && self.before.outfit.as_ref() != Some(goal)
                        && now.outfit.as_ref() == Some(goal),
                ),
                Target::Stand => (
                    &mut latest.stand,
                    cappie::on_furniture(self.before.pose.as_deref())
                        && now.pose.as_deref() == Some("站着"),
                ),
                Target::SofaLie | Target::Other => continue,
            };
            let newer = std::mem::replace(seen, true);
            if a.current().terminal() {
                continue;
            }
            let same_site = if matches!(a.0.target, Target::Movement(_)) {
                self.before.same_feedback_site(now)
            } else {
                self.before.place.same(&now.place)
            };
            if newer || a.0.issued.elapsed() > OBSERVE_FOR || !same_site {
                a.advance(Phase::Unconfirmed);
            } else if matched {
                a.advance(Phase::Observed);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Observed {
    walk: bool,
    movement: bool,
    outfit: bool,
    stand: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wardrobe() -> Trail {
        let trail = Trail::new(
            Uuid::new_v4(),
            CharacterId::Cappie,
            Uuid::new_v4(),
            None,
            Scene::default(),
        );
        trail.controls(&json!([{"clothes":["CatMelody"]}]));
        trail
    }

    #[test]
    fn expression_receipt_confirms_only_the_first_channel() {
        let trail = Trail::new(
            Uuid::new_v4(),
            CharacterId::Cappie,
            Uuid::new_v4(),
            None,
            Scene::default(),
        );
        trail.controls(&json!([{"face_params":["Shy"]},{"face_params":["ClearBlush"]}]));
        assert!(!trail.bind_console_expression("emotions"));
        assert!(trail.bind_console_expression("face_params"));
        assert!(!trail.console_result("queued", true));
        assert!(trail.console_result("executed", true));
        assert!(!trail.console_result("executed", false));
        let steps = trail.steps.lock().unwrap();
        assert_eq!(steps[0].current(), Phase::Completed);
        assert_eq!(steps[1].current(), Phase::Issued);
    }

    #[test]
    fn console_outfit_needs_an_execution_result_and_ignores_stale_messages() {
        let first = wardrobe();
        let second = wardrobe();
        assert!(!first.console_result("executed", true));
        assert!(first.bind_console_outfit() && second.bind_console_outfit());
        assert!(!first.bind_console_outfit());
        assert!(first.console_result("queued", true));
        assert_eq!(
            first.console_action.get().unwrap().current(),
            Phase::Received
        );
        assert!(!first.console_result("queued", false));
        assert!(second.console_result("executed", true));
        assert!(first.console_result("executed", false));
        assert!(!first.console_result("executed", true));
        assert!(!second.console_result("queued", true));
        assert_eq!(first.console_action.get().unwrap().current(), Phase::Failed);
        assert_eq!(
            second.console_action.get().unwrap().current(),
            Phase::Completed
        );
    }

    #[test]
    fn rejected_outfit_and_ambiguous_controls_never_confirm() {
        let trail = wardrobe();
        assert!(trail.bind_console_outfit());
        assert!(trail.console_result("rejected", false));
        assert!(!trail.console_result("executed", true));
        let mixed = Trail::new(
            Uuid::new_v4(),
            CharacterId::Cappie,
            Uuid::new_v4(),
            None,
            Scene::default(),
        );
        mixed.controls(&json!([{"clothes":["base","SchoolClothes"]}]));
        assert!(!mixed.bind_console_outfit());
    }
}
