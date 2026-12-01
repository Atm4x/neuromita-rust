use std::{
    collections::BTreeMap,
    fmt::Write,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use serde_json::Value;

pub(crate) const LOAD_SKILL: &str = "load_skill";
const MAX_CATALOG_CHARS: usize = 1200;
const MAX_BODY_CHARS: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkillCatalog {
    summary: String,
    entries: BTreeMap<String, Skill>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Skill {
    title: String,
    description: String,
    body: String,
}

impl SkillCatalog {
    pub(crate) fn from_snapshot(
        directory: &Path,
        files: &BTreeMap<PathBuf, Arc<str>>,
    ) -> Option<Self> {
        let manifest = files.get(&directory.join("catalog.json"))?;
        let Ok(payload) = serde_json::from_str::<Value>(manifest) else {
            tracing::warn!("invalid Skills/catalog.json");
            return None;
        };
        let items = Self::runtime_entries(&payload)?;
        Self::from_entries(items, |item| Skill::from_snapshot(item, directory, files))
    }

    pub(crate) fn runtime_entries(payload: &Value) -> Option<&[Value]> {
        if payload
            .get("version")
            .is_some_and(|version| version.as_u64() != Some(1))
        {
            return None;
        }
        payload
            .as_array()
            .or_else(|| payload.get("skills")?.as_array())
            .map(Vec::as_slice)
    }

    pub(crate) fn from_runtime(payload: &Value) -> Option<Self> {
        Self::from_entries(Self::runtime_entries(payload)?, |item| {
            Skill::from_body(item, item.get("body")?.as_str()?)
        })
    }

    fn from_entries<'a>(
        items: &'a [Value],
        skill_from: impl Fn(&'a Value) -> Option<(&'a str, Skill)>,
    ) -> Option<Self> {
        let mut entries = BTreeMap::new();
        let mut summary = String::from("[SKILLS]\n");
        let footer = "[/SKILLS]";
        let mut remaining = MAX_CATALOG_CHARS - summary.len() - footer.len();
        for (index, item) in items.iter().enumerate() {
            let Some((id, skill)) = skill_from(item) else {
                tracing::warn!(index, "invalid skill catalog entry");
                continue;
            };
            if entries.contains_key(id) {
                tracing::warn!(index, "duplicate skill catalog entry");
                continue;
            }
            let row = if skill.description.is_empty() {
                format!("- {id}: {}\n", skill.title)
            } else {
                format!("- {id}: {} — {}\n", skill.title, skill.description)
            };
            let row_chars = row.chars().count();
            if row_chars > remaining {
                continue;
            }
            remaining -= row_chars;
            summary.push_str(&row);
            entries.insert(id.to_owned(), skill);
        }
        summary.push_str(footer);
        (!entries.is_empty()).then_some(Self { summary, entries })
    }

    pub(crate) fn body(&self, id: &str) -> Option<&str> {
        self.entries.get(id).map(|entry| entry.body.as_str())
    }

    pub(crate) fn summary(&self) -> &str {
        &self.summary
    }

    pub(crate) fn ids(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    pub(crate) fn load(
        &self,
        args: &serde_json::Map<String, Value>,
    ) -> Result<String, &'static str> {
        let ids = args
            .get("ids")
            .and_then(Value::as_array)
            .filter(|ids| args.len() == 1 && (1..=2).contains(&ids.len()))
            .ok_or("expected only ids with one or two skill IDs")?;
        let mut result = String::new();
        let mut previous = None;
        for value in ids {
            let id = value
                .as_str()
                .filter(|id| valid_id(id))
                .ok_or("ids must contain valid skill IDs")?;
            if previous == Some(id) {
                continue;
            }
            previous = Some(id);
            if let Some(skill) = self.entries.get(id) {
                let _ = writeln!(result, "[skill: {id}] {}\n{}\n", skill.title, skill.body);
            } else {
                let _ = writeln!(result, "Unknown skill '{id}'.");
            }
        }
        Ok(result.trim_end().to_owned())
    }
}

impl Skill {
    fn from_snapshot<'a>(
        item: &'a Value,
        directory: &Path,
        files: &BTreeMap<PathBuf, Arc<str>>,
    ) -> Option<(&'a str, Self)> {
        let relative = item.get("file")?.as_str()?.trim();
        // Treat manifest paths consistently on Windows and Unix.
        let path = Path::new(relative);
        if relative.contains(['\\', ':'])
            || !path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            || !matches!(
                path.extension().and_then(|part| part.to_str()),
                Some("md" | "txt")
            )
        {
            return None;
        }
        Self::from_body(item, files.get(&directory.join(path))?)
    }

    fn from_body<'a>(item: &'a Value, body: &str) -> Option<(&'a str, Self)> {
        let id = item.get("id")?.as_str()?.trim();
        let body = body.trim();
        if !valid_id(id) || body.is_empty() {
            return None;
        }
        let display = |key| {
            item.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let title = display("title");
        Some((
            id,
            Self {
                title: if title.is_empty() {
                    id.into()
                } else {
                    truncate(&title, 80)
                },
                description: truncate(&display("description"), 160),
                body: truncate(body, MAX_BODY_CHARS),
            },
        ))
    }
}

fn valid_id(id: &str) -> bool {
    let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    id.len() <= 40
        && id.bytes().next().is_some_and(alphanumeric)
        && id
            .bytes()
            .all(|byte| alphanumeric(byte) || matches!(byte, b'-' | b'_'))
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().nth(max_chars).is_none() {
        return text.to_owned();
    }
    let end = text
        .char_indices()
        .nth(max_chars - 1)
        .expect("text exceeds limit")
        .0;
    format!("{}…", text[..end].trim_end())
}
