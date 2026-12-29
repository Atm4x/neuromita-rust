use super::{CharacterId, Hub, Recall, Uuid, config, epoch_ms, search, store};
use crate::{
    character::CharacterMemorySnapshot,
    memory::{
        MemoryCommand as Change, MemoryId, MemoryIsland, MemoryKind, MemoryPriority, MemoryRecord,
        MemoryState,
    },
    panel::model::Reply,
    runtime::ApiBindings,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Open,
    Schedule {
        text: String,
        minutes: u32,
    },
    Cancel {
        number: u64,
        id: Uuid,
    },
    Reminders {
        enabled: bool,
    },
    Adjust {
        revision: Uuid,
        key: String,
        delta: i32,
    },
    Save {
        revision: Uuid,
        name: String,
    },
    Load {
        revision: Uuid,
        name: String,
    },
    Original {
        revision: Uuid,
    },
    Search {
        text: String,
    },
    Warm,
    Index,
    Unload,
    Edit {
        stamp: String,
        change: Edit,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Island {
        island: MemoryIsland,
        text: String,
    },
    Merge {
        target: MemoryId,
        source: MemoryId,
    },
    Add {
        text: String,
        priority: MemoryPriority,
    },
    Update {
        id: MemoryId,
        text: String,
        priority: MemoryPriority,
    },
    Forget {
        id: MemoryId,
    },
    Restore {
        id: MemoryId,
    },
    Protect {
        id: MemoryId,
        protected: bool,
    },
    Delete {
        id: MemoryId,
    },
    Expire {
        id: MemoryId,
        days: u32,
    },
}
#[derive(Serialize, Deserialize)]
pub struct Hit {
    #[serde(skip)]
    pub(super) fact_id: Option<MemoryId>,
    #[serde(skip)]
    pub(super) is_graph: bool,
    pub source: String,
    pub methods: String,
    pub score: f64,
    pub text: String,
}
#[derive(Serialize, Deserialize)]
pub struct Category {
    pub kind: MemoryIsland,
    pub title: String,
    pub record: Option<MemoryRecord>,
}
#[derive(Serialize, Deserialize)]
pub struct Alarm {
    pub number: u64,
    pub id: Uuid,
    pub due: String,
    pub body: String,
}
#[derive(Serialize, Deserialize)]
pub struct Book {
    #[serde(default)]
    pub counts: std::collections::BTreeMap<MemoryId, u32>,
    pub who: CharacterId,
    pub stamp: String,
    pub revision: Uuid,
    pub status: String,
    pub options: Vec<config::Control>,
    pub profiles: Vec<String>,
    pub records: Vec<MemoryRecord>,
    pub hits: Vec<Hit>,
    pub categories: Vec<Category>,
    pub reminders: Vec<Alarm>,
    pub scheduled: bool,
}
fn stamp(view: &CharacterMemorySnapshot) -> Result<String, String> {
    let data = serde_json::to_vec(&(view.character(), view.anchor().branch_id, view.records()))
        .map_err(|_| store::ERROR)?;
    Ok(format!(
        "{:?}",
        ring::digest::digest(&ring::digest::SHA256, &data)
    ))
}
fn commands(change: Edit) -> Result<Vec<Change>, String> {
    let content = |text: String| -> Result<String, String> {
        let trimmed = text.trim();
        if trimmed.is_empty()
            || trimmed.chars().count() > 2000
            || trimmed.contains('\0')
            || trimmed.contains("data:image/")
        {
            return Err("请输入 1 至 2000 个文字字符".into());
        }
        Ok(trimmed.into())
    };
    Ok(vec![match change {
        Edit::Island { island, text } => Change::SetIsland {
            island,
            content: content(text)?,
        },
        Edit::Merge { target, source } => Change::Merge {
            target,
            sources: vec![source],
            content: None,
        },
        Edit::Add { text, priority } => Change::Add {
            priority,
            content: content(text)?,
        },
        Edit::Update { id, text, priority } => Change::Update {
            id,
            priority: Some(priority),
            content: content(text)?,
        },
        Edit::Restore { id } => {
            return Ok(vec![
                Change::Restore { id },
                Change::SetExpiry {
                    id,
                    expires_at_unix_ms: None,
                },
            ]);
        }
        Edit::Forget { id } => Change::Forget { id },
        Edit::Delete { id } => Change::SoftDelete { id },
        Edit::Protect {
            id,
            protected: true,
        } => {
            return Ok(vec![
                Change::SetExpiry {
                    id,
                    expires_at_unix_ms: None,
                },
                Change::SetProtection {
                    id,
                    protected: true,
                },
            ]);
        }
        Edit::Protect {
            id,
            protected: false,
        } => Change::SetProtection {
            id,
            protected: false,
        },
        Edit::Expire { id, days } => {
            if days > 3650 {
                return Err("到期天数超过限制".into());
            }
            Change::SetExpiry {
                id,
                expires_at_unix_ms: (days != 0).then(|| epoch_ms() + u64::from(days) * 86_400_000),
            }
        }
    }])
}
impl Hub {
    pub(crate) async fn recall_action(
        &self,
        api: &ApiBindings,
        actor: CharacterId,
        action: Action,
    ) -> Reply {
        let Some(recall) = self.recall.get() else {
            return Reply::err("请通过新版启动器打开本机服务。");
        };
        match recall.action(api, actor, action).await {
            Ok((book, message)) => Reply {
                recall: Some(book),
                ..Reply::ok(message)
            },
            Err(message) => Reply::err(message),
        }
    }
}
impl Recall {
    fn change(
        &self,
        revision: Uuid,
        edit: impl FnOnce(&mut config::Options) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut value = self.settings.lock().map_err(|_| store::ERROR)?;
        if value.1 != revision {
            return Err("检索设置已改变，请刷新后重试".into());
        }
        let mut next = value.0.clone();
        edit(&mut next)?;
        if self.trial && next.archive != 0 {
            return Err("独立测试档不读取原版记忆与对话。".into());
        }
        let version = store::save(&self.path, &next, revision)?;
        *value = (next, version);
        Ok(())
    }
    async fn action(
        self: &Arc<Self>,
        api: &ApiBindings,
        who: CharacterId,
        action: Action,
    ) -> Result<(Book, String), String> {
        let character = api.characters.get(who).ok_or("角色不可用")?;
        let mut view = character.memories().await.map_err(|_| "无法读取角色记忆")?;
        let mut hits = Vec::new();
        let changed = matches!(
            &action,
            Action::Adjust { .. } | Action::Load { .. } | Action::Original { .. }
        );
        let mut message = String::new();
        match action {
            Action::Open => {}
            Action::Schedule { text, minutes } => {
                if !api.reminders.snapshot().enabled
                    || !(1..=525600).contains(&minutes)
                    || text.trim().is_empty()
                {
                    return Err("请开启提醒，再输入内容和有效的分钟数".into());
                }
                let due = crate::reminders::DueSpec::after(std::time::Duration::from_secs(
                    u64::from(minutes) * 60,
                ))
                .map_err(|_| "时间超出范围")?;
                api.reminders
                    .create(crate::reminders::CreateReminder::new(who, text.trim(), due))
                    .await
                    .map_err(|_| "提醒未创建，请检查内容和时间")?;
                message = "已创建提醒，后端需要保持运行。".into()
            }
            Action::Cancel { number, id } => {
                if !api
                    .reminders
                    .list(who)
                    .await
                    .map_err(|_| "无法读取提醒")?
                    .iter()
                    .any(|a| a.character == who && a.number == number && a.id.0 == id && a.active)
                {
                    return Err("提醒已改变，请刷新后重试".into());
                }
                api.reminders
                    .delete(who, number)
                    .await
                    .map_err(|_| "提醒已失效，请刷新")?;
                message = "已取消这条提醒。".into()
            }
            Action::Reminders { enabled } => {
                api.reminders
                    .set_enabled(enabled)
                    .await
                    .map_err(|_| "无法更新提醒开关")?;
                message = "已保存全局提醒设置。".into()
            }
            Action::Adjust {
                revision,
                key,
                delta,
            } => {
                self.change(revision, |o| o.edit(&key, delta))?;
                message = "已保存检索设置，下次查询生效。".into()
            }
            Action::Save { revision, name } => {
                let (options, current) = self.options();
                if current != revision {
                    return Err("检索设置已改变，请刷新".into());
                }
                store::add_profile(&self.path, name.trim(), &options)?;
                message = "检索预设已另存。".into()
            }
            Action::Load { revision, name } => {
                self.change(revision, |opts| {
                    *opts = store::load_profile(&self.path, &name)?;
                    Ok(())
                })?;
                message = "已应用检索预设。".into()
            }
            Action::Original { revision } => {
                if !self.root.join("Settings/settings.json").is_file() {
                    return Err("未找到原版设置".into());
                }
                self.change(revision, |o| {
                    *o = config::Options::from_source(&self.root)?;
                    Ok(())
                })?;
                message = "已重新读取原版支持的参数，旧库共享保持关闭。".into()
            }
            Action::Edit {
                stamp: expected,
                change,
            } => {
                if expected != stamp(&view)? {
                    return Err("角色或记忆已改变，请刷新后编辑".into());
                }
                view = character
                    .edit_memories(view, commands(change)?)
                    .await
                    .map_err(|_| "未保存，请检查保护状态、重复内容或刷新后重试")?
                    .snapshot;
                message = "已保存到当前角色的时间线。".into()
            }
            Action::Warm => {
                let opts = self.options().0;
                let mut devices = Vec::new();
                if opts.vector != 0 || opts.rerank == 0 {
                    let (device, _) = self.encoder.run(&self.models, &["本地检索".into()]).await?;
                    devices.push(format!("Qwen3 0.6B · {device} · 1024 维"));
                }
                if opts.rerank != 0 {
                    let (device, _) = self
                        .reranker
                        .score(&self.models, "检索", &["本地检索"], 90)
                        .await?;
                    devices.push(format!("Qwen3 重排 · {device}"));
                }
                message = format!("{} · 预热完成", devices.join(" · "));
                self.note(who, message.clone());
            }
            Action::Unload => {
                self.encoder.unload().await;
                self.reranker.unload().await;
                message = "已释放本地向量和重排模型，下次使用时重新加载。".into();
                self.note(who, message.clone());
            }
            other @ (Action::Search { .. } | Action::Index) => {
                let opts = self.options().0;
                let index = matches!(other, Action::Index);
                let query = if let Action::Search { text } = other {
                    if text.trim().is_empty() {
                        return Err("请先填写检索内容".into());
                    }
                    text.trim().chars().take(opts.chars as usize).collect()
                } else {
                    String::new()
                };
                if index && opts.vector == 0 {
                    return Err("请先开启本地语义向量".into());
                }
                if !index && opts.enabled == 0 {
                    return Err("请先开启 RAG 检索".into());
                }
                let history = {
                    let timeline = api.timeline.lock().map_err(|_| "时间线不可用")?;
                    if timeline.anchor() != view.anchor() {
                        return Err("时间线已更新，请重试".into());
                    }
                    timeline
                        .conversation_only(who)
                        .map_err(|_| "无法读取对话")?
                };
                let docs = search::local(who, &opts, view.records(), &history, 0);
                (hits, message) = self
                    .search(search::Search {
                        actor: who,
                        opts,
                        docs,
                        query,
                        tail: Vec::new(),
                        index,
                        interactive: true,
                    })
                    .await?;
                self.note(who, message.clone());
            }
        }
        let (opts, revision) = self.options();
        if changed {
            if opts.vector == 0 || opts.enabled == 0 {
                self.encoder.unload().await;
            }
            if opts.rerank == 0 || opts.enabled == 0 {
                self.reranker.unload().await;
            }
        }
        let status = self
            .status
            .lock()
            .map_err(|_| store::ERROR)?
            .get(&who)
            .cloned()
            .unwrap_or_else(|| "等待检索 · 支持本机 Qwen3 0.6B / 1024 维".into());
        let mut records = view
            .records()
            .iter()
            .filter(|r| r.kind == MemoryKind::Fact)
            .cloned()
            .collect::<Vec<_>>();
        records.sort_by_key(|r| {
            (
                r.state != MemoryState::Active,
                r.state == MemoryState::Deleted,
                !r.protected,
                std::cmp::Reverse(r.priority),
            )
        });
        let categories = [
            (MemoryIsland::Relationship, "彼此关系"),
            (MemoryIsland::Opinion, "看法"),
            (MemoryIsland::Preferences, "偏好"),
            (MemoryIsland::CommitmentsConflicts, "承诺与分歧"),
            (MemoryIsland::Language, "语言与称呼"),
        ]
        .into_iter()
        .map(|(kind, title)| Category {
            kind,
            title: title.into(),
            record: view
                .records()
                .iter()
                .find(|m| m.kind == MemoryKind::Island(kind) && m.state != MemoryState::Deleted)
                .cloned(),
        })
        .collect();
        // The reminder service acknowledges a command before publishing its
        // watch snapshot. Queue an ordered read to reflect the acknowledged edit.
        let alarms = api.reminders.list(who).await.map_err(|_| "无法读取提醒")?;
        let alarm_state = api.reminders.snapshot();
        let reminders = alarms
            .iter()
            .filter(|m| m.character == who && m.active)
            .map(|m| Alarm {
                id: m.id.0,
                number: m.number,
                body: m.text.clone(),
                due: format!("{} · {}", m.due_local, m.zone.as_str()),
            })
            .collect();
        Ok((
            Book {
                counts: store::counts(&self.path, who, view.anchor().branch_id, &records)
                    .map_err(|_| store::ERROR)?,
                categories,
                reminders,
                scheduled: alarm_state.enabled,
                who,
                revision,
                stamp: stamp(&view)?,
                options: opts
                    .rows()
                    .into_iter()
                    .filter(|row| !self.trial || row.key != "archive")
                    .collect(),
                hits,
                records,
                status,
                profiles: store::profiles(&self.path)?,
            },
            message,
        ))
    }
}
