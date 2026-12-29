//! Only Native's confirmed sustained loops may yield to a new body command.
//! The general "animation queue is running" lock stays in place for every
//! other activity, including one-shots and protected paired sequences.
use super::{ALL, Channel, Direct, Gesture};
use crate::character::CharacterId;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const BUSY: &str = "Primary action: a configured animation queue is running.";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Held {
    pub instance: i32,
    pub name: &'static str,
}

fn registered(name: &str) -> Option<Gesture> {
    ALL.iter()
        .copied()
        .find(|g| g.channel == Channel::Posture && g.native == name)
}

#[derive(Default)]
pub(crate) struct Feed {
    enabled: bool,
    active: BTreeMap<CharacterId, (Held, Instant)>,
}

impl Feed {
    pub(crate) fn reset(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.active.clear();
    }

    pub(crate) fn update(&mut self, actor: CharacterId, report: &Value) {
        self.active.remove(&actor);
        if self.enabled
            && actor.in_native_scene()
            && let Some(g) = report["name"].as_str().and_then(registered)
            && let Some(instance) = report["instance"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .filter(|n| *n != 0)
        {
            self.active.insert(
                actor,
                (
                    Held {
                        instance,
                        name: g.native,
                    },
                    Instant::now(),
                ),
            );
        }
    }

    pub(crate) fn plan(&self, actor: CharacterId, ctx: &Value, line: &str) -> Option<Direct> {
        let (held, at) = self.active.get(&actor)?;
        if at.elapsed() > Duration::from_secs(4) {
            return None;
        }
        let text = line
            .trim()
            .trim_end_matches(['。', '！', '!', '？', '?', '吧']);
        let stop = matches!(
            text,
            "/结束姿势"
                | "/停止姿势"
                | "/起身"
                | "/停"
                | "结束姿势"
                | "停止姿势"
                | "结束这个姿势"
                | "结束当前姿势"
                | "别保持了"
                | "不用保持了"
                | "取消姿势"
                | "恢复站姿"
                | "站起来"
                | "站直"
                | "起身"
                | "结束当前互动"
                | "结束这个动作"
                | "先停下这个动作"
                | "停止动作"
        );
        let cue = super::motion_request(line).or_else(|| Gesture::shortcut(line));
        if !stop && cue.is_none_or(|g| g.facial()) {
            return None;
        }
        let idle = unlocked(ctx, held.name)?;
        if stop {
            let mut d = Direct::explain("结束当前保持的姿势，回到自然站姿。动作还要等游戏执行。");
            d.end_pose = Some(*held);
            return Some(d);
        }
        let cue = cue?;
        if cue.native == held.name {
            return Some(Direct::explain("已经在保持玩家要求的姿势了，不重复播放。"));
        }
        // The Native executor performs the recorded exit and next enter.
        // Never enqueue a raw exit clip, or a second copy of the target.
        let scene = super::scene_for(actor, &idle);
        let d = super::direct(line, &scene)?;
        (d.segment.animations.as_slice() == [cue.native]).then_some(d)
    }
}

pub(super) fn unlocked(ctx: &Value, name: &str) -> Option<Value> {
    registered(name)?;
    let state = ctx["world_state"].as_str()?;
    if !state.lines().any(|s| s.trim_start().starts_with(BUSY))
        || !state.contains("Posture: standing")
        || super::interacting(ctx)
        || super::outing::active(ctx)
    {
        return None;
    }
    let mut idle = ctx.clone();
    idle["world_state"] = state
        .lines()
        .filter(|s| !s.trim_start().starts_with(BUSY))
        .collect::<Vec<_>>()
        .join("\n")
        .into();
    if super::restricted(&idle) {
        return None;
    }
    Some(idle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn held_loop_yields_only_to_one_explicit_command_for_the_current_actor() {
        let ctx = json!({"world_state":format!("Posture: standing.\n{BUSY} Additional physical actions are serialized."),
            "runtime_static_catalog":"--- ANIMATION PROTOCOL ---\n- 'Mita Start Tired': hold\n- 'Mita Hello': Available\n- 'Mita Oi': hold"});
        let actor = CharacterId::Kind;
        let mut feed = Feed::default();
        let report = json!({"name":"Mita Start Tired","instance":-42});
        feed.update(actor, &report);
        assert!(feed.plan(actor, &ctx, "挥手").is_none());
        feed.reset(true);
        feed.update(actor, &report);
        assert_eq!(
            feed.plan(actor, &ctx, "/动作 oihold")
                .unwrap()
                .segment
                .animations,
            ["Mita Oi"]
        );
        assert_eq!(
            feed.plan(actor, &ctx, "挥挥手").unwrap().segment.animations,
            ["Mita Hello"]
        );
        assert_eq!(
            feed.plan(actor, &ctx, "结束这个姿势")
                .unwrap()
                .end_pose
                .unwrap()
                .instance,
            -42
        );
        assert!(feed.plan(CharacterId::Mila, &ctx, "/结束姿势").is_none());
        for text in [
            "/动作 挥手>拍手",
            "/换装 原装",
            "别挥手",
            "假如你能挥手",
            "抱抱我",
            "/场景 Sofa center",
        ] {
            assert!(feed.plan(actor, &ctx, text).is_none(), "{text}");
        }
        let mut locked = ctx.clone();
        locked["sequence_active"] = true.into();
        assert!(feed.plan(actor, &locked, "/结束姿势").is_none());
        feed.active.get_mut(&actor).unwrap().1 -= Duration::from_secs(6);
        assert!(feed.plan(actor, &ctx, "挥手").is_none());
        feed.update(actor, &report);
        feed.update(actor, &json!({"name":"Mita Hello","instance":-42}));
        assert!(feed.plan(actor, &ctx, "/结束姿势").is_none());
        feed.update(actor, &report);
        feed.reset(true);
        assert!(feed.plan(actor, &ctx, "/动作 oihold").is_none());
    }
}
