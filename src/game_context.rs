//! Transient runtime information captured from one connected game session.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

use crate::prompts::skills::SkillCatalog;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GameRuntimeContext {
    pub revision: u64,
    pub scene: Option<String>,
    pub world: Map<String, Value>,
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_catalog: Option<Value>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skills_catalog_revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skills_scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_contract_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scene_mechanics: Vec<SceneMechanic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneMechanic {
    pub mechanic: String,
    pub skill: String,
    pub state: SceneMechanicState,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SceneMechanicState {
    Available,
    Unavailable,
    Missing,
}

impl GameRuntimeContext {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.scene.as_ref().is_some_and(|s| s.len() > 256)
            || self.capabilities.len() > 64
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
        if self.skills_catalog_revision.len() > 128
            || self.skills_scope.len() > 512
            || self.skills_catalog.as_ref().is_some_and(|catalog| {
                SkillCatalog::runtime_entries(catalog).is_none_or(|entries| entries.len() > 64)
                    || serde_json::to_vec(catalog).map_or(true, |data| data.len() > 48 * 1024)
            })
            || self.scene_mechanics.len() > 32
            || self
                .scene_mechanics
                .iter()
                .any(|entry| !valid_label(&entry.mechanic, 96) || !valid_label(&entry.skill, 40))
        {
            return Err("game runtime skills or scene mechanics exceed limits");
        }
        Ok(())
    }

    pub fn render(&self) -> Arc<str> {
        Arc::from(
            serde_json::json!({
                "revision": self.revision,
                "scene": self.scene,
                "world": self.world,
                "capabilities": self.capabilities,
            })
            .to_string(),
        )
    }
}

fn valid_label(text: &str, max_bytes: usize) -> bool {
    !text.trim().is_empty()
        && text.len() <= max_bytes
        && !text
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | '[' | ']'))
}
