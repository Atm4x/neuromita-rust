//! Read the named participant and milestones emitted by DateWalk.Describe.
//! All facts belong to one Native snapshot. Only Unity knows when a trip
//! ends or its actor, house or 30-minute return window is no longer valid.
use crate::character::CharacterId;
use serde_json::{Map, Value, json};

#[derive(Clone, Copy)]
enum Subject {
    Both,
    Player,
    Actor,
}

use Subject::*;

struct Fact(&'static str, Subject, &'static str);

const NOW: &[Fact] = &[
    Fact("wheel", Both, "正在同乘摩天轮"),
    Fact("wheel_top", Both, "乘摩天轮到达最高点"),
    Fact("wheel_hold", Both, "同乘的摩天轮已暂停"),
    Fact("wheel_top_hold", Both, "同乘的摩天轮暂停在最高点"),
    Fact("train", Both, "正在同乘环城夜车"),
    Fact("train_hand", Both, "正在环城夜车上牵手"),
    Fact("train_solo", Player, "独自乘坐环城夜车"),
    Fact("keys_ready", Player, "刚在钢琴前就座，还没开始弹"),
    Fact("keys", Player, "正在弹钢琴"),
    Fact("mita_ready", Actor, "在钢琴前准备演奏"),
    Fact("practice", Actor, "正在用钢琴练习和弦"),
    Fact("practice_done", Actor, "刚弹完钢琴和弦练习"),
    Fact("echo", Actor, "正在用钢琴回弹玩家的旋律"),
    Fact("echo_done", Actor, "刚回弹完玩家的旋律"),
    Fact("claw", Player, "正在玩娃娃机"),
    Fact("prize", Player, "在娃娃机上抓到了玩偶"),
    Fact("arcade0", Player, "正在玩街机《星光弹球》"),
    Fact("arcade1", Player, "正在玩街机《夜航》"),
    Fact("arcade2", Player, "正在玩街机《心跳接力》"),
];

const ENDED: &[Fact] = &[
    Fact("wheel_board", Both, "一起进入了摩天轮舱"),
    Fact("wheel", Both, "一起坐过摩天轮"),
    Fact("wheel_high", Both, "一起坐摩天轮到了最高点"),
    Fact("wheel_full", Both, "一起坐完一整圈摩天轮"),
    Fact("train", Both, "一起坐过环城夜车"),
    Fact("train_full", Both, "一起坐完环城夜车全程"),
    Fact("train_solo", Player, "独自坐过环城夜车"),
    Fact("keys", Player, "弹过钢琴"),
    Fact("practice", Actor, "练过钢琴和弦"),
    Fact("practice_done", Actor, "弹完了钢琴和弦练习"),
    Fact("echo", Actor, "回弹了玩家旋律中的音符"),
    Fact("echo_done", Actor, "回弹完了玩家的旋律"),
    Fact("claw", Player, "玩过娃娃机"),
    Fact("prize", Player, "在娃娃机上抓到了玩偶"),
    Fact("arcade0", Player, "玩过街机《星光弹球》"),
    Fact("arcade1", Player, "玩过街机《夜航》"),
    Fact("arcade2", Player, "玩过街机《心跳接力》"),
];

fn describe(table: &[Fact], key: &str, who: CharacterId) -> Option<String> {
    let Fact(_, subject, action) = table.iter().find(|entry| entry.0 == key)?;
    let name = match subject {
        Both => "两人",
        Player => "玩家",
        Actor => crate::panel::model::label(who),
    };
    Some(format!("{name}{action}"))
}

pub(super) fn capture(world: &mut Map<String, Value>, ctx: &Value, actor: CharacterId) {
    let Some(wire) = ctx["cityVisit"].as_str().filter(|s| s.len() <= 128) else {
        return;
    };
    let mut fields = wire.split('|');
    let (Some(partner), Some(current), Some(history), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return;
    };
    let city = ctx["worldPlayer"] == "ZeroCityDate";
    if CharacterId::native(partner) != Some(actor)
        || ctx.get("character_id").is_some_and(|id| {
            !id.is_null() && id != "" && id.as_str().and_then(CharacterId::native) != Some(actor)
        })
        || ctx["worldPlayer"] != ctx["worldMita"]
        || !(city || ctx["worldPlayer"] == "InfinityDate" || world.contains_key("角色所在住宅"))
    {
        return;
    }
    if city && let Some(line) = describe(NOW, current, actor) {
        world.insert("当前同行活动".into(), json!(line));
    }
    // Unity normally de-duplicates and keeps eight. Never extend that
    // window even when an older client sends duplicates or unknown IDs.
    let mut recent = Vec::new();
    for key in history.rsplit(',').take(8) {
        if let Some(line) = describe(ENDED, key, actor)
            && !recent.contains(&line)
        {
            recent.push(line);
        }
    }
    if !recent.is_empty() {
        recent.reverse();
        world.insert("最近同行已结束的活动".into(), json!(recent.join("，随后")));
    }
}

pub(in crate::generation::cappie) fn report(
    runtime: &crate::game_context::GameRuntimeContext,
) -> String {
    let field = |key: &str| runtime.world.get(key).and_then(Value::as_str);
    let mut message = String::new();
    if let Some(now) = field("当前同行活动") {
        message.push_str(&format!("{now}。"));
    }
    if let Some(past) = field("最近同行已结束的活动") {
        message.push_str(&format!("最近一次同行中，{past}。"));
    }
    if message.is_empty() {
        "游戏还没有回报这次同行的活动记录。".into()
    } else {
        message
    }
}

pub(in crate::generation::cappie) fn relevant(text: &str) -> bool {
    names_activity(text)
        || [
            "刚刚",
            "刚才",
            "之前",
            "上次",
            "方才",
            "记得",
            "刚回",
            "玩了",
            "玩过",
            "做了",
            "玩什么",
            "去了",
            "干了",
            "经历",
            "一起玩",
            "同行",
            "约会",
            "回忆",
            "外出",
            "去过",
        ]
        .iter()
        .any(|w| text.contains(w))
}

pub(super) fn names_activity(text: &str) -> bool {
    [
        "全程",
        "一圈",
        "最高点",
        "到顶",
        "提前",
        "拿到",
        "零点",
        "环城",
        "花店街",
        "摩天轮",
        "观景",
        "车站",
        "夜车",
        "火车",
        "坐车",
        "弹了",
        "弹的",
        "弹过",
        "回弹",
        "琴",
        "练习",
        "和弦",
        "演奏",
        "旋律",
        "街机",
        "星光弹球",
        "游戏厅",
        "游乐厅",
        "夜航",
        "心跳接力",
        "娃娃",
        "玩偶",
        "抓到",
        "抓奖",
        "奖品",
    ]
    .iter()
    .any(|w| text.contains(w))
}
