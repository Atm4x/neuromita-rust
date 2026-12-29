//! Read models for the role picker and settings editor.
use super::view::{ProfileCard, Studio};
use neuromita::{
    character::CharacterId,
    panel::{
        model::{Options, Snapshot, label},
        roles::{self, Style},
    },
};
use slint::{ModelRc, VecModel};

pub fn actor(s: &Snapshot, sandbox: CharacterId) -> CharacterId {
    if s.connected {
        s.scene.actor.or(s.pinned).or(s.primary).unwrap_or(sandbox)
    } else {
        sandbox
    }
}

pub fn profiles(ui: &Studio, s: &Snapshot, who: CharacterId, options: &Options) {
    let mut list = Vec::new();
    let draft = &options.conversation;
    for p in roles::catalog() {
        let live = s.connected && s.actors.contains(&p.id);
        let selected = who == p.id && (!s.connected || s.controls);
        let hint = if selected {
            "当前"
        } else if live {
            "在场"
        } else if !p.native {
            "沙盒"
        } else if p.id == draft.home {
            "默认"
        } else {
            ""
        };
        let caption = if !p.native {
            "游戏主持  ·  仅可单独对话"
        } else if !s.connected {
            "可单独聊天，也可进入游戏互动"
        } else if !live {
            "未入场  ·  在游戏中找到她后再同步"
        } else if selected && s.pinned == Some(p.id) {
            "已指定  ·  对话和互动将发给这位米塔"
        } else if selected {
            "跟随游戏  ·  当前互动对象"
        } else if s.primary == Some(p.id) {
            "在场  ·  游戏主视角"
        } else {
            "在场  ·  可以指定她为互动对象"
        };
        let recent = s.chat.iter().filter(|m| m.actor == Some(p.id)).count();
        let calls = s.activity.get(&p.id).map_or(0, |v| v.calls);
        let session = format!("最近消息   {recent} 条      对话模型   {calls} 次");
        let available = if live && selected && s.scene.actor == Some(p.id) {
            let count = |group: &str| {
                s.scene
                    .rows
                    .iter()
                    .filter(|r| r.group == group && !r.buttons.is_empty())
                    .count()
            };
            if s.scene.busy {
                "角色正忙，等待本轮动作结束".into()
            } else {
                format!(
                    "可换服装 {}    动作 {}    表情 {}    邀请 {}",
                    count("wear"),
                    count("move"),
                    count("face"),
                    count("permit")
                )
            }
        } else {
            String::new()
        };
        let card = ProfileCard {
            session: session.into(),
            available: available.into(),
            key: p.id.as_str().into(),
            name: p.name.into(),
            native: p.native,
            selected,
            live,
            interests: p.interests.into(),
            intro: p.intro.into(),
            starter: p.starter.into(),
            wardrobe: p.wardrobe.into(),
            capability: p.capability.into(),
            caption: caption.into(),
            hint: hint.into(),
            style: draft.style_for(p.id).label().into(),
            allow: !s.connected || live,
            index: p.id.index() as i32,
        };
        if p.id == who {
            let mut chosen = card.clone();
            chosen.style = s.options.conversation.style_for(who).label().into();
            ui.set_chosen(chosen)
        }
        list.push(card);
    }
    ui.set_pinned(s.pinned.is_some());
    ui.set_roster_summary(
        if s.connected {
            format!("{} 位在场", s.actors.len())
        } else {
            format!("{} 位", list.len())
        }
        .into(),
    );
    ui.set_profiles(ModelRc::new(VecModel::from(list)));
    ui.set_styles(ModelRc::new(VecModel::from(
        Style::ALL.map(|style| style.label().into()).to_vec(),
    )));
}
pub fn info(ui: &Studio, s: &Snapshot, who: CharacterId) {
    let name = label(who);
    let in_scene = s.connected && s.controls && s.scene.actor == Some(who);
    let scope = if !s.connected {
        format!("沙盒  ·  {name}  ·  独立文字对话，不执行游戏指令")
    } else if !in_scene {
        "等待场景  ·  请在游戏里进入「米塔选择」".into()
    } else if s.pinned.is_some() {
        format!("已指定{name}，离场后需要重新选择或切回跟随。")
    } else {
        "跟随游戏正在互动的角色。也可在「米塔角色」中手动指定。".into()
    };
    ui.set_scope(scope.into());
    let mismatch = in_scene && s.primary.is_some_and(|primary| primary != who);
    ui.set_preview_hint(
        if mismatch {
            "当前镜头属于另一位角色，请切回跟随或等待视角切换。"
        } else {
            "只使用游戏镜头，不访问电脑摄像头或桌面。"
        }
        .into(),
    );
}
