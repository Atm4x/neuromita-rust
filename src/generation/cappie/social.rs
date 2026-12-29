//! The player can request one Native social interaction. This list is separate
//! from gestures. In particular the clip called "kiss" is just a facial pose.
use std::sync::{Arc, OnceLock};

mod selection;
pub(crate) use selection::Choices;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Interaction {
    Hug,
    Gaze,
    Kiss,
    Carry,
    Head,
    Face,
    Hold,
    CapOff,
    CapOn,
}

use Interaction::*;

impl Interaction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Hug => "拥抱",
            Gaze => "深情对视",
            Kiss => "亲吻",
            Carry => "公主抱",
            Head => "摸头",
            Face => "摸脸",
            Hold => "牵手",
            CapOff => "摘帽",
            CapOn => "戴帽",
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            Hug => "靠近后在互动菜单中选择拥抱或拒绝。",
            Gaze => "靠近后在互动菜单中选择深情对视。",
            Kiss => "靠近后选择亲吻，按空格可以提前结束。",
            Carry => "空手面对她，靠近后选择公主抱。在平地按空格放下。",
            Head => {
                "空出右手，结束对话后靠近正对她，在互动菜单选摸头。若没碰到头顶，调整站位后再选。"
            }
            Face => {
                "正对她的脸，在互动菜单选摸脸。贴得太近没开始时稍退一点再选。左右移动鼠标，点击结束。"
            }
            Hold => "空手靠近选择牵手。并排坐稳也可按 E，按 E 松手。",
            CapOff | CapOn => "等卡皮站稳后由游戏播放。",
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Hug => "hug",
            Gaze => "gaze",
            Kiss => "kiss",
            Carry => "carry",
            Head => "headpat",
            Face => "facepat",
            Hold => "handhold",
            CapOff => "capoff",
            CapOn => "capon",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "拥抱" | "抱抱" | "抱抱我" | "拥抱我" | "抱一下" | "抱一个" | "抱我一下" | "抱你"
            | "抱抱你" | "抱你一下" | "拥抱你" | "一个拥抱" | "来个拥抱" | "相拥" | "抱一抱"
            | "抱一抱你" | "互相拥抱" | "抱我" | "抱住我" | "抱住你" | "拥抱一下" | "抱一下你"
            | "抱一下我" | "拥抱一下你" | "拥抱一下我" | "抱一抱我" | "拥抱你一下"
            | "拥抱我一下" | "抱你一会" | "抱你一会儿" | "抱会儿" | "来一个拥抱" | "抱个抱"
            | "抱个" | "抱一会儿" | "搂一下你" | "搂住你" | "抱抱你一下" | "给我一个拥抱"
            | "抱着" | "抱着你" | "抱着我" | "抱着你一会" | "抱着你一会儿" | "抱着我一会儿"
            | "抱着你会儿" | "抱一会儿你" | "抱一会你" | "抱一会" | "搂着你" | "搂着我"
            | "抱紧你" | "抱紧我" | "hug" => Hug,
            "深情对视"
            | "拥抱对视"
            | "对视"
            | "对视一下"
            | "对视一会儿"
            | "深情地对视"
            | "深情对望"
            | "拥抱时对视"
            | "抱着对视"
            | "拥抱并深情对视"
            | "拥抱时深情对视"
            | "搂住对视"
            | "搂着对视"
            | "搂住你对视"
            | "抱着你对视"
            | "深情地看着对方"
            | "gaze" => Gaze,
            "亲吻" | "接吻" | "亲亲" | "亲一下" | "亲亲我" | "亲我一下" | "亲一个" | "亲吻你"
            | "亲吻我" | "亲你" | "亲你一下" | "亲亲你" | "亲一口" | "亲你一口" | "亲我"
            | "亲亲一下" | "亲吻一下" | "吻你" | "吻我" | "亲一下你" | "亲一下我" | "亲一口你"
            | "亲吻一下你" | "吻一下你" | "吻你一下" | "吻我一下" | "kiss" => Kiss,
            "抱起"
            | "抱起来"
            | "抱起你"
            | "抱你起来"
            | "把你抱起"
            | "把你抱起来"
            | "把你给抱起来"
            | "将你抱起"
            | "将你抱起来"
            | "把你抱起来走"
            | "把你抱起来走一走"
            | "把你抱走"
            | "抱你走"
            | "抱着你走走"
            | "抱着你走一走"
            | "抱着你出去"
            | "抱着你去游乐场"
            | "把你横抱起来"
            | "拦腰抱起你"
            | "把你拦腰抱起来"
            | "把卡皮抱起来"
            | "抱着你走"
            | "抱起你走走"
            | "把你抱起来走走"
            | "公主抱"
            | "公主抱你"
            | "公主抱一下你"
            | "用公主抱抱你"
            | "用公主抱把你抱起来"
            | "给你公主抱"
            | "给你个公主抱"
            | "来个公主抱"
            | "给你一个公主抱"
            | "carry" => Carry,
            "摸头"
            | "摸摸头"
            | "摸一下头"
            | "摸摸你的头"
            | "摸你的头"
            | "摸你头"
            | "摸摸你头"
            | "摸摸你的脑袋"
            | "摸摸脑袋"
            | "摸脑袋"
            | "摸摸你的头发"
            | "摸摸你的头顶"
            | "摸一下你的头"
            | "摸一摸你的头"
            | "摸一摸头"
            | "摸一下头发"
            | "摸摸头发"
            | "摸一摸你的头发"
            | "摸一下你的头顶"
            | "摸一下你的小脑袋"
            | "摸一下你头"
            | "摸摸你的小脑袋"
            | "摸一下你的头发"
            | "摸摸你的脑袋瓜"
            | "揉揉你的头"
            | "摸摸卡皮的头"
            | "摸一下你的脑袋"
            | "摸你一下头"
            | "headpat" => Head,
            "摸脸"
            | "摸摸脸"
            | "摸一下脸"
            | "摸摸你的脸"
            | "摸你的脸"
            | "摸你脸"
            | "摸摸你脸"
            | "摸摸你的脸颊"
            | "摸一下你的脸"
            | "摸一摸你的脸"
            | "摸一摸脸"
            | "摸摸你的脸蛋"
            | "摸摸脸颊"
            | "摸摸脸蛋"
            | "摸摸卡皮的脸"
            | "轻抚你的脸"
            | "摸一下你的脸颊"
            | "摸一下你的脸蛋"
            | "摸摸你的小脸"
            | "摸一下你脸"
            | "facepat" => Face,
            "牵手"
            | "拉手"
            | "手牵手"
            | "牵牵手"
            | "牵个手"
            | "牵一下手"
            | "牵着手"
            | "牵我的手"
            | "牵住我的手"
            | "牵着我的手"
            | "牵着我"
            | "牵着你"
            | "牵住你"
            | "牵牵你"
            | "牵着你走"
            | "牵着你走走"
            | "牵着你的手一起走"
            | "牵你的手走走"
            | "牵你的手一会儿"
            | "牵一会儿手"
            | "牵一会手"
            | "牵会儿手"
            | "牵着你手"
            | "牵住你手"
            | "牵牵你手"
            | "牵一牵手"
            | "握住你的手"
            | "握着你的手"
            | "拉住你的手"
            | "拉着你的手"
            | "把手给我"
            | "牵你手"
            | "牵你的手"
            | "牵着你的手"
            | "牵住你的手"
            | "牵牵你的手"
            | "拉着我的手"
            | "牵手走"
            | "牵手同行"
            | "牵手散步"
            | "手给我"
            | "牵一下你的手"
            | "牵一下我的手"
            | "牵一下你手"
            | "牵一牵你的手"
            | "牵你的小手"
            | "拉你的手"
            | "拉一下你的手"
            | "牵你"
            | "牵着手走"
            | "牵着手走走"
            | "牵着你的手走"
            | "牵起你的手"
            | "牵起我的手"
            | "牵着手散步"
            | "牵着手走一走"
            | "牵手走走"
            | "拉拉手"
            | "拉一下手"
            | "牵着你的手走走"
            | "牵着手一起走"
            | "牵手走一走"
            | "handhold" => Hold,
            "摘帽" | "摘帽子" | "摘下帽子" | "把帽子摘下" | "把帽子摘下来" | "脱帽" | "capoff" => {
                CapOff
            }
            "戴帽" | "戴帽子" | "戴上帽子" | "戴回帽子" | "把帽子戴上" | "把帽子戴回去"
            | "capon" => CapOn,
            _ => return None,
        })
    }
}

// A one-turn response channel. Neither the decision nor any file paths enter
// conversation history. A free-form answer can never serve as a permission.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decision {
    pub(crate) choices: Choices,
    pub(crate) reinvited: bool,
    pub(crate) proactive: bool,
    pub(crate) followup: bool,
    pub(crate) resumed: bool,
    pub(crate) shortcut: bool,
    verdict: Arc<OnceLock<(Verdict, String)>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    Granted(Interaction),
    Declined,
    Invalid,
}

impl Decision {
    pub(crate) fn new(kind: Interaction) -> Self {
        Self::for_choices(Choices::one(kind))
    }

    pub(crate) fn for_choices(choices: Choices) -> Self {
        Self {
            choices,
            proactive: choices.only().is_none(),
            reinvited: false,
            followup: false,
            resumed: false,
            shortcut: false,
            verdict: Arc::default(),
        }
    }
    fn outcome(&self) -> Option<Verdict> {
        self.verdict.get().map(|(result, _)| *result)
    }
    pub(crate) fn selected(&self) -> Option<Interaction> {
        match self.outcome() {
            Some(Verdict::Granted(k)) => Some(k),
            _ => None,
        }
    }
    pub(crate) fn approved(&self) -> bool {
        self.selected().is_some()
    }
    pub(crate) fn unresolved_choice(&self) -> Option<Choices> {
        // A malformed answer can supply the scope for a new explicit
        // request. Neither a refusal nor an inferred suggestion can.
        (self.proactive && self.outcome() == Some(Verdict::Invalid)).then_some(self.choices)
    }

    pub(crate) fn retry_kind(&self) -> Option<Interaction> {
        self.choices
            .only()
            .filter(|_| !self.proactive && self.outcome() == Some(Verdict::Invalid))
    }
    pub(crate) fn instruction(&self) -> String {
        let instruction = self.decision_instructions();
        if self.resumed {
            return format!(
                "刚才「{}」的请求因当时的动作或姿势暂时搁置。现在玩家在继续这个请求。尚未同意，也没有发出邀请。请按此刻的意愿重新判断。\n{instruction}",
                self.choices.names()
            );
        }
        if self.reinvited {
            return format!(
                "玩家请你重新发起邀请。上次的台词、邀请或选择都不能证明互动已完成。不要编造刚抱过、摸过或其他感受。这次由你重新决定是否邀请。\n{instruction}"
            );
        }
        instruction
    }
    fn decision_instructions(&self) -> String {
        let Some(requested) = self.choices.only() else {
            return self.choices.instruction();
        };
        let direction = match requested {
            Head => "玩家伸手摸你的头或揉你的头发，你是被摸的人。",
            Face => "玩家轻抚你的脸颊，你是被摸的人。",
            Carry => "玩家把你抱离地面。抱起你、横抱、把你抱起来走都叫公主抱。你是被抱的人。",
            Hug => "双方站在地面上抱抱，不把任何人抱离地面。",
            Hold => "你和玩家牵手，拉手或十指相扣也算，不能代替跟随。",
            Gaze => "你和玩家近距离对视，看着彼此的眼睛。",
            Kiss => "你和玩家亲吻，区别于单人飞吻。",
            CapOff => "你自己摘下帽子。",
            CapOn => "你自己重新戴好帽子。",
        };
        let action = requested.label();
        let kind = requested.code();
        let purpose = if self.shortcut {
            "玩家通过面板或简短指令请求这项互动。你尚未同意，请自己判断是否接受。"
        } else if self.followup {
            "上一轮由你提议，玩家已经答应。请表达你此刻的决定。"
        } else if self.proactive {
            "玩家请你主动邀请他，也可以由你选择不邀请。"
        } else {
            "玩家正在请求这项互动。是否接受由你决定。"
        };
        format!(
            r#"{purpose} 本轮互动为「{action}」。{direction}参考此刻的情境和关系，按你的性格用中文自然接话。
只返回 JSON。愿意时 decision 为 [[allow:{kind}]]，不愿意时为 [[none]]。line 是你实际要说的话。邀请尚未执行。"#
        )
    }

    /// Control metadata selects at most one available action. The model
    /// owns the words, including asides, punctuation and refusals.
    pub(crate) fn resolve(&self, verdict: &str) -> String {
        self.verdict
            .get_or_init(|| {
                let reply = super::reply::Reply::read(verdict);
                let tag = reply.decision.trim();
                let selected = self
                    .choices
                    .iter()
                    .find(|k| tag == format!("[[allow:{}]]", k.code()));
                let (outcome, decision) = match selected {
                    Some(k) => (Verdict::Granted(k), "granted"),
                    None if tag == "[[none]]" => (Verdict::Declined, "declined"),
                    None => (Verdict::Invalid, "dialogue_only"),
                };
                tracing::info!(
                    action = selected.or(self.choices.only()).map_or("互动", Interaction::label),
                    candidates = %self.choices.names(), decision,
                    proactive = self.proactive,
                    followup = self.followup,
                    shortcut = self.shortcut,
                    spoken = !reply.line.is_empty(),
                    "Native invitation decision"
                );
                (outcome, reply.line)
            })
            .1
            .clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Intent {
    Stand,
    EndCurrent,
    Posture,
    Ask(Interaction),
    Suggest(Interaction),
    Choose(Choices),
    Reinvite,
    Different,
    Automatic(bool),
    Shortcut(Interaction),
    List,
    Status,
    Cancel,
    Usage,
    Help(Interaction),
    Reverse,
}

fn remove_prefix<'a>(text: &'a str, choices: &[&str]) -> &'a str {
    choices
        .iter()
        .find_map(|p| text.strip_prefix(p))
        .unwrap_or(text)
}

fn reason_to_stand(tail: &str) -> bool {
    let tail = remove_prefix(tail, &["因为", "接下来"]);
    let tail = remove_prefix(tail, &["我们", "咱们", "我"]);
    let tail = remove_prefix(tail, &["还有", "还要", "还得", "准备", "要"]);
    let tail = remove_prefix(
        tail,
        &[
            "很多事情",
            "很多东西",
            "很多事",
            "很多",
            "好多",
            "一些",
            "其他动作",
            "其他",
        ],
    );
    matches!(
        tail,
        "需要测试"
            | "需要测试的"
            | "需要测试的动作"
            | "需要测"
            | "测试"
            | "继续测试"
            | "测试一下"
            | "测试别的动作"
            | "测试其他动作"
            | "要测试"
            | "要测"
            | "要做"
            | "要忙"
            | "事情要做"
            | "事要做"
            | "出发"
            | "出发了"
            | "走了"
            | "这里看不清"
            | "这样看不清"
    )
}

// A seat exit is a distinct Native world interaction. Match the complete
// request, so a mention, an instruction to the player or a quoted line
// cannot accidentally interrupt the character's current interaction.
fn asks_to_stand(words: &str) -> bool {
    // Accept a complete instruction followed by a reason. A negation,
    // quotation or second action in that tail must not trigger a seat exit.
    let words = words
        .split_once(['，', ',', '。'])
        .filter(|(_, tail)| reason_to_stand(tail))
        .map_or(words, |(first, _)| first);
    let words = remove_prefix(words, &["/动作", "/互动", "/指令", "/"]);
    let words = remove_prefix(
        words,
        &[
            "我的意思是让你",
            "我的意思是",
            "我是让你",
            "我让你",
            "我叫你",
            "我是说",
            "那就",
            "那",
            "麻烦你",
            "麻烦",
            "请你",
            "请",
        ],
    );
    let words = words.trim_start_matches(['，', ',']);
    let words = remove_prefix(
        words,
        &[
            "你能不能",
            "你可以",
            "你能",
            "你",
            "可以",
            "能不能",
            "能",
            "先请你",
        ],
    );
    let words = remove_prefix(
        words,
        &[
            "现在先",
            "现在",
            "先",
            "赶紧",
            "快点",
            "快",
            "直接",
            "慢慢",
            "试着",
        ],
    );
    let words = remove_prefix(
        words,
        &[
            "不要坐着了，",
            "别坐着了，",
            "别坐了，",
            "不要坐了，",
            "别坐着，",
        ],
    );
    let words = if let Some(place) = words.strip_prefix('从') {
        let place = remove_prefix(
            place,
            &[
                "你现在坐着的",
                "你现在坐的",
                "你坐着的",
                "你坐的",
                "现在的",
                "那个",
                "这个",
            ],
        );
        let place = remove_prefix(
            place,
            &["客厅里的", "客厅的", "客厅", "大厅里的", "大厅的", "大厅"],
        );
        let Some(place) = [
            "板凳",
            "小凳子",
            "凳子",
            "椅子",
            "座椅",
            "座位",
            "沙发",
            "长椅",
            "床边",
            "床",
            "地板",
            "地上",
            "那里",
            "这里",
        ]
        .iter()
        .find_map(|seat| place.strip_prefix(seat)) else {
            return false;
        };
        remove_prefix(place, &["上面", "上", "里"])
    } else {
        words
    };
    let words = [
        "可以吗",
        "好不好",
        "好吗",
        "行吗",
        "好么",
        "一下吧",
        "一下",
        "吧",
        "啊",
        "呀",
        "吗",
        "嘛",
        "呗",
        "来吧",
    ]
    .iter()
    .find_map(|suffix| words.strip_suffix(suffix))
    .unwrap_or(words);
    matches!(
        words,
        "站起"
            | "站起来"
            | "起身"
            | "起立"
            | "站立"
            | "站起来先"
            | "站直"
            | "离开座位"
            | "从座位起身"
            | "standup"
    )
}

// These are only considered when this character's auto invitations are enabled.
pub(crate) fn opportunity(text: &str) -> Option<Interaction> {
    if text.len() > 240 || text.contains(['\n', '\r']) {
        return None;
    }
    let compact = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?', '~', '～'])
        .replace([' ', '　'], "")
        .replace(',', "，");
    let s = compact.strip_suffix('吧').unwrap_or(&compact);
    match s {
        "陪我去散步"
        | "我们出去散散步"
        | "一起去散步"
        | "我们一起去散步"
        | "陪我走走"
        | "我们出去走走"
        | "我们一起走走"
        | "一起散步"
        | "我们一起散步"
        | "我们去散步"
        | "一起出去走走"
        | "陪我出去走走"
        | "要不要一起去散步"
        | "能陪我去散步吗"
        | "能陪我出去走走吗" => Some(Hold),
        "能安慰我一下吗"
        | "能不能安慰我一下"
        | "你能安慰我一下吗"
        | "可以安慰我一下吗"
        | "安慰我一下"
        | "我有点难过，能安慰我一下吗"
        | "我今天有点累，想要一点安慰"
        | "我想要一点安慰"
        | "我今天有点难过，能安慰我一下吗"
        | "我有点难过，陪陪我"
        | "给我一点安慰" => Some(Hug),
        _ => None,
    }
}

// A question followed by one concrete example is a request for a decision,
// not a local shortcut. Match both clauses in full, including the speaker.
fn invitation_example(s: &str) -> Option<Intent> {
    let (question, example) = s.split_once("比如").or_else(|| s.split_once("例如"))?;
    let question = question.trim_end_matches(['，', ',', '？', '?', '。', '！', '!']);
    let direction = remove_prefix(question, &["我可不可以", "我能不能", "我可以", "我能"]);
    let (suggest, rest) = if direction != question {
        (false, direction.strip_prefix("邀请你")?)
    } else {
        let question = remove_prefix(question, &["你可不可以", "你能不能", "你可以", "你能"]);
        (
            true,
            question
                .strip_prefix("主动邀请我")
                .or_else(|| question.strip_prefix("邀请我"))?,
        )
    };
    if !matches!(
        rest.trim_end_matches(['吗', '嘛', '么', '呢']),
        "" | "做一些事"
            | "做一些事情"
            | "做点事"
            | "做点什么"
            | "做些事"
            | "做些什么"
            | "做一些互动"
            | "互动"
            | "一起做点什么"
    ) {
        return None;
    }
    let name = example
        .strip_prefix('说')
        .unwrap_or(example)
        .trim_start_matches(['，', ',', '：', ':'])
        .trim_end_matches(['吗', '嘛', '呢', '呀']);
    let name = name
        .strip_suffix("之类的")
        .or_else(|| name.strip_suffix("之类"))
        .unwrap_or(name);
    let kind = Interaction::parse(name)?;
    if !matches!(kind, Hug | Hold | Gaze | Kiss | Carry | Head | Face) {
        return None;
    }
    Some(if suggest {
        Intent::Suggest(kind)
    } else {
        Intent::Ask(kind)
    })
}

pub(crate) fn intent(text: &str) -> Option<Intent> {
    use Intent::*;
    if text.len() > 240 || text.contains(['\n', '\r']) {
        return None;
    }
    let compact = text
        .trim()
        .trim_end_matches(['。', '!', '！', '?', '？', '~', '～'])
        .replace([' ', '　'], "")
        .replace('／', "/")
        .to_ascii_lowercase();
    let s = remove_prefix(&compact, &["卡皮", "cappie"]).trim_start_matches(['，', ',']);
    if let Some(example) = invitation_example(s) {
        return Some(example);
    }
    // A clarification can refine an actual request, never create one out of
    // a quote, a refusal, "did you already do it?" or a different action.
    if let Some((first, rest)) = s.split_once(['？', '?', '，', ',', '。', '！', '!'])
        && carry_clarification(rest)
        && matches!(invitation(first), Some(Ask(Hug | Carry)))
    {
        return Some(Ask(Carry));
    }
    // A compliment may qualify an explicit request, but never supply one.
    if let Some((request, tail)) = s.split_once(['？', '?', '，', ',', '。', '！', '!'])
        && matches!(
            remove_prefix(tail, &["毕竟", "因为", "谁让", "实在是"])
                .trim_end_matches(['呀', '啊', '嘛', '啦']),
            "你这么可爱"
                | "你太可爱了"
                | "你实在太可爱了"
                | "你这么可爱呢"
                | "你很可爱"
                | "你真可爱"
                | "你好可爱"
                | "你这么好看"
                | "我很喜欢你"
                | "我好想你"
                | "我想你了"
                | "我有点难过"
                | "我今天有点累"
                | "我有点累"
                | "我想抱抱你"
        )
        && let Some(Ask(kind @ (Hug | Hold))) = invitation(request)
        && (!tail.contains('抱') || kind == Hug)
    {
        return Some(Ask(kind));
    }
    // A spoken restart ("把手我给我") is only meaningful when the next
    // clause independently requests holding hands.
    if let Some((lead, reason)) = s.split_once(['，', ',', '。', '？', '?'])
        && matches!(
            remove_prefix(
                lead,
                &[
                    "你能不能",
                    "你可以",
                    "你能",
                    "可以",
                    "能不能",
                    "能",
                    "请你",
                    "请"
                ]
            )
            .trim_end_matches(['吗', '嘛', '吧']),
            "把手我给我" | "把手给我" | "把你的手给我" | "手给我" | "把手递给我" | "把小手给我"
        )
        && matches!(invitation(reason), Some(Ask(Hold)))
    {
        return Some(Ask(Hold));
    }
    if asks_to_stand(s) {
        return Some(Stand);
    }
    let stop = remove_prefix(s, &["那就", "那", "请你", "请", "先", "你先", "你"]);
    let stop = remove_prefix(stop.trim_start_matches(['，', ',']), &["先"]);
    if matches!(
        stop.trim_end_matches(['吧', '呀', '啊']),
        "结束当前的互动" | "结束当前互动" | "结束这次互动" | "结束互动" | "结束这个互动"
    ) {
        return Some(EndCurrent);
    }
    match s {
        "/自动邀请开" | "/自动邀请开启" | "你可以主动邀请我" | "开启自动邀请" =>
        {
            return Some(Automatic(true));
        }
        "/自动邀请关"
        | "/自动邀请关闭"
        | "别再主动邀请我了"
        | "不要主动邀请我"
        | "关闭自动邀请" => return Some(Automatic(false)),
        "/姿势" | "/姿态" | "你现在是坐着还是站着" | "你站起来了吗" | "你现在站起来了吗" =>
        {
            return Some(Posture);
        }
        "/许可" | "/许可列表" | "/互动" | "/互动列表" | "/许可动作" | "许可列表" | "互动列表" =>
        {
            return Some(List);
        }
        "/许可状态" | "/互动状态" | "许可状态" => return Some(Status),
        "/取消许可" | "/撤销许可" | "/取消互动" | "/拒绝" | "/松手" | "取消许可" | "撤销许可"
        | "撤回许可" | "取消互动" | "取消邀请" | "算了" | "松手" | "松开手" | "放手" | "放开我"
        | "放我下来" => return Some(Cancel),
        _ => {}
    }
    if let Some(choice) = selection::request(s) {
        return Some(choice);
    }
    for p in ["/许可动作", "/许可", "/互动", "/动作", "/"] {
        if let Some(name) = s.strip_prefix(p) {
            // Existing gesture names have priority within /动作. In
            // particular its English key "kiss" is the blow_a_kiss gesture.
            if p == "/动作" && super::Gesture::shortcut(s).is_some() {
                return None;
            }
            if let Some(kind) = Interaction::parse(name) {
                return Some(Shortcut(kind));
            }
            if matches!(p, "/许可动作" | "/许可" | "/互动") {
                return Some(Usage);
            }
            return None;
        }
    }
    if let Some(name) = s
        .strip_suffix("有吗")
        .or_else(|| s.strip_prefix("有没有"))
        .or_else(|| s.strip_prefix('有').and_then(|v| v.strip_suffix('吗')))
        && let Some(kind @ (Hold | Carry | Hug | Head | Face | Kiss | Gaze)) =
            Interaction::parse(name.trim_end_matches("选项"))
    {
        return Some(Help(kind));
    }
    // A menu clarification can refine an actual paired request only.
    if let Some((first, clarification)) = s.split_once("也就是") {
        let clarification = clarification.trim_start_matches(['，', ',']);
        let name = remove_prefix(
            clarification,
            &[
                "互动菜单里的",
                "互动菜单那个",
                "菜单里的",
                "选项那个",
                "那个选项",
                "那个",
            ],
        );
        let first = first.trim_end_matches(['。', '，', ',', '?', '？', '！', '!']);
        return (name == "深情对视" && matches!(invitation(first), Some(Ask(Hug | Gaze))))
            .then_some(Ask(Gaze));
    }
    // A pasted direct question can have a stray opening quote. A complete
    // quotation or a quoted command must not execute.
    if let Some(question) = s.strip_prefix(['“', '"', '「'])
        && text.trim_end().ends_with(['?', '？'])
        && question.starts_with('我')
    {
        return match invitation(question) {
            Some(Ask(kind)) => Some(Ask(kind)),
            _ => None,
        };
    }
    // A stray slash after a spoken question is not a slash command.
    let s = s
        .strip_suffix(['/', '／'])
        .unwrap_or(s)
        .trim_end_matches(['。', '？', '?', '！', '!']);
    let addressed = remove_prefix(s, &["我想让你", "请你", "请", "你来", "你", "我希望你"]);
    let request = remove_prefix(
        addressed,
        &["能不能", "可不可以", "可以", "能", "愿不愿意", "愿意"],
    );
    if let Some(rest) = request
        .strip_prefix("主动邀请我")
        .or_else(|| request.strip_prefix("邀请我"))
        .or_else(|| s.strip_prefix("你主动"))
        .or_else(|| s.strip_prefix("你来主动"))
    {
        return match invitation(remove_prefix(rest, &["进行", "一起"])) {
            Some(Ask(k @ (Hug | Hold | Kiss | Gaze | Carry | Face | Head))) => Some(Suggest(k)),
            _ => contextual_request(s),
        };
    }
    for start in [
        "我可不可以邀请你",
        "我能不能邀请你",
        "我可以邀请你",
        "我能邀请你",
        "我想邀请你",
        "我邀请你",
    ] {
        if let Some(rest) = s.strip_prefix(start) {
            return invitation(remove_prefix(rest, &["进行", "一起"]))
                .filter(|i| matches!(i, Ask(Hug | Hold | Kiss | Gaze | Carry | Face | Head)))
                .or_else(|| contextual_request(s));
        }
    }
    invitation(s)
        .or_else(|| conversational_pair(s))
        .or_else(|| paired_request(s))
        .or_else(|| repeated_request(s))
        .or_else(|| contextual_request(s))
}

// Route flexible wording to ONE constrained model decision. A noun, a
// player message or a line of dialogue can never issue a permit on its own.
fn contextual_request(s: &str) -> Option<Intent> {
    let has = |terms: &[&str]| terms.iter().any(|term| s.contains(term));
    if s.contains([
        '“', '”', '「', '」', '"', '【', '[', ']', '/', '／', '她', '他',
    ]) || has(&[
        "不是",
        "不想",
        "不愿",
        "不要",
        "不许",
        "别",
        "拒绝",
        "取消",
        "算了",
        "不能邀请",
        "如果",
        "假如",
        "假设",
        "要是",
        "比如",
        "例如",
        "或者",
        "还是",
        "然后",
        "接着",
        "再亲",
        "之前",
        "刚才",
        "上次",
        "我想知道",
        "我想问问你为什么",
        "我以为",
        "曾经",
        "会不会",
        "能不能别",
        "不可以邀请",
        "没让",
        "不需要",
        "不用",
        "不让",
        "不要再",
        "也不要",
        "开玩笑",
        "先不",
        "没有",
        "没反应",
        "没有反应",
        "能否介绍",
        "就说",
        "说一句",
        "说一下",
        "复述",
        "为什么",
        "怎么",
        "选项",
        "按钮",
        "功能",
        "菜单",
        "指令",
        "说过",
        "你说",
        "我说",
    ]) {
        return None;
    }
    let suggest = has(&[
        "邀请我",
        "向我发",
        "对我发",
        "给我发",
        "给我一个",
        "你主动",
        "你发起",
        "你来发",
        "你来邀",
        "你发出",
        "你发个",
        "你先邀",
        "你提出",
        "你向我",
        "你对我",
        "你给我",
        "你来提",
    ]) && has(&["邀请", "主动", "发起"]);
    let lift = has(&[
        "抱起",
        "抱你起来",
        "抱我起来",
        "抱着你走",
        "抱着你去",
        "抱着你移动",
        "抱着你逛",
        "抱着你到",
        "抱你走",
        "抱你去",
        "把你抱高",
        "把你抱离",
        "横抱",
        "公主抱",
        "抱离地",
        "抱到怀里走",
    ]);
    let touch = has(&["摸", "揉", "轻抚"]);
    let choices = [
        (Head, touch && has(&["头", "脑袋"])),
        (Face, touch && has(&["脸", "面颊"])),
        (Carry, lift),
        (
            Hug,
            !lift && has(&["拥抱", "抱抱", "抱一下", "抱一抱", "搂住", "抱住", "抱个"]),
        ),
        (
            Hold,
            has(&["牵", "拉手", "握住", "十指相扣"]) && has(&["手", "十指"]),
        ),
        (
            Kiss,
            has(&["亲亲", "亲我", "亲你", "亲一下", "吻"]) && !has(&["飞吻"]),
        ),
        (Gaze, has(&["对视", "对望"])),
    ];
    let mut kinds = choices.into_iter().filter_map(|(k, yes)| yes.then_some(k));
    let kind = kinds.next()?;
    // A short second verb ("再抱你", "再牵你") can make the request
    // ambiguous even when it is too vague to select an action on its own.
    if kinds.next().is_some()
        || (!matches!(kind, Hug | Carry) && s.contains(['抱', '搂']))
        || (kind != Hold && s.contains('牵'))
        || has(&[
            "摸我的",
            "摸我头",
            "抱起我",
            "把我抱",
            "你抱我起来",
            "摸摸我的",
        ])
    {
        return None;
    }
    if suggest {
        return Some(Intent::Suggest(kind));
    }
    let directed = has(&[
        "我想",
        "我可以",
        "我能",
        "让我",
        "我来",
        "我把",
        "我邀请你",
        "能让我",
        "可不可以",
    ]);
    let direct_action = has(&["让我", "我想", "我来", "我可以", "可以让我", "我能", "我把"])
        && has(&[
            "你的头",
            "你的脑袋",
            "你的脸",
            "你的手",
            "和你",
            "跟你",
            "抱你",
            "抱起你",
            "亲你",
            "吻你",
        ]);
    (directed && (s.contains("邀请你") || (kind == Carry && s.contains('你')) || direct_action))
        .then_some(Intent::Ask(kind))
}

/// A bare "you choose" needs a prior explicit invitation on this peer.
pub(crate) fn delegate_again(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['。', '？', '?', '！', '!', '吧', '呀']),
        "你来选" | "你选一个" | "要不你来选" | "那你来选" | "你来挑一个" | "你随便选一个"
    )
}

// The object is deliberately missing. A caller must have a recent, matching
// Native touch receipt before asking for a *new* decision.
pub(crate) fn repeat_touch(text: &str) -> bool {
    if text.len() > 96 || text.contains(['\n', '\r']) {
        return false;
    }
    let compact = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?', '~', '～'])
        .replace([' ', '　'], "");
    let subject = remove_prefix(&compact, &["那我", "我", "那", "请"]);
    let request = remove_prefix(subject, &["还"]);
    let s = remove_prefix(request, &["能不能", "可不可以", "可以", "能", "想要", "想"]);
    // Keep the entire sentence anchored. “再” can precede or follow the
    // request verb. Without it, require an explicit “还想 / 还可以 …”.
    let verbs = &["让我", "申请", "请求"];
    let s = if let Some(rest) = s.strip_prefix('再') {
        remove_prefix(rest, verbs)
    } else if let Some(rest) = remove_prefix(s, verbs).strip_prefix('再') {
        rest
    } else if subject != request && request != s {
        remove_prefix(s, verbs)
    } else {
        return false;
    };
    let s = s.trim_end_matches(['吗', '嘛', '呢', '呀', '啊', '吧']);
    let s = s
        .strip_suffix("可以")
        .or_else(|| s.strip_suffix("好不好"))
        .or_else(|| s.strip_suffix("好"))
        .unwrap_or(s)
        .trim_end_matches(['，', ',']);
    matches!(
        s,
        "摸一次"
            | "摸次"
            | "摸一下"
            | "摸下"
            | "摸一摸"
            | "摸摸"
            | "摸一回"
            | "摸一会儿"
            | "摸一会"
    )
}

pub(crate) fn affirmative(s: &str) -> bool {
    matches!(
        s.trim().trim_end_matches(['。', '！', '!', '~', '～']),
        "好" | "好呀"
            | "好啊"
            | "好哇"
            | "好的"
            | "好吧"
            | "行"
            | "行啊"
            | "可以"
            | "可以啊"
            | "可以呀"
            | "当然可以"
            | "愿意"
            | "我愿意"
            | "我答应"
            | "我同意"
            | "来吧"
            | "嗯嗯"
            | "嗯"
            | "好，来吧"
            | "好呀，来吧"
            | "当然愿意"
            | "那好呀"
            | "可以的"
            | "好哦"
    )
}

// Only a direct question addressed to this player can introduce a new
// candidate. A fresh structured decision is still required on acceptance.
pub(crate) fn offered(line: &str) -> Option<Interaction> {
    let s = line.trim().strip_suffix(['？', '?'])?;
    if s.len() > 360
        || s.contains([
            '“', '”', '「', '」', '"', '[', ']', '？', '?', '她', '他', '\n',
        ])
        || [
            "拒绝",
            "不想要",
            "别",
            "算了",
            "如果",
            "假如",
            "还是",
            "或者",
            "你说",
            "我说",
            "比如",
            "不能",
            "不要再",
            "开玩笑",
        ]
        .iter()
        .any(|term| s.contains(term))
    {
        return None;
    }
    let s = s.rsplit(['。', '！', '!', '～', '~']).next()?.trim();
    let s = s.rsplit_once(['，', ',']).map_or(s, |(head, tail)| {
        if [
            "要不要",
            "想不想",
            "你想",
            "愿不愿意",
            "你愿意",
            "你要不要",
            "你能不能",
            "可以",
        ]
        .iter()
        .any(|p| tail.trim().starts_with(p))
            && !head.contains(['摸', '搂', '抱', '牵', '亲', '吻', '视'])
        {
            tail.trim()
        } else {
            s
        }
    });
    let base = remove_prefix(s, &["那你", "那我们", "那", "你", "我们", "咱们"]);
    let body = remove_prefix(
        base,
        &[
            "我可以",
            "我能不能",
            "要不要",
            "想不想",
            "愿不愿意",
            "能不能",
            "可不可以",
            "愿意",
            "可以",
            "能",
            "要不",
            "想",
            "要",
        ],
    );
    let body = if body == base {
        base.strip_suffix("好吗")
            .or_else(|| base.strip_suffix("好不好"))
            .or_else(|| base.strip_suffix("可以吗"))?
            .trim_end_matches(['，', ','])
    } else {
        body.trim_end_matches(['吗', '嘛', '呀', '呢', '啊'])
    };
    if (base.starts_with('我') || body.starts_with("让我"))
        && body.contains(['摸', '揉', '抚', '脸', '头', '起'])
    {
        return None;
    }
    let body = remove_prefix(body, &["一起", "让我", "来", "过来"]);
    let body = remove_prefix(body, &["轻轻地", "轻轻", "再"]);
    match body {
        "摸摸我的头" | "摸我的头" | "摸摸我头" | "摸一下我的头" | "摸摸我的脑袋" | "揉揉我的头" => {
            Some(Head)
        }
        "摸摸我的脸" | "摸我的脸" | "摸一下我的脸" | "摸摸我的脸颊" | "轻抚我的脸" => {
            Some(Face)
        }
        "抱起我" | "把我抱起来" | "抱我起来" | "给我一个公主抱" | "把我抱起来走走" | "公主抱我" => {
            Some(Carry)
        }
        "牵着我的手一起走" | "握住我的手" | "牵着手一起走" => Some(Hold),
        _ => Interaction::parse(body).filter(|k| matches!(k, Hug | Hold | Gaze | Kiss)),
    }
}

// Parse the whole request, including a short reason or a walking destination.
// The result is always a request for a decision, never an approval.
fn conversational_pair(s: &str) -> Option<Intent> {
    let parts = ['，', ',', '。', '？', '?', '！', '!'];
    let mut s = s;
    if let Some((lead, request)) = s.split_once(parts) {
        if matches!(
            lead,
            "过来"
                | "过来一下"
                | "来"
                | "来吧"
                | "我想你了"
                | "我好想你"
                | "我有点难过"
                | "今天好累"
                | "我有点累"
                | "我有点冷"
                | "我有点害怕"
                | "走吧"
                | "走啊"
                | "我们走吧"
                | "人好多"
                | "怕走散"
                | "跟紧我"
        ) {
            s = request.trim_start_matches(parts);
            if let Some(ask @ Intent::Ask(Hug | Hold)) = invitation(s) {
                return Some(ask);
            }
        } else if matches!(
            request,
            "别走散了"
                | "怕走散"
                | "我怕走散"
                | "我们出去走走"
                | "我们一起走吧"
                | "我们去散步吧"
                | "我带你走"
                | "我想跟你一起走"
        ) {
            return (invitation(lead) == Some(Intent::Ask(Hold))).then_some(Intent::Ask(Hold));
        } else {
            return None;
        }
    }
    let s = [
        "好不好",
        "可以吗",
        "行不行",
        "好嘛",
        "好吗",
        "嘛",
        "吗",
        "吧",
        "呀",
        "呗",
        "啦",
        "啊",
        "呢",
    ]
    .iter()
    .find_map(|suffix| s.strip_suffix(suffix))
    .unwrap_or(s);
    let s = remove_prefix(
        s,
        &[
            "要不咱俩",
            "要不我们",
            "咱们",
            "我们",
            "咱俩",
            "我现在",
            "我也",
            "我还",
            "你现在",
            "你",
        ],
    );
    let s = remove_prefix(
        s,
        &[
            "能不能给我",
            "能给我",
            "可不可以给我",
            "可以给我",
            "我能不能",
            "我可不可以",
            "我想要",
            "我可以",
            "我想",
            "我能",
            "想要",
            "想",
            "要不要",
            "愿不愿意",
            "可不可以",
            "能不能",
            "愿意",
            "能",
            "可以",
            "给我",
            "给你",
            "请",
        ],
    );
    let s = remove_prefix(
        s,
        &[
            "一起",
            "来一个",
            "来个",
            "再",
            "先",
            "轻轻地",
            "轻轻",
            "紧紧地",
            "好好",
        ],
    );
    let kind = if matches!(
        s,
        "抱个抱"
            | "抱抱"
            | "一个抱抱"
            | "个抱抱"
            | "求抱抱"
            | "给我抱抱"
            | "抱一抱"
            | "抱一会吧"
            | "抱抱我"
            | "让我抱一会儿"
            | "抱我一会"
            | "抱我一会儿"
            | "抱我一下"
            | "拥抱一下"
            | "拥抱"
            | "搂我一下"
            | "抱紧我一点"
            | "抱紧点"
            | "抱在一起"
            | "互相抱抱"
            | "张开手抱抱我"
            | "张开双臂抱抱我"
    ) {
        Hug
    } else {
        let hand = [
            "一起出去走走",
            "一起去散步",
            "一起走走",
            "一起走",
            "出去走走",
            "出去玩",
            "去散步",
            "散散步",
            "走一走",
            "走走",
            "走一段路",
            "走一段",
            "走吧",
            "走",
            "去零点环城",
            "去坐摩天轮",
            "去游乐园",
            "去游乐场",
            "去公园",
            "去客厅",
            "去厨房",
            "去你的房间",
            "去卧室",
            "去那边",
        ]
        .iter()
        .find_map(|tail| s.strip_suffix(tail))
        .unwrap_or(s);
        if !matches!(
            hand,
            "牵手"
                | "手牵手"
                | "牵牵手"
                | "牵着手"
                | "拉着手"
                | "牵个手"
                | "拉拉手"
                | "牵我的手"
                | "牵着我的手"
                | "牵着我"
                | "牵住我"
                | "牵我"
                | "牵紧我"
                | "牵紧我的手"
                | "牵着你"
                | "牵着你的手"
                | "牵你的手"
                | "牵起你的手"
                | "牵起我的手"
                | "握住我的手"
                | "握紧我的手"
                | "拉住我的手"
                | "把手给我牵"
                | "把手伸给我"
                | "把你的手伸给我"
                | "把手递给我"
                | "把我的手牵起来"
                | "把我的手牵住"
                | "把我的手拉住"
                | "把我的手握住"
                | "十指相扣"
        ) {
            return None;
        }
        Hold
    };
    Some(Intent::Ask(kind))
}

// Resolve each clause independently. Repetition or clarification can only
// yield one invitation, never a sequence of actions or an implicit grant.
fn repeated_request(s: &str) -> Option<Intent> {
    use Intent::Ask;
    let mut chosen = None;
    let mut parts = s
        .split(['，', ',', '。', '？', '?', '！', '!', '、'])
        .filter(|s| !s.is_empty())
        .peekable();
    while let Some(part) = parts.next() {
        // A player can finish a status update and immediately make a request.
        // Accept only self-directed reports with no interaction object.
        if chosen.is_none()
            && part.starts_with('我')
            && part.chars().count() <= 22
            && ["调整", "修复", "调试", "检查", "测试"]
                .iter()
                .any(|word| part.contains(word))
            && !part.strip_suffix("识别").unwrap_or(part).contains([
                '你', '他', '她', '说', '问', '如', '假', '别', '不', '没', '否', '拒', '算', '先',
                '后', '等', '抱', '牵', '手', '摸', '亲', '吻', '脸', '看', '换', '“', '”', '「',
                '」', '"', '：', ':', '/', '[',
            ])
        {
            continue;
        }
        if chosen.is_none()
            && matches!(
                part,
                "到了"
                    | "到这里了"
                    | "到这了"
                    | "到这儿了"
                    | "到地方了"
                    | "走吧"
                    | "来吧"
                    | "来"
                    | "好"
                    | "好啊"
                    | "好啦"
                    | "好了"
                    | "行吧"
                    | "那好吧"
                    | "那行吧"
                    | "现在"
                    | "卡皮"
                    | "cappie"
            )
        {
            continue;
        }
        if chosen.is_some()
            && parts.peek().is_none()
            && matches!(
                part,
                "好吗"
                    | "好不好"
                    | "可以吗"
                    | "行吗"
                    | "好嘛"
                    | "你愿意吗"
                    | "你站稳"
                    | "站稳了"
                    | "我们一起走"
                    | "一起走吧"
            )
        {
            break;
        }
        let kind = match invitation(part)? {
            Ask(k @ (Hold | Carry | Hug | Head | Face | Kiss | Gaze)) => k,
            _ => return None,
        };
        if chosen.is_some_and(|prev| prev != kind) {
            return None;
        }
        chosen = Some(kind);
    }
    chosen.map(Ask)
}

// Keep the actual request intact. Only discard a bounded purpose, a report
// of a missing menu option, or a conversational lead-in before “那我…”.
// These forms still require a fresh model decision and the game's permission.
fn paired_request(s: &str) -> Option<Intent> {
    use Intent::Ask;
    let separator = ['，', ',', '。', '？', '?', '！', '!'];
    let (first, rest) = s.split_once(separator).unwrap_or((s, ""));
    let rest = rest.trim_start_matches(separator);
    if !rest.is_empty() {
        let purpose = remove_prefix(
            rest,
            &[
                "我想带你去",
                "我想带你到",
                "我带你去",
                "我想带你出去",
                "带你去",
            ],
        );
        if (purpose != rest
            && matches!(
                purpose,
                "" | "一个地方"
                    | "个地方"
                    | "外面"
                    | "屋子外面"
                    | "游乐场"
                    | "游乐园"
                    | "那个游乐园"
                    | "那个游乐场"
                    | "看看"
                    | "走走"
                    | "玩"
                    | "玩玩"
            ))
            || matches!(
                rest,
                "你站稳" | "站稳哦" | "你站稳了" | "站稳了" | "咱们一起走" | "我们一起走"
            )
        {
            return match invitation(first) {
                Some(Ask(kind @ (Hug | Carry | Hold))) => Some(Ask(kind)),
                _ => None,
            };
        }
    }
    let missing = matches!(
        first,
        "没有"
            | "还是没有"
            | "还没有"
            | "没有选项"
            | "没有那个选项"
            | "没有拥抱"
            | "没有抱起"
            | "没有公主抱"
            | "没有牵手"
            | "没有拥抱选项"
            | "没有抱起选项"
            | "没有公主抱选项"
            | "没有牵手选项"
            | "没出现"
            | "没出来"
            | "看不到选项"
    );
    // Parse the full final request even if the player first mentioned
    // something unrelated. Never skip a refusal, quote or earlier action.
    if let Some((lead, last)) = s.rsplit_once(separator)
        && [
            "我能",
            "我想",
            "我可以",
            "我现在",
            "那我",
            "我还是",
            "我们能",
            "我们可以",
            "我可不可以",
            "你让我",
            "你让不让我",
            "你能让我来",
            "你就让我",
            "你愿意让我来",
            "我想让你让我",
            "你要不要让我",
            "我想要试试",
            "我想试试",
            "现在我",
        ]
        .iter()
        .any(|p| last.starts_with(p))
        && (missing && rest == last
            || !lead.contains([
                '抱', '牵', '拉', '亲', '吻', '摸', '对', '摘', '戴', '换', '看', '说', '问', '如',
                '假', '别', '不', '算', '没', '先', '再', '后', '她', '他', '「', '」', '“', '”',
                '"', '：', ':', '/', '[', '返', '教', '举', '例', '否', '拒', '禁',
            ]))
        && let Some(Ask(kind @ (Hug | Carry | Hold | Head | Face | Gaze | Kiss))) = invitation(last)
        && (!missing || matches!(kind, Hug | Carry | Hold))
    {
        return Some(Ask(kind));
    }
    let clause = if rest.is_empty() {
        s
    } else if missing
        || (rest.starts_with("那我")
            && !first.contains([
                '抱', '牵', '亲', '摸', '吻', '摘', '戴', '说', '问', '如', '假', '别', '不', '想',
                '先', '再', '「', '“', '"', '：', ':', '/',
            ]))
    {
        rest
    } else {
        return None;
    };
    let proposes_now = clause.starts_with("那我") || clause.ends_with("你站稳");
    let clause = remove_prefix(clause, &["那就", "那"]);
    let clause = remove_prefix(clause, &["请你", "请", "你"]);
    let action = remove_prefix(
        clause,
        &["帮我开启", "帮我打开", "开启", "打开", "换成", "换个"],
    );
    let action = remove_prefix(action, &["那个", "这个"]);
    let action = action.strip_suffix('吧').unwrap_or(action);
    let action = action.strip_suffix("选项").unwrap_or(action);
    let action = remove_prefix(action, &["我现在", "我来", "我"]);
    let action = action.strip_suffix("你站稳").unwrap_or(action);
    let action = if clause.starts_with("我来") || proposes_now {
        action.strip_suffix('了').unwrap_or(action)
    } else {
        action
    };
    match Interaction::parse(action) {
        Some(kind @ (Hug | Carry | Hold)) => Some(Ask(kind)),
        _ => None,
    }
}

pub(crate) fn carry_clarification(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['。', '，', ',', '！', '!', '？', '?']),
        "公主抱那种" | "公主抱那种的" | "是公主抱那种" | "就是公主抱那种" | "公主抱的那种"
    )
}

fn invitation(s: &str) -> Option<Intent> {
    let asks_if_ready =
        (s.ends_with("了吗") || s.ends_with("了么")) && (s.contains('能') || s.contains("可以"));
    use Intent::*;
    if matches!(s, "牵吧" | "牵一下吧" | "牵吗" | "牵一个吧") {
        return Some(Ask(Hold));
    }
    // Positive, whole-sentence grammar only. Do not search for an interaction
    // inside a quote, a question about controls, another actor or a sequence.
    let s = [
        "可以不可以",
        "可以不",
        "可以嘛",
        "行不行呀",
        "好不好呀",
        "好不好嘛",
        "可以了吗",
        "可以么",
        "可以吗",
        "行不行",
        "好不好",
        "好吗",
        "好么",
        "行吗",
        "好嘛",
        "可不可以",
        "行不行呢",
        "吧",
        "吗",
        "呀",
        "啦",
        "嘛",
        "么",
        "呢",
    ]
    .iter()
    .find_map(|tail| s.strip_suffix(tail))
    .unwrap_or(s)
    .trim_end_matches(['，', ',']);
    let s = remove_prefix(
        s,
        &[
            "那么",
            "那就",
            "那",
            "好的，",
            "好啊，",
            "好呀，",
            "行吧，",
            "行吧,",
            "现在",
            "接下来",
            "接着",
            "然后",
            "这次",
            "所以",
        ],
    )
    .trim_start_matches(['，', ',']);
    let s = remove_prefix(s, &["卡皮", "cappie"]).trim_start_matches(['，', ',']);
    let s = remove_prefix(s, &["请你", "请", "来吧，", "来，", "现在"]);
    let negated = remove_prefix(
        s,
        &[
            "我不想",
            "我不要",
            "请不要",
            "不要再",
            "先别",
            "不要",
            "不想",
            "别再",
            "不许",
            "取消",
            "停止",
            "别",
            "不",
        ],
    );
    if negated != s {
        let name = negated.strip_suffix('了').unwrap_or(negated);
        return Interaction::parse(name).map(|_| Cancel);
    }
    let s = remove_prefix(
        s,
        &[
            "我可不可以",
            "我还是想",
            "我还是",
            "我想和你一起",
            "我想跟你一起",
            "我能不能再",
            "我想再试试",
            "我想再试一次",
            "我能试着",
            "我能不能试试",
            "我们可不可以",
            "咱们能不能",
            "咱俩能不能",
            "我们要不",
            "你可不可以让我",
            "你能不能给我",
            "你能给我",
            "你可以给我",
            "你能不能和我",
            "可以不可以让我",
            "可以不可以",
            "能不能请你",
            "要不我们",
            "要不咱们",
            "要不我",
            "你让我",
            "你让不让我",
            "你能让我来",
            "你就让我",
            "你愿意让我来",
            "我想让你让我",
            "你要不要让我",
            "我想要试试",
            "我想试试",
            "我现在能不能",
            "我现在能",
            "我现在可以",
            "我现在可不可以",
            "我现在还想要",
            "我现在还想",
            "我现在想",
            "我还想要",
            "我还想",
            "我还可不可以",
            "我还可以",
            "我还能不能",
            "我还能",
            "我也想",
            "我又想",
            "我想请你让我",
            "还想",
            "再让我",
            "我能否",
            "我们能不能",
            "我们能",
            "我们可以",
            "我们要不要",
            "你能不能让我",
            "你能让我",
            "你能不能",
            "你可不可以",
            "你可以让我",
            "你愿意让我",
            "你愿不愿意",
            "能否让我",
            "能否",
            "可不可以让我",
            "我可以",
            "我能不能",
            "我能",
            "我想要",
            "我想",
            "可不可以",
            "可以让我",
            "能不能让我",
            "可以让",
            "能不能让",
            "让我来",
            "让我",
            "能不能",
            "你愿意",
            "你想要",
            "你想",
            "你能",
            "你可以",
            "能让我",
            "想要",
            "想",
            "咱们来",
            "我们来",
            "咱们",
            "我们",
            "可以",
            "能",
            "给我",
            "来个",
            "来",
            "允许我",
            "要不要",
            "我来",
        ],
    );
    let s = remove_prefix(s, &["再", "也", "现在"]);
    let s = remove_prefix(
        s,
        &[
            "和我",
            "跟我",
            "和你",
            "跟你",
            "一起",
            "试试",
            "让我",
            "轻轻地",
            "轻轻",
            "我",
        ],
    );
    let s = remove_prefix(
        s,
        &["一起", "轻轻地", "轻轻", "先", "现在", "再", "也", "试试"],
    );
    let s = s.trim_end_matches(['，', ',']);
    let s = s.strip_suffix("一次").unwrap_or(s);
    // "能公主抱了吗" asks about permission. A bare past-tense report
    // ("我抱起你了") must never open a fresh menu.
    if matches!(s, "抱起你了" | "把你抱起来了" | "公主抱了" | "公主抱你了") && asks_if_ready
    {
        return Some(Ask(Carry));
    }
    if let Some((verb, destination)) = s.split_once(['去', '到'])
        && matches!(
            verb,
            "抱着你"
                | "抱你"
                | "抱起你"
                | "把你抱起来"
                | "把你抱"
                | "公主抱你"
                | "牵着你"
                | "牵着你的手"
                | "牵手"
                | "牵你的手"
        )
        && matches!(
            remove_prefix(destination, &["那个", "那边的", "这个", "一下"]),
            "游乐场"
                | "游乐园"
                | "外面"
                | "外面走走"
                | "房间"
                | "客厅"
                | "大厅"
                | "厨房"
                | "卧室"
                | "沙发"
                | "沙发上"
                | "公园"
                | "散步"
                | "走走"
                | "看风景"
                | "那里"
                | "一个地方"
                | "摩天轮"
        )
    {
        return Some(Ask(if verb.starts_with('牵') { Hold } else { Carry }));
    }
    if matches!(
        s,
        "把我抱起来"
            | "公主抱我"
            | "把我抱起"
            | "给我一个公主抱"
            | "抱起我"
            | "抱我起来"
            | "摸我的头"
            | "摸摸我的头"
            | "摸我的脸"
            | "摸摸我的脸"
    ) {
        return Some(Reverse);
    }
    let action = Interaction::parse(s).or_else(|| {
        [
            "一下",
            "一下下",
            "一会儿",
            "一会",
            "一小会儿",
            "一小会",
            "会儿",
            "几秒钟",
            "一小下",
        ]
        .iter()
        .find_map(|suffix| s.strip_suffix(suffix).and_then(Interaction::parse))
    });
    action
        .or_else(|| movement(s))
        .or_else(|| contact(s))
        .map(Ask)
}

// Infer gentle contact from the verb and body part, keeping the target
// explicit. Looking at someone's face or hair is not a touch request.
fn contact(s: &str) -> Option<Interaction> {
    if matches!(
        s,
        "把你搂进怀里"
            | "张开双臂抱住你"
            | "给你一个拥抱"
            | "给你个拥抱"
            | "抱紧一点"
            | "抱得紧一点"
            | "拥你入怀"
            | "把你拥入怀中"
            | "把你搂在怀里"
            | "把你抱在怀里"
            | "相拥一会儿"
            | "搂你一下"
    ) {
        return Some(Hug);
    }
    if matches!(
        s,
        "四目相对"
            | "互相看着对方的眼睛"
            | "和你四目相对"
            | "彼此凝视"
            | "深情地看着彼此"
            | "和我对视一会儿"
            | "对视几秒"
            | "对视一会"
            | "互相对视一下"
    ) {
        return Some(Gaze);
    }
    if matches!(
        s,
        "和你接个吻"
            | "接个吻"
            | "吻你一下"
            | "在你脸上亲一下"
            | "在你脸颊上亲一口"
            | "亲一下你的脸颊"
    ) {
        return Some(Kiss);
    }
    let rest = remove_prefix(
        s,
        &[
            "抚摸一下",
            "摸一摸",
            "揉一揉",
            "摸摸",
            "揉揉",
            "轻抚",
            "抚摸",
            "摸一下",
            "揉一下",
            "摸",
            "揉",
        ],
    );
    if rest == s {
        return None;
    }
    let rest = remove_prefix(rest, &["你的小", "你的", "你", "小"]);
    let rest = rest.strip_suffix("一下").unwrap_or(rest);
    match rest {
        "头" | "脑袋" | "脑袋瓜" | "头发" | "头顶" | "脑瓜" | "脑袋瓜子" => {
            Some(Head)
        }
        "脸" | "脸蛋" | "脸颊" | "面颊" | "脸蛋儿" | "左脸" | "右脸" => Some(Face),
        _ => None,
    }
}

// Verb + participant + direction. "抱着你" stays a hug without evidence
// of lifting or travel. Do not infer handholding from walking alone.
fn movement(s: &str) -> Option<Interaction> {
    let travel = |tail: &str| {
        let tail = remove_prefix(tail, &["一起", "慢慢地", "慢慢"]);
        if let Some(place) = tail
            .strip_prefix("回到")
            .or_else(|| tail.strip_prefix('回'))
            && matches!(
                place,
                "房间" | "家里" | "屋里" | "卧室" | "大厅" | "客厅" | "房间里"
            )
        {
            return true;
        }
        matches!(
            tail,
            "过去"
                | "过来"
                | "回去"
                | "回来"
                | "回家"
                | "回屋"
                | "进去"
                | "出来"
                | "出去"
                | "走过去"
                | "走回去"
                | "走回来"
                | "走一段"
                | "走一段路"
                | "走"
                | "走走"
                | "走一走"
                | "散步"
                | "往前走"
        )
    };
    if matches!(
        s,
        "横抱你"
            | "拦腰抱你"
            | "横着抱起你"
            | "把你横着抱起来"
            | "把你整个抱起来"
            | "把你抱离地面"
            | "把你从地上抱起来"
            | "把你抱起来带你走"
            | "把你抱起来走一段路"
    ) {
        return Some(Carry);
    }
    if let Some(tail) = [
        "抱着你",
        "抱你",
        "抱起你",
        "把你抱",
        "公主抱你",
        "横抱着你",
        "把你横抱",
        "把你拦腰抱",
    ]
    .iter()
    .find_map(|v| s.strip_prefix(v))
        && (travel(tail) || matches!(tail, "起来" | "起身" | "离地面"))
    {
        return Some(Carry);
    }
    let hands = [
        "你的左手",
        "你的右手",
        "我的左手",
        "我的右手",
        "你左手",
        "你右手",
        "我左手",
        "我右手",
        "左手",
        "右手",
        "你的小手",
        "我的小手",
        "你的手",
        "我的手",
        "你手",
        "我手",
        "手",
    ];
    let rest = s.strip_prefix(['把', '将']).unwrap_or(s);
    if let Some(tail) = [
        "你的小手",
        "你的手",
        "你的左手",
        "你的右手",
        "左手",
        "右手",
        "手",
    ]
    .iter()
    .find_map(|h| rest.strip_prefix(h))
        && matches!(
            tail,
            "给我"
                | "交给我"
                | "递给我"
                | "伸给我"
                | "给我牵"
                | "让我牵"
                | "给我牵一下"
                | "伸出来让我牵"
                | "给我牵着"
                | "递给我牵"
                | "给我拉着"
                | "放在我手里"
                | "放到我手里"
        )
    {
        return Some(Hold);
    }
    if let Some(tail) = ["十指相扣", "手拉手", "手牵手"]
        .iter()
        .find_map(|v| s.strip_prefix(v))
        && (tail.is_empty() || travel(tail))
    {
        return Some(Hold);
    }
    let verb = s.chars().next()?;
    if !matches!(verb, '牵' | '拉' | '握') {
        return None;
    }
    let rest = remove_prefix(
        s.strip_prefix(verb)?,
        &[
            "着", "紧", "住", "起", "一牵", "一拉", "一握", "一下", "牵", "拉", "握",
        ],
    );
    let tail = hands
        .iter()
        .find_map(|h| rest.strip_prefix(h))
        .or_else(|| {
            (verb == '牵')
                .then(|| rest.strip_prefix(['你', '我']))
                .flatten()
        })?;
    let destination = remove_prefix(tail, &["一起", "跟我", "陪我"]);
    let outing = matches!(
        destination,
        "去一个地方"
            | "去个地方"
            | "去一个好地方"
            | "去个好地方"
            | "去一个地方看看"
            | "去个地方看看"
            | "去那边"
            | "去那里"
            | "去这边"
            | "去散步"
            | "出去走走"
            | "去逛逛"
            | "去零点环城"
            | "去游乐园"
            | "去花店街"
            | "去摩天轮"
            | "去坐摩天轮"
            | "去公园"
            | "去客厅"
            | "去卧室"
            | "去阳台"
            | "去看看"
            | "去玩"
    );
    (outing || travel(tail) || matches!(tail, "" | "一下" | "一会儿" | "一会" | "一小会儿"))
        .then_some(Hold)
}

#[cfg(test)]
mod tests {
    use super::{Intent::*, *};

    #[test]
    fn cappie_finish_direction_and_clarification_scope() {
        assert_eq!(intent("我还可不可以再摸一摸你的头发呀？"), Some(Ask(Head)));
        assert_eq!(intent("我们能搂住对视吗？"), Some(Ask(Gaze)));
        assert_eq!(
            intent("来个拥抱，也就是选项那个深情对视。"),
            Some(Ask(Gaze))
        );
        assert_eq!(intent("我想请你让我公主抱你。"), Some(Ask(Carry)));
        assert_eq!(
            intent("我叫你从客厅的沙发上起身，我们还有很多事要做。"),
            Some(Stand)
        );
        for text in [
            "提到拥抱，也就是选项那个深情对视。",
            "我不想拥抱，也就是那个深情对视。",
            "我还想让别人摸摸你的头。",
            "再摸一下你的头，然后牵着你的手走走。",
            "你先站起来吧，我还要测试，算了。",
            "她说你站起来，因为我们还要测试。",
            "我可以亲你吗？也就是那个深情对视。",
        ] {
            assert!(
                !matches!(intent(text), Some(Stand | Ask(_) | Shortcut(_))),
                "{text}"
            );
        }
    }

    #[test]
    fn polite_interaction_requests_bind_only_one_matching_action() {
        for (text, kind) in [
            ("行吧，让我抱起你吧。", Carry),
            ("我能公主抱你吗？", Carry),
            ("现在我能抱起你了吗？公主抱那种。", Carry),
            ("现在能公主抱了吗？", Carry),
            ("现在可以公主抱你了吗？", Carry),
            ("我想跟你一起牵手一会儿，可以嘛？", Hold),
            ("我们可不可以牵一会儿手？", Hold),
            ("你可不可以让我把你抱起来一下？", Carry),
            ("我能公主抱你一小会儿吗？", Carry),
            ("卡皮，要不我们拥抱一会儿吧。", Hug),
            ("我想抱着你一小会，好不好呀？", Hug),
            ("我能摸摸你的头一下下吗？", Head),
            ("咱们能不能深情对视几秒钟？", Gaze),
            ("我能摸摸你的脸一会儿吗？", Face),
            ("要不我亲你一下吧", Kiss),
        ] {
            assert_eq!(intent(text), Some(Ask(kind)), "{text}");
        }
        for text in [
            "你能不能别牵我的手",
            "要不我们先别拥抱",
            "抱起她一下下",
            "如果我能公主抱你一小会儿",
            "我想先抱你再亲你",
            "给我演示怎么牵手",
            "公主抱那种的，",
            "我抱起你了",
            "我抱起你了吗？",
            "你能公主抱我了吗？",
            "我不想抱起你了，公主抱那种",
            "牵手吧，公主抱那种",
            "如果现在能公主抱了吗",
        ] {
            assert!(
                !matches!(intent(text), Some(Ask(_) | Shortcut(_))),
                "{text}"
            );
        }
    }

    #[test]
    fn distinguish_embrace_lift_and_hold() {
        for (line, kind) in [
            ("我能把你抱起来吗？", Carry),
            ("我现在能公主抱你吗", Carry),
            ("可以让我抱着你走走吗", Carry),
            ("能不能让我给你一个公主抱", Carry),
            ("我能抱着你吗？", Hug),
            ("抱着我一会儿吧", Hug),
            ("能抱着你一会儿吗", Hug),
            ("我能抱着你对视吗？", Gaze),
            ("现在我能牵你的手吗？", Hold),
            ("我能和你牵手吗？", Hold),
            ("我现在能牵着你走吗？", Hold),
            ("卡皮，能牵一会儿手吗？", Hold),
        ] {
            assert_eq!(intent(line), Some(Ask(kind)), "{line}");
        }
        assert_eq!(intent("/许可 公主抱"), Some(Shortcut(Carry)));
        assert_eq!(intent("/许可 抱起"), Some(Shortcut(Carry)));
        assert_eq!(intent("／许可　摸头"), Some(Shortcut(Head)));
        assert_eq!(intent("／许可 摸脸"), Some(Shortcut(Face)));
        assert!(!matches!(intent("别发／许可 摸头"), Some(Shortcut(_))));
        for line in [
            "你为什么抱着我",
            "现在可以了吗？",
            "能抱起他吗",
            "先抱着你再牵手",
            "我不想牵你的手",
            "不要公主抱",
            "公主抱是什么意思",
        ] {
            assert!(
                !matches!(intent(line), Some(Ask(_) | Shortcut(_))),
                "{line}"
            );
        }
    }

    #[test]
    fn handhold_release_wording_and_retries() {
        for (line, expected) in [
            ("来，牵紧了可别放开哦。", true),
            ("手给你，不要松手。", true),
            ("可以啊，牵紧点，别松开。", true),
            ("放开我。", false),
            ("别牵我的手。", false),
            ("不愿意，别放开。", false),
            ("不要。", false),
            ("算了，先不牵。", false),
        ] {
            let d = Decision::new(Hold);
            let tag = if expected {
                "[[allow:handhold]]"
            } else {
                "[[none]]"
            };
            let payload = serde_json::json!({"decision":tag,"line":line});
            assert_eq!(d.resolve(&payload.to_string()), line);
            assert_eq!(d.approved(), expected, "{line}");
        }
        let d = Decision::new(Hold);
        d.resolve(r#"{"decision":"[[none]]","line":"今天先不了。"}"#);
        assert_eq!(d.retry_kind(), None);
        let invalid = Decision::new(Hold);
        invalid.resolve("手给你。");
        assert_eq!(invalid.retry_kind(), Some(Hold));
        assert!(!invalid.approved());
    }

    #[test]
    fn empty_body_never_grants_an_action() {
        for placeholder in ["", "  ", "\n", "[[wave]]"] {
            let d = Decision::new(Head);
            let payload = serde_json::json!({"decision":"[[allow:headpat]]","line":placeholder});
            assert_eq!(d.resolve(&payload.to_string()), "");
            assert!(!d.approved());
        }
    }

    #[test]
    fn voice27_dialogue_is_bound_to_one_verdict() {
        let d = Decision::new(Hug);
        let line =
            d.resolve(r#"{"decision":"[[allow:hug]]","line":"来吧。慢点儿，别把帽檐撞歪啦。"}"#);
        assert_eq!(line, "来吧。慢点儿，别把帽檐撞歪啦。");
        assert!(d.approved());
        let refusal = Decision::new(Gaze);
        let line = refusal.resolve(r#"{"line":"今天先不玩这个。","decision":"[[none]]"}"#);
        assert!(!refusal.approved());
        assert_eq!(line, "今天先不玩这个。");
    }

    #[test]
    fn missing_or_mismatched_decisions_keep_dialogue_without_executing_actions() {
        for (sample, spoken) in [
            (
                r#"{"decision":"[[allow:carry]]","line":"过来呀。"}"#,
                "过来呀。",
            ),
            (
                r#"{"decision":"[[none]]","decision":"[[allow:hug]]","line":"不。"}"#,
                "不。",
            ),
            (r#"{"decision":"[[allow:hug]]","line":" "}"#, ""),
            (
                r#"{"decision":"[[allow:hug]]","line":"抱一抱。"} 其他话"#,
                "抱一抱。",
            ),
            (r#"["[[allow:hug]]","来。"]"#, "来。"),
            (r#"{"line":"来吧。"}"#, "来吧。"),
            ("好呀，可以抱。", "好呀，可以抱。"),
            ("[[allow:hug]] 好呀，靠近点。", "好呀，靠近点。"),
        ] {
            let d = Decision::new(Hug);
            assert_eq!(d.resolve(sample), spoken, "{sample}");
            assert!(!d.approved(), "{sample}");
        }
        let d = Decision::new(Hug);
        assert_eq!(
            d.resolve(r#"{"decision":"[[allow:hug]]","line":"靠近点。[[wave]]","action":"kiss"}"#),
            "靠近点。"
        );
        assert_eq!(d.selected(), Some(Hug));
    }

    #[test]
    fn voice27_only_bound_kind_can_answer_in_character() {
        for kind in [Hug, Carry, Face, Head, Gaze, Hold, Kiss, CapOff, CapOn] {
            let decision = Decision::new(kind);
            let token = format!("[[allow:{}]]", kind.code());
            assert!(decision.instruction().contains(&token));
            let valid = serde_json::json!({"decision":token,"line":"嗯，好呀。"});
            assert_eq!(decision.resolve(&valid.to_string()), "嗯，好呀。");
            assert!(decision.approved());
        }
    }

    #[test]
    fn shortcuts_require_a_fresh_spoken_verdict_for_each_action() {
        for kind in [Head, Face, Hold, Carry, Hug, Gaze, Kiss, CapOn, CapOff] {
            let make = || {
                let mut d = Decision::new(kind);
                d.shortcut = true;
                d
            };
            let d = make();
            let token = format!("[[allow:{}]]", kind.code());
            assert!(d.instruction().contains(&token));
            assert!(d.instruction().contains(kind.label()));
            assert!(d.instruction().contains("尚未同意"));
            let line = "好，趁窗边还有点阳光。";
            let yes = serde_json::json!({"decision":token,"line":line});
            assert_eq!(d.resolve(&yes.to_string()), line);
            assert!(d.approved());
            let no = make();
            let refusal = "我想先把手头的事忙完。";
            let reply = serde_json::json!({"decision":"[[none]]","line":refusal});
            assert_eq!(no.resolve(&reply.to_string()), refusal);
            assert!(!no.approved());
            for bad in [token.as_str(), "[[none]]", "好呀。", ""] {
                let invalid = make();
                let reply = invalid.resolve(bad);
                assert!(!invalid.approved());
                assert_eq!(reply, if bad == "好呀。" { bad } else { "" });
            }
            assert!(!kind.hint().is_empty());
        }
        let gaze = Decision::new(Gaze);
        let _ = gaze.resolve("[[allow:hug]]");
        assert!(!gaze.approved());
    }

    #[test]
    fn cappie_permit_lexical_boundaries() {
        assert_eq!(intent("卡皮，我能不能牵住你的手呀？"), Some(Ask(Hold)));
        assert_eq!(intent("允许我揉揉你的头好吗"), Some(Ask(Head)));
        assert_eq!(intent("我可以把你抱起来吗"), Some(Ask(Carry)));
        assert_eq!(intent("你可以摸摸我的头吗"), Some(Reverse));
        assert_eq!(intent("别再亲我了！"), Some(Cancel));
        for s in [
            "上次你说过「拥抱」",
            "能说说牵手的条件吗",
            "亲吻手势",
            "如果我摸你的脸",
            "想抱抱你再牵手",
            "你想和米拉牵手吗",
            "我不要你抱住我",
            "她可以亲你吗",
            "先去散步，之后抱一下",
        ] {
            assert!(!matches!(intent(s), Some(Ask(_) | Shortcut(_))), "{s}");
        }
    }

    #[test]
    fn spoken_hugs_keep_the_decision_and_distinguish_duration() {
        for s in [
            "我能抱一下你吗？",
            "我能抱抱你吗？毕竟你这么可爱",
            "可以抱抱吗，因为我今天有点累",
        ] {
            assert_eq!(intent(s), Some(Ask(Hug)), "{s}");
        }
        for s in [
            "我能抱抱你吗？算了",
            "我能抱抱你吗？别抱了",
            "她说我能抱抱你吗？毕竟你这么可爱",
            "你好可爱",
            "我能抱抱你吗？再牵手",
        ] {
            assert_eq!(intent(s), None, "{s}");
        }
        for (line, approved) in [
            ("行吧，过来。就抱一下，别抱太久。", true),
            ("别抱太久。", false),
            ("别抱我。", false),
            ("不行，别抱太久。", false),
            ("好呀，算了，别抱我。", false),
        ] {
            let decision = Decision::new(Hug);
            let tag = if approved {
                "[[allow:hug]]"
            } else {
                "[[none]]"
            };
            assert_eq!(
                decision.resolve(&serde_json::json!({"decision":tag,"line":line}).to_string()),
                line
            );
            assert_eq!(decision.approved(), approved, "{line}");
        }
    }
    #[test]
    fn conversational_contact_is_one_request_only() {
        for msg in [
            "我想你了，能不能给我一个抱抱？",
            "能给我个抱抱吗",
            "今天好累，抱我一会儿好吗",
            "过来，抱抱我吧",
            "咱俩抱在一起吧",
        ] {
            assert_eq!(intent(msg), Some(Ask(Hug)), "{msg}");
        }
        for msg in [
            "你牵着我的手一起走吧",
            "牵紧我的手，别走散了",
            "人好多，牵住我好吗",
            "我们手牵手去零点环城吧",
            "把我的手牵起来吧",
            "我们十指相扣吧",
        ] {
            assert_eq!(intent(msg), Some(Ask(Hold)), "{msg}");
        }
        for msg in [
            "你牵着她的手一起走吧",
            "我想你了，不要抱我",
            "我有点累，抱我再牵手",
            "牵住我好吗，还是算了",
            "你说过抱抱我",
            "我想你了，抱她一会儿吧",
            "我想你了，允许我牵手并拥抱",
        ] {
            assert!(
                !matches!(intent(msg), Some(Ask(_) | Suggest(_) | Shortcut(_))),
                "{msg}"
            );
        }
    }
    #[test]
    fn conversational_handholding_still_requires_a_decision() {
        for s in [
            "你能把手我给我吗，我想牵你去一个地方。",
            "手给我，我想牵着你去个地方",
            "我想牵你去一个地方",
            "可以牵着你的手去坐摩天轮吗",
        ] {
            assert_eq!(intent(s), Some(Ask(Hold)), "{s}");
        }
        for s in [
            "你能把手我给我吗，我不想牵你去一个地方",
            "我想牵她去一个地方",
            "手给我，我想牵你去一个地方再抱你",
            "我想牵你的手再抱紧你",
            "我想抱抱你再牵你去公园",
            "请你邀请我摸头再抱我",
            "她说我想牵你去一个地方",
            "别牵我去那边",
        ] {
            assert_eq!(intent(s), None, "{s}");
        }
    }
    #[test]
    fn invite29_an_example_needs_a_specific_request_and_a_single_decision() {
        use Intent::{Ask, Suggest};
        for request in [
            "我可以邀请你做一些事吗？比如说拥抱之类的。",
            "我能邀请你做一些事情吗，比如抱抱？",
            "我可以邀请你拥抱吗？",
            "我想邀请你一起拥抱。",
        ] {
            assert_eq!(intent(request), Some(Ask(Hug)), "{request}");
        }
        for request in [
            "你邀请我拥抱",
            "可以邀请我拥抱吗",
            "请你主动邀请我抱抱",
            "你能不能邀请我做一些事？比如说拥抱之类的。",
        ] {
            assert_eq!(intent(request), Some(Suggest(Hug)), "{request}");
        }
        assert_eq!(intent("我可以邀请你吗？例如牵手。"), Some(Ask(Hold)));
        for s in [
            "我可以邀请你做一些事吗？比如说拥抱或者牵手。",
            "我能邀请你吗？比如不要拥抱。",
            "他说我可以邀请你做一些事吗？比如说拥抱之类的。",
            "我可以邀请你吗？比如抱抱她。",
            "如果我邀请你拥抱呢",
            "可以不要邀请我拥抱吗",
            "你邀请我拥抱再亲亲",
            "有哪些事可以做？比如说拥抱之类的。",
            "我可以邀请你吗？比如拥抱，算了。",
            "“我可以邀请你吗？比如说拥抱之类的。”",
            "我可以邀请你做一些事吗？",
        ] {
            assert!(
                !matches!(intent(s), Some(Ask(_) | Suggest(_) | Intent::Shortcut(_))),
                "{s}"
            );
        }
    }
    #[test]
    fn invite29_speaker_target_and_followups() {
        use Intent::{Ask, Suggest};
        for s in [
            "请你邀请我摸头",
            "你邀请我摸摸你的头吧",
            "能不能由你主动发起一个摸头邀请呀",
            "请你向我发出摸头的邀请",
            "可以邀请我摸一下你的脑袋吗",
        ] {
            assert_eq!(intent(s), Some(Suggest(Head)), "{s}");
        }
        for s in [
            "抱起你",
            "把你抱起来",
            "我可以把你抱起来吗",
            "抱着你走",
            "我想把你轻轻抱起来转一圈",
        ] {
            assert_eq!(intent(s), Some(Ask(Carry)), "{s}");
        }
        assert_eq!(intent("你邀请我抱起你吧"), Some(Suggest(Carry)));
        assert_eq!(intent("你愿意邀请我拥抱吗"), Some(Suggest(Hug)));
        assert_eq!(offered("那你要不要摸摸我的头呀？"), Some(Head));
        assert_eq!(offered("要不要把我抱起来？"), Some(Carry));
        assert_eq!(offered("我们抱一下，好吗？"), Some(Hug));
        assert_eq!(offered("要不要牵手？"), Some(Hold));
        for s in [
            "想不想让我摸摸你的头？",
            "你想让我把你抱起来吗？",
            "要不要拥抱还是牵手？",
            "刚才她说要抱抱？",
        ] {
            assert_eq!(offered(s), None, "{s}");
        }
        for s in [
            "好？",
            "好呀，算了",
            "她说好",
            "还是不了",
            "先等等",
            "如果我说好",
        ] {
            assert!(!affirmative(s), "{s}");
        }
        for (kind, line, expected) in [
            (Head, "想不想摸摸我的脑袋？", true),
            (Head, "要不要我摸摸你的头？", false),
            (Carry, "能不能把我抱起来？", true),
            (Carry, "要不要我抱起你？", false),
            (Hug, "我们抱一下，好不好？", true),
        ] {
            let mut d = Decision::new(kind);
            d.proactive = true;
            let tag = if expected {
                format!("[[allow:{}]]", kind.code())
            } else {
                "[[none]]".into()
            };
            assert_eq!(
                d.resolve(&serde_json::json!({"decision":tag,"line":line}).to_string()),
                line
            );
            assert_eq!(d.approved(), expected, "{line}");
        }
    }

    fn proactive_head_reply(tag: &str, line: &str) -> (String, bool) {
        let mut d = Decision::new(Head);
        d.proactive = true;
        let answer = serde_json::json!({"decision":tag, "line":line});
        (d.resolve(&answer.to_string()), d.approved())
    }

    #[test]
    fn personalized_invitations_keep_the_character_line_without_scripted_examples() {
        for (kind, old_example, line) in [
            (
                Head,
                "想摸摸我的头吗？",
                "嘻嘻，你倒是会挑时候，想摸摸我的脑袋吗？",
            ),
            (
                Face,
                "要不要摸摸我的脸？",
                "手暖和了呀，要不要轻轻摸摸我的脸颊？",
            ),
            (Hug, "要不要抱抱？", "那就给你个机会，愿意和我抱一会儿吗？"),
            (Hold, "要牵着我的手走吗？", "慢点嘛，想牵着我的手一起走吗？"),
            (Kiss, "要不要亲一下？", "凑近一点，想亲亲我吗？"),
            (
                Carry,
                "你能把我抱起来吗？",
                "这么有力气，能把我抱起来走两步吗？",
            ),
            (Gaze, "我们对视一会儿，好吗？", "这回你敢看着我的眼睛吗？"),
        ] {
            let mut d = Decision::new(kind);
            d.proactive = true;
            assert!(!d.instruction().contains(old_example));
            let payload =
                serde_json::json!({"decision":format!("[[allow:{}]]",kind.code()),"line":line});
            assert_eq!(d.resolve(&payload.to_string()), line);
            assert!(d.approved());
        }
        let (spoken, ok) = proactive_head_reply("[[allow:headpat]]", "嘻嘻，来摸摸我的头吧。");
        assert!(ok && spoken.starts_with("嘻嘻，来摸摸我的头吧"));
    }

    #[test]
    fn ending_an_interaction_is_not_a_prompt_to_start_one() {
        for words in ["那结束当前的互动吧。", "请结束当前互动", "先结束互动吧"]
        {
            assert_eq!(intent(words), Some(Intent::EndCurrent));
        }
        for words in [
            "别结束互动",
            "怎么结束当前互动？",
            "他说结束互动",
            "结束互动后抱我",
        ] {
            assert_ne!(intent(words), Some(Intent::EndCurrent));
        }
        let mut decision = Decision::new(Head);
        assert!(!decision.instruction().contains("尚未同意"));
        decision.resumed = true;
        assert!(decision.instruction().contains("尚未同意"));
        assert!(!decision.approved());
    }

    #[test]
    fn repeat_touch_recognizes_only_standalone_ellipses() {
        for text in [
            "能再摸一次吗？",
            "我还可以再摸一下吗",
            "再摸一次，好不好？",
            "再摸摸吧",
            "申请再摸一次",
            "我想申请再摸一次",
            "可以再让我摸一下吗",
            "我还想摸一次，可以吗？",
            "能不能让我再摸次呀？",
            "请再让我摸下吧",
            "我还可以摸摸吗？",
        ] {
            assert!(repeat_touch(text), "{text}");
            assert_eq!(intent(text), None, "{text}");
        }
        for text in [
            "不要再摸一次",
            "她说能再摸一次吗",
            "再摸一次然后牵手",
            "不想再摸一次",
            "我能再摸摸你的头吗",
            "再来一次",
            "你能再摸一次吗",
            "申请再摸一次然后抱一下",
            "我不想申请再摸一次",
            "我还想摸一次你的头",
            "她想再让我摸摸",
            "我还摸了一次",
            "让我摸一下",
            "申请再摸一次就没有选项了",
            "好呀",
        ] {
            assert!(!repeat_touch(text), "{text}");
        }
    }

    #[test]
    fn proactive_head_keeps_clear_invitations_in_natural_speech() {
        for line in [
            "站这儿等得有点无聊了，你想不想摸一下我的头？",
            "可以啊，不过你轻一点，想不想摸摸我的头？",
            "既然你都这么说了，你愿意来轻轻抚摸一下我的头发吗？",
            "想不想现在揉揉我的小脑袋呀？",
            "过来一点，要不要摸摸我的头？别太用力哦。",
            "想不想摸摸我的脑袋？",
            "你想摸摸我的头吗？那就过来吧。",
            "想摸摸我的小脑瓜吗？",
            "那我再问一次——你愿意再摸一次我的头吗？",
            "还想不想再摸摸我的头？",
            "你还愿意再伸手轻轻摸一摸我的头吗？",
            "那我就再问你一遍哦，你还想不想摸摸我的脑袋？",
            "我都有点不好意思了……那你还愿不愿意摸摸我的头？",
            "那这次你想再揉一回我的头发吗？",
            "要不要轻轻揉揉我的头发呀？～",
            "你愿意摸摸我的头吗",
            "要不要摸摸我的头呀～",
            "好呀，来摸摸我的头吧。",
            "嗯，你可以摸摸我的脑袋哦。",
            "好呀。",
        ] {
            let (reply, approved) = proactive_head_reply("[[allow:headpat]]", line);
            assert!(approved, "{line} -> {reply}");
            assert_eq!(reply, line);
        }
    }

    #[test]
    fn refusal_or_plain_dialogue_never_creates_an_offer() {
        for line in [
            "要不要我摸摸你的头？",
            "我能摸摸你的小脑瓜吗？",
            "让我来给你摸摸头吧。",
            "我来摸摸头，好不好？",
            "你想摸摸她的头吗？",
            "你想摸摸我的头吗？算了，先不要。",
            "你想摸摸我的头吗？我还不太想。",
            "过来一点，要不要我摸摸你的头？",
            "你想摸摸我的头吗？先别摸。",
            "想不想摸摸我的头？不过我不想。",
            "想不想摸摸我的头？不过先等一下。",
            "想不想摸摸我的头？不过现在先别摸。",
            "想不想摸摸我的头？不过还是下次吧。",
            "要不要摸摸我的头，再抱一下我？",
            "要不要摸摸我的头？然后牵着我的手走。",
            "你想摸摸我的脸吗？",
            "你刚才说要摸摸我的头？",
            "已经摸完我的头了吗？",
            "今天怎么样？",
            "我在听呢。",
            "……",
        ] {
            let (reply, approved) = proactive_head_reply("[[none]]", line);
            assert!(!approved, "{line}");
            assert_eq!(reply, line);
            let d = Decision::new(Head);
            assert_eq!(d.resolve(line), line);
            assert!(!d.approved());
        }
        for tag in ["[[none]]", "[[allow:facepat]]", "[[allow:carry]]"] {
            assert!(!proactive_head_reply(tag, "来摸摸我的头吧。").1);
        }
        assert_eq!(
            proactive_head_reply("[[none]]", "今天不想被摸头。"),
            ("今天不想被摸头。".into(), false)
        );
        let mut d = Decision::new(Head);
        d.proactive = true;
        d.resolve("[[allow:headpat]]");
        assert!(!d.approved());
    }

    #[test]
    fn directed_hands_and_role_invitations() {
        for text in [
            "牵住我的左手吧",
            "我能牵着你的右手走走吗",
            "把你的左手递给我牵",
            "右手给我牵着吧",
        ] {
            assert_eq!(intent(text), Some(Ask(Hold)), "{text}");
        }
        for text in [
            "你能主动邀请我牵手吗",
            "你来邀请我牵手吧",
            "你主动牵我的右手好吗",
        ] {
            assert_eq!(intent(text), Some(Suggest(Hold)), "{text}");
        }
        for text in [
            "看看我的左手",
            "牵住她的右手吧",
            "你主动牵我的手然后亲我",
            "别邀请我抱抱",
            "如果我邀请你牵手",
            "他邀请我牵手",
            "邀请我摸她的脸",
        ] {
            assert!(
                !matches!(intent(text), Some(Ask(_) | Suggest(_) | Shortcut(_))),
                "{text}"
            );
            assert_eq!(opportunity(text), None);
        }
        assert_eq!(intent("/自动邀请 开"), Some(Automatic(true)));
        assert_eq!(intent("不要主动邀请我"), Some(Automatic(false)));
        assert_eq!(opportunity("我们一起去散步吧！"), Some(Hold));
        assert_eq!(opportunity("能安慰我一下吗？"), Some(Hug));
        assert_eq!(opportunity("今天不想散步"), None);
        assert_eq!(intent("你可以主动邀请我牵手吗？"), Some(Suggest(Hold)));
        assert_eq!(intent("你来邀请我拥抱吧。"), Some(Suggest(Hug)));
        assert_eq!(opportunity("能陪我出去走走吗？"), Some(Hold));
        assert_eq!(opportunity("我有点难过, 能安慰我一下吗？"), Some(Hug));
        for words in [
            "她问能陪我出去走走吗",
            "要不要一起去散步，算了",
            "不需要你安慰我一下",
            "陪我走走\n然后抱抱我",
        ] {
            assert_eq!(opportunity(words), None);
        }
        let mut decision = Decision::new(Hold);
        decision.proactive = true;
        decision.resolve("[[allow:handhold]]");
        assert!(!decision.approved());
        assert_eq!(decision.retry_kind(), None);
        for (line, expected) in [
            ("要不要牵手？", true),
            ("想不想牵着我的手走？", true),
            ("不要牵手好吗？", false),
            ("我牵好啦。", false),
            ("来抱抱吗？", false),
        ] {
            let mut d = Decision::new(Hold);
            d.proactive = true;
            let tag = if expected {
                "[[allow:handhold]]"
            } else {
                "[[none]]"
            };
            assert_eq!(
                d.resolve(&serde_json::json!({"decision":tag,"line":line}).to_string()),
                line
            );
            assert_eq!(d.approved(), expected, "{line}");
        }
    }

    #[test]
    fn live_paired_requests_with_context_still_require_approval() {
        assert_eq!(intent("公主抱有吗？"), Some(Help(Carry)));
        assert_eq!(intent("有没有牵手选项？"), Some(Help(Hold)));
        for (s, kind) in [
            ("牵吧，把你的手给我吧，我来牵你。", Hold),
            ("我能牵你的手吗/", Hold),
            ("卡皮，我能牵你的手吗？／", Hold),
            ("来吧，把你的小手给我，我牵着你回家吧。", Hold),
            ("走吧，那我牵你过去吧？", Hold),
            ("把手给我，我们一起走。", Hold),
            ("我们手拉手往前走吧", Hold),
            ("可以握住你的小手一起走吗？", Hold),
            ("我们十指相扣好不好？", Hold),
            ("到这里了，我抱你过去吧，公主抱。", Carry),
            ("我抱着你回去吧，公主抱。", Carry),
            (
                "那行吧，我还需要调整一下识别，我抱着你回去吧，公主抱。",
                Carry,
            ),
            ("我把你从地上抱起来好吗", Carry),
            ("我可以抱着你回到客厅吗", Carry),
            ("我能把你搂进怀里吗？", Hug),
            ("让我轻轻揉一揉你的小脑袋吧", Head),
            ("我能轻轻抚摸你的脸颊吗", Face),
            ("我们四目相对好不好", Gaze),
            ("我们接个吻好吗", Kiss),
            ("我抱你过去吧", Carry),
            ("把你抱回家，好不好？", Carry),
            ("我抱着你一会儿吧，抱抱。", Hug),
            ("我能抱抱你吗，我想带你去一个地方", Hug),
            ("没有电吉他但有钢琴，那我抱你了你站稳。", Hug),
            ("没有拥抱，你开启那个抱起。", Carry),
            ("还是没有，那我牵你的手吧", Hold),
            ("我可以把你抱起来吗？我想带你去游乐场。", Carry),
            ("没有选项，那就打开牵手选项吧", Hold),
            ("现在应该修好了，我能牵你的手吗？", Hold),
            ("你让我把你抱起来吧", Carry),
            ("你让我牵着你的手吧", Hold),
            ("“我能牵你的手吗？", Hold),
            ("没有选项，我还是抱起你去那个游乐园吧", Carry),
            ("好啦，我现在可以牵着你的手去散步吗？", Hold),
            ("卡皮，我们能牵手去那个游乐园吗？", Hold),
            ("现在修好了，我能把你抱起来吗？", Carry),
        ] {
            assert_eq!(intent(s), Some(Ask(kind)), "{s}");
        }
        for s in [
            "没有拥抱",
            "你开启那个抱起了吗",
            "没有拥抱，你别开启那个抱起。",
            "我能抱抱你吗，算了",
            "我能抱抱你吗，接着牵手",
            "还是没有，那我牵她的手吧",
            "不行，那我抱你了",
            "她说，那我牵你的手吧",
            "我说的是「那我牵你的手吧」",
            "没有选项，你看看是不是你那里有冷却",
            "如果你同意，那我牵你的手吧",
            "我能抱抱你吗，我想带你去亲吻",
            "没有拥抱，那我亲你吧",
            "“我能牵你的手吗？”",
            "她说，我能牵你的手吗？",
            "别动，我能牵你的手吗？",
            "我想抱起你去摸她的头",
            "假设修好了，我能牵你的手吗？",
            "我能牵你的手吗//",
            "牵吧，我不想牵手",
            "牵吧，把她的手给我吧",
            "我抱着你回去吧，拥抱",
            "牵手，再公主抱",
            "上次我说，牵吧，把手给我",
            "牵手，算了",
            "公主抱，别抱我",
            "到这里了，我抱你过去吧，还是别了",
            "我们一起走",
            "你把我抱回家吧",
            "把你的手机给我",
            "我握住你的手了吗",
            "我还需要调整，别牵我的手，牵手",
            "我还需要调整别的，算了，公主抱",
        ] {
            assert!(!matches!(intent(s), Some(Ask(_) | Shortcut(_))), "{s}");
        }
    }

    #[test]
    fn cappie_permit_scoped_verdict() {
        for bad in [
            "[[allow:facepat]] 好的",
            "[[allow:carry]]",
            "[[allow:facepat]][[none]]",
            "同意",
            "[[allow:facepat>hug]]",
        ] {
            let d = Decision::new(Face);
            let expected = match bad {
                "[[allow:facepat]] 好的" => "好的",
                "同意" => "同意",
                _ => "",
            };
            assert_eq!(d.resolve(bad), expected);
            assert!(!d.approved());
        }
        let d = Decision::new(CapOn);
        assert_eq!(d.resolve("  [[allow:capon]]\n"), "");
        assert!(!d.approved());
        let d = Decision::new(CapOn);
        assert_eq!(
            d.resolve(r#"{"decision":"[[allow:capon]]","line":"好，我把帽檐理好。"}"#),
            "好，我把帽檐理好。"
        );
        assert!(d.approved());
    }
}
