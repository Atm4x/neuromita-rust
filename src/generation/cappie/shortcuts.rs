use super::{ALL, CharacterId, Gesture, available, outfit_title, wardrobe};
use crate::{game_context::GameRuntimeContext, turn::ResponseSegment};

/// A passive check may keep the referent of "again"; a cancellation
/// updates the same receipt but must end the request chain.
#[derive(Clone, Copy)]
pub(crate) enum PermitUpdate {
    Status,
    Cancel,
    Waiting(super::social::Interaction),
}

/// An explicit command overrides model cues as one atomic presentation.
/// Local explanations still pass through normal turn acceptance.
#[derive(Default)]
pub(crate) struct Direct {
    pub request: Option<String>,
    pub local_reply: Option<String>,
    /// True only for a failed invitation precondition or a missing referent.
    pub invitation_blocked: bool,
    pub segment: ResponseSegment,
    // A seat exit can precede movement, but a paired invitation still
    // requires a new standing turn and a decision from the character.
    pub continuation: Option<super::Continuation>,
    pub permit_update: Option<PermitUpdate>,
    pub look: Option<super::appearance::Look>,
    /// Only a matched face command may override the usual ten-second fade.
    pub blush_seconds: Option<u8>,
    pub end_pose: Option<super::posture::Held>,
}

impl Direct {
    pub(crate) fn waiting_for_invitation(kind: super::social::Interaction) -> Self {
        use super::social::Interaction::{Face, Head};
        if matches!(kind, Head | Face) {
            return Self::waiting_for_touch(kind);
        }
        Self::permit_update(
            PermitUpdate::Status,
            format!(
                "上次「{}」邀请仍有效，游戏尚未确认选择。请使用原来的选项，不用再发。{}",
                kind.label(),
                kind.hint()
            ),
        )
    }

    pub(crate) fn waiting_for_touch(kind: super::social::Interaction) -> Self {
        Self {
            permit_update: Some(PermitUpdate::Waiting(kind)),
            local_reply: Some(format!("「{}」邀请仍有效。{}", kind.label(), kind.hint())),
            ..Self::default()
        }
    }

    pub(crate) fn action_brief(&self, input: &str, actor: CharacterId) -> Option<String> {
        use super::Continuation;
        if self.look.is_some() || self.end_pose.is_some() {
            return self.local_reply.clone();
        }
        if let Some(PermitUpdate::Waiting(kind)) = self.permit_update {
            // Native may finish the animation without hand-to-head contact.
            // The live permit alone tells us neither that it played nor that
            // the player has never clicked. Keep the exact same permit.
            let tip = match kind {
                super::social::Interaction::Head => {
                    "让玩家空出右手，靠近并正对你。若没碰到头顶，是玩家调整站位。"
                }
                super::social::Interaction::Face => {
                    "让玩家正对你的脸，贴得太近就稍退一点再选，开始后左右移动鼠标，点击结束。"
                }
                _ => return None,
            };
            return Some(format!(
                "上次{0}的邀请仍有效，游戏尚未确认完成。{tip}原选项仍在互动菜单中。",
                kind.label()
            ));
        }
        let segment = &self.segment;
        if input.trim_start().starts_with(['/', '／'])
            && segment.face_params.is_empty()
            && segment.emotions.is_empty()
            && segment.animations.is_empty()
            && segment.clothes.is_empty()
            && segment.interactions.is_empty()
            && segment.intents.is_empty()
        {
            // A valid /许可 request may be blocked before the decision
            // stage. Let the actor explain the reason without authorizing
            // anything. Queries, cancellation and syntax help stay local.
            if let Some(super::social::Intent::Shortcut(kind)) = super::social::intent(input) {
                let feedback = self.local_reply.as_deref()?;
                return Some(format!(
                    "玩家请求「{}」。这一轮不新增邀请或动作。用自己的语气说明游戏反馈，保留原因和必要的操作提示，不说已经同意或完成。\n{feedback}",
                    kind.label()
                ));
            }
            return None;
        }
        if let Some(mood) = segment
            .emotions
            .first()
            .or_else(|| segment.face_params.first())
        {
            let field = if segment.emotions.is_empty() {
                "face_params"
            } else {
                "emotions"
            };
            let label = super::cue_title(field, mood);
            return Some(format!(
                "能做这次的「{label}」表情。照顾上一句的意思，用自己的语气和玩家聊。别复述指令，避免重复上次的句尾。"
            ));
        }
        let reply = self.local_reply.as_deref()?;
        let fact = if segment.interactions == ["Stand Up"] {
            match self.continuation {
                Some(Continuation::Follow) => "准备先离座，再跟随玩家。".into(),
                Some(Continuation::Choose(kinds)) => {
                    format!("准备离座。站稳后可以考虑{}，尚未发出邀请。", kinds.names())
                }
                Some(Continuation::Ask(k) | Continuation::Suggest(k)) => {
                    format!("准备离座。玩家想要{}，站稳后可以继续。", k.label())
                }
                None => "准备从座位上起身。自然回应玩家，动作还没开始。".into(),
            }
        } else if let Some(move_to) = segment
            .intents
            .iter()
            .find(|i| i.kind == "actor.set_movement_mode")
        {
            if move_to.payload["mode"] == "follow_player" {
                "答应跟随玩家，由玩家领路，准备跟上。".into()
            } else {
                "答应停下跟随，在原地等玩家。".into()
            }
        } else if let Some(key) = segment.clothes.first() {
            format!(
                "准备试穿「{}」。只表达自己的反应，不能声称已经换好。",
                outfit_title(actor, key)
            )
        } else if !segment.animations.is_empty() {
            let names = segment
                .animations
                .iter()
                .map(|id| super::cue_title("animations", id))
                .collect::<Vec<_>>()
                .join("、");
            format!(
                "玩家想看{names}。可以做，顺着他的意思接话，用自己的语气回应。别念动作名或写旁白。"
            )
        } else if !segment.interactions.is_empty() {
            "准备尝试玩家指定的场景互动，还没执行。".into()
        } else if let Some(Continuation::Choose(kinds)) = self.continuation {
            format!("当前无法发起{}邀请，条件恢复后可再申请。", kinds.names())
        } else if let Some(Continuation::Ask(k) | Continuation::Suggest(k)) = self.continuation {
            format!("当前暂时无法{}，还没有发出邀请。", k.label())
        } else if super::social::intent(input) == Some(super::social::Intent::Stand)
            && reply.contains("已经站")
        {
            "本来就站着，不需要起身。".into()
        } else {
            // These results can include a live status, an equipment name,
            // an unavailable action or an exact key binding. Keep their facts.
            format!("游戏状态供参考。\n{}", reply)
        };
        Some(fact)
    }

    pub(crate) fn blocked_invitation(message: impl Into<String>) -> Self {
        Self {
            invitation_blocked: true,
            ..Self::explain(message)
        }
    }

    pub(crate) fn explain(message: impl Into<String>) -> Self {
        Self {
            local_reply: Some(message.into()),
            ..Self::default()
        }
    }

    pub(crate) fn permit_update(change: PermitUpdate, message: impl Into<String>) -> Self {
        Self {
            permit_update: Some(change),
            ..Self::explain(message)
        }
    }
}

fn negative(text: &str) -> bool {
    [
        "不要",
        "先别",
        "别再",
        "别动",
        "不用",
        "不许",
        "不准",
        "别换",
        "别穿",
        "不换",
        "禁止",
        "先停",
        "停下",
        "取消动作",
        "别拍",
        "别看",
        "别做",
        "停止",
        "保持不动",
        "别挥",
        "别跳",
        "别笑",
        "别转",
        "别给",
        "无需",
        "不需要",
        "取消换装",
        "不要动",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

pub(crate) fn halt(text: &str) -> bool {
    let words = text
        .trim()
        .trim_start_matches("卡皮")
        .trim_start_matches(['，', ',', ' '])
        .trim_end_matches(['。', '！', '!', '？', '?'])
        .trim();
    matches!(
        words,
        "/停"
            | "/停止"
            | "/取消"
            | "/停止动作"
            | "停"
            | "停下"
            | "先停一下"
            | "停一下"
            | "取消动作"
            | "先别动"
            | "别动"
            | "停止动作"
            | "取消换装"
            | "取消看图"
    )
}

pub(crate) fn wants_camera(text: &str) -> bool {
    if negative(text)
        || [
            "如果",
            "假如",
            "比如",
            "例如",
            "引用",
            "昨天",
            "上次",
            "以前",
            "还记得",
            "只聊天",
            "不拍",
            "别发",
            "不发送",
            "不想发",
            "不许看",
            "不准拍",
            "别上传",
            "不上传",
            "不想让你看",
            "为什么",
            "可以看到我的屏幕",
            "摄像头",
            "桌面",
            "屏幕",
            "现实",
            "「",
            "“",
            "\"",
            "'",
            "怎么用",
        ]
        .iter()
        .any(|s| text.contains(s))
    {
        return false;
    }
    // A final direct sight check may follow a separate sentence. Keep
    // the exclusions above scoped to the entire message.
    let question = text.trim_end_matches(['？', '?', '。', '！', '!', ' ']);
    let question = question
        .rsplit(['。', '！', '!', '？', '?', '，', ','])
        .next()
        .unwrap_or("")
        .trim();
    let question = question.strip_prefix("现在").unwrap_or(question);
    let question = question.strip_prefix('你').unwrap_or(question);
    let question = question.strip_prefix("现在").unwrap_or(question);
    matches!(
        question,
        "能看见吗"
            | "能看见我吗"
            | "能看到我吗"
            | "能不能看到我"
            | "看得到我了吗"
            | "看得见我了吗"
            | "可以看到我了吗"
            | "可以看见我了吗"
            | "能看清我的衣服吗"
            | "我穿的什么"
            | "我穿的什么衣服"
            | "我穿的什么颜色"
            | "我穿的什么颜色的衣服"
            | "我现在穿的是什么颜色"
            | "我现在穿什么衣服"
            | "我穿什么颜色的衣服"
            | "我的衣服是什么颜色"
            | "我衣服是什么颜色"
            | "我的头发是什么颜色"
            | "我的头发是什么颜色的"
            | "我是什么发色"
            | "我现在是什么表情"
            | "我是什么表情"
            | "我在做什么动作"
            | "我现在在做什么动作"
            | "我现在做的是什么手势"
            | "我做的是什么手势"
            | "我举的是哪只手"
            | "我举起的是哪只手"
            | "我举起的是左手还是右手"
            | "我抬的是哪只手"
            | "我背对你举的是哪只手"
            | "我侧身举的是哪只手"
            | "我背对你时举的是哪只手"
            | "我侧身时举的是哪只手"
            | "我挥了哪只手"
            | "我的手是怎么动的"
            | "我哪只手动了"
            | "看看我的连续动作"
            | "看看我的动作变化"
            | "看看我的手势变化"
            | "连续看看我的左右手"
            | "我闭眼了吗"
            | "我在眨眼吗"
            | "我笑的时候露齿了吗"
            | "我的帽子上有什么"
            | "我的袖口是什么颜色"
            | "我的左手和右手分别在做什么"
            | "我的左右手分别在做什么"
            | "我的双手在哪"
            | "我的左手在哪"
            | "我的右手在哪"
            | "我在笑吗"
            | "我现在在笑吗"
            | "我现在穿的什么衣服"
            | "看看我的左手"
            | "看看我的右手"
            | "我摆的什么姿势"
            | "我的发型是什么样的"
            | "我的眼睛是什么颜色"
            | "我头上戴着什么"
            | "我手里有什么"
            | "我左手拿着什么"
            | "我右手拿着什么"
            | "画面里有几个人"
            | "画面里写了什么"
            | "看得清我的脸吗"
            | "帮我看看我的发型"
            | "我穿的衣服是什么颜色"
            | "看看我的衣服"
            | "帮我看看我的衣服"
            | "能看见几个人"
            | "眼前有几个人"
            | "能看到吗"
            | "看得见吗"
            | "看得到吗"
            | "能看见了吗"
            | "能看到了吗"
            | "能看清了吗"
            | "能看清我吗"
            | "看得见了吗"
            | "能看见我了吗"
            | "能看到我了吗"
            | "能不能看见"
            | "能不能看到"
            | "能看到画面吗"
            | "能看见画面吗"
            | "看得清吗"
            | "看到我了吗"
            | "看见我了吗"
            | "看得见我吗"
            | "看得到我吗"
    ) || text.starts_with("/看图")
        || text.starts_with("／看图")
        || [
            "看看眼前",
            "看看你眼前",
            "你看到什么",
            "你能看到什么",
            "你看见什么",
            "你能看到我吗",
            "你能看见我吗",
            "你现在能看到我吗",
            "你现在能看见我吗",
            "你看得到我吗",
            "看得见我吗",
            "你面前有什么",
            "你面前是什么",
            "我手里拿的是什么",
            "我手里拿着什么",
            "我手上拿的是什么",
            "我穿的是什么",
            "我现在穿的什么",
            "我现在穿的是什么",
            "我现在穿着什么",
            "我穿了什么",
            "我穿着什么",
            "你看到了什么",
            "你能看见什么",
            "你现在看见什么",
            "你现在看到什么",
            "你现在能看见什么",
            "看看我的手",
            "帮我看一下画面",
            "看一下周围",
            "看一眼眼前",
            "看看前面",
            "看看你面前",
            "看看这张图",
            "看一下这张图",
            "看看面前",
            "看一下眼前",
            "看一下你眼前",
            "看看我手里",
            "看看我手上",
            "看看我拿",
            "用你的眼睛看看",
            "看看周围",
            "看一眼周围",
            "看看现在的画面",
            "看一下游戏画面",
            "拍一张游戏画面",
            "你现在看到了什么",
            "你现在能看到什么",
            "你眼前有什么",
            "你眼前是什么",
            "看看游戏画面",
            "看看我现在",
            "看看我穿",
            "你看见了什么",
        ]
        .iter()
        .any(|s| text.contains(s))
}

fn gesture(name: &str, face: bool, allowed: &[Gesture]) -> Option<Gesture> {
    let prefix = if face { "/表情" } else { "/动作" };
    let name = name.trim();
    let name = name.strip_prefix(prefix).unwrap_or(name).trim();
    let cue = Gesture::shortcut(&format!("{prefix} {name}"))?;
    allowed.contains(&cue).then_some(cue)
}

fn outfit(actor: CharacterId, name: &str, choices: &[String]) -> Option<String> {
    let name = name.trim();
    if let Ok(index) = name.parse::<usize>() {
        return (index.to_string() == name).then(|| choices.get(index.checked_sub(1)?).cloned())?;
    }
    let name = match name {
        "原装" | "日常装" | "辣妹日常装" | "恢复默认" | "默认装" | "默认" | "原来那套" | "base"
            if actor == CharacterId::Gyaru =>
        {
            "MainClothes"
        }
        "恢复默认" | "默认装" | "默认" | "原来那套" => "base",
        "蓝校服" => "蓝色校服",
        "黑校服" => "黑色校服",
        "白校服" => "白色校服",
        "海蓝水手校服" | "蓝色水手校服" => "蓝色校服",
        "墨黑水手校服" | "黑色水手校服" => "黑色校服",
        "纯白水手校服" | "白色水手校服" => "白色校服",
        "米拉海军外套" => "深海军蓝长外套",
        _ => super::garments::spoken(name).map_or(name, |s| s.title),
    };
    // Console variants are printed as Outfit:Variant but the game command
    // accepts only the comma-separated identifier from this actor's catalog.
    let canonical = name
        .split_once([':', '：'])
        .map(|(outfit, variant)| format!("{}, {}", outfit.trim(), variant.trim()));
    let name = canonical.as_deref().unwrap_or(name);
    let mut matches = choices
        .iter()
        .filter(|s| name == outfit_title(actor, s) || s.eq_ignore_ascii_case(name));
    let one = matches.next()?;
    matches.next().is_none().then(|| one.clone())
}

fn sequence(text: &str, runtime: &GameRuntimeContext) -> Option<Direct> {
    let actor = runtime.native.actor?;
    let who = crate::panel::model::label(actor);
    let allowed = available(actor, Some(runtime));
    let choices = wardrobe(actor, Some(runtime));
    let mut order = Direct::default();
    let mut labels = Vec::new();
    let mut rest = text;
    if let Some(name) = text.strip_prefix("/表情") {
        let (name, tail) = name.split_once('+').unwrap_or((name, ""));
        let cue = gesture(name, true, &allowed)?;
        cue.apply(&mut order.segment);
        if tail.is_empty() {
            if text.contains('+') {
                return None;
            }
            order.request = Some(cue.player_request(actor));
            order.local_reply = Some(format!("表情请求为「{}」。", cue.label()));
            return Some(order);
        }
        labels.push(cue.label().to_owned());
        rest = tail.trim();
    }
    let mut last = None;
    for (i, step) in rest.split('>').enumerate() {
        if i > 1 {
            return None;
        }
        let step = step.trim();
        if i == 0
            && let Some(name) = step.strip_prefix("/换装")
        {
            let selected = outfit(actor, name, &choices)?;
            labels.push(format!("换上{}", outfit_title(actor, &selected)));
            order.segment.clothes.push(selected);
            continue;
        }
        let cue = gesture(step, false, &allowed)?;
        if last == Some(cue)
            || (cue.channel == super::Channel::Posture
                && (text.contains('>') || text.contains('+')))
        {
            return None;
        }
        cue.apply(&mut order.segment);
        last = Some(cue);
        labels.push(cue.label().to_owned());
    }
    order.local_reply = Some(format!("请求执行{}。", labels.join("、")));
    order.request = Some(
        if labels.len() == 1
            && let Some(cue) = last
        {
            cue.player_request(actor)
        } else {
            format!("{who}，请{}。", labels.join("，然后"))
        },
    );
    Some(order)
}

/// Only explicit imperatives or the complete name of an unambiguous
/// gesture. Never extract a physical action from a longer sentence.
pub(crate) fn motion_request(text: &str) -> Option<Gesture> {
    let raw = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?', '~', '～']);
    if raw.len() > 180
        || raw.contains([
            '\n', '\r', '/', '／', '>', '+', '[', ']', '“', '”', '"', '「', '」',
        ])
    {
        return None;
    }
    let mut s = raw;
    for group in [
        &["麻烦你", "请你", "请", "那你", "你"][..],
        &["现在", "再", "先"],
        &["可不可以", "能不能", "可以", "能"],
        &["再", "先"],
        &[
            "给我看看你",
            "给我表演一下",
            "给我表演个",
            "给我做一下",
            "给我做个",
            "给我",
            "向我",
            "对我",
            "来一个",
            "来个",
            "做一个",
            "做个",
            "表演一下",
        ],
    ] {
        s = group.iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s);
    }
    let asked = s != raw;
    for group in [
        &[
            "好不好",
            "可以吗",
            "行吗",
            "好吗",
            "吗",
            "吧",
            "呀",
            "呗",
            "嘛",
        ][..],
        &[
            "给我看看",
            "给我看",
            "给大家看看",
            "看看",
            "试试",
            "的动作",
            "动作",
        ],
        &["一下", "一次", "一个"],
    ] {
        let next = group.iter().find_map(|p| s.strip_suffix(p));
        if let Some(next) = next.filter(|n| !n.is_empty()) {
            s = next.trim_end_matches(['，', ',']);
        }
    }
    let alias = match s {
        "招招手" | "挥个手" | "挥一下手" | "挥挥你的手" => "挥手",
        "拍拍手" | "拍个手" | "鼓个掌" => "拍手",
        "打个响指" => "打响指",
        "比个耶" | "比个剪刀手" => "比耶",
        "转个圈" | "转一圈儿" => "转圈",
        "翻个后空翻" | "来个后空翻" => "后空翻",
        "伸个懒腰" => "伸懒腰",
        "跳个街舞" | "跳一段街舞" => "跳街舞",
        "跳个伦巴" | "跳伦巴" | "跳个伦巴舞" => "伦巴",
        "摆个姿势" | "摆个造型" => "摆姿势",
        "跳" if s != raw => "跳一下",
        "拍两下" | "4" | "嘿" | "嘿嘿" | "加油" | "兴奋" | "争辩" | "争论" | "思考" | "受惊"
        | "挑衅" | "诶嘿"
            if !asked =>
        {
            return None;
        }
        _ => s,
    };
    ALL.iter().copied().find(|g| {
        !g.facial()
            && g.names
                .split('|')
                .any(|name| name == alias && !name.is_ascii())
    })
}

// Spoken requests use the same live registry and output channels as /表情.
// Keep the original utterance for dialogue. Never derive a command from a reply.
pub(crate) fn face_request(text: &str) -> Option<Gesture> {
    let text = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?', '~', '～']);
    if text.starts_with(['/', '／']) || text.len() > 180 || text.contains(['\n', '\r']) {
        return None;
    }
    let compact = text.replace([' ', '　'], "");
    let mut s = compact.as_str();
    for prefixes in [
        &[
            "卡皮，",
            "卡皮,",
            "那好吧，",
            "好吧，",
            "好的，",
            "那行吧，",
            "不对，",
            "那种",
            "那眼睛的",
            "来，",
        ][..],
        &["请你", "麻烦你", "请", "那你", "你"],
        &["现在", "再", "先", "自己", "主动"],
        &["看看", "试试看", "试试"],
        &[
            "你能不能",
            "可不可以",
            "能不能",
            "你可以",
            "可以",
            "能",
            "让我看看你",
            "让我看看",
            "给我看看你",
            "给我看看",
            "给我",
            "我想看看你",
            "我想看你",
        ],
        &[
            "给我看看你",
            "给我看看",
            "给我",
            "露出一个",
            "露出",
            "来一个",
            "来个",
            "做一个",
            "做个",
            "做出",
            "表演一下",
            "把",
        ],
    ] {
        s = prefixes.iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s);
    }
    for suffixes in [
        &[
            "好不好",
            "可以吗",
            "好吗",
            "行吗",
            "吧",
            "吗",
            "呀",
            "嘛",
            "啦",
        ][..],
        &["给我看看", "给我看", "试试看", "试试", "看看", "一下"],
    ] {
        s = suffixes.iter().find_map(|p| s.strip_suffix(p)).unwrap_or(s);
        s = s.trim_end_matches(['，', ',']);
    }
    let switch = ["打开", "开启", "开一下", "关掉", "关闭", "关上", "取消"]
        .iter()
        .find_map(|verb| {
            s.strip_prefix(verb)
                .or_else(|| s.strip_suffix(verb))
                .map(|name| (*verb, name))
        });
    if let Some((_, name)) = switch {
        s = name;
    }
    let name = ["的表情", "表情", "的开关", "开关", "的效果", "效果"]
        .iter()
        .find_map(|p| s.strip_suffix(p))
        .unwrap_or(s);
    let off = matches!(switch, Some(("关掉" | "关闭" | "关上" | "取消", _)));
    let name = match (off, name) {
        (true, "脸红" | "脸颊泛红" | "满脸通红" | "非常害羞") => "取消脸红",
        (true, "爱心眼" | "桃心眼") => "取消爱心眼",
        (true, "开心脸红") => "取消开心脸红",
        (true, "眼镜") => "摘下眼镜",
        (true, "悲伤面具" | "难过面具") => "摘下悲伤面具",
        (true, "害羞" | "微笑") => "恢复自然",
        (true, _) => return None,
        (false, "戴眼镜" | "戴上眼镜" | "把眼镜戴上" | "眼镜戴上") => "戴上眼镜",
        (false, "摘眼镜" | "摘下眼镜" | "摘掉眼镜" | "眼镜摘下" | "眼镜摘掉" | "眼镜取下") => {
            "摘下眼镜"
        }
        (false, "悲伤面具" | "难过面具" | "戴悲伤面具" | "戴上悲伤面具") => {
            "悲伤面具"
        }
        (false, "摘下悲伤面具" | "摘掉悲伤面具" | "清除面部图层") => {
            "摘下悲伤面具"
        }
        (false, "恢复自然" | "恢复自然表情" | "表情恢复自然") => "恢复自然",
        (false, "害羞一点" | "害羞点" | "害羞一些" | "害羞的样子" | "害羞的表情") => {
            "害羞"
        }
        (false, "别害羞了" | "不要害羞了" | "不用害羞了") => "恢复自然",
        (false, "笑" | "笑一个" | "笑一下" | "笑笑" | "微笑一下") => "微笑",
        (false, "脸红一点" | "脸红点" | "脸红一下" | "稍微脸红" | "脸红一会儿" | "脸红一会") => {
            "脸红"
        }
        (
            false,
            "再红一点"
            | "再红点"
            | "脸再红一点"
            | "脸再红点"
            | "脸红得明显一点"
            | "脸红得更明显一点"
            | "更害羞一点"
            | "脸红得厉害一点"
            | "让脸更红一点"
            | "很害羞",
        ) => "满脸通红",
        (
            false,
            "开心的脸红"
            | "开心地脸红"
            | "那种开心的脸红"
            | "开心地红着脸"
            | "红着脸笑"
            | "带着脸红的笑",
        ) => "开心脸红",
        (
            false,
            "爱心能使用"
            | "爱心能用"
            | "爱心眼能使用"
            | "爱心眼能用"
            | "眼睛的爱心能使用"
            | "眼睛的爱心能用"
            | "眼睛变成爱心眼"
            | "眼睛里有爱心"
            | "爱心眼能打开"
            | "用一下爱心眼"
            | "眼睛冒出爱心",
        ) => "爱心眼",
        (
            false,
            "邪笑"
            | "邪笑一下"
            | "邪笑一个"
            | "来个邪笑"
            | "坏笑"
            | "怪笑"
            | "露出邪笑"
            | "邪魅一笑"
            | "邪恶的笑"
            | "还需要更大点，那种邪笑"
            | "笑得邪恶一点",
        ) => "邪笑",
        (
            false,
            "笑的很灿烂"
            | "笑得很灿烂"
            | "要笑的很大"
            | "要笑得很大"
            | "笑得很大"
            | "笑的很大"
            | "笑的更大点"
            | "笑得更大点"
            | "大笑"
            | "笑的灿烂点"
            | "笑得灿烂点"
            | "笑得灿烂一点"
            | "笑灿烂点"
            | "灿烂笑"
            | "露齿笑"
            | "笑得再明显一点"
            | "笑明显一点"
            | "笑得明显一点"
            | "笑大一点"
            | "露个齿笑"
            | "露出牙齿笑"
            | "张嘴笑"
            | "张嘴笑一个"
            | "咧嘴笑"
            | "笑一个露齿的",
        ) => "灿烂笑",
        (
            false,
            "眼睛能冒爱心" | "眼睛冒爱心" | "眼睛里冒爱心" | "眼睛变成爱心" | "爱心眼" | "桃心眼",
        ) => "爱心眼",
        (false, "生气" | "愤怒" | "生个气" | "装作生气" | "凶一个") => "生气",
        (
            false,
            "眯眼笑" | "对我笑一笑" | "冲我笑一个" | "对我笑一个" | "开心地笑一个" | "甜甜地笑一个"
            | "微笑一个" | "笑一笑嘛",
        ) => "微笑",
        (
            false,
            "露齿微笑"
            | "笑得开心一点"
            | "露出牙齿"
            | "咧嘴笑一个"
            | "笑的时候露出牙齿"
            | "笑得灿烂些"
            | "笑得再灿烂一点"
            | "牙齿笑",
        ) => "灿烂笑",
        (false, "惊讶" | "吃惊" | "惊讶一下" | "装作吃惊") => "惊讶",
        (false, "吐舌" | "吐舌头" | "吐一下舌头" | "吐个舌头") => "吐舌头",
        (false, "装作难过" | "装作伤心") => "难过",
        (
            false,
            "脸红" | "害羞" | "羞涩" | "满脸通红" | "非常害羞" | "开心脸红" | "微笑" | "笑一笑"
            | "脸颊泛红",
        ) => name,
        (false, _)
            if name != s
                || switch.is_some()
                || (s != compact
                    && ALL
                        .iter()
                        .any(|g| g.facial() && g.names.split('|').any(|alias| alias == name))) =>
        {
            name
        }
        _ => return None,
    };
    if name.contains(['+', '>', '/']) {
        return None;
    }
    Gesture::shortcut(&format!("/表情 {name}"))
}

fn spoken_face(text: &str, runtime: &GameRuntimeContext) -> Option<Direct> {
    let cue = face_request(text)?;
    let command = format!("/表情 {}", cue.key);
    let Some(mut order) = sequence(&command, runtime) else {
        return Some(Direct::explain("当前表情不可用。"));
    };
    order.request = None;
    order.local_reply = None;
    Some(order)
}

fn clear_blush(text: &str) -> Option<&'static str> {
    let text = text
        .trim_start_matches("卡皮")
        .trim_start_matches(['，', ',', ' ']);
    let text = [
        "请你",
        "请",
        "你能不能",
        "你可以",
        "你自己",
        "你",
        "能不能",
        "可以",
        "/",
    ]
    .iter()
    .find_map(|p| text.strip_prefix(p))
    .unwrap_or(text);
    let text = text.strip_prefix("自己").unwrap_or(text);
    let text = ["好吗", "可以吗", "吧", "吗", "呀", "啦"]
        .iter()
        .find_map(|p| text.strip_suffix(p))
        .unwrap_or(text);
    if matches!(
        text,
        "取消开心脸红" | "关掉开心脸红" | "关闭开心脸红" | "把开心脸红关掉" | "清除开心脸红"
    ) {
        return Some("/表情 取消开心脸红");
    }
    matches!(
        text,
        "取消脸红"
            | "关闭脸红"
            | "关掉脸红"
            | "停止脸红"
            | "清除脸红"
            | "消除脸红"
            | "消退脸红"
            | "退红"
            | "别脸红了"
            | "不要脸红了"
            | "不用脸红了"
            | "别再脸红了"
            | "别脸红"
            | "不要脸红"
            | "别再脸红"
            | "别一直脸红"
            | "别一直脸红了"
            | "不要一直脸红"
            | "不要一直脸红了"
            | "把脸红关掉"
            | "把脸红关闭"
            | "把脸红取消"
            | "把脸红去掉"
            | "把脸红消掉"
            | "脸红关掉"
            | "把脸红效果关掉"
            | "关闭脸红效果"
            | "关掉脸红效果"
            | "让脸红消退"
            | "脸红消退"
    )
    .then_some("/表情 取消脸红")
}

// Only an exact, affirmative request for one live wardrobe entry. Questions,
// options, quotes, indirect references and sequences stay with dialogue.
fn conventional_name(text: &str) -> Option<&str> {
    if text.contains(['？', '?']) {
        return None;
    }
    let text = text.trim_end_matches(['。', '！', '!']).trim();
    let text = text.strip_prefix("现在").unwrap_or(text);
    let text = text.strip_prefix("请").unwrap_or(text);
    let text = text.strip_prefix('你').unwrap_or(text);
    let text = text.strip_prefix("现在").unwrap_or(text);
    let name = ["换上", "换成", "穿上", "换回", "换", "穿"]
        .iter()
        .find_map(|verb| text.strip_prefix(verb))?;
    let name = ["那件", "那套", "这件", "这套", "一件", "一套", "件", "套"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name);
    let name = name.strip_suffix('吧').unwrap_or(name).trim();
    if name.is_empty() || name.chars().all(char::is_numeric) {
        return None;
    }
    Some(name)
}

fn named_change(text: &str, runtime: &GameRuntimeContext) -> Option<Direct> {
    let actor = runtime.native.actor?;
    if runtime.world.contains_key("外出地点") || negative(text) {
        return None;
    }
    let style = super::garments::request(text);
    let name = style.map(|s| s.title).or_else(|| conventional_name(text))?;
    let Some(selected) = outfit(actor, name, &wardrobe(actor, Some(runtime))) else {
        let style = style?;
        let reason = if !style.supports(actor) {
            "当前角色不能穿这套衣服。"
        } else if !runtime.world.contains_key("换装选项") {
            "当前姿势或场景不允许换装。"
        } else {
            "当前衣柜里没有这套衣服。"
        };
        return Some(Direct::explain(format!(
            "「{}」暂时无法换上。{reason}",
            style.title
        )));
    };
    let mut order = Direct::explain(format!(
        "已请求试穿「{}」。",
        outfit_title(actor, &selected)
    ));
    order.segment.clothes.push(selected);
    Some(order)
}

pub(crate) fn direct(text: &str, runtime: &GameRuntimeContext) -> Option<Direct> {
    if let Some(order) = named_change(text.trim(), runtime) {
        return Some(order);
    }
    let text = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?'])
        .trim();
    if halt(text) {
        return Some(Direct::explain("已取消待发动作。"));
    }
    if matches!(text, "/结束姿势" | "/停止姿势") {
        return Some(Direct::explain("当前没有可以结束的保持姿势。"));
    }
    // A read-only closet may still list every outfit while the actors are
    // separated. Don't send a clear change request to unconstrained dialogue.
    if !runtime.world.contains_key("换装选项")
        && runtime.world.contains_key("衣柜")
        && !negative(text)
        && !text.contains([
            '“', '”', '「', '」', '"', '假', '如', '说', '别', '她', '他',
        ])
        && !text.replace("要不", "").contains('不')
    {
        let request = text.strip_prefix("到了，").unwrap_or(text);
        let request = request.strip_prefix("要不").unwrap_or(request);
        let request = request.strip_prefix('你').unwrap_or(request);
        let request = request.strip_prefix("现在").unwrap_or(request);
        let named = request.strip_prefix("换成").is_some_and(|name| {
            runtime.world["衣柜"].as_array().is_some_and(|choices| {
                choices
                    .iter()
                    .filter_map(|choice| choice.as_str())
                    .any(|title| name.starts_with(title))
            })
        });
        if (named
            || [
                "换上",
                "换件衣服",
                "换一件衣服",
                "换一套衣服",
                "换衣服",
                "换身衣服",
                "换装吧",
            ]
            .iter()
            .any(|p| request.starts_with(p)))
            && !request.contains(['，', ',', '。', '？', '?'])
            && !request.ends_with("了吗")
            && !request.ends_with("了没")
        {
            return Some(Direct::explain("当前场景换不了衣服。"));
        }
    }
    if let Some(command) = clear_blush(text) {
        let mut order = sequence(command, runtime)
            .unwrap_or_else(|| Direct::explain("当前互动期间无法取消脸红。"));
        order.request = None;
        return Some(order);
    }
    if let Some(order) = spoken_face(text, runtime) {
        return Some(order);
    }
    if let Some(cue) = motion_request(text) {
        let mut order = sequence(&format!("/动作 {}", cue.key), runtime)
            .unwrap_or_else(|| Direct::explain("当前姿势或场景不允许做这个动作。"));
        order.request = None;
        return Some(order);
    }
    if let Some(query) = super::outing::Inquiry::command(text) {
        return Some(Direct::explain(match query {
            super::outing::Inquiry::Place => super::outing::location(runtime),
            super::outing::Inquiry::Visit => super::outing::visit::report(runtime),
        }));
    }
    if text == "/牵手状态" {
        return Some(Direct::explain(
            match runtime
                .world
                .get("牵手状态")
                .and_then(serde_json::Value::as_str)
            {
                Some("正在牵手") => "正在牵手，按 E 可以松手。",
                Some("没有牵手") => "当前没有牵手。",
                _ => "还没有外出牵手状态。用 /许可状态 查看互动进度。",
            },
        ));
    }
    if runtime.world.contains_key("外出地点")
        && ["/动作", "/衣柜", "/换装"]
            .iter()
            .any(|s| text.starts_with(s))
    {
        return Some(Direct::explain(
            "外出时不能换装或播放肢体动作，可以用 /表情列表 查看可用表情。",
        ));
    }
    if matches!(text, "/帮助" | "/米塔帮助" | "/卡皮帮助") {
        return Some(Direct::explain(
            "查 /衣柜、/动作列表、/表情列表、/捏脸列表，可加页码。/外观帮助 查染发和眼效。试试 /表情 微笑+比耶、/换装 霜雪来信>转圈。/起身 离开座位，/姿势 查姿势。/位置 查地点、当前活动和牵手状态，/同行记录 查刚才的活动。/道具 查手持物和背包，/场景列表 查附近互动。/许可列表 查邀请。/看图 加问题看画面，/停 取消待发动作和许可。",
        ));
    }
    if text.starts_with("/看图") {
        return Some(Direct::explain("本次未拍摄，只支持游戏内镜头。"));
    }
    if let Some(page) = text.strip_prefix("/衣柜") {
        let actor = runtime.native.actor?;
        let choices = wardrobe(actor, Some(runtime));
        if choices.is_empty() {
            return Some(Direct::explain(
                "现在没法换装，等我站好、结束互动后再看看衣柜吧。",
            ));
        }
        let page = if page.trim().is_empty() {
            1
        } else {
            page.trim().parse::<usize>().unwrap_or_default()
        };
        let pages = choices.len().div_ceil(7);
        if page == 0 || page > pages {
            return Some(Direct::explain(format!(
                "衣柜有 {pages} 页，用 /衣柜 加页码翻页。"
            )));
        }
        let items = choices
            .iter()
            .enumerate()
            .skip((page - 1) * 7)
            .take(7)
            .map(|(i, s)| format!("{} {}", i + 1, outfit_title(actor, s)))
            .collect::<Vec<_>>()
            .join("，");
        return Some(Direct::explain(format!(
            "衣柜第 {page}/{pages} 页，共 {} 项。{items}。",
            choices.len()
        )));
    }
    for (prefix, face) in [("/动作列表", false), ("/表情列表", true)] {
        if let Some(number) = text.strip_prefix(prefix) {
            let names = ALL
                .iter()
                .filter(|cue| cue.facial() == face && runtime.capabilities.contains(&cue.token()))
                .map(|cue| cue.label())
                .collect::<Vec<_>>();
            if names.is_empty() {
                return Some(Direct::explain("现在没有可用选项。"));
            }
            let pages = names.len().div_ceil(10);
            let page = if number.trim().is_empty() {
                1
            } else {
                number.trim().parse::<usize>().unwrap_or_default()
            };
            let Some(items) = page.checked_sub(1).and_then(|n| names.chunks(10).nth(n)) else {
                return Some(Direct::explain(format!(
                    "共 {pages} 页，用 {prefix} 加页码翻页。"
                )));
            };
            return Some(Direct::explain(format!(
                "第 {page}/{pages} 页，共 {} 项。{}。",
                names.len(),
                items.join("、")
            )));
        }
    }
    if ["/动作", "/表情", "/换装"]
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        return Some(sequence(text, runtime).unwrap_or_else(|| {
            Direct::explain(
                "当前无法执行这组动作。用 /衣柜、/动作列表 或 /表情列表 查看当前可选项吧。",
            )
        }));
    }
    if negative(text)
        || [
            "假如",
            "如果",
            "举例",
            "引用",
            "比如",
            "怎么用",
            "是什么意思",
            "指令示例",
            "只聊天",
            "不执行",
            "不要执行",
        ]
        .iter()
        .any(|s| text.contains(s))
    {
        return Some(Direct::default());
    }
    None
}

#[cfg(test)]
mod spoken_tests {
    use super::*;
    use crate::generation::cappie::player_scene;
    use serde_json::json;

    #[test]
    fn pending_touch_uses_the_original_option_and_actor_specific_hint() {
        use super::super::social::Interaction::{Face, Head};
        for (kind, expected) in [(Head, "右手"), (Face, "鼠标")] {
            let order = Direct::waiting_for_touch(kind);
            for text in ["能再摸一次吗？", "/许可 摸头", "／许可 摸脸"] {
                let brief = order.action_brief(text, CharacterId::Cappie).unwrap();
                assert!(brief.contains("尚未确认完成"));
                assert!(brief.contains(expected) && brief.contains(kind.label()));
                assert!(brief.contains("原选项仍在互动菜单"));
                assert!(!brief.contains("[[allow:"));
                if kind == Face {
                    assert!(brief.contains("稍退") && kind.hint().contains("稍退"));
                }
            }
            assert!(order.segment.animations.is_empty() && order.segment.interactions.is_empty());
        }
        assert!(
            Direct::explain("许可状态")
                .action_brief("/许可状态", CharacterId::Cappie)
                .is_none()
        );
    }

    #[test]
    fn blocked_permission_is_explained_in_character_without_a_new_decision() {
        let order = Direct::explain("摘帽和戴帽只适用于卡皮。");
        for text in ["/许可 摘帽", "／许可　摘帽"] {
            let brief = order.action_brief(text, CharacterId::Cappie).unwrap();
            assert!(brief.contains("不新增邀请") && brief.contains("只适用于卡皮"));
            assert!(!brief.contains("[[allow:"));
        }
        for text in [
            "/许可",
            "/许可状态",
            "/取消许可",
            "／许可列表",
            "/许可 无此项",
        ] {
            assert!(order.action_brief(text, CharacterId::Cappie).is_none());
        }
    }

    #[test]
    fn blocked_wardrobe_does_not_claim_to_have_changed() {
        let scene = player_scene(
            &json!({"worldPlayer":"ZeroCityDate","worldMita":"home","world_state":"Posture: standing.","runtime_static_catalog":"Available Outfits.\n- base: default\n- CatMelody: test"}),
        );
        for text in ["到了，要不你换一件衣服吧。", "换成猫咪乐章吧"] {
            let order = direct(text, &scene).unwrap();
            assert!(
                order.segment.clothes.is_empty() && order.local_reply.unwrap().contains("换不了")
            );
        }
        assert!(direct("你换成猫咪乐章了吗？", &scene).is_none());
    }

    #[test]
    fn visible_gestures_are_questions_not_invitations() {
        for text in [
            "我举的是哪只手？",
            "我的左手和右手分别在做什么",
            "我在笑吗",
            "我现在穿的什么衣服",
        ] {
            assert!(wants_camera(text), "{text}");
        }
        for text in [
            "昨天我在笑吗",
            "你主动牵我的右手好吗",
            "别拍，我举的是哪只手",
            "如果我在笑吗",
        ] {
            assert!(!wants_camera(text), "{text}");
        }
    }

    #[test]
    fn motion_requests_keep_player_words_but_use_live_clips() {
        let scene = player_scene(&json!({"world_state":"Posture: standing.",
            "runtime_static_catalog":"--- ANIMATION PROTOCOL ---\n- 'Mita Hello': Available\n- 'Mita Cheerful': Available\n- 'northern_soul_spin': Available"}));
        for (line, clip) in [
            ("你能向我挥挥手吗？", "Mita Hello"),
            ("请你鼓个掌吧。", "Mita Cheerful"),
            ("给我转个圈看看", "northern_soul_spin"),
        ] {
            let d = direct(line, &scene).unwrap();
            assert!(d.request.is_none());
            assert_eq!(d.segment.animations, [clip], "{line}");
            assert!(d.action_brief(line, CharacterId::Cappie).is_some());
        }
        for line in [
            "你刚才挥手了吗",
            "昨天你给我转个圈",
            "我给你招招手",
            "别鼓掌",
            "如果你能拍手",
            "她说，给我挥手",
            "转圈再牵手",
            "我在挥手",
            "加油",
            "嘿嘿",
            "4",
            "/动作 @jump",
        ] {
            assert!(motion_request(line).is_none(), "{line}");
        }
        let off = direct("比个耶", &scene).unwrap();
        assert!(off.segment.animations.is_empty());
        let command = direct("/动作 @Mita Hello", &scene).unwrap();
        assert_eq!(command.segment.animations, ["Mita Hello"]);
        assert!(
            command
                .action_brief("/动作 @Mita Hello", CharacterId::Cappie)
                .is_some()
        );
        assert!(
            direct("/动作列表", &scene)
                .unwrap()
                .action_brief("/动作列表", CharacterId::Cappie)
                .is_none()
        );
    }

    #[test]
    fn natural_face_requests_use_the_live_channels() {
        let scene = player_scene(
            &json!({"world_state":"Posture: standing.\nFace/Eye controls v4\nface_params: \"Shy\" \"ClearBlush\" \"LoveEyesOn\" \"LoveEyesOff\""}),
        );
        for (text, style) in [
            ("那好吧，你现在看看你能不能开启脸红的开关。", "Shy"),
            ("你眼睛能冒爱心吗？", "LoveEyesOn"),
            ("请把脸红的开关关掉吧", "ClearBlush"),
            ("打开爱心眼", "LoveEyesOn"),
            ("你现在能不能关闭爱心眼的效果？", "LoveEyesOff"),
        ] {
            assert!(!wants_camera(text), "{text}");
            let order = direct(text, &scene).unwrap();
            assert_eq!(order.segment.face_params, [style], "{text}");
            assert!(order.segment.emotions.is_empty());
        }
        for (text, emotion) in [
            ("害羞。", "shy"),
            ("你能害羞一点吗？", "shy"),
            ("给我看看害羞的样子吧", "shy"),
            ("你能给我看看你害羞的样子吗？", "shy"),
            ("别害羞了", "off"),
            ("笑一个。", "smile"),
            ("笑的灿烂点。", "smileteeth"),
            ("生气", "angry"),
            ("做个惊讶的表情", "surprise"),
            ("你能对我笑一个吗？", "smile"),
            ("我想看看你吐个舌头", "smiletongue"),
            ("你能不能笑得再灿烂一点？", "smileteeth"),
            ("你能不能笑一下？", "smile"),
        ] {
            let order =
                direct(text, &scene).unwrap_or_else(|| panic!("unrecognized expression {text}"));
            assert_eq!(order.segment.emotions, [emotion], "{text}");
            assert!(order.segment.face_params.is_empty());
        }
        for text in [
            "我很害羞",
            "你是不是脸红了",
            "别笑一个",
            "她说，笑一个",
            "如果你害羞",
            "笑一个再牵手",
            "昨天你笑了",
            "我想看你穿的衣服",
        ] {
            assert!(spoken_face(text, &scene).is_none(), "{text}");
        }
        let missing = player_scene(&json!({"world_state":"Posture: standing."}));
        let order = direct("打开脸红的开关", &missing).unwrap();
        assert!(order.segment.face_params.is_empty() && order.local_reply.is_some());
    }
}
