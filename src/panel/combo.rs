//! A local, reversible editor for the exact command grammar implemented by
//! generation::cappie::shortcuts. It never sends an action or grants a permit.
use super::model::{ActionRow, Snapshot};
use crate::character::CharacterId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Outfit,
    Motion,
    Expression,
}

#[derive(Default)]
pub struct Combination {
    owner: Option<CharacterId>,
    outfit: Option<ActionRow>,
    expression: Option<ActionRow>,
    motions: Vec<ActionRow>,
}
impl Combination {
    fn selected(&self) -> impl Iterator<Item = &ActionRow> {
        self.expression
            .iter()
            .chain(self.outfit.iter())
            .chain(&self.motions)
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn validate(&mut self, s: &Snapshot) -> bool {
        if self.owner.is_none() {
            return true;
        }
        let ok = s.connected
            && s.controls
            && self.owner == s.scene.actor
            && !s.scene.busy
            && self.selected().all(|r| s.scene.rows.contains(r));
        if !ok {
            self.clear();
        }
        ok
    }
    pub fn add(&mut self, s: &Snapshot, row: &ActionRow) -> Result<(), &'static str> {
        if !self.validate(s)
            || !s.connected
            || !s.controls
            || s.scene.actor.is_none()
            || s.scene.busy
            || row.buttons.len() != 1
            || !s.scene.rows.contains(row)
        {
            return Err("场景已变更，请同步后重新选择。");
        }
        match row.combinable {
            Some(Slot::Expression) => self.expression = Some(row.clone()),
            Some(Slot::Outfit) => {
                if self.motions.len() >= 2 {
                    return Err("换装会占用第一步。请先移除一个动作。");
                }
                self.outfit = Some(row.clone());
            }
            Some(Slot::Motion) => {
                if self.motions.contains(row) {
                    return Err("同一个动作只需添加一次。");
                }
                if self.motions.len() + usize::from(self.outfit.is_some()) >= 2 {
                    return Err("最多两步，换装也算一步。");
                }
                self.motions.push(row.clone());
            }
            None => return Err("这项操作需要单独执行。"),
        }
        self.owner = s.scene.actor;
        Ok(())
    }
    pub fn undo(&mut self) {
        if self.motions.pop().is_none() && self.outfit.take().is_none() {
            self.expression = None;
        }
        if self.selected().next().is_none() {
            self.owner = None;
        }
    }
    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if let Some(face) = &self.expression {
            parts.push(face.buttons[0].text.clone());
        }
        let mut steps = Vec::new();
        if let Some(wear) = &self.outfit {
            steps.push(wear.buttons[0].text.clone());
        }
        for row in &self.motions {
            steps.push(if steps.is_empty() {
                row.buttons[0].text.clone()
            } else {
                row.title.clone()
            });
        }
        if !steps.is_empty() {
            parts.push(steps.join(">"));
        }
        parts.join("+")
    }
}
