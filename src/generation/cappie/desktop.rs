//! Desktop uses the same Core catalogs and current-turn availability as chat.
use super::{ALL, Channel, objects, restricted, scene, scene_for, social::Interaction::*};
use crate::character::CharacterId;
use crate::panel::combo::Slot;
use crate::panel::model::{ActionRow, Scene, label};
use serde_json::Value;

// Original Native reference frame for browsing offline. Never used to grant actions.
const REFERENCE: &[&str] = &[
    "base",
    "ChristmasClothes",
    "ChristmasClothes, black",
    "ChristmasClothes, blue",
    "MainClothes",
    "MainClothes, standard_gothic_costume",
    "MilaMainClothes",
    "SchoolClothes",
    "SchoolClothes, blue",
    "SchoolClothes, black",
    "SchoolClothes, white",
    "SleepyClothes",
    "SleepyClothes, light_blue_stars_2k",
    "SleepyClothes, pink_hearts",
    "SleepyClothes, blue_stars",
    "SleepyClothes, light_blue_stars",
    "VampClothes",
    "VampClothes, blood_elf",
    "VampClothes, blood_face",
    "VampClothes, vamp_harlequin",
    "VampClothes, vamp_neon_circuit",
    "VampClothes, vamp_circus_purple_gold",
    "VampClothes, vamp_bone_crimson",
    "VampClothes, vamp_arcane_eyes",
    "VampClothes, vamp_frost",
    "VampClothes, vamp_blood_moon",
    "VampClothes, vamp_nebula_turquoise",
    "VampClothes, vamp_galaxy_blue",
    "SnowBunnyPajamas",
    "FrostLetter",
    "BerryRibbon",
    "CatMelody",
    "护士服",
    "爱丽丝",
    "兔女郎",
    "粉色校服",
    "夜祷",
];
pub fn reference() -> Scene {
    reference_for(CharacterId::Cappie)
}

/// A directory is descriptive only. It carries no identity, scene or executable buttons.
pub fn reference_for(who: CharacterId) -> Scene {
    if !who.in_native_scene() {
        return Scene::default();
    }
    build(None, who, &Value::Null)
}

pub(crate) fn view(actor: Option<CharacterId>, context: &Value) -> Scene {
    build(actor, actor.unwrap_or(CharacterId::Cappie), context)
}
pub(crate) fn connected(actor: Option<CharacterId>, context: &Value, appearance: bool) -> Scene {
    let mut scene = view(actor, context);
    if appearance
        && actor.is_some_and(CharacterId::in_native_scene)
        && let Some(name) = context["held_pose"].as_str()
        && let Some(mut idle) = super::posture::unlocked(context, name)
    {
        // Only explicit body transitions and exit are offered while looping.
        idle["panel_busy"] = false.into();
        let replacement = view(actor, &idle);
        for (row, next) in scene.rows.iter_mut().zip(replacement.rows) {
            if row.group == "move" && row.native == next.native && row.native != name {
                row.buttons = next.buttons;
                row.combinable = None;
            }
        }
        let mut end = ActionRow::new("move", "结束保持姿势", name, "恢复站姿");
        end.add("结束", "/结束姿势".into());
        scene.rows.insert(0, end);
        scene.pose = super::cue_title("animations", name).into();
    }
    if appearance && actor.is_some_and(CharacterId::in_native_scene) && !scene.busy {
        super::appearance::append_rows(context, &mut scene.rows);
    }
    scene
}
fn build(actor: Option<CharacterId>, catalog_owner: CharacterId, context: &Value) -> Scene {
    let mut result = Scene {
        actor,
        actor_name: actor.map(label).unwrap_or("等待游戏").to_owned(),
        ..Default::default()
    };
    let current = actor.is_some_and(CharacterId::in_native_scene);
    if actor.is_some() && !current {
        return result;
    }
    let live = actor.map(|a| scene_for(a, context));
    let who = actor.map(label).unwrap_or_default();
    let get = |name: &str| {
        live.as_ref()
            .and_then(|r| r.world.get(name)?.as_str())
            .unwrap_or("")
            .to_string()
    };
    let empty = || String::from("未回报");
    result.room = get(&format!("{who}房间"));
    if !get("外出地点").is_empty() {
        for field in ["附近", "牵手状态", "当前同行活动"] {
            let value = get(field);
            if !value.is_empty() {
                result.room.push_str(" · ");
                // The two sides of a bridge can be different. Keep both
                // subjects, while omitting longer route instructions.
                let label = if value.contains("，玩家在") {
                    value.as_str()
                } else if value.contains("蝴蝶结门") {
                    "蝴蝶结门通往花店街"
                } else {
                    value.split('，').next().unwrap_or(&value)
                };
                result.room.push_str(label);
            }
        }
    } else if scene::separate_worlds(context) {
        let mut place = get("玩家所在住宅");
        if place.is_empty() {
            place = get("玩家房间");
        }
        result.room = if place.is_empty() {
            "不同场景".into()
        } else {
            format!("不同场景 · 玩家在{place}")
        };
    } else {
        let house = get("角色所在住宅");
        if result.room.is_empty() {
            result.room = house;
        } else if !house.is_empty() {
            let player = get("玩家房间");
            result.room = if !player.is_empty() && player != result.room {
                format!("{house} · {who}在{}，玩家在{player}", result.room)
            } else {
                format!("{house} · {}", result.room)
            };
        }
    }
    result.pose = get(&format!("{who}当前姿势"));
    result.camera_ready = context["camera_ready"] == true;
    result.busy = restricted(context) || context["panel_busy"] == true;
    result.distance = live
        .as_ref()
        .and_then(|r| r.world.get(&format!("玩家与{who}距离_米"))?.as_f64());
    result.wardrobe = get("当前服装全名");
    if result.wardrobe.is_empty() {
        result.wardrobe = get("当前服装")
    }
    if current && result.wardrobe.is_empty() {
        result.wardrobe = empty()
    }
    let wardrobe = if current {
        scene::wardrobe_for(
            actor.expect("native actor"),
            context["runtime_static_catalog"].as_str().unwrap_or(""),
        )
    } else if catalog_owner == CharacterId::Cappie {
        REFERENCE.iter().map(|s| s.to_string()).collect()
    } else {
        Vec::new()
    };
    let ready = live
        .as_ref()
        .is_some_and(|r| r.world.contains_key("换装选项"))
        && !result.busy;
    for name in wardrobe {
        let display = super::outfit_title(catalog_owner, &name);
        let mut row = ActionRow::new(
            "wear",
            display,
            &name,
            if !current {
                "参考衣柜"
            } else if super::outing::active(context) {
                "外出中"
            } else if ready {
                "当前衣柜"
            } else {
                "等待站稳"
            },
        );
        row.active = display == result.wardrobe;
        if ready && !row.active {
            row.combinable = Some(Slot::Outfit);
            row.add(
                if actor == Some(CharacterId::Crazy) {
                    "请她试穿"
                } else {
                    "换上"
                },
                format!("/换装 {display}"),
            )
        }
        result.rows.push(row);
    }
    for g in ALL {
        let (group, word, tag) = match g.channel {
            Channel::Style => ("face", "表情", "脸部效果"),
            Channel::Emotion => ("face", "表情", "表情"),
            Channel::Posture => ("move", "动作", "保持姿势"),
            _ => (
                "move",
                "动作",
                if g.interaction_safe() {
                    "交互中可用"
                } else {
                    "站立动作"
                },
            ),
        };
        let mut row = ActionRow::new(group, g.label(), g.native, tag);
        if (!result.busy || (g.clears_face() && context["panel_busy"] != true))
            && live
                .as_ref()
                .is_some_and(|r| r.capabilities.contains(&g.token()))
        {
            row.combinable = match g.channel {
                Channel::Style | Channel::Emotion => Some(Slot::Expression),
                Channel::Motion => Some(Slot::Motion),
                Channel::Posture | Channel::Movement => None,
            };
            row.add("执行", format!("/{word} {}", g.label()));
        }
        result.rows.push(row);
    }
    for action in [Hold, Hug, Gaze, Kiss, Carry, Head, Face, CapOff, CapOn] {
        if matches!(action, CapOff | CapOn) && catalog_owner != CharacterId::Cappie {
            continue;
        }
        let title = action.label();
        let mut row = ActionRow::new("permit", title, "", action.hint());
        if current
            && !result.busy
            && live
                .as_ref()
                .is_some_and(|r| super::outing::restriction(r, action == Hold).is_none())
            && (result.pose == "站着" || (action == Hold && result.pose == "坐着"))
        {
            row.add("邀请", format!("/许可 {title}"))
        }
        result.rows.push(row)
    }
    if current {
        result.rows.extend(objects::rows(context));
    }
    result
}
