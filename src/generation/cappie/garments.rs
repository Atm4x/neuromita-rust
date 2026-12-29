//! Native20 seasonal clothing. A recognized name describes an item, but only
//! the actor's current catalog can supply a command ID.
use super::{CharacterId, GameRuntimeContext};
use serde_json::json;

#[derive(Debug)]
pub(super) struct Style {
    pub title: &'static str,
    native: &'static [&'static str],
    spoken: &'static [&'static str],
    crazy_only: bool,
    description: &'static str,
}

const STYLES: &[Style] = &[
    Style {
        title: "粉色校服",
        native: &["PinkSchool", "粉色水手校服"],
        spoken: &[
            "粉校服",
            "粉色水手服",
            "粉色的校服",
            "粉色的水手服",
            "粉红色水手服",
            "粉红色的校服",
            "粉红校服",
            "粉红色校服",
            "粉红水手服",
            "粉红色水手校服",
            "樱花粉校服",
        ],
        crazy_only: false,
        description: "白色长袖、粉色水手领、蝴蝶结、樱花刺绣和白边粉色百褶裙",
    },
    Style {
        title: "夜祷",
        native: &["Nocturne", "修女服", "夜祷修女服"],
        spoken: &["夜祷服", "修女装", "夜祷修女装"],
        crazy_only: false,
        description: "夜蓝连体衣、白领袖口、金边头纱、石榴石胸饰和黑色短靴",
    },
    Style {
        title: "绯心蔷薇",
        native: &["RubyHeart", "酒红心饰哥特裙"],
        spoken: &["绯心蔷薇裙", "酒红色心饰哥特裙"],
        crazy_only: true,
        description: "酒红心饰哥特裙、心形宝石颈饰、双条纹长袜和搭带粗跟鞋",
    },
];

const POCKET: &[&str] = &["樱雪垂耳", "夜猫铃铛", "薄荷花园", "冬日莓果"];

impl Style {
    pub fn supports(&self, actor: CharacterId) -> bool {
        actor.in_native_scene() && (!self.crazy_only || actor == CharacterId::Crazy)
    }

    fn mentioned(&self, lower: &str) -> bool {
        lower.contains(self.title)
            || self.native.iter().chain(self.spoken).any(|s| {
                if s.is_ascii() {
                    lower.contains(&s.to_ascii_lowercase())
                } else {
                    lower.contains(s)
                }
            })
    }
}

// Extension rows may only be introduced by an actual Native catalog spelling.
pub(super) fn catalog(name: &str) -> Option<&'static Style> {
    STYLES
        .iter()
        .find(|s| s.title == name || s.native.iter().any(|id| name.eq_ignore_ascii_case(id)))
}

pub(super) fn spoken(name: &str) -> Option<&'static Style> {
    catalog(name).or_else(|| STYLES.iter().find(|s| s.spoken.contains(&name)))
}

// Match a complete target, never just a noun embedded in a question, quote
// or negative. Other wardrobe requests keep the existing general parser.
fn target(raw: &str) -> Option<&str> {
    let text = raw.trim();
    let question = text.ends_with(['？', '?']);
    let text = text.trim_end_matches(['。', '！', '!', '？', '?']).trim();
    let text = text.strip_prefix("现在").unwrap_or(text);
    let (mut line, polite) = [
        "你能不能",
        "能不能",
        "你可不可以",
        "可不可以",
        "你可以",
        "你能",
        "可以",
        "能",
    ]
    .into_iter()
    .find_map(|prefix| text.strip_prefix(prefix).map(|rest| (rest, true)))
    .unwrap_or_else(|| {
        let rest = ["麻烦你", "请你", "请", "我想看你", "你"]
            .into_iter()
            .find_map(|p| text.strip_prefix(p))
            .unwrap_or(text);
        (rest, false)
    });
    line = line.trim_start();
    line = line.strip_prefix("现在").unwrap_or(line);
    line = line.strip_prefix("给我").unwrap_or(line);
    line = ["把衣服", "把身上的衣服", "把这身衣服"]
        .into_iter()
        .find_map(|p| line.strip_prefix(p))
        .unwrap_or(line)
        .trim_start();
    // “你能穿粉色校服吗” asks about eligibility. A request to change or
    // try something on is a different verb even if the ending is polite.
    let polite = polite && (!line.starts_with('穿') || line.starts_with("穿上"));
    let line = [
        "试穿一下",
        "试穿",
        "试试看",
        "试试",
        "换一下",
        "换上",
        "换成",
        "换回",
        "穿上",
        "穿一下",
        "换",
        "穿",
    ]
    .into_iter()
    .find_map(|v| line.strip_prefix(v))?
    .trim();
    let line = [
        "那件", "那套", "那条", "那身", "这件", "这套", "这条", "这身", "一件", "一套", "一条",
        "一身", "件", "套", "条", "身",
    ]
    .into_iter()
    .find_map(|p| line.strip_prefix(p))
    .unwrap_or(line)
    .trim();
    let request = ["可以吗", "好不好", "行吗", "好吗", "好么", "好嘛"]
        .into_iter()
        .find_map(|p| line.strip_suffix(p));
    if question && !polite && request.is_none() {
        return None;
    }
    let line = request.unwrap_or(line).trim_end_matches(['吧', '呀', '啦']);
    let line = if polite {
        line.strip_suffix('吗').unwrap_or(line)
    } else {
        line
    };
    Some(
        ["给我看看", "给我看", "试试", "看看"]
            .into_iter()
            .find_map(|p| line.strip_suffix(p))
            .unwrap_or(line)
            .trim_end_matches(['，', ',', ' ']),
    )
}

pub(super) fn request(text: &str) -> Option<&'static Style> {
    spoken(target(text)?)
}

pub(crate) fn inspect(actor: CharacterId, text: &str) -> Option<String> {
    let manual = text.strip_prefix("/换装").map(str::trim);
    if POCKET.iter().any(|s| text.contains(s)) {
        return Some("手机袖珍衣橱款式 · 在手机衣橱的「新款」页选择".into());
    }
    if actor == CharacterId::Gyaru
        && manual.or_else(|| target(text)).is_some_and(|s| {
            matches!(
                s,
                "辣妹日常装"
                    | "日常装"
                    | "原装"
                    | "默认装"
                    | "默认"
                    | "原来那套"
                    | "MainClothes"
                    | "base"
            )
        })
    {
        return Some("换装请求 · 辣妹日常装 · 以现场衣柜和姿势为准".into());
    }
    let choice = manual.and_then(spoken).or_else(|| request(text))?;
    let note = if !choice.supports(actor) {
        "当前角色不可穿"
    } else if actor == CharacterId::Crazy {
        "以现场衣柜和角色意愿为准"
    } else {
        "以现场衣柜和姿势为准"
    };
    Some(format!("换装请求 · {} · {note}", choice.title))
}

pub(crate) fn inspect_topic(text: &str) -> Option<String> {
    if text.starts_with('/') {
        return None;
    }
    let lower = text.to_lowercase();
    let names = STYLES
        .iter()
        .filter(|s| s.mentioned(&lower))
        .map(|s| s.title)
        .collect::<Vec<_>>();
    (!names.is_empty()).then(|| format!("服装话题 · {} · 这句话不会直接换装", names.join("、")))
}

/// Prompt a named query with just the relevant style, without exposing a
/// writable selection to a question, a declined change or an unavailable rig.
/// Exact requests are resolved by the direct route before model projection.
pub(super) fn describe(runtime: &mut GameRuntimeContext, lower: &str) -> bool {
    let Some(actor) = runtime.native.actor else {
        return false;
    };
    if let Some(name) = POCKET.iter().find(|name| lower.contains(**name)) {
        runtime.world.insert(
            "袖珍衣橱".into(),
            json!(format!(
                "「{name}」仅适用于手机小屋，在手机衣橱的「新款」页选择，不换现场服装"
            )),
        );
        return true;
    }
    let mut notes = Vec::new();
    let about_current = [
        "你穿的是什么",
        "穿的什么",
        "现在穿的是",
        "穿着什么",
        "身上这",
        "这身衣服",
        "这件衣服",
        "这套衣服",
        "你的穿着",
        "你身上的",
    ]
    .iter()
    .any(|s| lower.contains(s))
        && !["换", "穿上", "挑一", "选一", "试穿"]
            .iter()
            .any(|s| lower.contains(s));
    for style in STYLES {
        let active = runtime
            .world
            .get("当前服装")
            .is_some_and(|v| v == style.title);
        if !(style.mentioned(lower) || (active && about_current)) {
            continue;
        }
        let available = runtime
            .world
            .get("衣柜")
            .and_then(|v| v.as_array())
            .is_some_and(|items| items.iter().any(|v| v == style.title));
        let status = if !style.supports(actor) {
            if style.crazy_only {
                "仅疯狂米塔可穿"
            } else {
                "这个角色不可穿"
            }
        } else if active {
            "游戏确认正在穿"
        } else if available {
            "衣柜有此款"
        } else {
            "本轮衣柜没有此款"
        };
        notes.push(format!(
            "{}（{}）{}",
            style.title, status, style.description
        ));
    }
    if notes.is_empty() {
        return false;
    }
    runtime
        .world
        .insert("问到的款式（不代表已穿）".into(), json!(notes));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::CharacterId::*,
        generation::cappie::{self, context, desktop, scene},
    };
    use serde_json::Value;

    const CATALOG: &str = "Available Outfits. Copy IDs exactly.\n- base: original\n- SchoolClothes: sailor (variants: blue — ocean, black — ink, white — white)\nExamples: none\n- 粉色校服: pink\nPinkSchool: alias\n- 夜祷: special\n- 绯心蔷薇: special\nNocturne: alias\nTrueSelf: guarded";
    fn frame() -> Value {
        json!({"worldPlayer":"CrazyHouse","worldMita":"CrazyHouse","roomMita":1,"roomPlayer":1,
            "world_state":"Posture: standing.\n- outfit: SchoolClothes\n- variant: blue","runtime_static_catalog":CATALOG})
    }
    #[test]
    fn wardrobe29_enforces_the_nine_rigs_and_each_live_catalog() {
        for actor in CharacterId::ALL {
            let choices = scene::wardrobe_for(actor, CATALOG);
            let pink = actor != GameMaster;
            let scene = cappie::scene_for(actor, &frame());
            for (query, key, allowed) in [
                ("换上粉色校服", "粉色校服", pink),
                ("请你试穿粉色水手校服吧", "粉色校服", pink),
                ("我想看你穿粉色水手服", "粉色校服", pink),
                ("换成PinkSchool", "粉色校服", pink),
                ("/换装 pinkschool", "粉色校服", pink),
                ("能不能换上那套粉色校服？", "粉色校服", pink),
                ("你可以试穿粉校服吗？", "粉色校服", pink),
                ("请把衣服换成粉色的水手服", "粉色校服", pink),
                ("给我换一身粉红色的校服吧", "粉色校服", pink),
                ("试试修女服吧", "夜祷", actor != GameMaster),
                ("换上夜祷修女服给我看看", "夜祷", actor != GameMaster),
                ("/换装 NOCTURNE", "夜祷", actor != GameMaster),
                ("换那条酒红心饰哥特裙", "绯心蔷薇", actor == Crazy),
                ("换成RubyHeart吧", "绯心蔷薇", actor == Crazy),
            ] {
                assert_eq!(
                    choices.iter().filter(|s| s.as_str() == key).count(),
                    usize::from(allowed),
                    "{actor} {query}"
                );
                let order = cappie::direct(query, &scene);
                assert_eq!(
                    order
                        .as_ref()
                        .and_then(|d| d.segment.clothes.first())
                        .map(String::as_str),
                    allowed.then_some(key),
                    "{actor} {query}"
                );
            }
            assert!(!choices.iter().any(|k| k == "TrueSelf"));
        }
        let mut ctx = frame();
        ctx["runtime_static_catalog"] =
            json!("Available Outfits.\n- base: original\nExamples: 粉色校服");
        let rt = cappie::scene_for(Kind, &ctx);
        assert!(
            cappie::direct("换上粉色校服", &rt)
                .unwrap()
                .segment
                .clothes
                .is_empty()
        );
        ctx["worldMita"] = json!("KindHouse");
        ctx["runtime_static_catalog"] = json!(CATALOG);
        let rt = cappie::scene_for(Kind, &ctx);
        assert!(
            cappie::direct("试穿粉色校服", &rt)
                .unwrap()
                .segment
                .clothes
                .is_empty()
        );
    }
    #[test]
    fn wardrobe29_preserves_the_catalog_id_and_active_overlay() {
        for (actor, available, active, title) in [
            (Cappie, "PinkSchool", "粉色水手校服", "粉色校服"),
            (Crazy, "夜祷", "Nocturne", "夜祷"),
            (Crazy, "RubyHeart", "绯心蔷薇", "绯心蔷薇"),
        ] {
            let mut data = frame();
            data["runtime_static_catalog"] = json!(format!(
                "Available Outfits.\n- base: original\nExamples:\n- {available}：example\nCurrently wearing: {active}."
            ));
            let live = cappie::scene_for(actor, &data);
            assert_eq!(live.world["当前服装"], title);
            assert!(!live.world.contains_key("当前款式"));
            let panel = desktop::view(Some(actor), &data);
            assert_eq!(panel.wardrobe, title);
            assert_eq!(
                panel
                    .rows
                    .iter()
                    .filter(|row| row.group == "wear" && row.active && row.title == title)
                    .count(),
                1
            );
            let order = cappie::direct(&format!("/换装 {title}"), &live).unwrap();
            assert_eq!(order.segment.clothes, [available]);
            assert!(cappie::known_outfit(available));
        }
        let rt = cappie::scene_for(Kind, &frame());
        for (alias, key) in [
            ("粉色水手校服", "粉色校服"),
            ("纯白水手校服", "SchoolClothes, white"),
            ("海蓝水手校服", "SchoolClothes, blue"),
            ("墨黑水手校服", "SchoolClothes, black"),
        ] {
            let order = cappie::direct(&format!("穿上{alias}吧"), &rt).unwrap();
            assert_eq!(order.segment.clothes, [key]);
        }
    }
    #[test]
    fn wardrobe29_gyaru_restore_is_distinct_and_never_offers_the_donor_catalog() {
        let mut frame = frame();
        let catalog = "Available Outfits.\n- base: default\n- MainClothes: donor (variants: standard_gothic_costume — donor)\n- SchoolClothes: donor\nExamples: none\n- 粉色校服: pink\n- 夜祷: dark\n兔女郎：lapin\n- 绯心蔷薇: only Crazy\nCatMelody: only Cappie\nCurrently wearing: Nocturne.";
        frame["runtime_static_catalog"] = json!(catalog);
        frame["worldMita"] = json!("GyaruHouse");
        frame["worldPlayer"] = json!("GyaruHouse");
        frame["world_state"] = json!("Posture: standing.\n- outfit: MainClothes\n- variant: none");
        let mut live = cappie::scene_for(Gyaru, &frame);
        assert_eq!(
            live.world["衣柜"],
            json!(["辣妹日常装", "粉色校服", "夜祷", "兔女郎"])
        );
        assert_eq!(live.world["当前服装"], "夜祷");
        let panel = desktop::view(Some(Gyaru), &frame);
        assert_eq!(panel.rows.iter().filter(|r| r.group == "wear").count(), 4);
        assert!(
            panel
                .rows
                .iter()
                .any(|r| r.group == "wear" && r.active && r.title == "夜祷")
        );
        for text in [
            "换回辣妹日常装",
            "换回日常装吧",
            "换回原装",
            "/换装 原装",
            "/换装 1",
        ] {
            let order = cappie::direct(text, &live).unwrap();
            assert_eq!(order.segment.clothes, ["MainClothes"], "{text}");
            assert!(
                order
                    .action_brief(text, Gyaru)
                    .unwrap()
                    .contains("辣妹日常装")
            );
        }
        for bad in [
            "换上经典装",
            "/换装 MainClothes:standard_gothic_costume",
            "换上校服",
            "换上绯心蔷薇",
        ] {
            assert!(
                cappie::direct(bad, &live).is_none_or(|d| d.segment.clothes.is_empty()),
                "{bad}"
            );
        }
        context::focus(&mut live, "你现在穿的是什么呀？", None);
        let prompt = context::snapshot(&live);
        assert!(prompt.contains("头纱") && prompt.contains("游戏确认正在穿"));
        assert!(!prompt.contains("standard_gothic_costume") && !prompt.contains("SchoolClothes"));
        assert!(cappie::wardrobe(Gyaru, Some(&live)).is_empty());
        // A read-only report can confirm the active overlay even if the menu is absent.
        frame["runtime_static_catalog"] = json!("Currently wearing: PinkSchool.");
        let read_only = cappie::scene_for(Gyaru, &frame);
        assert_eq!(read_only.world["当前服装"], "粉色校服");
        assert!(cappie::wardrobe(Gyaru, Some(&read_only)).is_empty());
    }
    #[test]
    fn wardrobe29_questions_and_pocket_looks_cannot_equip_a_house_outfit() {
        for line in [
            "能穿粉色校服吗？",
            "换上粉色校服？",
            "换上夜祷了吗",
            "你喜欢哪套，夜祷还是绯心蔷薇？",
            "不要换粉色校服",
            "如果换成粉色校服怎么样？",
            "她说换上粉色校服",
            "我想问夜祷修女服是什么样的",
            "刚才你穿过绯心蔷薇吗",
            "换上樱雪垂耳",
            "换上夜猫铃铛",
            "试试薄荷花园",
            "换上冬日莓果",
        ] {
            let mut rt = cappie::scene_for(Crazy, &frame());
            assert!(
                cappie::direct(line, &rt).is_none_or(|d| d.segment.clothes.is_empty()),
                "{line}"
            );
            context::focus(&mut rt, line, None);
            assert!(cappie::wardrobe(Crazy, Some(&rt)).is_empty(), "{line}");
            assert!(!rt.native.focus.unwrap().choose_outfit, "{line}");
            assert!(
                context::snapshot(&rt).contains(if POCKET.iter().any(|n| line.contains(n)) {
                    "袖珍衣橱"
                } else {
                    "问到的款式"
                })
            );
        }
        let mut plain = cappie::scene_for(Crazy, &frame());
        context::focus(&mut plain, "今天怎么样", None);
        assert!(!context::snapshot(&plain).contains("樱花刺绣"));
    }
}
