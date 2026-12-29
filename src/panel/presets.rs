//! The Native panel and launcher use this single local catalog. The original
//! Python directory is a read-only source, never a save target. The panel
//! protocol carries a revision number, never a provider key or editable URL.
mod runtime;
mod vault;
pub use runtime::RuntimeSelection;
#[cfg(test)]
mod tests;

use crate::generation::SecretKey;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub settings_dir: PathBuf,
    pub data_dir: PathBuf,
    pub vision: String,
    pub gemini_preset_id: String,
}
fn json_at(path: &Path) -> Result<Value, String> {
    if fs::metadata(path).map_or(true, |m| m.len() > 16 * 1024 * 1024) {
        return Err("找不到原版预设文件，或文件过大。".into());
    }
    let text = fs::read_to_string(path).map_err(|_| "无法读取预设文件。")?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "预设文件格式错误。".into())
}
impl Config {
    pub fn open(root: &Path) -> Result<Self, String> {
        let mut config: Self = serde_json::from_value(
            json_at(&root.join("Cappie.json")).map_err(|_| "请检查同目录的 Cappie.json。")?,
        )
        .map_err(|_| "Cappie.json 配置格式错误。")?;
        config.settings_dir = root.join(&config.settings_dir);
        config.data_dir = root.join(&config.data_dir);
        Ok(config)
    }
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    pub name: String,
    pub url: String,
    pub model: String,
}

pub struct Card {
    pub id: String,
    pub fields: Fields,
    pub chat: bool,
    pub camera: bool,
    pub has_key: bool,
    pub imported: bool,
    pub modified: bool,
    pub can_see: bool,
    pub kind: usize,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UseFor {
    Chat,
    Camera,
}
pub struct Template {
    pub label: &'static str,
    pub url: &'static str,
}
pub const TEMPLATES: &[Template] = &[
    Template {
        label: "OpenAI 兼容",
        url: "",
    },
    Template {
        label: "DeepSeek",
        url: "https://api.deepseek.com",
    },
    Template {
        label: "Gemini 兼容",
        url: "https://api.teamorouter.com/v1",
    },
    Template {
        label: "本地服务",
        url: "http://127.0.0.1:1234/v1",
    },
];

struct Imported {
    id: String,
    fields: Fields,
    key: Option<SecretKey>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    id: String,
    fields: Fields,
    // None on original presets means follow the exact matching original URL.
    key: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Local {
    schema: u8,
    revision: Uuid,
    chat: Option<String>,
    camera: Option<String>,
    edits: Vec<Saved>,
}
impl Default for Local {
    fn default() -> Self {
        Self {
            schema: 1,
            revision: Uuid::nil(),
            chat: None,
            camera: None,
            edits: Vec::new(),
        }
    }
}
pub struct Book {
    path: PathBuf,
    originals: Vec<Imported>,
    original_chat: Option<String>,
    original_camera: String,
    local: Local,
}
struct Connection {
    endpoint: Url,
    model: String,
    key: Option<SecretKey>,
}

fn original_id(value: &Value) -> Option<String> {
    let id = value.as_u64().or_else(|| value.as_str()?.parse().ok())?;
    Some(format!("original-{id}"))
}
fn local(endpoint: &Url) -> bool {
    endpoint
        .host_str()
        .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "[::1]"))
}
fn origin(url: &str) -> Result<Url, String> {
    let clean = url.trim().trim_end_matches('/');
    let err = "请填写有效的 HTTPS API 地址。本机可用 HTTP，地址中不能含密钥、参数或账号。";
    if clean.len() > 1000
        || clean.is_empty()
        || clean.contains('\\')
        || clean.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(err.into());
    }
    let mut endpoint = Url::parse(clean).map_err(|_| err)?;
    if endpoint.host().is_none()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.query().is_some()
        || endpoint.fragment().is_some()
        || !(endpoint.scheme() == "https" || (endpoint.scheme() == "http" && local(&endpoint)))
    {
        return Err(err.into());
    }
    let base = endpoint.path().trim_end_matches('/');
    if !base.ends_with("/chat/completions") {
        let path = format!("{base}/chat/completions");
        endpoint.set_path(&path);
    }
    Ok(endpoint)
}
fn camera_allowed(url: &Url, model: &str) -> bool {
    local(url)
        || url.as_str() == "https://api.teamorouter.com/v1/chat/completions"
            && model.to_ascii_lowercase().starts_with("gemini-")
}
fn kind(url: &Url) -> usize {
    if local(url) {
        3
    } else if url.host_str() == Some("api.deepseek.com") {
        1
    } else if url.host_str() == Some("api.teamorouter.com") {
        2
    } else {
        0
    }
}
fn clean_id(value: &str, limit: usize) -> bool {
    !value.is_empty()
        && value.len() <= limit
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}
fn clean_key(value: &str) -> bool {
    !value.is_empty() && value.len() <= 8192 && value.bytes().all(|b| b.is_ascii_graphic())
}
fn rows(data: &Value) -> Vec<Imported> {
    let Some(map) = data["presets"].as_object() else {
        return Vec::new();
    };
    let mut order = data["order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(original_id)
        .collect::<Vec<_>>();
    for k in map.keys() {
        let Ok(n) = k.parse::<u64>() else { continue };
        let id = format!("original-{n}");
        if !order.contains(&id) {
            order.push(id)
        }
    }
    let mut rows = Vec::<Imported>::new();
    for id in order {
        if rows.iter().any(|r| r.id == id) || rows.len() >= 128 {
            continue;
        }
        let Some(row) = map.get(id.trim_start_matches("original-")) else {
            continue;
        };
        let value = |k: &str| row[k].as_str().unwrap_or("").trim();
        if value("protocol_id") != "openai_compatible_default" {
            continue;
        }
        let url = value("url");
        if origin(url).is_err() {
            continue;
        }
        let model = match value("preferred_model") {
            "" => value("default_model"),
            m => m,
        };
        let name = value("name");
        if !clean_id(model, 256) || name.len() > 256 || name.chars().any(char::is_control) {
            continue;
        }
        let k = value("key");
        if k.len() >= 8 && [name, url, model].iter().any(|p| p.contains(k)) {
            continue;
        }
        let fields = Fields {
            name: if name.is_empty() { model } else { name }.into(),
            url: url.into(),
            model: model.into(),
        };
        rows.push(Imported {
            id,
            fields,
            key: clean_key(k).then(|| SecretKey::new(k)),
        });
    }
    rows
}

impl Book {
    pub fn open(root: &Path) -> Result<Self, String> {
        let cfg = Config::open(root)?;
        let path = root.join("Runtime/api-presets.dat");
        let local = vault::read(&path)?;
        let original_chat = json_at(&cfg.settings_dir.join("settings.json"))
            .ok()
            .and_then(|s| original_id(&s["LAST_API_PRESET_ID"]));
        let originals = json_at(&cfg.settings_dir.join("api_presets.json"))
            .as_ref()
            .map(rows)
            .unwrap_or_default();
        Ok(Self {
            path,
            originals,
            original_chat,
            original_camera: format!("original-{}", cfg.gemini_preset_id),
            local,
        })
    }
    pub fn revision(&self) -> Uuid {
        self.local.revision
    }
    pub fn choice(&self, target: UseFor) -> Option<&str> {
        match target {
            UseFor::Chat => self.local.chat.as_deref().or(self.original_chat.as_deref()),
            UseFor::Camera => Some(
                self.local
                    .camera
                    .as_deref()
                    .unwrap_or(&self.original_camera),
            ),
        }
    }
    fn imported(&self, id: &str) -> Option<&Imported> {
        self.originals.iter().find(|r| r.id == id)
    }
    fn saved(&self, id: &str) -> Option<&Saved> {
        self.local.edits.iter().find(|r| r.id == id)
    }
    fn fields(&self, id: &str) -> Option<&Fields> {
        self.saved(id)
            .map(|r| &r.fields)
            .or_else(|| self.imported(id).map(|r| &r.fields))
    }
    pub fn cards(&self) -> Vec<Card> {
        self.originals
            .iter()
            .map(|p| &p.id)
            .chain(
                self.local
                    .edits
                    .iter()
                    .filter(|p| self.imported(&p.id).is_none())
                    .map(|p| &p.id),
            )
            .filter_map(|id| {
                let fields = self.fields(id)?.clone();
                let url = origin(&fields.url).ok()?;
                let has_key = self.secret(id).is_some();
                Some(Card {
                    id: id.clone(),
                    chat: self.choice(UseFor::Chat) == Some(id),
                    camera: self.choice(UseFor::Camera) == Some(id),
                    imported: id.starts_with("original-"),
                    modified: self.saved(id).is_some(),
                    has_key,
                    can_see: camera_allowed(&url, &fields.model) && has_key,
                    kind: kind(&url),
                    fields,
                })
            })
            .collect()
    }
    /// For an explicit local reveal or for the provider connector. Never serialize it.
    pub fn secret(&self, id: &str) -> Option<SecretKey> {
        if let Some(edit) = self.saved(id) {
            if let Some(k) = &edit.key {
                return (!k.is_empty()).then(|| SecretKey::new(k.as_str()));
            }
            let base = self.imported(id)?;
            if origin(&base.fields.url).ok()? != origin(&edit.fields.url).ok()? {
                return None;
            }
        }
        self.imported(id).and_then(|r| r.key.clone())
    }
    fn connection(
        &self,
        id: &str,
        fields: &Fields,
        input: Option<&str>,
    ) -> Result<Connection, String> {
        let endpoint = origin(&fields.url)?;
        if !clean_id(fields.model.trim(), 256) {
            return Err("请填写正确的模型名称，名称不能含空格。".into());
        }
        let key = if let Some(k) = input {
            if k.is_empty() && local(&endpoint) {
                None
            } else if !clean_key(k) {
                return Err("请检查 API 密钥，不能包含空格或换行。".into());
            } else {
                Some(SecretKey::new(k))
            }
        } else {
            let previous = self.secret(id);
            if previous.is_some()
                && self.fields(id).and_then(|v| origin(&v.url).ok()).as_ref() != Some(&endpoint)
            {
                return Err("API 地址已更改，请为新地址重新填写密钥。".into());
            }
            previous
        };
        if key.is_none() && !local(&endpoint) {
            return Err("请填写 API 密钥。".into());
        }
        if let Some(k) = &key {
            let k = k.expose();
            if !clean_key(k)
                || k.len() >= 8
                    && [&fields.url, &fields.model, &fields.name]
                        .iter()
                        .any(|v| v.contains(k))
            {
                return Err("请只把密钥填入 API 密钥栏。".into());
            }
        }
        Ok(Connection {
            endpoint,
            model: fields.model.trim().into(),
            key,
        })
    }
    fn resolve(&self, id: &str) -> Result<Connection, String> {
        let fields = self
            .fields(id)
            .ok_or("找不到已选预设，请在设置中选择 API 预设。")?;
        self.connection(id, fields, None)
    }
    fn commit(&mut self, mut next: Local) -> Result<(), String> {
        next.revision = Uuid::new_v4();
        vault::write(&self.path, self.revision(), &next)?;
        self.local = next;
        Ok(())
    }
    pub fn save(
        &mut self,
        id: &str,
        mut fields: Fields,
        new_key: Option<&str>,
    ) -> Result<String, String> {
        fields.name = fields.name.trim().into();
        fields.model = fields.model.trim().into();
        fields.url = fields.url.trim().into();
        if fields.name.is_empty()
            || fields.name.len() > 256
            || fields.name.chars().any(char::is_control)
        {
            return Err("请填写预设名称。".into());
        }
        if !id.is_empty() && self.fields(id).is_none() {
            return Err("找不到要修改的预设。".into());
        }
        let checked = self.connection(id, &fields, new_key)?;
        if self.choice(UseFor::Camera) == Some(id)
            && (!camera_allowed(&checked.endpoint, &fields.model) || checked.key.is_none())
        {
            return Err("这是当前识图预设。请先选择其他识图预设，或添加一个新预设。".into());
        }
        let id = if id.is_empty() {
            format!("local-{}", Uuid::new_v4().simple())
        } else {
            id.to_string()
        };
        let mut next = self.local.clone();
        let key = match new_key {
            Some(k) => Some(k.into()),
            None => self.saved(&id).and_then(|p| p.key.clone()),
        };
        let edit = Saved {
            id: id.clone(),
            fields,
            key,
        };
        if let Some(row) = next.edits.iter_mut().find(|p| p.id == id) {
            *row = edit
        } else {
            next.edits.push(edit)
        }
        self.commit(next)?;
        Ok(id)
    }
    pub fn activate(&mut self, id: &str, target: UseFor) -> Result<(), String> {
        let checked = self.resolve(id)?;
        let mut next = self.local.clone();
        match target {
            UseFor::Chat => next.chat = Some(id.into()),
            UseFor::Camera => {
                if !camera_allowed(&checked.endpoint, &checked.model) || checked.key.is_none() {
                    return Err("请选择已配置密钥的 Gemini 识图预设。".into());
                }
                next.camera = Some(id.into())
            }
        }
        self.commit(next)
    }
    pub fn remove_edit(&mut self, id: &str) -> Result<(), String> {
        if self.saved(id).is_none() {
            return Err("原版预设保持只读。".into());
        }
        let active = [UseFor::Chat, UseFor::Camera]
            .into_iter()
            .any(|t| self.choice(t) == Some(id));
        if active && self.imported(id).is_none() {
            return Err("请先启用其他预设。".into());
        }
        let mut next = self.local.clone();
        next.edits.retain(|p| p.id != id);
        self.commit(next)
    }
    pub fn probe(&self, id: &str, fields: &Fields, input: Option<&str>) -> Result<Probe, String> {
        let mut conn = self.connection(id, fields, input)?;
        let base = conn
            .endpoint
            .path()
            .strip_suffix("/chat/completions")
            .ok_or("请检查 API 地址。")?;
        conn.endpoint.set_path(&format!("{base}/models"));
        Ok(Probe(conn))
    }
}

/// Only a user-initiated check can issue this request. No chat or images.
pub struct Probe(Connection);
impl Probe {
    pub async fn check(self) -> Result<&'static str, String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "无法初始化连接。")?;
        let mut r = client.get(self.0.endpoint);
        if let Some(k) = self.0.key {
            r = r.bearer_auth(k.expose())
        }
        let mut response = r
            .send()
            .await
            .map_err(|_| "未连接到服务，请检查 API 地址。")?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            return Err(match status {
                401 | 403 => "服务未授权，请检查 API 密钥。".into(),
                404 | 405 => "服务未提供模型列表接口，未发送对话。".into(),
                _ => format!("服务返回 HTTP {status}，未发送对话。"),
            });
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "模型列表不完整。")? {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err("服务返回的模型列表过大。".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let list: Value =
            serde_json::from_slice(&bytes).map_err(|_| "服务未返回可读取的模型列表。")?;
        let list = list["data"]
            .as_array()
            .ok_or("服务未返回兼容的模型列表。")?;
        if list
            .iter()
            .any(|item| item["id"].as_str() == Some(&self.0.model))
        {
            Ok("连接正常，已找到所填模型。")
        } else {
            Ok("已连接，服务的公开列表里没有这个模型。")
        }
    }
}
