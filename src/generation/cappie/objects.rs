//! Dynamic Native inventory and room affordances. Accept only exact names
//! from this turn. Neither a model tag nor a stale desktop row is authority.
use super::{Direct, interacting, restricted};
use crate::panel::model::ActionRow;
use serde_json::Value;

#[derive(Default, Debug)]
struct Items {
    near: Vec<String>,
    hand: Vec<String>,
    bag: Vec<String>,
    left: Option<String>,
    right: Option<String>,
    room: Vec<(String, bool, String)>,
    blocked: bool,
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 70
        && !name
            .chars()
            .any(|c| c.is_control() || "|:：<>[]{}\"'`\\/".contains(c))
        && !["empty", "none", "null", "unknown", "-"]
            .iter()
            .any(|s| name.eq_ignore_ascii_case(s))
}

fn entries(raw: &str) -> Vec<String> {
    let Some(raw) = raw
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
    else {
        return vec![];
    };
    let mut names = Vec::new();
    for name in raw.split(',').map(str::trim).take(48) {
        if valid(name) && !names.iter().any(|s| s == name) {
            names.push(name.to_owned());
        }
    }
    names
}

fn from_context(context: &Value) -> Items {
    if super::outing::active(context) {
        return Items {
            blocked: true,
            ..Default::default()
        };
    }
    let mut items = Items {
        blocked: restricted(context) || interacting(context) || context["panel_busy"] == true,
        ..Default::default()
    };
    let state = context["world_state"].as_str().unwrap_or("");
    for line in state.lines().map(str::trim) {
        if let Some(x) = line.strip_prefix("Nearby items you can interact with: ") {
            items.near = entries(x)
        }
        if let Some(x) = line
            .strip_prefix("Nearby hand-only items ")
            .and_then(|s| s.split_once(": ").map(|(_, v)| v))
        {
            items.hand = entries(x)
        }
        if let Some(x) = line.strip_prefix("Inventory: ") {
            items.bag = entries(x)
        }
        if let Some(x) = line
            .strip_prefix("Left hand: ")
            .map(str::trim)
            .filter(|v| valid(v))
        {
            items.left = Some(x.to_owned())
        }
        if let Some(x) = line
            .strip_prefix("Right hand: ")
            .map(str::trim)
            .filter(|v| valid(v))
        {
            items.right = Some(x.to_owned())
        }
    }
    items.near.retain(|name| !items.hand.contains(name));
    for key in [
        "available_interactions",
        "runtime_rules",
        "runtime_capabilities",
        "world_state",
    ] {
        let Some(source) = context[key].as_str() else {
            continue;
        };
        for line in source.lines().map(str::trim) {
            let Some((name, rest)) = line.strip_prefix("- '").and_then(|s| s.split_once("' ("))
            else {
                continue;
            };
            let Some((tip, state)) = rest.rsplit_once(") [") else {
                continue;
            };
            if !valid(name) || !state.starts_with("Available]") && !state.starts_with("Taken") {
                continue;
            }
            let ok = state == "Available]";
            let note = if state.contains("only after:") {
                "需要先完成前置互动".into()
            } else if !ok {
                "已被占用".into()
            } else {
                tip.chars().filter(|c| !c.is_control()).take(68).collect()
            };
            if let Some(entry) = items.room.iter_mut().find(|(k, _, _)| k == name) {
                if !ok {
                    entry.1 = false;
                    entry.2 = note
                }
            } else if items.room.len() < 80 {
                items.room.push((name.to_owned(), ok, note));
            }
        }
    }
    items
}

const COMMANDS: [(&str, &str); 8] = [
    ("拿起", "take"),
    ("收进背包", "collect"),
    ("右手装备", "equip_right"),
    ("左手装备", "equip_left"),
    ("放下", "drop"),
    ("放回原处", "return"),
    ("收起右手", "unequip_right"),
    ("收起左手", "unequip_left"),
];

fn caption(name: &str) -> &str {
    known_caption(name).unwrap_or(name)
}

fn known_caption(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "cup" | "mug" => "杯子",
        "teapot" => "茶壶",
        "apple" => "苹果",
        "book" => "书",
        "pillow" => "枕头",
        "duck" | "rubber duck" => "小黄鸭",
        "phone" => "手机",
        "flashlight" => "手电筒",
        "ball" => "球",
        "can" => "易拉罐",
        "carrot" => "胡萝卜",
        "cola" => "可乐",
        "bottle" => "瓶子",
        "plate" => "盘子",
        "chair" => "椅子",
        "sofa" => "沙发",
        "sofa center" => "沙发中间",
        "sofa left_1" => "沙发左一",
        "sofa left_2" => "沙发左二",
        "sofa right_1" => "沙发右一",
        "sofa right_2" => "沙发右二",
        "sofa lie" => "躺在沙发上",
        "sofa up back" => "沙发后侧",
        "sofa up front" => "沙发前侧",
        "bed sit" => "坐床边",
        "bed prepare sleep" => "床上准备入睡",
        "sit bedroomchair" => "坐卧室椅子",
        "tv remote" | "remote" => "遥控器",
        "guitar" => "吉他",
        "teddy bear" => "泰迪熊",
        "bread" => "面包",
        "knife" => "刀",
        "spoon" => "勺子",
        "key" => "钥匙",
        _ => return None,
    })
}

/// Only table entries can be quoted in the next turn. Arbitrary scene IDs
/// and inventory names stay in the local catalogue.
pub(crate) fn interaction_title(raw: &str) -> String {
    if let Some(item) = raw.strip_prefix("item|") {
        if let Some((op, name)) = item.split_once('|')
            && let Some((verb, _)) = COMMANDS.iter().find(|(_, key)| *key == op)
        {
            return format!("{verb}{}", known_caption(name).unwrap_or("道具"));
        }
        return "道具互动".into();
    }
    known_caption(raw).unwrap_or("场景互动").into()
}

impl Items {
    fn allowed(&self, op: &str, name: &str) -> bool {
        if self.blocked {
            return false;
        }
        let contains = |set: &[String]| set.iter().any(|n| n == name);
        let right = self.right.as_deref() == Some(name);
        let left = self.left.as_deref() == Some(name);
        match op {
            "take" => {
                (contains(&self.near) || contains(&self.hand))
                    && (self.left.is_none() || self.right.is_none())
            }
            "collect" => contains(&self.near) && !contains(&self.hand),
            "equip_right" => contains(&self.bag) && self.right.is_none() && !left,
            "equip_left" => contains(&self.bag) && self.left.is_none() && !right,
            "unequip_left" => left && contains(&self.bag),
            "unequip_right" => right && contains(&self.bag),
            "return" => right || left || contains(&self.bag),
            "drop" => contains(&self.bag),
            _ => false,
        }
    }
    fn rows(&self) -> Vec<ActionRow> {
        let mut rows = vec![];
        for (group, names) in [
            ("附近", self.near.as_slice()),
            ("仅限手持", self.hand.as_slice()),
            ("背包", self.bag.as_slice()),
            ("右手", self.right.as_slice()),
            ("左手", self.left.as_slice()),
        ] {
            for name in names {
                let mut row = ActionRow::new("item", caption(name), name, group);
                for (label, key) in COMMANDS {
                    if self.allowed(key, name)
                        && (match group {
                            "附近" | "仅限手持" => key == "take" || key == "collect",
                            "背包" => {
                                matches!(key, "equip_right" | "equip_left" | "drop" | "return")
                            }
                            "左手" => matches!(key, "return" | "unequip_left"),
                            _ => matches!(key, "return" | "unequip_right"),
                        })
                    {
                        row.add(label, format!("/道具 {label} {name}"));
                    }
                }
                rows.push(row)
            }
        }
        for (name, available, detail) in &self.room {
            let mut row = ActionRow::new("room", caption(name), name, detail);
            if !self.blocked && *available {
                row.add("互动", format!("/场景 {name}"));
            }
            rows.push(row);
        }
        rows
    }
}

pub(crate) fn rows(context: &Value) -> Vec<ActionRow> {
    from_context(context).rows()
}

pub(crate) fn describe(context: &Value) -> Option<String> {
    let items = from_context(context);
    if items.bag.is_empty()
        && items.near.is_empty()
        && items.hand.is_empty()
        && items.left.is_none()
        && items.right.is_none()
    {
        return None;
    }
    Some(format!(
        "左手 {}，右手 {}。背包 {}。附近 {}。仅限手持 {}。",
        items.left.as_deref().unwrap_or("空"),
        items.right.as_deref().unwrap_or("空"),
        list(&items.bag),
        list(&items.near),
        list(&items.hand)
    ))
}

fn list(s: &[String]) -> String {
    if s.is_empty() {
        "无".into()
    } else {
        s.iter()
            .take(10)
            .map(|s| caption(s))
            .collect::<Vec<_>>()
            .join("、")
    }
}

/// Furniture is only actionable when this exact identifier is available in
/// the current room. In particular, an occupied seat never selects another.
pub(crate) fn furniture(text: &str) -> Option<&'static str> {
    let mut line = text.trim().trim_end_matches(['。', '？', '！', '?', '!']);
    for prefixes in [
        &["请你", "那你", "麻烦你", "请", "你"][..],
        &["能不能", "可不可以", "可以", "能"],
        &["先", "现在", "试着"],
        &["去", "到那边去"],
    ] {
        line = prefixes
            .iter()
            .find_map(|p| line.strip_prefix(p))
            .unwrap_or(line);
    }
    for suffixes in [
        &["可以吗", "好不好", "好吗", "行吗", "吧", "呀", "吗", "呗"][..],
        &[
            "休息一下",
            "坐一会儿",
            "坐一会",
            "坐一下",
            "坐坐",
            "一会儿",
            "一会",
            "一下",
        ],
    ] {
        line = suffixes
            .iter()
            .find_map(|p| line.strip_suffix(p))
            .unwrap_or(line)
            .trim_end_matches(['，', ',']);
    }
    Some(match line {
        "坐在床边" | "坐到床边" | "坐床边" | "坐在床上" | "坐到床上" | "坐床上" => {
            "Bed sit"
        }
        "坐到沙发上" | "坐沙发" | "坐到沙发" | "坐在沙发上" | "坐沙发上" | "坐在沙发中间"
        | "坐到沙发中间" | "坐沙发中间" => "Sofa center",
        "坐在沙发左一" | "坐沙发左一" | "坐到沙发左一" => "Sofa left_1",
        "坐在沙发左二" | "坐沙发左二" | "坐到沙发左二" => "Sofa left_2",
        "坐在沙发右一" | "坐沙发右一" | "坐到沙发右一" => "Sofa right_1",
        "坐在沙发右二" | "坐沙发右二" | "坐到沙发右二" => "Sofa right_2",
        "坐在沙发后侧" | "坐到沙发后侧" | "坐沙发后侧" => "sofa up back",
        "坐在沙发前侧" | "坐到沙发前侧" | "坐沙发前侧" => "sofa up front",
        "到床上准备睡觉" | "床上准备入睡" | "在床上准备入睡" | "上床准备睡觉" => {
            "Bed prepare sleep"
        }
        "躺到沙发上" | "躺在沙发上" | "躺沙发上" | "躺沙发" => "Sofa lie",
        "坐卧室椅子" | "坐在卧室椅子上" => "Sit BedroomChair",
        _ => return None,
    })
}

pub(crate) fn plan(text: &str, context: &Value) -> Option<Direct> {
    let text = text.trim();
    if super::outing::active(context)
        && ["/场景", "/道具", "/物品", "/背包"]
            .iter()
            .any(|s| text.starts_with(s))
    {
        return Some(Direct::explain(
            "外出时不能操作家里的道具或家具。用 /位置 查看当前地点。",
        ));
    }
    if matches!(
        text,
        "/道具" | "/道具列表" | "/背包" | "/物品" | "/场景列表" | "/场景"
    ) {
        if text.starts_with("/场景") {
            let rooms = from_context(context)
                .room
                .into_iter()
                .filter_map(|(id, active, _)| active.then_some(id))
                .take(10)
                .collect::<Vec<_>>();
            return Some(Direct::explain(if rooms.is_empty() {
                "当前没有可用的场景互动。".into()
            } else {
                format!("当前有 {}。用 /场景 加原名选择。", rooms.join("、"))
            }));
        }
        return Some(Direct::explain(
            describe(context).unwrap_or_else(|| "当前没有可用道具。".into()),
        ));
    }
    if let Some(name) = text.strip_prefix("/场景 ").or_else(|| furniture(text)) {
        let items = from_context(context);
        let name = name.trim();
        if items.blocked || super::outing::active(context) {
            return Some(Direct::explain("场景互动需要角色在同一房间站稳。"));
        }
        let mut matches = items
            .room
            .iter()
            .filter(|(n, _, _)| n == name || caption(n) == name);
        let Some((id, true, _)) = matches.next() else {
            return Some(Direct::explain("这个位置现在不能用，靠近后再看看。"));
        };
        if matches.next().is_some() {
            return Some(Direct::explain(
                "有不止一个同名位置，请用 /场景 加原名指定。",
            ));
        }
        let mut order = Direct::explain(format!("已请求场景互动「{}」。", caption(id)));
        order.segment.interactions.push(id.clone());
        return Some(order);
    }
    let explicit = text
        .strip_prefix("/道具 ")
        .or_else(|| text.strip_prefix("/物品 "));
    let input = explicit
        .unwrap_or(
            text.trim_start_matches("卡皮")
                .trim_start_matches(['，', ',', ' '])
                .trim_start_matches("请")
                .trim_end_matches(['吧', '。', '！', '!', '呀']),
        )
        .trim();
    let Some((label, op)) = COMMANDS
        .into_iter()
        .find(|(label, _)| input.starts_with(label))
    else {
        return explicit
            .map(|_| Direct::explain("可以用 /道具 查物品，再用 /道具 拿起 加物品原名。"));
    };
    let requested = input[label.len()..].trim();
    let items = from_context(context);
    let mut names: Vec<&str> = items
        .near
        .iter()
        .chain(&items.hand)
        .chain(&items.bag)
        .chain(&items.left)
        .chain(&items.right)
        .map(String::as_str)
        .filter(|s| {
            s.eq_ignore_ascii_case(requested)
                || caption(s) == requested
                || (requested.is_empty()
                    && matches!(op, "unequip_left" | "unequip_right")
                    && items.allowed(op, s))
        })
        .collect();
    names.sort();
    names.dedup();
    let [name] = names.as_slice() else {
        return explicit
            .map(|_| Direct::explain("现在不能确定是哪件，用 /道具 看这一轮的清单吧。"));
    };
    if !items.allowed(op, name) {
        return Some(Direct::explain(
            "现在的姿势、手持状态或物品条件不允许这样做。",
        ));
    }
    let mut order = Direct::explain(format!("已请求{label}「{}」。", caption(name)));
    order.segment.interactions.push(format!("item|{op}|{name}"));
    Some(order)
}

#[cfg(test)]
mod tests;
