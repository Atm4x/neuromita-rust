//! Role presentation is derived from the same ordered Core catalog as the workers.
//! Only character IDs from the F player can become live targets.
use super::model::label;
use crate::character::CharacterId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: CharacterId,
    pub name: String,
    pub native: bool,
    pub interests: String,
    pub wardrobe: String,
    pub capability: String,
    pub intro: String,
    pub starter: String,
}

pub fn profile(id: CharacterId) -> Profile {
    use CharacterId::*;
    let (interests, intro, starter) = match id {
        Crazy => (
            "小游戏 · 惊喜",
            "擅长布置房间，总爱把惊喜留到最后。偶尔会故意只说半句，等你猜下去。",
            "如果让你来设计今晚的小游戏，第一条规则会是什么？",
        ),
        Kind => (
            "倾听 · 一起想办法",
            "住在 1.9 版的家里，习惯先听你说完。遇到难题，她会陪你找出可以先做的一件事。",
            "我今天有点累，能陪我聊一会儿吗？",
        ),
        Cappie => (
            "电吉他 · 节奏挑战",
            "喜欢摇滚和打赌，最爱接住你话里的梗。那顶帽子可别随便拿走。",
            "如果今天来一场吉他对决，你想怎么定规则？",
        ),
        ShortHair => (
            "版本 · 路线",
            "在意条理和细节。面对陌生人会先问清来意，也很擅长用一句话指出问题的关键。",
            "第一次来你的版本，有什么容易忽略的细节？",
        ),
        Mila => (
            "阅读 · 书评",
            "来自 1.0F 版本，喜欢有自己的安静角落。挑书很讲究，比起泛泛称赞更喜欢有意思的观点。",
            "你最近更喜欢怎样的故事开头？",
        ),
        Sleepy => (
            "午后 · 梦境",
            "总想在柔软的被子里多待一会儿。说话慢悠悠的，偶尔会讲起刚才那个有趣的梦。",
            "如果能继续做刚才的梦，你想梦见什么？",
        ),
        Ghost => (
            "光影 · 绘画",
            "喜欢画画和安静的下午，善于发现细微的光影变化。她需要一点时间来熟悉别人。",
            "如果用一种颜色画今天的心情，你会选哪一种？",
        ),
        Creepy => (
            "旧版本 · 陪伴",
            "来自早期版本，偶尔会有些不协调。叫她的名字，给她一点时间把话讲完。",
            "米塔，你希望别人怎样和你打招呼？",
        ),
        GameMaster => (
            "文字游戏 · 引导",
            "负责解释玩法、组织文字小游戏和整理线索。只参与对话，不控制游戏里的角色。",
            "帮我设计一场只用文字就能玩的三轮猜谜。",
        ),
        Gyaru => (
            "穿搭 · 配色",
            "擅长发现别人的亮点，喜欢讨论发型、穿搭和拍照构图。在辣妹米塔的家里可以找到她。",
            "我想给日常穿搭加一点亮色，你会先换哪件配饰？",
        ),
    };
    let wardrobe = match id {
        Cappie => "可离线浏览参考服装，包含粉色校服和夜祷，进游戏后以卡皮衣柜为准。",
        Crazy => "同步她的衣柜后可请求试穿。她会先决定是否同意，会调用对话模型。",
        Gyaru => "同步后可查看辣妹日常装、兔女郎、粉色校服和夜祷，按本次游戏衣柜选择。",
        GameMaster => "仅支持独立文字对话，无需进入游戏。",
        _ => "进入她所在的场景后，可查看实际衣柜和当前穿着。",
    };
    let capability = match id {
        GameMaster => "沙盒对话",
        Cappie => "游戏对话、互动邀请、帽子和镜头",
        _ => "游戏对话、互动邀请和镜头",
    };
    Profile {
        id,
        name: label(id).into(),
        native: id.in_native_scene(),
        wardrobe: wardrobe.into(),
        capability: capability.into(),
        interests: interests.into(),
        intro: intro.into(),
        starter: starter.into(),
    }
}
pub fn catalog() -> Vec<Profile> {
    CharacterId::ALL.into_iter().map(profile).collect()
}
// Spoken forms are local phrasing only. They never enter the protocol,
// storage keys, catalog, or filenames.
fn spoken_names(who: CharacterId) -> impl Iterator<Item = &'static str> {
    use CharacterId::*;
    let additional: &[&str] = match who {
        Crazy => &["疯狂的米塔", "疯米塔"],
        Kind => &["善良的米塔", "好米塔"],
        Cappie => &["帽子米塔"],
        ShortHair => &["短发的米塔"],
        Mila => &["米拉米塔"],
        Sleepy => &["困困米塔", "困倦米塔", "瞌睡的米塔"],
        Ghost => &["透明米塔"],
        Creepy => &["诡异米塔", "长颈米塔"],
        GameMaster => &["游戏主持人"],
        Gyaru => &["辣妹", "辣妹的米塔"],
    };
    [label(who), who.as_str()]
        .into_iter()
        .chain(additional.iter().copied())
}
pub(crate) fn address(actor: CharacterId, text: &str) -> Option<&str> {
    let text = text.trim();
    // "米塔" by itself is a vocative for the current scene partner.
    // Never register it as a per-role alias (all composite names contain it).
    // Check the remaining sentence for other recipients as usual.
    let text = if actor.in_native_scene() {
        text.strip_prefix("米塔")
            .and_then(|s| s.strip_prefix(['，', ',', '！', '!', ' ', '　', '：', ':']))
            .map(str::trim_start)
            .filter(|s| !s.is_empty())
            .unwrap_or(text)
    } else {
        text
    };
    let lower = text.to_ascii_lowercase();
    let control = text.starts_with('/')
        || [
            "摸摸",
            "摸头",
            "摸脸",
            "抱起",
            "公主抱",
            "抱着",
            "抱抱",
            "牵手",
            "亲吻",
            "对视",
            "拥抱",
            "站起来",
            "起身",
            "挥手",
            "拍手",
            "换上",
            "换装",
            "看图",
            "戴帽",
            "摘帽",
        ]
        .iter()
        .any(|s| text.contains(s));
    let mut candidate = text;
    for who in CharacterId::ALL {
        for prefix in spoken_names(who) {
            let name = prefix.to_ascii_lowercase();
            if let Some((index, _)) = lower.match_indices(&name).find(|(i, _)| {
                let end = i + name.len();
                let rest = &text[end..];
                !rest.starts_with('装')
                    && !(name.is_ascii()
                        && (text[..*i].ends_with(|c: char| c.is_ascii_alphabetic())
                            || rest.starts_with(|c: char| c.is_ascii_alphabetic())))
            }) {
                let rest = &text[index + name.len()..];
                if who != actor
                    && (control
                        || index == 0
                            && (rest.starts_with(['，', ',', ' ', '！', '!', '：', ':', '　'])
                                || rest.starts_with("请")
                                || rest.starts_with("我们")))
                {
                    return None;
                }
                if who == actor && index == 0 && rest.len() < candidate.len() {
                    candidate =
                        rest.trim_start_matches(['，', ',', ' ', '！', '!', '：', ':', '　']);
                }
            }
        }
    }
    Some(candidate)
}

#[test]
fn scene_vocative_preserves_ownership_and_full_action() {
    use CharacterId::*;
    assert_eq!(
        address(Kind, "米塔，你先站起来吧。"),
        Some("你先站起来吧。")
    );
    assert_eq!(address(Kind, "米塔，卡皮你站起来吧"), None);
    assert_eq!(address(Kind, "米塔的衣服"), Some("米塔的衣服"));
    assert_eq!(address(Kind, "善良米塔，跟紧我"), Some("跟紧我"));
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationOptions {
    pub home: CharacterId,
    pub temperature: u8,
    pub tokens: u32,
    pub style: std::collections::BTreeMap<CharacterId, Style>,
    pub show_debug: bool,
    pub poll_seconds: u32,
    pub time_labels: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Natural,
    Brief,
    Rich,
}
impl Style {
    pub const ALL: [Self; 3] = [Self::Natural, Self::Brief, Self::Rich];
    pub fn label(self) -> &'static str {
        match self {
            Self::Natural => "自然",
            Self::Brief => "简短",
            Self::Rich => "细致",
        }
    }
    pub(crate) fn instruction(self) -> &'static str {
        match self {
            Self::Natural => "长短跟着话题和心情走。",
            Self::Brief => "简短回答，尽量只说一句具体的话，保留自己的说话习惯。",
            Self::Rich => "可以多讲一两处具体细节，顺着对方的话题展开，保留自己的说话习惯。",
        }
    }
}
impl Default for ConversationOptions {
    fn default() -> Self {
        Self {
            home: CharacterId::Cappie,
            temperature: 7,
            tokens: 512,
            style: Default::default(),
            show_debug: true,
            poll_seconds: 10,
            time_labels: true,
        }
    }
}
impl ConversationOptions {
    pub fn style_for(&self, id: CharacterId) -> Style {
        self.style.get(&id).copied().unwrap_or_default()
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.temperature > 15
            || !(64..=2048).contains(&self.tokens)
            || !(5..=60).contains(&self.poll_seconds)
        {
            return Err("对话参数超出范围，请检查回复长度、温度和同步间隔。");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub calls: u64,
    pub answered: u64,
    pub errors: u64,
    pub requests_in_flight: u32,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub latency_ms: Option<u64>,
    pub state: Option<[f64; 3]>,
    pub last_ms: u64,
}
