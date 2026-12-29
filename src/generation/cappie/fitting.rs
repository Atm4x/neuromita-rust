//! The Crazy wardrobe is a proposal, not an automatic equip command.
use crate::character::CharacterId;
use std::sync::{Arc, OnceLock};

/// Only narrow the player's live catalog. A matching name alone cannot
/// grant an item. Gyaru's Native closet hides the donor outfit rig.
pub(crate) fn supports(actor: CharacterId, key: &str) -> bool {
    use CharacterId::*;
    if !actor.in_native_scene() {
        return false;
    }
    // PinkSchoolAll2's Selection.Load exposes exactly four unmodified
    // keys to actor 11. The underlying Cappie rig is never its closet.
    if actor == Gyaru {
        return !key.contains(',')
            && (matches!(key, "MainClothes" | "兔女郎" | "WinterLapin")
                || super::garments::catalog(key).is_some_and(|style| style.supports(actor)));
    }
    let garment = key
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if let Some(style) = super::garments::spoken(&garment) {
        return style.supports(actor);
    }
    match garment.as_str() {
        "trueself" | "true_self" | "真容" => actor == Crazy,
        "catmelody" | "猫咪乐章" => actor == Cappie,
        "milanavycoat" | "深海军蓝长外套" => actor == Mila,
        "snowbunnypajamas" | "雪夜兔睡衣" | "frostletter" | "霜雪来信" | "berryribbon"
        | "莓心缎带" | "nurseuniform" | "护士服" | "爱丽丝" => actor != Creepy,
        _ => true,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fitting {
    key: String,
    accept: Arc<OnceLock<bool>>,
}
impl Fitting {
    pub(crate) fn new(key: &str) -> Option<Self> {
        let key = key.replace(", ", ",");
        if !valid(&key) || protected(&key) || !supports(CharacterId::Crazy, &key) {
            return None;
        }
        Some(Self {
            key,
            accept: Default::default(),
        })
    }
    pub(crate) fn instruction(&self) -> String {
        format!(
            r#"玩家给你挑了「{0}」，由你按自己的意愿决定。只返回 JSON。决定换上这件时 decision 为 [[wear:{0}]]，保留原衣服时为 [[keep]]。line 是你要对玩家说的中文原话。换装还没有执行。"#,
            self.key
        )
    }
    pub(crate) fn resolve(&self, text: &str) -> String {
        let reply = super::reply::Reply::read(text);
        let tag = reply.decision.trim();
        let _ = self.accept.set(tag == format!("[[wear:{}]]", self.key));
        reply.line
    }
    pub(crate) fn accepted(&self) -> bool {
        self.accept.get() == Some(&true)
    }
}
pub(crate) fn valid(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 160
        && key.split(',').count() <= 2
        && key.split(',').all(|v| {
            !v.is_empty()
                && v.trim() == v
                && v.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
        })
}
pub(crate) fn protected(key: &str) -> bool {
    key.split(',').next().is_some_and(|first| {
        matches!(
            first.trim().to_ascii_lowercase().as_str(),
            "真容" | "trueself" | "true_self"
        )
    })
}
