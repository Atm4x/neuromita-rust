//! A walk requires a player request and a matching affirmative reply. A room
//! mentioned in an invitation only becomes eligible after a player accepts.
//! Only the connected player can resolve that room to a scene transform.
pub(super) fn destination(text: &str, previous: Option<i64>) -> Option<i64> {
    if text.len() > 256 || text.contains(['\n', '\r', '“', '”', '"']) {
        return None;
    }
    let s = text
        .trim()
        .trim_end_matches(['。', '!', '！', '?', '？', '~', '～'])
        .replace(['，', ',', ' '], "");
    let mut s = s.as_str();
    for lead in [
        "好呀",
        "好啊",
        "那好吧",
        "行吧",
        "好的",
        "好吧",
        "那就",
        "行啊",
        "嗯",
        "好",
        "那",
    ] {
        if let Some(rest) = s.strip_prefix(lead) {
            s = rest;
            break;
        }
    }
    let s = [
        "好不好",
        "可以吗",
        "行不行",
        "行吗",
        "好吗",
        "好嘛",
        "吧",
        "吗",
        "呀",
        "啦",
        "嘛",
        "呗",
        "呢",
        "啊",
    ]
    .iter()
    .find_map(|suffix| s.strip_suffix(suffix))
    .unwrap_or(s);
    if matches!(
        s,
        "带路"
            | "你带路"
            | "请带路"
            | "你来带路"
            | "你带我去"
            | "带我去"
            | "走"
            | "我们走"
            | "出发"
            | "我跟着你"
            | "你带我过去"
            | "带我过去"
            | "你走前面"
            | "带我过去看看"
            | "你在前面带路"
    ) {
        return previous;
    }
    let s = [
        "你可不可以",
        "可不可以",
        "我能不能",
        "我可以",
        "我能",
        "你能不能",
        "你愿意",
        "能否",
        "能不能请你",
        "能不能",
        "能",
        "可以",
        "你可以",
        "你能",
        "请你",
        "麻烦你",
        "请",
        "你",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))
    .unwrap_or(s);
    let room = [
        "带我一起去",
        "带我去参观一下",
        "带我去参观",
        "带我去看一下",
        "带我去逛逛",
        "带我到",
        "带我过去看看",
        "领我去看看",
        "领我到",
        "带我一起看看",
        "带我看一下",
        "我想让你带我去",
        "我想去看看",
        "我想去参观一下",
        "我想参观一下",
        "去看看",
        "去参观一下",
        "带我去看看",
        "带我去看",
        "带我去",
        "带我看看",
        "带我参观一下",
        "带我参观",
        "领我去",
        "我们一起去",
        "我们去",
        "一起去",
        "咱们去",
        "我想看看",
        "我想看",
        "我想去",
        "我想参观",
        "去",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))?;
    let room = [
        "里面看看",
        "里看看",
        "去看看",
        "看看",
        "逛逛",
        "参观一下",
        "看一下",
        "里面",
        "里",
    ]
    .iter()
    .find_map(|tail| room.strip_suffix(tail))
    .unwrap_or(room);
    match room {
        "厨房" => Some(0),
        "客厅" | "大厅" => Some(1),
        "你的房间" | "你房间" | "你的卧室" | "你卧室" | "卧室" | "房间" | "你自己的房间"
        | "你的屋子" | "你的卧房" | "你的屋" | "你住的房间" | "你睡觉的地方" => {
            Some(2)
        }
        "厕所" | "卫生间" | "浴室" | "洗手间" => Some(3),
        _ => None,
    }
}
pub(super) fn name(room: i64) -> Option<&'static str> {
    ["厨房", "客厅", "卧室", "卫生间"]
        .get(usize::try_from(room).ok()?)
        .copied()
}

// Do not let an aside, quote, correction or second destination authorize a walk.
fn conflicting(line: &str) -> bool {
    line.len() > 600
        || line.contains(['“', '”', '「', '」', '"', '\n', '/', '[', '【'])
        || [
            "不带",
            "不能带",
            "没说",
            "没答应",
            "不可以",
            "不行",
            "不去",
            "不想",
            "不了",
            "不方便",
            "不太想",
            "别去",
            "别跟",
            "别走",
            "先不",
            "拒绝",
            "下次",
            "稍后",
            "以后",
            "一会再",
            "一会儿再",
            "等一下",
            "等会",
            "改天",
            "算了",
            "开玩笑",
            "假如",
            "如果",
            "要是",
            "或者",
            "还是去",
            "你说",
            "她说",
            "他说",
            "你自己去",
            "我才不",
            "不是",
            "不愿",
            "不会带",
            "不跟",
        ]
        .iter()
        .any(|v| line.contains(v))
}

fn mentioned(line: &str) -> Result<Option<i64>, ()> {
    let mut seen = None;
    for (room, aliases) in [
        (0, &["厨房"][..]),
        (1, &["客厅", "大厅"]),
        (2, &["卧室", "房间", "卧房", "我的屋子", "我的屋"]),
        (3, &["卫生间", "浴室", "洗手间", "厕所"]),
    ] {
        if aliases.iter().any(|word| line.contains(word)) && seen.replace(room).is_some() {
            return Err(());
        }
    }
    Ok(seen)
}
fn affirmative(clause: &str) -> bool {
    let clause = clause.trim_matches([' ', '…', '~', '～', '、']);
    !clause.contains([
        '?', '？', '不', '没', '别', '拒', '假', '等', '却', '想', '吗', '么',
    ]) && [
        "跟我来",
        "跟着我",
        "我带你",
        "我现在带你",
        "我现在就带你",
        "走吧",
        "带你去",
        "我来带路",
        "跟上",
        "跟紧",
        "随我来",
        "这边走",
        "出发吧",
        "咱们走",
        "我领你",
        "跟我走",
        "来这边",
        "我在前面带路",
        "往这边走",
        "我们走",
    ]
    .iter()
    .any(|v| clause.starts_with(v))
}

pub(super) fn accepts(line: &str, room: i64) -> bool {
    let Ok(named) = mentioned(line) else {
        return false;
    };
    // A request for confirmation is still an invitation, even if a preceding
    // clause by itself sounds like a command.
    if conflicting(line)
        || line.contains(['?', '？'])
        || ["好吗", "好不好", "愿意吗", "行吗", "可以吗", "要不要"]
            .iter()
            .any(|s| line.contains(s))
        || named.is_some_and(|n| n != room)
    {
        return false;
    }
    let mut clauses = line
        .split(['。', '！', '!', ',', '，', '…', '~', '～'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .take(5);
    clauses.any(|v| {
        let clause = [
            "现在", "来吧", "那就", "那好", "那", "好呀", "好啊", "好", "快", "请",
        ]
        .iter()
        .find_map(|p| v.strip_prefix(p))
        .unwrap_or(v);
        affirmative(clause)
    })
}

// A named invitation can only be used by a direct answer in the same scene.
// Never infer a destination from the current model reply.
pub(super) fn offered(line: &str) -> Option<i64> {
    if conflicting(line) {
        return None;
    }
    let room = mentioned(line).ok()??;
    let explicit = line
        .split(['。', '！', '!', ',', '，', '…', '~', '～'])
        .any(|clause| {
            let s = clause.trim();
            let s = ["要不要", "要不", "那就", "那", "让我", "现在", "来吧"]
                .iter()
                .find_map(|p| s.strip_prefix(p))
                .unwrap_or(s);
            [
                "我带你去",
                "我带你到",
                "我领你去",
                "我带你看看",
                "我带你参观",
                "跟我去",
                "要跟我去",
                "我们去",
            ]
            .iter()
            .any(|v| s.starts_with(v))
                && mentioned(s) == Ok(Some(room))
                && !s.contains("还是")
        });
    explicit.then_some(room)
}

pub(super) fn reply_to_offer(text: &str, prior: &str) -> Option<i64> {
    let room = offered(prior)?;
    let input = text.trim().trim_end_matches(['。', '!', '！', '~', '～']);
    if matches!(
        input,
        "好" | "好的"
            | "好啊"
            | "好呀"
            | "好哇"
            | "好吧"
            | "可以"
            | "可以啊"
            | "行"
            | "行啊"
            | "愿意"
            | "嗯"
            | "走吧"
            | "去吧"
            | "那走吧"
            | "我跟你走"
            | "好，你带路"
            | "好呀，走吧"
    ) {
        Some(room)
    } else {
        destination(input, Some(room))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offers_need_an_answer_and_a_matching_direction() {
        assert_eq!(
            reply_to_offer("好啊！", "要不要我带你去我的房间看看？"),
            Some(2)
        );
        assert_eq!(
            reply_to_offer("那你带路吧", "我带你去厨房，好吗？"),
            Some(0)
        );
        for s in ["等一下", "她说好呀", "你自己去吧", "好啊，算了", "好啊？"] {
            assert_eq!(reply_to_offer(s, "我带你去我的房间吧。"), None);
        }
        for s in [
            "我不带你去厨房",
            "她说我带你去卧室",
            "我带你去卧室还是厨房？",
            "我带你去卧室。算了。",
            "厨房在那边。",
        ] {
            assert_eq!(reply_to_offer("好啊", s), None);
        }
        for msg in [
            "你能带我去参观一下你的房间吗？",
            "我能去你房间看看吗？",
            "我想去看看你的卧室",
            "带我到你的房间里看看吧",
        ] {
            assert_eq!(destination(msg, None), Some(2), "{msg}");
        }
        for msg in [
            "好啊！我现在就带你去我的房间。",
            "好呀。跟我来。",
            "走吧，跟紧我。",
            "来，跟我走。",
        ] {
            assert!(accepts(msg, 2), "{msg}");
        }
        for msg in [
            "走吧。下次带你去。",
            "不行！跟我来。",
            "跟我来？",
            "跟我来，去厨房。",
            "我带你去我的房间，好吗？",
            "跟我来，好不好",
            "你说跟我来。",
            "我带你去卧室还是客厅？",
            "跟我来。算了。",
        ] {
            assert!(!accepts(msg, 2), "{msg}");
        }
    }
    #[test]
    fn room_and_followup() {
        assert_eq!(destination("我想看你的房间。", None), Some(2));
        assert_eq!(destination("行吧，你带路吧。", Some(2)), Some(2));
        assert_eq!(destination("行吧，你带路吧。", None), None);
        assert_eq!(destination("别带我去厨房", Some(2)), None);
        assert_eq!(destination("你可以带我去客厅吗？", None), Some(1));
        assert!(accepts(
            "我的房间啊……行，跟我来。不过先说好，进去别乱看。",
            2
        ));
        assert!(!accepts("我不想带你去。", 2));
        assert!(!accepts("我带你去还是你自己去？", 2));
    }
}
