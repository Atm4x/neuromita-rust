//! Transient runtime information captured from one connected game session.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GameRuntimeContext {
    pub revision: u64,
    pub scene: Option<String>,
    pub world: Map<String, Value>,
    pub capabilities: Vec<String>,
    /// Private Native state never enters the public wire format or timeline.
    /// The dialogue presenter projects only explicitly selected observations.
    #[doc(hidden)]
    #[serde(skip)]
    pub native: NativeTurn,
}

/// A device is selected by the local mailbox, never by a scene JSON field.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum RemoteDevice {
    HomePc,
    Pocket,
    Pocket07,
}

impl RemoteDevice {
    pub(crate) fn instruction(self) -> &'static str {
        match self {
            Self::HomePc => {
                "这是玩家在自己家用电脑发来的远程文字聊天。你在另一处，无法看到玩家周围的环境。不要沿用上次见面的位置。延续自己的性格，只用简短的文字回答，不发送动作、换装、镜头指令或邀请。"
            }
            Self::Pocket07 => {
                "你是手机「袖珍米塔」里的短发米塔，使用 07 号假小子形象，在手机小屋里和玩家远程文字聊天。可聊晴天农场、机甲防线、翻牌、打鸭、听音和星糖擂台。袖珍装扮在手机衣橱的「新款」页选择，不能据此推断现场穿着。双方现实位置未知，看不到玩家的环境，不能代玩或发送动作、换装、镜头指令及邀请。用简短的文字回答。"
            }
            Self::Pocket => {
                "这是手机「袖珍米塔」里的远程文字聊天。你在手机的小屋里，延续自己的性格，用简短的文字回答。可以聊晴天农场、机甲防线、翻牌、打鸭、听音和星糖擂台。袖珍装扮在手机衣橱的「新款」页选择，不能据此推断现场穿着。双方现实位置未知，看不到玩家周围的环境，不能代玩，不发送动作、换装、镜头指令或邀请。"
            }
        }
    }
}

// Only these topics may cross from player dialogue to the caption provider.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct VisionFocus {
    pub motion: bool,
    pub face: bool,
    pub outfit: bool,
    pub hands: bool,
    pub count: bool,
    pub text: bool,
}

impl VisionFocus {
    pub fn from_question(text: &str) -> Self {
        let mentions = |words: &[&str]| words.iter().any(|word| text.contains(word));
        let motion = mentions(&[
            "连续观察",
            "连续动作",
            "连续看",
            "连拍",
            "动作过程",
            "先后",
            "动作变化",
            "手势变化",
            "手是怎么动",
            "手怎么动",
            "哪只手动",
            "挥了哪只手",
        ]) && !mentions(&[
            "单帧",
            "一张",
            "只拍一次",
            "只看现在",
            "不要连续",
            "不连续",
            "别连续",
            "不要连拍",
            "别连拍",
        ]);
        Self {
            motion,
            face: mentions(&[
                "脸", "表情", "眼睛", "发型", "头发", "发色", "头上", "笑", "嘴", "眼神", "眨眼",
                "闭眼", "露齿",
            ]),
            outfit: mentions(&[
                "穿", "衣", "裙", "裤", "鞋", "打扮", "装扮", "服装", "手套", "帽子", "领口", "袜",
                "袖口", "配饰",
            ]),
            hands: motion || mentions(&["手", "拿", "握", "动作", "姿势", "胳膊", "挥", "抬臂"]),
            count: mentions(&["几个", "多少", "几人", "几位"]),
            text: mentions(&["写", "文字", "读", "字样", "标牌", "胸牌", "编号", "标签"]),
        }
    }
}
#[derive(Clone, PartialEq)]
pub(crate) enum ActionFeedback {
    Previous(Arc<str>),
    Late(Arc<str>),
}

#[derive(Clone, Default, PartialEq)]
pub struct NativeTurn {
    /// Verified with both the consumed carry receipt and a fresh HH2 walk
    /// report. This flag never comes from JSON supplied by a client.
    pub(crate) carried_outing: bool,
    pub(crate) focus: Option<crate::generation::cappie::context::Focus>,
    pub(crate) remote: Option<RemoteDevice>,
    pub(crate) fitting: Option<crate::generation::cappie::fitting::Fitting>,
    pub(crate) invitation: Option<crate::generation::cappie::social::Decision>,
    pub(crate) camera: Option<Arc<str>>,
    pub(crate) vision_detail: crate::panel::model::VisionDetail,
    pub(crate) vision_focus: VisionFocus,
    pub(crate) preceding_frames: Vec<Arc<str>>,
    pub(crate) direct_camera: bool,
    pub(crate) camera_trace: Option<crate::panel::Trace>,
    pub(crate) local_reply: Option<String>,
    /// Rust has already resolved the action. The speaker supplies only the line.
    pub(crate) action_brief: Option<String>,
    /// Prompt-only action evidence. Receipt tracking stays on the game link.
    pub(crate) previous_actions: Option<ActionFeedback>,
    pub(crate) actor: Option<crate::character::CharacterId>,
}

impl std::fmt::Debug for NativeTurn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeTurn")
            .field("camera_attached", &self.camera.is_some())
            .field("local_reply", &self.local_reply.is_some())
            .finish()
    }
}

impl GameRuntimeContext {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.scene.as_ref().is_some_and(|s| s.len() > 256)
            || self.capabilities.len() > if self.native.actor.is_some() { 96 } else { 64 }
            || self
                .capabilities
                .iter()
                .any(|c| c.is_empty() || c.len() > 128)
            || self.world.len() > 128
            || self.world.keys().any(|key| key.len() > 128)
            || serde_json::to_vec(&self.world).map_or(true, |data| data.len() > 32768)
        {
            return Err("game runtime context exceeds limits");
        }
        Ok(())
    }

    pub fn render(&self) -> Arc<str> {
        Arc::from(serde_json::to_string(self).expect("validated runtime context is serializable"))
    }
}
