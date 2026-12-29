//! One facial expression and up to two ordered physical cues per native character reply. Never interpret arbitrary clip
//! names, commands or the contents of a player's message as executable data.
use crate::{character::CharacterId, game_context::GameRuntimeContext};

pub(crate) mod appearance;
pub(crate) mod context;
pub(crate) mod desktop;
pub(crate) mod fitting;
pub(crate) mod garments;
pub(crate) mod objects;
pub(crate) mod outing;
pub(crate) mod posture;
mod reply;
mod scene;
mod shortcuts;
pub(crate) mod social;
pub(crate) use shortcuts::{
    Direct, PermitUpdate, direct, face_request, halt, motion_request, wants_camera,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    Movement,
    Motion,
    Posture,
    Emotion,
    Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gesture {
    key: &'static str,
    native: &'static str,
    names: &'static str,
    channel: Channel,
}

impl Gesture {
    const fn motion(key: &'static str, native: &'static str, names: &'static str) -> Self {
        Self {
            key,
            native,
            names,
            channel: Channel::Motion,
        }
    }

    const fn face(id: &'static str, names: &'static str) -> Self {
        Self {
            key: id,
            native: id,
            names,
            channel: Channel::Emotion,
        }
    }

    const fn posture(key: &'static str, native: &'static str, names: &'static str) -> Self {
        Self {
            key,
            native,
            names,
            channel: Channel::Posture,
        }
    }

    const fn style(key: &'static str, native: &'static str, names: &'static str) -> Self {
        Self {
            key,
            native,
            names,
            channel: Channel::Style,
        }
    }

    pub(crate) fn facial(self) -> bool {
        matches!(self.channel, Channel::Emotion | Channel::Style)
    }

    fn clears_face(self) -> bool {
        matches!(
            self.key,
            "clearblush" | "clearhearts" | "resetface" | "noglasses" | "off"
        )
    }

    // Native builds runtime_static_catalog with a default execution snapshot.
    // In that overload there are no activity hints. Only these 15 visible
    // entries have playableInInteraction set in the supplied registry.
    fn interaction_safe(self) -> bool {
        matches!(
            self.key,
            "wave"
                | "recorder"
                | "heh"
                | "think"
                | "fingers"
                | "selfie"
                | "snap"
                | "oi"
                | "handsdown"
                | "chest"
                | "behind"
                | "concern"
                | "fist"
                | "peace"
                | "nape"
        )
    }

    pub(crate) fn field(self) -> &'static str {
        match self.channel {
            Channel::Movement => "intents",
            Channel::Motion | Channel::Posture => "animations",
            Channel::Emotion => "emotions",
            Channel::Style => "face_params",
        }
    }

    pub(super) fn apply(self, segment: &mut crate::turn::ResponseSegment) {
        let values = match self.channel {
            Channel::Movement => {
                let mut payload = serde_json::Map::new();
                payload.insert("mode".into(), self.native.into());
                if self == FOLLOW {
                    payload.insert("distance".into(), serde_json::json!(0.65));
                }
                segment.intents.push(crate::turn::SegmentIntent {
                    kind: "actor.set_movement_mode".into(),
                    payload,
                });
                return;
            }
            Channel::Motion | Channel::Posture => &mut segment.animations,
            Channel::Emotion => &mut segment.emotions,
            Channel::Style => &mut segment.face_params,
        };
        values.push(self.native.to_owned());
    }

    pub(crate) fn clip(self) -> &'static str {
        self.native
    }

    pub(crate) fn label(self) -> &'static str {
        self.names.split('|').next().unwrap_or(self.names)
    }

    pub(crate) fn player_request(self, actor: CharacterId) -> String {
        let who = crate::panel::model::label(actor);
        let name = self.label();
        if self == WAVE {
            format!("{who}，向我挥挥手打个招呼吧。")
        } else if self.facial() {
            format!("{who}，请做个{name}的表情。")
        } else {
            format!("{who}，给我做一下{name}的动作吧。")
        }
    }

    pub(super) fn token(self) -> String {
        format!("[[{}]]", self.key)
    }

    pub(crate) fn shortcut(text: &str) -> Option<Self> {
        let command = text.trim().trim_end_matches(['。', '！', '!', '？', '?']);
        let (facial, name) = command
            .strip_prefix("/表情")
            .map(|s| (true, s))
            .or_else(|| command.strip_prefix("/动作").map(|s| (false, s)))?;
        let name = name.trim();
        let choices = || ALL.iter().copied().filter(|g| g.facial() == facial);
        // "jump" and "kiss" are both old shortcut keys and other Native
        // clips. A leading @ always means the exact console name.
        if let Some(id) = name.strip_prefix('@') {
            // Native uses "Shy" for the blush style and "shy" for the
            // emotion. Only accept a case-folded fallback if unambiguous.
            return choices().find(|g| id == g.native).or_else(|| {
                let mut found = choices().filter(|g| id.eq_ignore_ascii_case(g.native));
                let one = found.next()?;
                found.next().is_none().then_some(one)
            });
        }
        let alias = match (facial, name.to_ascii_lowercase().as_str()) {
            (true, "noneemotion" | "none" | "neutral") => "off",
            // The old FaceAnimation menu includes two enum values with
            // no playable clip in this build. Keep them as text aliases,
            // never as advertised native IDs or replacements for @ commands.
            (true, "smiletonque" | "trytoque") => "smiletongue",
            (true, "quest") => "catchquest",
            (false, "wavehello") => "wave",
            (false, "claphands") => "clap",
            (false, "fingergesture") => "fingers",
            (false, "fingeronchin") => "think",
            (false, "snapfingers") => "snap",
            (false, "becometired") => "tiredhold",
            (false, "becomedisappointed") => "disappointedhold",
            _ => name,
        };
        choices()
            .find(|g| {
                alias.eq_ignore_ascii_case(g.key) || g.names.split('|').any(|word| word == alias)
            })
            .or_else(|| choices().find(|g| name.eq_ignore_ascii_case(g.native)))
    }
}

pub(crate) const WAVE: Gesture = Gesture::motion("wave", "Mita Hello", "挥手|挥挥手|4|招手");
pub(crate) const CLAP: Gesture =
    Gesture::motion("clap", "Mita Cheerful", "拍手|鼓掌|拍两下手|拍两下");
pub(crate) const JUMP: Gesture =
    Gesture::motion("jump", "joyful_jump", "开心跳|开心地跳一下|跳一下");

// Registry commandName (not a clip filename or description). Only enabled,
// visible commands for Cappie can pass the live per-frame filter below.
const ALL: &[Gesture] = &[
    WAVE,
    CLAP,
    JUMP,
    Gesture::motion("snap", "Mita Click_2", "打响指|响指"),
    Gesture::motion("fingers", "Mita FingersGesture", "手指舞|手指手势"),
    Gesture::motion("think", "Mita TalkWithPlayer", "托腮思考|摸下巴|思考"),
    Gesture::motion("arms", "Mita HandsDance", "摆手舞|手臂舞"),
    Gesture::motion("hey", "Hey", "招呼一下|嘿"),
    Gesture::motion("kiss", "blow_a_kiss", "飞吻|送飞吻"),
    Gesture::motion("cheer", "cheering", "欢呼|加油"),
    Gesture::motion(
        "excited",
        "excited",
        "兴奋连跳|兴奋|兴奋一下|连跳|连续跳几下|hops",
    ),
    Gesture::motion("stretch", "arm_stretching", "伸懒腰|伸展手臂"),
    Gesture::motion("spin", "northern_soul_spin", "转圈|转一圈"),
    Gesture::motion("flip", "backflip", "后空翻"),
    Gesture::motion("pose", "posing", "摆姿势|摆造型"),
    Gesture::motion("rub", "shoulder_rubbing", "揉肩|揉揉肩"),
    Gesture::motion("argue", "arguing", "争辩|争论"),
    Gesture::motion("scared", "terrified", "吓一跳|受惊"),
    Gesture::motion("talk", "talking", "说话手势|比划"),
    Gesture::motion("hiphop", "dance_hiphop", "街舞|跳街舞"),
    Gesture::motion("hipwave", "wave_hip_hop_dance", "波浪舞"),
    Gesture::motion("hiparms", "arms_hip_hop_dance", "街舞摆臂"),
    Gesture::motion("rumba", "rumba_dancing", "伦巴|伦巴舞"),
    Gesture::motion("silly", "silly_dancing", "搞怪舞|搞怪跳舞"),
    Gesture::motion("recorder", "Mita Click Recorder", "按录音机手势|按录音机"),
    Gesture::motion("heh", "Mita Oi Heh", "诶嘿|嘿嘿"),
    Gesture::motion("kick", "Mita Kick", "踢腿|踢一下腿"),
    Gesture::motion("selfie", "Mita Selfi", "自拍姿势|摆自拍姿势"),
    Gesture::motion("oi", "Mita Oi Idle 1", "哎呀手势|哎呀"),
    Gesture::motion("handsdown", "Mita Hands Down Idle", "放下双手|手放下"),
    Gesture::motion("chest", "idle_brave_hand_on_chest", "手贴胸口|手放心口"),
    Gesture::motion("behind", "idle_calm_hands_on_back", "双手背后|背手"),
    Gesture::motion(
        "concern",
        "idle_concern_01_right_hand_front",
        "担忧伸手|右手向前",
    ),
    Gesture::motion("fist", "idle_energetic_right_fist_up", "举起右拳|举拳"),
    Gesture::motion("waist", "idleangryhandsonwaist", "生气叉腰|叉腰"),
    Gesture::motion("hop", "jump", "原地跳|普通跳"),
    Gesture::motion("pout", "kiss", "亲吻手势|嘟嘴亲吻"),
    Gesture::motion("peace", "idle_energetic_right_hand_piece", "比耶|剪刀手"),
    Gesture::motion("nape", "right_hand_on_back_head", "摸后脑勺|挠头"),
    Gesture::motion("loser", "loser", "失败手势|输了的手势"),
    Gesture::motion("strong", "strong_gesture", "展示力量|秀肌肉"),
    Gesture::motion("power", "sword_and_shield_power_up", "剑盾蓄力|蓄力姿势"),
    Gesture::motion("taunt", "taunt_gesture", "挑衅手势|挑衅"),
    Gesture::motion(
        "handwave",
        "wave_hip_hop_dance_hands",
        "手部波浪舞|波浪手势舞",
    ),
    Gesture::motion("guitar", "(dream)_guitar_playing", "空气吉他|弹空气吉他"),
    // Native owns enter/hold/exit. Never chain a persistent posture with
    // a second body command or dispatch its individual clips.
    Gesture::posture("tiredhold", "Mita Start Tired", "保持疲倦姿势|保持疲惫"),
    Gesture::posture("oihold", "Mita Oi", "保持哎呀姿势"),
    Gesture::posture(
        "disappointedhold",
        "Mita StartDisappointment",
        "保持失望姿势",
    ),
    Gesture::posture("selfiehold", "Mita Selfi Go", "保持自拍姿势"),
    Gesture::posture("angryhold", "Mita StartAngry", "保持生气姿势"),
    // MitaFaceController resolves these IDs through its separate face layer.
    Gesture::face("smile", "微笑|笑一笑"),
    Gesture::face("smileteeth", "露齿笑|灿烂笑"),
    Gesture::face("shy", "害羞|羞涩"),
    Gesture::face("smiletongue", "吐舌头|吐舌|调皮吐舌"),
    Gesture::face("smug", "得意|得意笑"),
    Gesture::face("broken", "崩溃|崩溃脸"),
    Gesture::face("yandere", "执着凝视|病娇|病娇脸"),
    Gesture::face("sleep", "闭眼睡脸|睡脸|闭眼"),
    Gesture::face("halfsleep", "睡眼惺忪|半睡半醒|困倦"),
    Gesture::face("tsundere", "傲娇"),
    Gesture::face("smilestrange", "坏笑|怪笑|邪笑|邪魅一笑|邪恶的笑"),
    Gesture::face("happy", "开心|高兴"),
    Gesture::face("smilecringe", "尴尬笑|尬笑"),
    Gesture::face("smileobvi", "会心笑"),
    Gesture::face("surprise", "惊讶|吃惊"),
    Gesture::face("surpriseo", "目瞪口呆|张嘴惊讶"),
    Gesture::face("catchquest", "疑惑|困惑|询问脸"),
    Gesture::face("suspicion", "怀疑|狐疑"),
    Gesture::face("sad", "难过|伤心"),
    Gesture::face("angry", "生气|愤怒"),
    Gesture::face("discontent", "不满|不高兴"),
    Gesture::face("arrogance", "高傲|傲慢"),
    Gesture::face("emptiness", "发呆|放空"),
    Gesture::face("ajar", "微张嘴"),
    Gesture::style("blush", "Shy", "脸红|脸颊泛红"),
    Gesture::style("blushmore", "VeryShy", "满脸通红|非常害羞"),
    Gesture::style("blushhappy", "HappyBlush", "开心脸红|红着脸笑"),
    Gesture::style(
        "clearblush",
        "ClearBlush",
        "取消脸红|消退脸红|关闭脸红|关掉脸红|清除脸红|消除脸红|停止脸红|脸红消退|退红",
    ),
    Gesture::style("hearts", "LoveEyesOn", "爱心眼|桃心眼"),
    Gesture::style("clearhearts", "LoveEyesOff", "取消爱心眼|关闭爱心眼"),
    Gesture::style("sadmask", "SadMask", "悲伤面具|难过面具|戴上悲伤面具"),
    Gesture::style("glasses", "GlassesOn", "戴眼镜|戴上眼镜"),
    Gesture::style("noglasses", "GlassesOff", "摘眼镜|摘下眼镜"),
    Gesture::style(
        "resetface",
        "ResetFace",
        "重置表情|清除特效|取消开心脸红|关掉开心脸红|摘下悲伤面具|清除面部图层",
    ),
    Gesture::face("off", "恢复自然|恢复|重置"),
];

// The original unscoped legacy protocol only exposed Cappie. For current
// Native turns a catalog is usable by its owner alone.
fn owns_scene(actor: CharacterId, runtime: Option<&GameRuntimeContext>) -> bool {
    actor.in_native_scene()
        && runtime.is_some_and(|r| {
            r.native.remote.is_none() && r.native.actor.unwrap_or(CharacterId::Cappie) == actor
        })
}

pub(crate) fn outfit_title(actor: CharacterId, raw: &str) -> &str {
    if actor == CharacterId::Gyaru && matches!(raw, "MainClothes" | "base") {
        "辣妹日常装"
    } else {
        scene::label(raw)
    }
}

pub(crate) fn known_outfit(raw: &str) -> bool {
    scene::label(raw) != raw || garments::catalog(raw).is_some()
}

pub(crate) fn cue_title(field: &str, clip: &str) -> &'static str {
    ALL.iter()
        .copied()
        .find(|g| g.field() == field && g.clip() == clip)
        .map_or("角色动作", |g| g.label())
}

// Issued only by the local game's player turn, never by the panel or remote chat.
const FOLLOW: Gesture = Gesture {
    key: "follow",
    native: "follow_player",
    names: "紧跟玩家",
    channel: Channel::Movement,
};
const STAY: Gesture = Gesture {
    key: "stay",
    native: "stay",
    names: "原地等候",
    channel: Channel::Movement,
};

#[derive(Clone, Copy)]
pub(crate) enum Continuation {
    Follow,
    Ask(social::Interaction),
    Suggest(social::Interaction),
    Choose(social::Choices),
}

pub(crate) fn follow_segment() -> crate::turn::ResponseSegment {
    let mut segment = crate::turn::ResponseSegment::default();
    FOLLOW.apply(&mut segment);
    segment
}

/// Check for a report before removing sentence particles. In particular
/// "你取消跟随了吗" must not be shortened to the command "取消跟随了".
pub(crate) fn movement_question(text: &str) -> bool {
    let raw = text.trim();
    if raw.len() > 360 || raw.starts_with(['/', '／']) {
        return false;
    }
    // Use the same whitespace rules as the command parser, e.g. “取消跟随了 吗”.
    let compact;
    let raw = if raw.contains([' ', '　']) {
        compact = raw.replace([' ', '　'], "");
        compact.as_str()
    } else {
        raw
    };
    let s = raw.trim_end_matches(['。', '！', '!', '？', '?', '~', '～', '呀', '啊', '呢']);
    if ![
        "跟随",
        "跟上",
        "跟着",
        "跟紧",
        "跟在",
        "紧跟",
        "落下",
        "掉队",
        "跟过来",
        "原地等",
        "移动模式",
        "还跟",
        "还在跟",
        "在跟我",
        "不跟我",
        "跟到",
        "停下",
        "跟我走",
        "跟得上",
    ]
    .iter()
    .any(|w| s.contains(w))
        || ["跟我说", "跟我聊", "跟我讲", "跟我玩", "跟我学"]
            .iter()
            .any(|part| s.contains(part))
    {
        return false;
    }
    [
        "了吗",
        "了么",
        "了没",
        "没有成功",
        "成功没",
        "成功了没",
        "完成没",
        "是否生效",
        "生效没",
        "执行没",
        "了没有",
        "跟上没",
        "跟上没有",
        "是什么模式",
        "什么移动模式",
    ]
    .iter()
    .any(|suffix| s.ends_with(suffix))
        || (raw.ends_with(['?', '？']) && s.ends_with('了'))
        || [
            "是否",
            "有没有",
            "是不是",
            "为什么",
            "怎么没",
            "还在跟",
            "怎么还在",
            "现在还跟",
            "现在在跟",
            "一直在跟",
            "移动模式是",
            "当前移动模式",
            "现在的移动模式",
        ]
        .iter()
        .any(|part| s.contains(part))
        || (s.ends_with(['吗', '么'])
            && !s.ends_with("好吗")
            && !s.ends_with("好么")
            && ["还跟", "在跟", "跟在", "跟得上", "原地等着"]
                .iter()
                .any(|part| s.contains(part))
            && !["能", "可以", "愿意", "请", "要不"]
                .iter()
                .any(|w| s.contains(w)))
}

pub(crate) fn walk_request(text: &str) -> Option<bool> {
    if movement_question(text) {
        return None;
    }
    walk_command(text)
}

fn walk_command(text: &str) -> Option<bool> {
    let compact = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?', '~', '～'])
        .replace([' ', '　'], "");
    let s = compact
        .strip_suffix("好吗")
        .or_else(|| compact.strip_suffix("好么"))
        .or_else(|| compact.strip_suffix("可以吗"))
        .unwrap_or(&compact)
        .trim_end_matches(['吗', '吧', '呀', '啊', '哦', '啦', '呢'])
        .trim_end_matches(['，', ',']);
    let s = [
        "你能不能",
        "你可以",
        "你能",
        "能不能",
        "能",
        "可以",
        "请你",
        "麻烦你",
        "请",
        "你",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))
    .unwrap_or(s);
    let s = s.strip_prefix("现在").unwrap_or(s);
    let s = s
        .strip_prefix('先')
        .unwrap_or(s)
        .trim_start_matches(['，', ',']);
    let rise = ["站起来", "起身", "起来"]
        .iter()
        .find_map(|p| s.strip_prefix(p));
    let s = if let Some(rest) = rise {
        let rest = rest.trim_start_matches(['，', ',']);
        rest.strip_prefix("然后")
            .or_else(|| rest.strip_prefix('再'))
            .unwrap_or(rest)
    } else {
        s
    };
    match s {
        "跟我" | "跟我来" | "跟着我" | "跟上我" | "跟上" | "跟紧我" | "跟紧" | "跟着" | "跟随"
        | "跟随我" | "跟我走" | "跟着我走" | "跟在我身后" | "紧跟我" | "紧紧跟着我"
        | "紧密跟随" | "靠近点跟着我" | "跟近点" | "跟紧一点" | "跟我一起走" | "/跟随"
        | "跟着我来" | "跟在我后面" | "跟在我旁边" | "紧跟着我" | "跟紧点" | "跟我过来"
        | "紧紧跟随我" | "跟好我" | "跟我跟紧点" | "跟我跟紧一点" | "跟紧我一点" | "/跟紧" => {
            Some(true)
        }
        "别跟了"
        | "别跟着"
        | "不要跟随"
        | "别跟随我"
        | "别再跟了"
        | "不要再跟着我了"
        | "不要跟随我了"
        | "不要跟随我"
        | "停止跟随我"
        | "停止跟着我"
        | "取消跟随我"
        | "把跟随取消"
        | "取消一下跟随"
        | "关闭跟随"
        | "关掉跟随"
        | "停止跟随了"
        | "取消跟随了"
        | "/取消跟随"
        | "别跟我"
        | "别跟着我"
        | "不要跟着我"
        | "不用跟着我了"
        | "别跟着我了"
        | "别再跟着我了"
        | "停止跟随"
        | "取消跟随"
        | "原地等我"
        | "在这里等我"
        | "在这等我"
        | "站在原地等我"
        | "别跟着了"
        | "你就留在这"
        | "就留在这"
        | "停下跟随"
        | "不要跟着我了"
        | "不要跟我"
        | "不用跟了"
        | "不用跟我了"
        | "不用跟着了"
        | "不用再跟着我了"
        | "留在这里"
        | "在原地等我"
        | "/停止跟随"
            if rise.is_none() =>
        {
            Some(false)
        }
        _ => None,
    }
}

pub(crate) fn walking(
    text: &str,
    ctx: &serde_json::Value,
    scene: &mut GameRuntimeContext,
    stand: impl FnOnce(CharacterId) -> Direct,
) -> Option<Direct> {
    if movement_question(text) {
        return None;
    }
    let fast = walk_command(text);
    if fast.is_none()
        && (text.len() > 360
            || text.contains(['\n', '\r', '"', '“', '”', '「', '」', '[', '/', '她', '他'])
            || [
                "我跟你",
                "别取消",
                "不要取消",
                "不许取消",
                "不要停止",
                "别停止",
                "不许停止",
                "我跟着你",
                "我来跟",
                "我想跟你",
                "我会跟",
                "跟你走",
                "我跟在你",
                "跟我说",
                "跟我讲",
                "跟我聊",
                "跟我玩",
                "跟我解释",
                "跟我分享",
                "跟我学",
                "如果",
                "假如",
                "假设",
                "上次",
                "为什么",
                "以前",
                "据说",
                "邀请",
                "牵手",
            ]
            .iter()
            .any(|part| text.contains(part))
            || ![
                "跟着",
                "跟上",
                "跟随",
                "跟紧",
                "紧跟",
                "跟我",
                "跟在",
                "跟近",
                "跟得",
                "跟好",
                "随我",
                "落下",
                "身后",
                "掉队",
                "走太远",
                "走散",
                "我带路",
                "我带你",
                "我来领路",
                "别掉队",
                "别走散",
                "离我近",
                "在这等",
                "原地等",
                "陪我走",
                "我走前",
                "你走后",
            ]
            .iter()
            .any(|part| text.contains(part)))
    {
        return None;
    }
    let world = ctx["worldMita"].as_str().unwrap_or_default();
    let state = ctx["world_state"].as_str().unwrap_or_default();
    let companion = scene.native.carried_outing
        && fast.is_some()
        && ctx["worldPlayer"] == world
        && outing::active(ctx)
        && outing::restriction(scene, true).is_none();
    if !companion
        && (!world.ends_with("House")
            || ctx["worldPlayer"] != world
            || scene.world.contains_key("外出地点"))
    {
        return fast.map(|_| Direct::explain("当前地点不支持跟随。"));
    }
    if restricted_except_walking(ctx, fast == Some(false)) {
        return fast.map(|_| {
            Direct::explain(if state.contains("Hug state: an invitation is active") {
                "有待选择的拥抱邀请。"
            } else if state.contains("Posture: transitioning") || ctx["is_transitioning"] == true {
                "正在切换姿势。"
            } else {
                "当前动作占用移动。"
            })
        });
    }
    if state.contains("Posture: sitting")
        || ctx["is_sitting"] == true
        || (state.contains("Posture: standing") && scene::sofa_hold(ctx).is_some())
    {
        if !fast? {
            return Some(Direct::explain("当前坐着，无需停止移动。"));
        }
        let mut order = stand(scene.native.actor?);
        if order.segment.interactions == ["Stand Up"] {
            order.local_reply = Some("准备离座后跟随玩家。".into());
            order.continuation = Some(Continuation::Follow);
        }
        return Some(order);
    }
    if interacting(ctx) || !state.contains("Posture: standing") {
        return fast.map(|_| Direct::explain("当前姿势不支持移动。"));
    }
    if let Some(follow) = fast {
        let mut order = Direct::explain(if follow {
            "已请求跟随玩家。"
        } else {
            "已请求停止跟随。"
        });
        (if follow { FOLLOW } else { STAY }).apply(&mut order.segment);
        return Some(order);
    }
    scene.capabilities.extend([FOLLOW.token(), STAY.token()]);
    None
}

pub(super) fn walk_prompt(gestures: &[Gesture]) -> Option<&'static str> {
    gestures.contains(&FOLLOW).then_some("按玩家最新一句的整体意思，不要求固定措辞。玩家让你跟上他、贴近些一起走、别落下或由他领路，你愿意就用 [[follow]]。玩家要求停下跟随、原地等他时用 [[stay]]。若玩家想跟着你、要你带路、只是在谈论跟随、转述、假设、拒绝或意思不清，不要移动。移动标签单独放在台词最前，不叠加表情和其他动作。不说已经抵达。")
}

pub(crate) fn available(
    character: CharacterId,
    runtime: Option<&GameRuntimeContext>,
) -> Vec<Gesture> {
    if !owns_scene(character, runtime) {
        return Vec::new();
    }
    let Some(runtime) = runtime else {
        return Vec::new();
    };
    ALL.iter()
        .copied()
        .filter(|g| {
            context::relevant(runtime.native.focus, *g) && runtime.capabilities.contains(&g.token())
        })
        .chain([FOLLOW, STAY].into_iter().filter(|g| {
            runtime.native.camera.is_none()
                && runtime.native.invitation.is_none()
                && runtime.native.fitting.is_none()
                && runtime.native.focus.is_none_or(|f| !f.wardrobe)
                && runtime.capabilities.contains(&g.token())
        }))
        .collect()
}

/// An ordinary seat may offer a paired handhold. An occupied sofa pose may
/// only exit, even when its underlying locomotion controller says Standing.
pub(crate) fn on_furniture(pose: Option<&str>) -> bool {
    matches!(pose, Some("坐着" | "躺在沙发上" | "在沙发上休息"))
}

pub(crate) fn restricted(context: &serde_json::Value) -> bool {
    restricted_except_walking(context, false)
}

// Stopping a walk and clearing a facial effect do not request a new body
// action. Only the locomotion gate may be relaxed, never an exclusive task.
fn restricted_except_walking(context: &serde_json::Value, allow_walking: bool) -> bool {
    let state = context["world_state"].as_str().unwrap_or_default();
    let rules = context["runtime_rules"].as_str().unwrap_or_default();
    scene::separate_worlds(context)
        || [state, rules]
            .iter()
            .any(|s| s.contains("--- ACTIVE SCENE BEHAVIOUR RESTRICTION ---"))
        || context["runtime_static_catalog"].as_str().is_some_and(|s| {
            s.contains("Unavailable until the current exclusive sequence finishes.")
        })
        || !allow_walking && state.contains("Primary action: Mita is moving toward a destination")
        || [
            "Posture: sleeping",
            "Posture: lying",
            "Posture: transitioning",
            "Exclusive sequence: '",
            "Hug state: an invitation is active",
            "Primary action: a magic command is being performed",
            "Primary action: a configured animation queue is running",
            "Grab sequence state: approaching",
            "Grab sequence state: holding",
            "Grab sequence state: choking",
            "Grab sequence state: releasing",
        ]
        .iter()
        .any(|p| state.contains(p))
        || context["is_sleeping"] == true
        || context["sequence_active"] == true
        || context["is_transitioning"] == true
        || state.lines().any(|line| {
            line.trim_start()
                .starts_with("You are hunting player with knife.")
        })
}

pub(crate) fn interacting(context: &serde_json::Value) -> bool {
    let state = context["world_state"].as_str().unwrap_or_default();
    context["is_sitting"] == true
        || state.contains("Posture: sitting")
        || state.contains("Posture: unknown")
        || state.contains("Primary action: world interaction is active")
        || state
            .lines()
            .any(|line| line.trim_start().starts_with("Current interaction:"))
}

pub(crate) fn native_context(context: &serde_json::Value) -> GameRuntimeContext {
    let state = context["world_state"].as_str().unwrap_or_default();
    let busy = restricted(context);
    let away = outing::active(context);
    let interacting = interacting(context);
    let catalog = context["runtime_static_catalog"]
        .as_str()
        .unwrap_or_default();
    let animation_section = catalog
        .split_once("--- ANIMATION PROTOCOL ---")
        .map(|(_, s)| s);
    let sections = [
        state,
        catalog,
        context["runtime_rules"].as_str().unwrap_or_default(),
        context["runtime_capabilities"].as_str().unwrap_or_default(),
    ];
    let face_lines: Vec<_> = sections
        .into_iter()
        .flat_map(str::lines)
        .filter(|line| line.contains("face_params"))
        .collect();
    let has_face =
        |text: &str| text.contains("Face/Eye controls") || text.contains("Face/eye controls");
    let no_face = |text: &str| {
        text.contains("Face/Eye system is not available")
            || text.contains("Face/eye system is not available")
            || text.contains("Face/eye is not available")
    };
    let face_available = !sections.into_iter().any(no_face)
        && (sections.into_iter().any(has_face) || !face_lines.is_empty());
    let clear_while_moving = busy
        && face_available
        && !interacting
        && state.contains("Posture: standing")
        && !restricted_except_walking(context, true);
    let clips: std::collections::HashMap<_, _> = animation_section
        .unwrap_or_default()
        .lines()
        .take_while(|line| {
            !line.trim_start().starts_with("--- ") && !line.starts_with("Available Outfits.")
        })
        .filter_map(|line| line.trim_start().strip_prefix("- '")?.split_once("':"))
        .collect();
    let capabilities: Vec<_> = ALL
        .iter()
        .copied()
        .filter(|cue| {
            if busy && !(clear_while_moving && cue.clears_face()) {
                return false;
            }
            if cue.facial() {
                return face_available
                    && (cue.channel != Channel::Style
                        || (cue.native == "ResetFace" && sections.into_iter().any(has_face))
                        || face_lines
                            .iter()
                            .any(|line| line.split('"').any(|id| id == cue.native)));
            }
            if away {
                return false;
            }
            if animation_section.is_some() {
                let Some(hint) = clips.get(cue.clip()) else {
                    return false;
                };
                if hint.contains("Unavailable") || hint.contains("after the current magic command")
                {
                    return false;
                }
                return !interacting
                    || hint.contains("Available inside the current interaction.")
                    || (cue.interaction_safe() && !hint.contains("after automatic safe standing"));
            }
            // Older clients omit the catalog field. A Native frame that
            // actually supplied a catalog without animations grants none.
            context.get("runtime_static_catalog").is_none()
                && [WAVE, CLAP, JUMP].contains(cue)
                && (!interacting || *cue == WAVE)
        })
        .map(Gesture::token)
        .collect();
    tracing::debug!(available=?capabilities, "Unity native cues");
    GameRuntimeContext {
        capabilities,
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn player_scene(context: &serde_json::Value) -> GameRuntimeContext {
    scene_for(CharacterId::Cappie, context)
}

pub(crate) fn scene_for(actor: CharacterId, context: &serde_json::Value) -> GameRuntimeContext {
    if !actor.in_native_scene() {
        return GameRuntimeContext::default();
    }
    let mut runtime = native_context(context);
    runtime.native.actor = Some(actor);
    if actor != CharacterId::Cappie && context.get("runtime_static_catalog").is_none() {
        runtime.capabilities.clear();
    }
    // A player-facing style must have a supported way to fade back out.
    let clear = runtime.capabilities.iter().any(|t| t == "[[clearblush]]");
    let reset = runtime.capabilities.iter().any(|t| t == "[[resetface]]");
    runtime.capabilities.retain(|t| match t.as_str() {
        "[[blush]]" | "[[blushmore]]" => clear,
        "[[blushhappy]]" => reset,
        _ => true,
    });
    scene::capture(
        &mut runtime,
        context,
        restricted(context) || interacting(context) || outing::active(context),
    );
    if let Some(summary) = objects::describe(context) {
        runtime.world.insert(
            "道具与手持物".to_owned(),
            serde_json::Value::String(summary),
        );
    }
    runtime
}

pub(super) fn wardrobe(
    character: CharacterId,
    runtime: Option<&GameRuntimeContext>,
) -> Vec<String> {
    if !owns_scene(character, runtime)
        || runtime
            .and_then(|r| r.native.focus)
            .is_some_and(|f| !f.wardrobe)
    {
        return vec![];
    }
    let Some(options) = runtime
        .and_then(|r| r.world.get("换装选项"))
        .and_then(|v| v.as_array())
    else {
        return vec![];
    };
    options
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

pub(super) fn wardrobe_rule(runtime: &GameRuntimeContext) -> String {
    let Some(actor) = runtime.native.actor else {
        return String::new();
    };
    if runtime.world.contains_key("外出地点") {
        return "这是公共约会地点。以本轮位置和牵手状态为准，按名字区分你和玩家所在的街区。不要根据过去的房间、穿着或画面猜测位置，不执行换装、移动、肢体动作和屋内互动。".into();
    }
    if runtime.native.focus.is_some_and(|f| !f.wardrobe) {
        return String::new();
    }
    let choices = wardrobe(actor, Some(runtime));
    if choices.is_empty() {
        return "本轮无法换装，请勿声称换了衣服。".into();
    }
    let mut rule = String::from(
        "单独换装用 [[wear:N]]，明确要求换好后再做一个动作时用 [[wear:N>动作代号]]，必须放在回复最开头，N是本轮衣柜的编号。按最新玩家意图结合上文理解简称、描述和指代。玩家想让你实际穿某件、让你自己挑一件穿时，选择匹配项并自然回应。恢复原装选base。只询问、否定、假设、引用、意图不清、衣柜没有时不换，也不承诺换，必要时追问。不要重复执行历史要求。只说台词，勿念编号或标签。",
    );
    if runtime.native.focus.is_some_and(|f| f.choose_outfit) {
        let mut options = String::from(
            "先判断玩家是否要你现在实际换衣。指定款式时只选对应项，确认时沿用刚才的选择，让你自选时挑一件和身上不同的。只从这次衣柜中选。仅询问、假设、引用、否定、无法确定、没有匹配款式或不愿意时填 0。衣柜编号如下。",
        );
        for (idx, key) in choices.iter().enumerate() {
            options.push_str(&format!(" {}={}", idx + 1, outfit_title(actor, key)));
        }
        return options;
    }
    if let Some(focus) = runtime.native.focus {
        rule = String::from(
            "本轮只有玩家明确想实际换装才可在台词前用 [[wear:N]]，按当前编号匹配，结合上文理解指代。询问、拒绝、假设、引用、缺少目标或意图不明不执行。不要复演历史、念标签或宣称已经完成。",
        );
        if focus.performance {
            rule.push_str("明确要求换好后做一个动作时用 [[wear:N>动作代号]]。");
        }
    }
    for (i, name) in choices.iter().enumerate() {
        if runtime.native.focus.is_some() {
            rule.push_str(&format!(
                " [[wear:{}]]={}",
                i + 1,
                outfit_title(actor, name)
            ));
            continue;
        }
        rule.push_str(&format!(
            " [[wear:{}]]={} ({})",
            i + 1,
            outfit_title(actor, name),
            name
        ));
    }
    rule
}

pub(super) fn instruction(allowed: &[Gesture]) -> String {
    let mut rule = String::from(
        "保持你自己的角色。回复开头只放一个控制标签，随后只写自然台词。根据玩家这一轮的意思和场景挑选。有明确情绪时主动选一个贴合台词的表情，平静时用 [[none]]，避免每句都笑。拒绝、否定、假设、引用、要求别动时用 [[none]]。禁止复演旧请求、念标签、写舞台说明或编造动作。仅可选本轮列出的编号和标签。",
    );
    for (facial, heading) in [(true, "表情"), (false, "动作")] {
        rule.push_str(heading);
        rule.push('：');
        for cue in allowed.iter().filter(|g| g.facial() == facial) {
            rule.push_str(&format!(" {}={}；", cue.token(), cue.label()));
        }
    }
    rule.push_str("默认脸红过一会儿会自动消退。眼镜、面具和爱心眼是持续效果，仅按明确要求使用或取消。明确要求组合时，同一个标签里用 + 连接表情与动作，用 > 表示先后。最多一个表情、两个不同动作，换装占第一个动作。指令不可用就自然说明，不声称已完成。");
    rule.push_str("起身、牵手、拥抱、深情对视、亲吻、公主抱、摸头、摸脸有独立互动流程，帽子操作仅限戴帽角色本人。抱着、抱抱是原地拥抱，把你抱起来或抱着走是公主抱。平时用角色自己的话交谈，不复述菜单、按键、控制标记或操作提示。仅在玩家问操作方法时介绍 /起身 或 /许可 加互动名。当前姿势以本轮场景为准。坐着时不说自己已经站起来。不要声称菜单已显示、已发出许可或动作已完成，也不要用单人手势代替双人互动。");
    rule.push_str("名称含保持的姿势只在玩家明确要求保持时单独使用，不能串联。闭眼睡脸和睡眼惺忪只改变表情。自拍、录音机和空气吉他仅做姿势，不能拍摄、录音或播放声音。看图只认本轮实际提供的游戏镜头资料，没有画面就坦率说明。");
    if allowed.contains(&WAVE) && allowed.contains(&CLAP) {
        rule.push_str("先挥手再拍手用 [[wave>clap]]。");
    }
    if allowed.contains(&WAVE) && allowed.iter().any(|g| g.key == "smile") {
        rule.push_str("微笑着挥手用 [[smile+wave]]。");
    }
    rule
}

/// Remove the control word before text validation, TTS, dialogue history and subtitles.
/// A missing, invalid, repeated or unavailable tag never initiates an action.
fn take_tag(text: &mut String) -> Option<String> {
    let source = text.trim();
    if !source.contains("[[") {
        return None;
    }
    let mut remaining = source;
    let mut cleaned = String::new();
    let mut choice = None;
    while let Some((prefix, tag)) = remaining.split_once("[[") {
        cleaned.push_str(prefix);
        let Some((name, rest)) = tag.split_once("]]") else {
            remaining = "";
            choice = None;
            break;
        };
        choice = (remaining == source && prefix.is_empty() && !rest.contains("[["))
            .then(|| name.trim().to_ascii_lowercase());
        remaining = rest.trim_start();
    }
    cleaned.push_str(remaining);
    *text = cleaned.trim().to_owned();
    choice.filter(|_| !text.is_empty())
}

pub(super) fn presentation(
    text: &mut String,
    allowed: &[Gesture],
    outfits: &[String],
) -> (Vec<Gesture>, Option<String>) {
    let Some(tag) = take_tag(text) else {
        return (vec![], None);
    };
    // Reject an unavailable or malformed sequence as a whole. Face changes
    // use a separate layer and do not consume a physical animation slot.
    // Only a single explicit facial tag may use a localized name. Physical
    // actions and composite plans still require the exact registered keys.
    let lookup = |key: &str| {
        allowed.iter().copied().find(|cue| {
            if cue.key == key {
                return true;
            }
            if !cue.facial() || key != tag {
                return false;
            }
            let name = ["表情：", "表情:", "emotion:", "face:"]
                .iter()
                .find_map(|prefix| key.strip_prefix(prefix))
                .unwrap_or(key)
                .trim();
            name == cue.key || cue.names.split('|').any(|alias| alias == name)
        })
    };
    let mut actions = Vec::new();
    let mut outfit = None;
    let mut steps = tag.as_str();
    if let Some((face, rest)) = tag.split_once('+') {
        let Some(expression) = lookup(face).filter(|cue| cue.facial()) else {
            return (vec![], None);
        };
        actions.push(expression);
        steps = rest;
    }
    for (i, step) in steps.split('>').enumerate() {
        if i == 0
            && let Some(index) = step.strip_prefix("wear:")
        {
            outfit = index
                .parse::<usize>()
                .ok()
                .filter(|n| n.to_string() == index)
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| outfits.get(n))
                .cloned();
            if outfit.is_none() {
                return (vec![], None);
            }
            continue;
        }
        let Some(action) = lookup(step) else {
            return (vec![], None);
        };
        if i > 1
            || (matches!(action.channel, Channel::Posture | Channel::Movement)
                && (tag.contains('>') || tag.contains('+')))
            || actions.contains(&action)
            || (action.facial() && (tag.contains('>') || tag.contains('+')))
        {
            return (vec![], None);
        }
        actions.push(action);
    }
    (actions, outfit)
}

#[cfg(test)]
fn take_choice(text: &mut String, allowed: &[Gesture]) -> Option<Gesture> {
    presentation(text, allowed, &[]).0.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn movement_questions_are_never_orders_even_when_stripping_particles_would_match() {
        for s in [
            "你取消跟随了吗？",
            "你取消跟随了 吗？",
            "你现在有在跟我吗",
            "你不跟我了吗",
            "刚才跟紧我成功了吗？",
            "你跟上了吗",
            "你还在跟着我吗？",
            "你是不是还在跟随？",
            "为什么没有跟紧我",
            "你停止跟随了没？",
            "刚才跟随生效没",
        ] {
            assert!(movement_question(s), "{s}");
            assert!(walk_request(s).is_none(), "{s}");
            let frame = serde_json::json!({"worldMita":"KindHouse","worldPlayer":"KindHouse","world_state":"Posture: standing."});
            let mut runtime = scene_for(CharacterId::Kind, &frame);
            assert!(walking(s, &frame, &mut runtime, |_| panic!("unexpected seat exit")).is_none());
            assert!(!runtime.capabilities.contains(&FOLLOW.token()));
            assert!(!runtime.capabilities.contains(&STAY.token()));
        }
        for (s, wanted) in [
            ("取消跟随", false),
            ("先停止跟随吧", false),
            ("取消跟随了", false),
            ("你可以跟紧我吗？", true),
            ("能不能跟紧我？", true),
            ("请你跟在我身后", true),
            ("跟在我后面好吗？", true),
            ("跟在我旁边好么", true),
        ] {
            assert_eq!(walk_request(s), Some(wanted), "{s}");
        }
        assert!(!movement_question("你还在跟我说话吗？"));
    }

    #[test]
    fn seated_follow_requires_explicit_direction_and_an_accepted_exit() {
        assert_eq!(walk_request("你跟着我可以吗？"), Some(true));
        assert_eq!(walk_request("先站起来，再跟我走"), Some(true));
        for line in [
            "你先停止跟随吧。",
            "你先停止跟随。",
            "取消跟随",
            "先别跟着我了",
            "请你先取消跟随",
            "/取消跟随",
        ] {
            assert_eq!(walk_request(line), Some(false), "{line}");
        }
        for line in [
            "别取消跟随",
            "不要停止跟随",
            "不许取消跟随",
            "你为什么停止跟随",
            "如果你先停止跟随",
            "她叫你停止跟随",
            "你别起来跟我走",
            "如果你站起来跟我走",
            "我跟你走",
            "站起来再抱我",
            "站起来别跟我",
        ] {
            assert_eq!(walk_request(line), None, "{line}");
        }
        let mut ctx = json!({"worldPlayer":"CappieHouse","worldMita":"CappieHouse",
                             "is_sitting":true,"world_state":"Posture: sitting."});
        let mut scene = player_scene(&ctx);
        let denied = walking("跟紧我", &ctx, &mut scene, |_| {
            Direct::explain("手还牵着呢。")
        })
        .unwrap();
        assert!(denied.continuation.is_none() && denied.segment.intents.is_empty());
        let order = walking("跟紧我", &ctx, &mut scene, |_| {
            let mut order = Direct::explain("起身");
            order.segment.interactions.push("Stand Up".into());
            order
        })
        .unwrap();
        assert!(matches!(order.continuation, Some(Continuation::Follow)));
        assert!(order.segment.intents.is_empty());
        ctx["sequence_active"] = true.into();
        let blocked = walking("跟紧我", &ctx, &mut scene, |_| {
            panic!("paired action interrupted")
        })
        .unwrap();
        assert!(blocked.continuation.is_none() && blocked.segment.interactions.is_empty());
    }

    #[test]
    fn wardrobe_only_catalog_never_grants_an_animation() {
        let runtime = player_scene(&json!({
            "runtime_static_catalog":"Available Outfits. Copy IDs exactly.\n- base: default",
            "world_state":"Posture: standing."
        }));
        assert!(runtime.capabilities.is_empty());
        assert_eq!(wardrobe(CharacterId::Cappie, Some(&runtime)), ["base"]);
        let plan = direct("/换装 原装>挥手", &runtime).unwrap();
        assert!(
            plan.local_reply.is_some()
                && plan.segment.animations.is_empty()
                && plan.segment.clothes.is_empty()
        );
    }

    #[test]
    fn acceptance_registry_round_trips_every_name_and_live_channel() {
        let mut seen = std::collections::HashSet::new();
        let mut catalog = String::from("--- ANIMATION PROTOCOL ---\n");
        let mut styles = String::from("Face styles: use face_params: ");
        for cue in ALL {
            assert!(seen.insert(cue.key));
            if cue.channel == Channel::Style {
                styles.push_str(&format!("\"{}\" ", cue.native));
            } else if !cue.facial() {
                catalog.push_str(&format!("- '{}': action\n", cue.native));
            }
            let prefix = if cue.facial() { "/表情" } else { "/动作" };
            assert_eq!(
                Gesture::shortcut(&format!("{prefix} @{}", cue.native)),
                Some(*cue)
            );
            assert_eq!(
                Gesture::shortcut(&format!("{prefix} {}", cue.key)),
                Some(*cue)
            );
            for alias in cue.names.split('|') {
                assert_eq!(
                    Gesture::shortcut(&format!("{prefix} {alias}！")),
                    Some(*cue)
                );
            }
        }
        let ctx = json!({"world_state":format!("Posture: standing\n{styles}"),"runtime_static_catalog":catalog});
        let list = available(CharacterId::Cappie, Some(&native_context(&ctx)));
        assert_eq!(list, ALL);
        for cue in ALL {
            let mut text = format!("{} 好呀！", cue.token());
            assert_eq!(presentation(&mut text, &list, &[]), (vec![*cue], None));
            assert_eq!(text, "好呀！");
        }
        assert!(Gesture::shortcut("/表情 微笑; jump").is_none());
        assert!(Gesture::shortcut("/动作 微笑").is_none());
        assert!(Gesture::shortcut("/表情 街舞").is_none());
        assert_eq!(Gesture::shortcut("/动作 @jump").unwrap().key, "hop");
        assert_eq!(Gesture::shortcut("/动作 jump").unwrap().key, "jump");
        assert_eq!(Gesture::shortcut("/动作 @kiss").unwrap().key, "pout");
        assert_eq!(
            Gesture::shortcut("/表情 smiletonque").unwrap().key,
            "smiletongue"
        );
        assert_eq!(Gesture::shortcut("/表情 Quest").unwrap().key, "catchquest");
        assert_eq!(
            Gesture::shortcut("/表情 TryToque").unwrap().key,
            "smiletongue"
        );
        assert!(Gesture::shortcut("/表情 @Quest").is_none());
        assert!(Gesture::shortcut("/表情 @TryToque").is_none());
        assert!(Gesture::shortcut("/动作 @LiftPlayerOneHand").is_none());
        assert!(Gesture::shortcut("/动作 @tojail").is_none());
        assert_eq!(Gesture::shortcut("/表情 @Shy").unwrap().key, "blush");
        assert_eq!(Gesture::shortcut("/表情 @shy").unwrap().key, "shy");
        assert!(Gesture::shortcut("/表情 @SHY").is_none());
    }

    #[test]
    fn clearing_blush_does_not_interrupt_walking_or_unlock_body_actions() {
        let mut ctx = json!({"worldMita":"KindHouse","worldPlayer":"KindHouse",
            "runtime_static_catalog":"Face/Eye controls v4\nface_params: \"ClearBlush\" \"Shy\"",
            "world_state":"Posture: standing.\nPrimary action: Mita is moving toward a destination."});
        assert!(restricted(&ctx));
        let runtime = scene_for(CharacterId::Kind, &ctx);
        assert_eq!(
            direct("取消脸红", &runtime).unwrap().segment.face_params,
            ["ClearBlush"]
        );
        assert!(
            available(CharacterId::Kind, Some(&runtime))
                .iter()
                .all(|cue| cue.clears_face())
        );
        for key in ["sequence_active", "is_transitioning", "is_sleeping"] {
            ctx[key] = json!(true);
            assert!(native_context(&ctx).capabilities.is_empty());
            ctx[key] = json!(false);
        }
        ctx["worldPlayer"] = json!("GhostHouse");
        assert!(native_context(&ctx).capabilities.is_empty());
    }

    #[test]
    fn acceptance_face_layer_respects_scene_limits_and_exact_style_names() {
        let ctx = json!({"world_state":"Posture: sitting\nFace styles: use face_params: \"VeryShy\"",
            "runtime_static_catalog":"--- ANIMATION PROTOCOL ---\n- 'Mita Hello': wave\n- 'joyful_jump': jump"});
        let allowed = available(CharacterId::Cappie, Some(&native_context(&ctx)));
        let has = |id: &str| allowed.iter().any(|g| g.clip() == id);
        assert!(has("VeryShy") && !has("Shy") && has("smile"));
        assert!(allowed.contains(&WAVE) && !allowed.contains(&JUMP));
        let mut unavailable = ctx.clone();
        unavailable["world_state"] = json!("Posture: standing\nFace/Eye system is not available.");
        assert!(
            !available(CharacterId::Cappie, Some(&native_context(&unavailable)))
                .iter()
                .any(|g| g.facial())
        );
        let mut busy = ctx;
        busy["sequence_active"] = json!(true);
        assert!(available(CharacterId::Cappie, Some(&native_context(&busy))).is_empty());
        for tag in [
            "smile+wave>jump",
            "wave+smile",
            "smile>clap",
            "smile+sad",
            "smile+wear:2>jump",
            "smile+wave>clap>jump",
        ] {
            let mut text = format!("[[{tag}]] 好的。");
            assert_eq!(
                presentation(&mut text, &allowed, &["base".into()]),
                (vec![], None)
            );
            assert_eq!(text, "好的。");
        }
    }

    #[test]
    fn ignores_data_outside_the_cappie_animation_allowlist() {
        let runtime = native_context(&json!({"runtime_static_catalog":
            "--- ANIMATION PROTOCOL ---\n- 'Mita Hello': wave\n- 'other': unsupported"}));
        assert_eq!(available(CharacterId::Cappie, Some(&runtime)), [WAVE]);
        assert!(available(CharacterId::Cappie, None).is_empty());
        assert!(available(CharacterId::Kind, Some(&runtime)).is_empty());
        for (state, expected) in [
            (
                json!({"world_state":"Current interaction: 'sofa'"}),
                vec![WAVE],
            ),
            (json!({"sequence_active":true}), vec![]),
            (json!({"is_sleeping":true}), vec![]),
            (json!({}), vec![WAVE, CLAP, JUMP]),
        ] {
            assert_eq!(
                available(CharacterId::Cappie, Some(&native_context(&state))),
                expected
            );
        }
    }

    #[test]
    fn accepts_one_cue_or_none_and_never_passes_through_a_clip_name() {
        for (tag, expected) in [
            ("[[wave]]", Some(WAVE)),
            ("[[clap]]", Some(CLAP)),
            ("[[jump]]", Some(JUMP)),
            ("[[none]]", None),
            (
                "[[表情：微笑]]",
                Some(Gesture::face("smile", "微笑|笑一笑")),
            ),
            ("[[emotion:shy]]", Some(Gesture::face("shy", "害羞|羞涩"))),
            ("[[表情：挥手]]", None),
            ("[[表情：微笑+wave]]", None),
            ("", None),
            ("[[Mita Hello]]", None),
            ("[[wave]][[jump]]", None),
            ("[[wave; jump]]", None),
        ] {
            let mut line = format!("{tag}你好");
            assert_eq!(take_choice(&mut line, ALL), expected);
            assert_eq!(line, "你好");
        }
        let mut line = "[[jump]] 好！".to_owned();
        assert_eq!(take_choice(&mut line, &[WAVE]), None);
        assert_eq!(line, "好！");
    }
}
