//! Typed desktop protocol. Only displays own translations and presentation.
use crate::character::CharacterId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionRow {
    pub group: String,
    pub title: String,
    pub native: String,
    pub note: String,
    pub buttons: Vec<ActionButton>,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combinable: Option<super::combo::Slot>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionButton {
    pub title: String,
    pub text: String,
}
impl ActionRow {
    pub(crate) fn new(group: &str, title: &str, native: &str, note: &str) -> Self {
        Self {
            group: group.into(),
            title: title.into(),
            native: native.into(),
            note: note.into(),
            ..Self::default()
        }
    }
    pub(crate) fn add(&mut self, title: &str, text: String) {
        self.buttons.push(ActionButton {
            title: title.to_owned(),
            text,
        });
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub actor: Option<CharacterId>,
    pub actor_name: String,
    pub room: String,
    pub pose: String,
    pub wardrobe: String,
    pub distance: Option<f64>,
    pub camera_ready: bool,
    pub busy: bool,
    pub age_ms: u64,
    pub rows: Vec<ActionRow>,
}
pub fn label(who: CharacterId) -> &'static str {
    use CharacterId::*;
    match who {
        Cappie => "卡皮",
        Crazy => "疯狂米塔",
        Kind => "善良米塔",
        Mila => "米拉",
        ShortHair => "短发米塔",
        Sleepy => "瞌睡米塔",
        Ghost => "幽灵米塔",
        Creepy => "恐怖米塔",
        GameMaster => "游戏主持",
        Gyaru => "辣妹米塔",
    }
}
pub fn actor_code(id: i32) -> Option<CharacterId> {
    use CharacterId::*;
    Some(match id {
        0 => Crazy,
        1 => Cappie,
        2 => Kind,
        4 => ShortHair,
        6 => Mila,
        7 => Sleepy,
        8 => Creepy,
        10 => Ghost,
        11 => Gyaru,
        _ => return None,
    })
}

/// Values and limits match ServerSettings::ApplyFromDictionary in the supplied player.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GameDialogue {
    pub automatic: bool,
    pub rounds: u32,
    pub turns: u32,
    pub continues: u32,
}
impl Default for GameDialogue {
    fn default() -> Self {
        Self {
            automatic: true,
            rounds: 1,
            turns: 24,
            continues: 3,
        }
    }
}
impl GameDialogue {
    pub fn increases(&self, old: &Self) -> bool {
        self.automatic
            && (!old.automatic
                || self.rounds > old.rounds
                || self.turns > old.turns
                || self.continues > old.continues)
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VisionDetail {
    Brief,
    #[default]
    Normal,
    Detailed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub vision_detail: VisionDetail,
    #[serde(default)]
    pub game: GameDialogue,
    #[serde(default)]
    pub conversation: super::roles::ConversationOptions,
    pub camera: bool,
    pub continuous: bool,
    pub on_demand: bool,
    pub interval: u32,
    pub quality: u32,
    pub buffer: u32,
    pub send_frames: u32,
    pub direct: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            vision_detail: VisionDetail::default(),
            conversation: Default::default(),
            game: Default::default(),
            camera: true,
            continuous: false,
            on_demand: true,
            interval: 5,
            quality: 80,
            buffer: 8,
            send_frames: 1,
            direct: false,
        }
    }
}
impl Options {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.conversation.validate()?;
        if !(1..=24).contains(&self.game.rounds)
            || !(1..=200).contains(&self.game.turns)
            || self.game.continues > 12
        {
            return Err("游戏自动对话参数超出客户端支持的范围。");
        }
        if !(1..=60).contains(&self.interval)
            || !(20..=95).contains(&self.quality)
            || !(1..=12).contains(&self.buffer)
            || !(1..=self.buffer.min(3)).contains(&self.send_frames)
        {
            return Err("相机参数超出范围。发送帧数须小于或等于缓存帧数。");
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Turn {
    #[serde(default)]
    pub actor: Option<CharacterId>,
    pub who: String,
    pub body: String,
    pub time: u64,
    pub player: bool,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Lens {
    pub frame: Option<std::sync::Arc<str>>,
    pub id: String,
    pub actor: String,
    pub received: u64,
    pub count: usize,
    pub total: usize,
    pub phase: String,
    pub label: String,
    pub description: String,
    pub elapsed: u64,
    pub height: u32,
    pub width: u32,
    pub result_kind: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Snapshot {
    #[serde(default)]
    pub trial: bool,
    #[serde(default)]
    pub tts: bool,
    #[serde(default)]
    pub actors: Vec<CharacterId>,
    #[serde(default)]
    pub pinned: Option<CharacterId>,
    #[serde(default)]
    pub primary: Option<CharacterId>,
    #[serde(default)]
    pub activity: std::collections::BTreeMap<CharacterId, super::roles::Activity>,
    pub connected: bool,
    pub scene: Scene,
    pub detail: String,
    pub seq: u64,
    pub options: Options,
    pub model: String,
    #[serde(default)]
    pub preset_revision: Option<uuid::Uuid>,
    pub vision: String,
    pub chat: Vec<Turn>,
    pub diagnostics: Vec<String>,
    pub controls: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "op", rename_all = "snake_case")]
pub enum Query {
    Speech {
        action: super::speech::Action,
    },
    #[cfg(feature = "sqlite-system")]
    Recall {
        who: CharacterId,
        action: super::recall::Action,
    },
    Status {
        since: u64,
    },
    Sync,
    ReloadPresets {
        revision: uuid::Uuid,
    },
    History {
        who: CharacterId,
    },
    Target {
        who: Option<CharacterId>,
    },
    Lens {
        last: String,
        subscribe: bool,
    },
    Identify {
        image: String,
        who: CharacterId,
    },
    Options {
        settings: Options,
    },
    Submit {
        who: CharacterId,
        text: String,
    },
    Sandbox {
        who: CharacterId,
        text: String,
    },
}

#[derive(Serialize, Deserialize, Default)]
pub struct Reply {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub speech: Option<super::speech::View>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub wave: Option<String>,
    #[cfg(feature = "sqlite-system")]
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub recall: Option<super::recall::Book>,
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub snapshot: Option<Snapshot>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub camera: Option<Lens>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub history: Option<Vec<Turn>>,
}
impl Reply {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: text.into(),
            ..Self::default()
        }
    }
    pub fn err(text: impl Into<String>) -> Self {
        Self {
            message: text.into(),
            ..Self::default()
        }
    }
}
pub fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
