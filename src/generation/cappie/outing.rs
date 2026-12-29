//! Native20 DateWalk overlays a temporary venue on the live snapshot only.
//! World registry rooms, furniture and saves still refer to the house.
use crate::game_context::GameRuntimeContext;
use serde_json::{Map, Value, json};

#[cfg(test)]
mod tests;
pub(super) mod visit;

/// Slash queries read the local frame. A spoken question gets the same facts,
/// but continues through the character's normal dialogue route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Inquiry {
    Place,
    Visit,
}

impl Inquiry {
    pub(crate) fn command(text: &str) -> Option<Self> {
        match text.trim_end_matches(['。', '！', '!', '？', '?']).trim() {
            "/位置" | "/外出位置" | "/在哪" | "/地点" | "/我在哪" | "/当前位置" | "/我们在哪" => {
                Some(Self::Place)
            }
            "/同行记录" | "/同行活动" | "/活动记录" | "/外出记录" => {
                Some(Self::Visit)
            }
            _ => None,
        }
    }

    pub(crate) fn question(text: &str) -> Option<Self> {
        if text.starts_with('/') {
            return None;
        }
        let has = |words: &[&str]| words.iter().any(|s| text.contains(s));
        if has(&[
            "谁家",
            "谁的家",
            "谁的房",
            "你家吗",
            "我家吗",
            "你的家吗",
            "我的家吗",
            "你家还是",
            "我家还是",
            "谁是主人",
            "谁是屋主",
            "是谁的客人",
            "这是哪",
            "这里是哪",
            "什么地方",
            "哪个街区",
            "哪间房",
            "哪个房间",
            "当前位置",
            "我们在哪",
            "咱们在哪",
            "我在哪",
            "你在哪",
            "现在在哪",
            "分别在哪",
            "到了哪里",
            "到了哪儿",
            "回家怎么走",
            "怎么回家",
            "怎么回去",
        ]) {
            return Some(Self::Place);
        }
        if has(&[
            "在做什么",
            "在干什么",
            "在玩什么",
            "玩了啥",
            "做了什么",
            "玩了什么",
            "做了啥",
            "去了哪",
            "去过哪",
            "干了什么",
            "玩过什么",
            "同行记录",
            "同行活动",
        ]) || (visit::names_activity(text)
            && has(&[
                "谁",
                "刚才",
                "刚刚",
                "之前",
                "上次",
                "还记得",
                "了没",
                "了吗",
                "有没有",
                "过吗",
            ]))
        {
            return Some(Self::Visit);
        }
        None
    }

    pub(crate) fn preview(self) -> &'static str {
        match self {
            Self::Place => "查询地点和同行活动 · 由当前场景提供",
            Self::Visit => "查询最近同行活动 · 以游戏实际记录为准",
        }
    }
}

pub(super) fn residence_note(runtime: &GameRuntimeContext) -> &'static str {
    let field = |key: &str| runtime.world.get(key).and_then(Value::as_str);
    let Some(house) = field("角色所在住宅") else {
        return "屋主未知，不凭装修、人物或旧对话猜测";
    };
    if house == "玩家的家" {
        "玩家是屋主，你来做客"
    } else if house.strip_suffix("的家") == field("场景角色") {
        "这是你自己的家，玩家不是屋主"
    } else {
        "屋主是另一位角色，你是客人"
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Venue {
    City,
    Gallery,
}

impl Venue {
    fn read(v: &Value) -> Option<Self> {
        match v.as_str()? {
            "ZeroCityDate" => Some(Self::City),
            "InfinityDate" => Some(Self::Gallery),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::City => "零点环城",
            Self::Gallery => "无限回廊",
        }
    }
}

pub(crate) fn active(context: &Value) -> bool {
    ["worldPlayer", "worldMita"]
        .iter()
        .any(|k| Venue::read(&context[*k]).is_some())
}

pub(super) fn split(context: &Value) -> bool {
    Venue::read(&context["worldPlayer"]) != Venue::read(&context["worldMita"])
}

/// The registry's house rooms are stale during a DateWalk. Use only known,
/// shared stops from the same venue for a conversational handoff.
pub(crate) fn shared_stop(ctx: &Value) -> Option<(&'static str, &'static str)> {
    let venue = Venue::read(&ctx["worldPlayer"])?;
    if split(ctx) {
        return None;
    }
    let info = Detail::read(venue, ctx);
    let stop = info.actor?;
    if venue == Venue::City && info.player != Some(stop) {
        return None;
    }
    Some((venue.label(), stop))
}

/// The venue is hundreds of metres from the original house. Room numbers
/// alone are ambiguous. Use only the live measured distance, never dialogue,
/// cached proximity, the fallback world_state text, or a missing/zero value.
pub(crate) fn carried_nearby(ctx: &Value) -> bool {
    let distance = ctx["distance"].as_f64().or_else(|| {
        ctx["distance"]
            .as_str()?
            .trim()
            .replace(',', ".")
            .parse()
            .ok()
    });
    Venue::read(&ctx["worldPlayer"]).is_some()
        && ctx["worldMita"]
            .as_str()
            .and_then(|id| id.strip_suffix("House"))
            .and_then(crate::character::CharacterId::parse)
            .is_some_and(|owner| owner.in_native_scene())
        && ctx["roomPlayer"] == -1
        && ctx["roomMita"] == -1
        && distance.is_some_and(|m| m > 0.0 && m <= 4.0)
        && ["cityMita", "cityPlayer", "outingHolding", "outingSeated"]
            .iter()
            .all(|key| ctx.get(*key).is_none())
        && ctx["world_state"]
            .as_str()
            .is_some_and(|s| s.contains("Posture: standing"))
        && !super::interacting(ctx)
}

// City40 DateWalk.District and Rider. Only canonical names may reach the
// panel or the prompt, including when the optional text block is truncated.
const DISTRICTS: &[&str] = &[
    "摩天轮 07 号舱",
    "环城夜车",
    "零点琴房",
    "星愿广场摩天轮站台",
    "星愿广场",
    "高架步道",
    "家庭放映室",
    "初见卧室",
    "点歌台",
    "草莓茶亭",
    "星光游乐厅",
    "玩偶工坊",
    "花店街星叶公寓 13 号门口",
    "环城夜车站台",
    "花店街",
    "零点邮局广场",
    "摩天轮步道",
    "西桥",
    "东桥",
    "环城步道",
];
const RIBBON: &str = "沿拱廊向任意一边走，台阶下系着蝴蝶结的门通往零点环城花店街，普通门可以回家。";
const RIBBON_HINT: &str = "沿拱廊往任一方向走，台阶下的蝴蝶结门通往零点环城花店街";

fn district(name: &str) -> Option<&'static str> {
    DISTRICTS.iter().copied().find(|&s| name == s)
}

#[derive(Default)]
struct Detail {
    actor: Option<&'static str>,
    player: Option<&'static str>,
    held: Option<bool>,
}

impl Detail {
    fn read(venue: Venue, ctx: &Value) -> Self {
        let mut info = detail(venue, ctx["world_state"].as_str().unwrap_or("")).unwrap_or_default();
        if venue == Venue::City
            && (ctx.get("cityMita").is_some() || ctx.get("cityPlayer").is_some())
        {
            let actor = ctx["cityMita"].as_str().and_then(district);
            let player = ctx["cityPlayer"].as_str().and_then(district);
            // Never combine a stale line with different live coordinates.
            if (actor, player) != (info.actor, info.player) {
                info = Self {
                    actor,
                    player,
                    held: None,
                };
            }
        }
        if let Some(held) = ctx["outingHolding"].as_bool() {
            info.held = Some(held);
            if venue == Venue::Gallery {
                info.actor = Some(RIBBON_HINT);
            }
        }
        info
    }

    fn seated(&self, ctx: &Value) -> bool {
        [self.actor, self.player]
            .into_iter()
            .any(|place| match place {
                Some("摩天轮 07 号舱" | "环城夜车") => true,
                Some("零点琴房") => ctx["outingSeated"] == true,
                _ => false,
            })
    }
}

// Legacy reports are accepted only as complete, known DateWalk sentences.
fn detail(venue: Venue, state: &str) -> Option<Detail> {
    let mut lines = state.lines().map(str::trim);
    lines.find(|s| *s == "--- LOCATION INFO ---")?;
    let line = lines
        .next()?
        .strip_prefix(venue.label())?
        .strip_prefix("。你和玩家一起外出。")?;
    let (near, held) = if let Some(s) = line.strip_suffix("两人正在牵手。") {
        (s, true)
    } else {
        (line.strip_suffix("两人现在没有牵手。")?, false)
    };
    let mut info = Detail {
        held: Some(held),
        ..Default::default()
    };
    info.actor = Some(match venue {
        Venue::Gallery => match near {
            RIBBON => RIBBON_HINT,
            "红色钟门已经出现。台阶下写着零点环城的钟门通往花店街，普通门可以回家。" => {
                "红色钟门已出现，可前往花店街"
            }
            "沿拱廊往前走一段才会出现通往零点环城的钟门，普通门可以回家。" => {
                "拱廊，继续向前才会出现钟门"
            }
            _ => return None,
        },
        Venue::City => {
            let line = near.strip_suffix("。星叶公寓 13 号门可以一起回家。")?;
            if let Some(both) = line.strip_prefix("你和玩家都在") {
                let place = district(both)?;
                info.player = Some(place);
                place
            } else if let Some(pair) = line.strip_prefix("你在") {
                let (actor, player) = pair.split_once("，玩家在")?;
                info.player = Some(district(player)?);
                district(actor)?
            } else {
                match line.strip_prefix("玩家在")? {
                    "摩天轮 07 号舱内，正和你一起观景" => "摩天轮 07 号舱",
                    "星愿广场的摩天轮站台" => "星愿广场的摩天轮站台",
                    "星愿广场的高架步道" => "星愿广场的高架步道",
                    "家庭放映室附近" => "家庭放映室附近",
                    "初见卧室附近" => "初见卧室附近",
                    "星光游乐厅，能玩抓娃娃机和街机" => {
                        "星光游乐厅，可玩抓娃娃机和街机"
                    }
                    "玩偶工坊附近" => "玩偶工坊附近",
                    "花店街南端的星叶公寓 13 号门口" => {
                        "花店街南端的星叶公寓 13 号门口"
                    }
                    "花店街，向北通往零点邮局" => "花店街，向北通往零点邮局",
                    "零点邮局前的广场" => "零点邮局前的广场",
                    "通往摩天轮的步道" => "通往摩天轮的步道",
                    "环城步道" => "环城步道",
                    _ => return None,
                }
            }
        }
    });
    Some(info)
}

pub(super) fn capture(
    world: &mut Map<String, Value>,
    ctx: &Value,
    character: crate::character::CharacterId,
) {
    visit::capture(world, ctx, character);
    let who = crate::panel::model::label(character);
    let room = format!("{who}房间");
    let player = Venue::read(&ctx["worldPlayer"]);
    let actor = Venue::read(&ctx["worldMita"]);
    for (place, field) in [(player, "玩家房间"), (actor, room.as_str())] {
        if let Some(venue) = place {
            world.insert(field.into(), json!(venue.label()));
        }
    }
    let Some(venue) = player.filter(|v| Some(*v) == actor) else {
        return;
    };
    world.insert("外出地点".into(), json!(venue.label()));
    let home = if venue == Venue::Gallery {
        "普通门可以回家"
    } else {
        "星叶公寓 13 号门可以回家"
    };
    let mut position = format!("我们一起在{}", venue.label());
    let detail = Detail::read(venue, ctx);
    let nearby = match (detail.actor, detail.player) {
        (Some(a), Some(p)) if a == p => Some(a.to_string()),
        (Some(a), Some(p)) => Some(format!("{who}在{a}，玩家在{p}")),
        (Some(a), None) if ctx.get("cityMita").is_some() && venue == Venue::City => {
            Some(format!("{who}在{a}"))
        }
        (Some(a), None) => Some(a.to_owned()),
        (None, Some(p)) => Some(format!("玩家在{p}")),
        _ => None,
    };
    if let Some(near) = nearby {
        position.push_str(&format!("，{near}"));
        world.insert("附近".into(), json!(near));
    }
    if detail.seated(ctx) {
        world.insert("外出乘坐中".into(), json!(true));
        world.insert(format!("{who}当前姿势"), json!("坐着"));
        if detail.actor == Some("零点琴房") {
            position.push_str("，已在琴房入座");
        }
    }
    if let Some(held) = detail.held {
        let hands = if held { "正在牵手" } else { "没有牵手" };
        world.insert("牵手状态".into(), json!(hands));
        position.push_str(&format!("。我们{hands}"));
    }
    world.insert("位置".into(), json!(format!("{position}。{home}。")));
}

// A new hand-holding proposal still requires the client's live HH2 proof.
pub(crate) fn restriction(
    scene: &GameRuntimeContext,
    allowed_on_foot: bool,
) -> Option<&'static str> {
    let world = &scene.world;
    if !world.contains_key("外出地点") {
        return None;
    }
    if world.get("外出乘坐中") == Some(&Value::Bool(true)) {
        if world.get("附近").and_then(Value::as_str) == Some("零点琴房") {
            return Some("我们在琴房入座了，先结束演奏再互动吧。");
        }
        return Some("我们还在乘坐中，等回到地面再互动吧。");
    }
    if world.get("牵手状态").and_then(Value::as_str) == Some("正在牵手") {
        return Some("我们已经牵着手了，按 E 可以松手。");
    }
    (!allowed_on_foot).then_some("我们在外面散步，先回家再做这个动作吧。")
}

pub(super) fn location(runtime: &GameRuntimeContext) -> String {
    let get = |key: &str| runtime.world.get(key).and_then(Value::as_str);
    if get("外出地点").is_some()
        && let Some(info) = get("位置")
    {
        return match get("当前同行活动") {
            Some(activity) => format!("{info}{activity}。"),
            None => info.to_owned(),
        };
    }
    let who = get("场景角色").unwrap_or("米塔");
    let mine = get(&format!("{who}房间"));
    let player = get("玩家房间");
    if let (Some(house), Some(theirs)) = (get("角色所在住宅"), get("玩家所在住宅")) {
        if house != theirs {
            return format!("你在{theirs}，我在{house}，我们在不同世界。");
        }
        return match (player, mine) {
            (Some(a), Some(b)) if a == b => format!("我们都在{house}的{a}。"),
            (Some(a), Some(b)) => format!("我们都在{house}。你在{a}，我在{b}。"),
            _ => format!("我们都在{house}。"),
        };
    }
    let mine = mine.or_else(|| get("角色所在住宅"));
    let player = player.or_else(|| get("玩家所在住宅"));
    match (get("位置"), player, mine) {
        (Some(info), Some(place), _) => format!("玩家在{place}。{info}。"),
        (Some(info), _, _) => format!("{info}。"),
        (_, Some(a), Some(b)) if a == b => format!("我们都在{a}。"),
        (_, Some(a), Some(b)) => format!("你在{a}，我在{b}。"),
        (_, Some(a), _) => format!("你在{a}，我的位置还没确认。"),
        (_, _, Some(b)) => format!("我在{b}，你的位置还没确认。"),
        _ => "游戏还没有回报当前位置。".into(),
    }
}
