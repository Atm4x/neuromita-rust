//! One turn's projection for Native text chat. It can narrow the live
//! catalog, never grant another role's cue or change the catalog numbering.
use super::{ALL, GameRuntimeContext, Gesture};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Focus {
    pub(crate) wardrobe: bool,
    pub(crate) choose_outfit: bool,
    pub(crate) performance: bool,
    items: bool,
    pub(crate) distance: bool,
    show_names: bool,
    residence: bool,
    recent_visit: bool,
    special: bool,
}

fn contains(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

fn named(text: &str, value: &str) -> bool {
    value.chars().count() >= 2 && text.contains(&value.to_lowercase())
}

fn asks_distance(text: &str) -> bool {
    if contains(
        text,
        &[
            "别报",
            "别提",
            "别说",
            "不要",
            "别强调",
            "不想听",
            "不用说",
            "别再",
            "心理距离",
            "心的距离",
            "距离感",
        ],
    ) {
        return false;
    }
    contains(
        text,
        &[
            "隔了多远",
            "离得远吗",
            "离得近吗",
            "how far",
            "how close",
            "сколько метров",
        ],
    ) || matches!(
        text.trim_end_matches(['？', '?', '。']),
        "几米" | "多少米" | "多远" | "距离" | "距离呢" | "现在的距离" | "当前距离"
    ) || (contains(
        text,
        &[
            "我们",
            "咱俩",
            "你我",
            "你和我",
            "我和你",
            "离我",
            "离你",
            "离得",
            "之间",
            "相隔",
            "相距",
            "距离",
        ],
    ) && contains(
        text,
        &[
            "多远",
            "多近",
            "几米",
            "多少米",
            "远不远",
            "近不近",
            "很远吗",
            "很近吗",
            "太近",
            "太远",
        ],
    )) || (text.contains("距离") && contains(text, &["多少", "报一下", "告诉我", "距离呢"]))
}

pub(crate) fn focus(scene: &mut GameRuntimeContext, text: &str, recent: Option<Focus>) {
    if scene.native.actor.is_none()
        || scene.native.remote.is_some()
        || scene.native.local_reply.is_some()
    {
        return;
    }
    let text = text.trim().to_lowercase();
    let explicit_style = scene.native.fitting.is_none()
        && scene.native.invitation.is_none()
        && scene.native.camera.is_none()
        && super::garments::describe(scene, &text);
    let native = &scene.native;
    let special =
        native.fitting.is_some() || native.invitation.is_some() || native.camera.is_some();
    // Short deictic responses need the preceding topic. Generic words
    // such as “一件事” or “第一个问题” alone are not outfit requests.
    let continuation = text.chars().count() <= 28
        && contains(
            &text,
            &[
                "就这个",
                "就那个",
                "就它",
                "这款",
                "那款",
                "刚才的",
                "刚才那个",
                "刚刚那个",
                "之前的",
                "上一个",
                "下一个",
                "最后一个",
                "第一个",
                "第二个",
                "第几个",
                "挑一个",
                "蓝色",
                "白色",
                "黑色",
                "红色",
                "粉色",
                "颜色",
                "再来一个",
                "还是那个",
                "你选",
                "试试",
                "别的",
                "再来一次",
                "刚才那种",
                "前面那个",
                "the other one",
            ],
        )
        && !contains(&text, &["问题", "故事", "事情", "意思", "话题", "道理"]);
    let previous_wardrobe = recent.is_some_and(|f| f.wardrobe || f.show_names);
    let request = text.trim_end_matches(['。', '！', '!', '？', '?']);
    let delegate = request
        .rsplit_once(['，', ',', '。'])
        .is_some_and(|(lead, tail)| {
            let phrase = lead
                .rsplit(['，', ',', '。'])
                .next()
                .unwrap_or_default()
                .trim();
            matches!(
                phrase,
                "你换件衣服吧"
                    | "换件衣服吧"
                    | "换件衣服"
                    | "你换件衣服"
                    | "换一件衣服"
                    | "你换一件衣服吧"
                    | "换一套衣服吧"
                    | "换一身吧"
                    | "换个衣服吧"
                    | "换一套吧"
            ) && matches!(
                tail.trim(),
                "自己选"
                    | "自己挑"
                    | "你自己选"
                    | "你自己挑"
                    | "自己选吧"
                    | "你自己选吧"
                    | "你自己挑吧"
                    | "随你挑"
                    | "随你选"
            ) && !contains(
                lead,
                &[
                    "不要", "别换", "不用", "不准", "举例", "假如", "如果", "说过", "说", "引用",
                    "「", "“", "禁止",
                ],
            )
        });
    // Let the model match descriptions to the live list. Keep observations
    // and multi-action plans outside this single-outfit console route.
    let requested_change = contains(
        request,
        &[
            "换上",
            "换成",
            "换一件",
            "换件",
            "换套",
            "换一套",
            "换身",
            "换个衣服",
            "换衣服",
            "换装",
            "穿上",
            "穿一下",
            "试穿",
        ],
    ) && !contains(
        request,
        &[
            "不",
            "别",
            "无需",
            "假如",
            "如果",
            "说",
            "例如",
            "引用",
            "刚才",
            "上次",
            "以前",
            "为什么",
            "怎么",
            "哪些",
            "什么",
            "有没有",
            "换好",
            "换过",
            "换了",
            "换完",
            "之后",
            "然后",
            "再做",
            "接着",
            "顺便",
            "「",
            "“",
            "\"",
            "/",
        ],
    );
    let choose = delegate
        || requested_change
        || matches!(
            request,
            "你自己选一件衣服吧"
                | "你自己挑一件衣服吧"
                | "你自己选一套衣服吧"
                | "你自己选一套换上吧"
                | "你自己挑一件换上吧"
                | "你换件衣服吧"
                | "换件衣服吧"
                | "你换一件衣服吧"
                | "换一件衣服吧"
                | "换身衣服吧"
                | "你自己选件衣服换上吧"
        )
        || (previous_wardrobe
            && matches!(
                request,
                "你自己选一件吧"
                    | "你自己选一套吧"
                    | "你自己选一件"
                    | "你自己选吧"
                    | "你自己挑一件吧"
                    | "你自己挑一套吧"
                    | "你自己挑吧"
                    | "你挑吧"
                    | "你选吧"
                    | "你来选吧"
                    | "行吧，你换吧"
                    | "好，你换吧"
                    | "行，你换吧"
                    | "那你换吧"
                    | "你换吧"
                    | "换吧"
                    | "换上吧"
                    | "就穿那件吧"
            ));
    let refer = choose
        || (previous_wardrobe && continuation)
        || contains(
            &text,
            &[
                "那套",
                "这套",
                "哪套",
                "这一身",
                "那一身",
                "上一件",
                "上一套",
                "原来那身",
                "换回",
                "换上",
                "换好",
                "换个造型",
                "换一套",
                "换件",
                "换套",
                "换一身",
                "另一套",
                "原装",
                "别的款",
                "同一款",
                "再换",
                "换掉",
                "挑一套",
                "挑一件",
                "试一件",
                "换成蓝",
                "换成白",
                "换成黑",
                "换成红",
                "换成粉",
                "换成之前",
                "换成刚才",
            ],
        )
        || (contains(&text, &["那件", "这件", "哪件"])
            && !contains(
                &text,
                &[
                    "件事",
                    "案件",
                    "文件",
                    "东西",
                    "物品",
                    "背包",
                    "道具",
                    "小玩意",
                    "行李",
                    "礼物",
                ],
            ));
    let show_names = contains(
        &text,
        &[
            "衣柜",
            "衣橱",
            "有哪些衣",
            "有哪些服",
            "几套衣",
            "可选的衣",
            "wardrobe",
        ],
    );
    let current_only = contains(
        &text,
        &[
            "穿的是什么",
            "现在穿",
            "正穿",
            "这身是什么",
            "身上这套",
            "身上的衣服",
            "what are you wearing",
        ],
    ) && !contains(&text, &["换", "试", "打扮", "穿上", "穿一", "穿回"]);
    let outfit = !current_only
        && (refer
            || contains(
                &text,
                &[
                    "衣",
                    "换装",
                    "穿",
                    "换个颜色",
                    "换款",
                    "裙",
                    "服装",
                    "着装",
                    "装扮",
                    "搭配",
                    "打扮",
                    "外套",
                    "校服",
                    "礼服",
                    "套装",
                    "睡裤",
                    "上身",
                    "款式",
                    "造型",
                    "帽衫",
                    "裤子",
                    "时装",
                    "换身",
                    "着替",
                    "服を",
                    "outfit",
                    "clothes",
                    "dress",
                    "wear",
                    "clothing",
                    "переод",
                    "одежд",
                    "надень",
                    "наряд",
                ],
            )
            || scene
                .world
                .get("衣柜")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .any(|n| named(&text, n))
            || scene
                .world
                .get("换装选项")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .any(|n| named(&text, n)));
    let performance = (continuation && recent.is_some_and(|f| f.performance && !f.wardrobe))
        || contains(
            &text,
            &[
                "挥",
                "手势",
                "打个招呼",
                "拍手",
                "拍拍手",
                "鼓掌",
                "拍掌",
                "比个",
                "转个",
                "转一",
                "跳",
                "舞",
                "蹦",
                "摆个",
                "动作",
                "做个",
                "做一个",
                "再来",
                "再做",
                "表演",
                "演示",
                "展示",
                "表情",
                "姿势",
                "模仿",
                "举起",
                "比心",
                "脸红",
                "眨眼",
                "闭眼",
                "眼镜",
                "爱心眼",
                "面具",
                "保持",
                "恢复",
                "重置",
                "笑一下",
                "吐舌",
                "卖萌",
                "伸个",
                "吉他",
                "嘟嘴",
                "wave",
                "clap",
                "gesture",
                "dance",
                "pose",
                "animation",
                "expression",
                "помаш",
                "хлоп",
                "танц",
            ],
        )
        || ALL
            .iter()
            .any(|g| g.names.split('|').any(|v| named(&text, v)) || named(&text, g.clip()));
    let items = (continuation && recent.is_some_and(|f| f.items && !f.special))
        || contains(
            &text,
            &[
                "背包",
                "道具",
                "手里",
                "左手",
                "右手",
                "手上",
                "物品",
                "附近",
                "周围",
                "桌上",
                "手持",
                "拿",
                "递",
                "捡",
                "放下",
                "送你",
                "装备",
                "带了",
                "有些什么东西",
                "有什么东西",
                "有什么可用",
                "inventory",
                "item",
                "holding",
                "hand",
                "рюкзак",
                "предмет",
            ],
        )
        || scene
            .world
            .get("道具与手持物")
            .and_then(|v| v.as_str())
            .is_some_and(|v| v.split(['、', '，', '。', ' ']).any(|x| named(&text, x)));
    let list_only = show_names
        && !contains(
            &text,
            &["换", "穿上", "挑", "试", "选一", "挑一", "wear", "dress"],
        );
    let query = super::outing::Inquiry::question(&text);
    let detail = Focus {
        wardrobe: outfit && !list_only && !special && !explicit_style,
        choose_outfit: choose
            && !explicit_style
            && !performance
            && !special
            && !list_only
            && scene
                .world
                .get("换装选项")
                .and_then(|v| v.as_array())
                .is_some_and(|a| !a.is_empty()),
        performance: performance && !special,
        items: items || native.camera.is_some(),
        distance: asks_distance(&text),
        show_names: list_only && !special,
        residence: !special
            && query == Some(super::outing::Inquiry::Place)
            && !scene.world.contains_key("外出地点"),
        recent_visit: scene.world.contains_key("最近同行已结束的活动")
            && !special
            && (query == Some(super::outing::Inquiry::Visit)
                || super::outing::visit::relevant(&text)
                || (recent.is_some_and(|f| f.recent_visit)
                    && [
                        "后来",
                        "然后",
                        "接着",
                        "还有",
                        "那次",
                        "那时候",
                        "那会儿",
                        "谁",
                        "结果",
                    ]
                    .iter()
                    .any(|w| text.contains(w)))),
        special,
    };
    tracing::debug!(
        wardrobe = detail.wardrobe,
        performance = detail.performance,
        items = detail.items,
        "Native context projection"
    );
    scene.native.focus = Some(detail);
}

pub(super) fn relevant(detail: Option<Focus>, cue: Gesture) -> bool {
    if detail.is_some_and(|f| f.special || f.choose_outfit) {
        return false;
    }
    if detail.is_none_or(|f| f.performance) {
        return true;
    }
    matches!(
        cue.key,
        "smile"
            | "smileteeth"
            | "shy"
            | "smug"
            | "surprise"
            | "catchquest"
            | "sad"
            | "angry"
            | "smileobvi"
            | "discontent"
            | "blush"
            | "clearblush"
    )
}

// Only a current, numbered selection can become a wardrobe cue. The
// spoken line is never searched for clothing names or executable tags.
pub(crate) fn chosen_outfit(raw: &str, count: usize) -> String {
    let reply = super::reply::Reply::read(raw);
    match reply.wear {
        Some(wear) if (1..=count).contains(&wear) && !reply.line.is_empty() => {
            format!("[[wear:{wear}]] {}", reply.line)
        }
        _ => reply.line,
    }
}

pub(crate) fn snapshot(runtime: &GameRuntimeContext) -> Arc<str> {
    use crate::game_context::ActionFeedback;
    let feedback = runtime.native.previous_actions.as_ref().filter(|_| {
        runtime.native.actor.is_some()
            && runtime.native.remote.is_none()
            && runtime.native.camera.is_none()
    });
    let project = |mut scene: serde_json::Value| -> Arc<str> {
        if let Some(note) = feedback {
            let (title, summary) = match note {
                ActionFeedback::Previous(text) => {
                    ("上轮动作反馈（仅作背景，不自动重做，现状以本轮为准）", text)
                }
                ActionFeedback::Late(text) => (
                    "较早动作反馈更新（仅作背景，不自动重做，现状以本轮为准）",
                    text,
                ),
            };
            scene[title] = json!(summary);
        }
        scene.to_string().into()
    };
    let Some(detail) = runtime.native.focus else {
        return if feedback.is_some() {
            project(json!(runtime))
        } else {
            runtime.render()
        };
    };
    // The full listing is still available locally. Include the list of
    // names only when someone asks and there is no executable mapping.
    let show_names =
        detail.show_names || (detail.wardrobe && !runtime.world.contains_key("换装选项"));
    let mut world = serde_json::Map::new();
    for (key, value) in &runtime.world {
        if key == "换装选项"
            || (runtime.native.camera.is_some()
                && (key.ends_with("当前姿势")
                    || matches!(key.as_str(), "当前服装" | "当前款式" | "当前服装全名")))
            || (!detail.distance && (key.ends_with("距离_米") || key == "远近"))
            || (key == "最近同行已结束的活动" && !detail.recent_visit)
            || (key == "衣柜" && !show_names)
            || (key == "道具与手持物" && !detail.items)
        {
            continue;
        }
        if !detail.distance
            && key == "位置"
            && let Some(place) = value.as_str().and_then(|s| s.strip_suffix("，距离未知"))
        {
            world.insert(key.clone(), json!(place));
            continue;
        }
        world.insert(key.clone(), value.clone());
    }
    if detail.residence {
        world.insert(
            "本轮住宅归属".into(),
            json!(super::outing::residence_note(runtime)),
        );
    }
    // Gesture names and valid indices occur only in the control rule.
    project(json!({"revision":runtime.revision,"scene":runtime.scene,"world":world}))
}

pub(crate) fn brief(allowed: &[Gesture], outfit: bool) -> String {
    let mut rule = String::new();
    if outfit {
        rule.push_str("实际换装按本轮衣柜规则使用一个换装标签。没有换装时，");
    }
    rule.push_str("开头主动选一个符合本句情绪的可用表情，随后只写台词。开心、惊讶、害羞时让表情跟上台词，平静或拒绝时用 [[none]]。玩家追问笑得更明显或指出闭嘴时，若愿意就选露齿笑。别复述操作提示、宣称已做动作或执行上轮指令。");
    for g in allowed {
        rule.push_str(&format!(" {}={}", g.token(), g.label()));
    }
    rule
}

#[cfg(test)]
mod tests;
