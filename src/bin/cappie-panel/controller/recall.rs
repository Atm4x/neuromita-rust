use super::{App, Job, Query, Studio, notice};
use crate::view::{RecallRow, RecallSetting};
use neuromita::{
    memory::{MemoryPriority as Priority, MemoryState},
    panel::{
        model::epoch_ms,
        recall::{Action, Book, Edit},
    },
};
use slint::{ModelRc, VecModel};

const LEVELS: [Priority; 4] = [
    Priority::Low,
    Priority::Normal,
    Priority::High,
    Priority::Critical,
];
fn list<T: 'static + Clone>(values: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(values.collect::<Vec<_>>()))
}
impl App {
    pub(super) fn clear_book(&mut self, ui: &Studio) {
        self.book = None;
        ui.set_recall_rows(Default::default());
        ui.set_recall_hits(Default::default());
        ui.set_recall_options(Default::default());
        ui.set_recall_categories(Default::default());
        ui.set_recall_alarms(Default::default());
        ui.set_recall_category(-1);
        ui.set_category_text("".into());
        ui.set_alarm_text("".into());
        ui.set_recall_profiles(Default::default());
        ui.set_recall_text("".into());
        ui.set_recall_query("".into());
        ui.set_recall_status("等待本机后端".into());
        ui.set_recall_edit(-1);
    }
    pub(super) fn show_book(&mut self, ui: &Studio, book: Book, write: bool) {
        ui.set_recall_status(book.status.as_str().into());
        if write || self.book.as_ref().is_none_or(|b| b.stamp != book.stamp) {
            ui.set_recall_category(-1);
            ui.set_category_text("".into());
            ui.set_recall_edit(-1);
            ui.set_recall_text("".into());
            ui.set_recall_priority(1);
        }
        ui.set_recall_profiles(list(book.profiles.iter().map(|s| s.as_str().into())));
        ui.set_recall_options(list(book.options.iter().map(|s| RecallSetting {
            title: s.title.as_str().into(),
            hint: s.hint.as_str().into(),
            display: s.display.as_str().into(),
            on: s.on,
            minus: s.minus,
            plus: s.plus,
        })));
        ui.set_recall_hits(list(book.hits.iter().map(|h| RecallRow {
            title: format!("{}    ·    {}    ·    {:.3}", h.source, h.methods, h.score).into(),
            body: h.text.as_str().into(),
            ..Default::default()
        })));
        let now = epoch_ms();
        ui.set_alarm_enabled(book.scheduled);
        ui.set_recall_alarms(list(book.reminders.iter().map(|a| RecallRow {
            title: a.due.as_str().into(),
            body: a.body.as_str().into(),
            ..Default::default()
        })));
        ui.set_recall_categories(list(book.categories.iter().map(|c| {
            RecallRow {
                title: c.title.as_str().into(),
                body: c
                    .record
                    .as_ref()
                    .map(|m| m.content.as_str())
                    .unwrap_or_default()
                    .into(),
                active: c.record.as_ref().is_none_or(|m| m.available_at(now)),
                locked: c.record.as_ref().is_some_and(|m| m.protected),
                ..Default::default()
            }
        })));
        ui.set_recall_rows(list(book.records.iter().map(|m| {
            let level = match m.priority {
                Priority::Low => "低",
                Priority::Normal => "普通",
                Priority::High => "高",
                Priority::Critical => "关键",
            };
            let status = match m.state {
                MemoryState::Deleted => "已移除".into(),
                MemoryState::Forgotten => "已遗忘".into(),
                _ if m.protected => "受保护".into(),
                _ => match m.expires_at_unix_ms {
                    None => "永久".into(),
                    Some(ms) if ms <= now => "已到期".into(),
                    Some(ms) => format!("剩余 {} 天", (ms - now).div_ceil(86_400_000)),
                },
            };
            RecallRow {
                title: format!(
                    "{level}   ·   {status}   ·   命中 {} 次",
                    book.counts.get(&m.id).copied().unwrap_or_default()
                )
                .into(),
                body: m.content.as_str().into(),
                active: m.available_at(now),
                deleted: m.state == MemoryState::Deleted,
                locked: m.protected,
                dated: m.expires_at_unix_ms.is_some(),
            }
        })));
        self.book = Some(book);
    }
    pub(super) fn recall(&mut self, ui: &Studio, code: &str, index: i32, delta: i32) {
        if !ui.get_online() || ui.get_busy() {
            return;
        }
        let who = self.actor();
        let book = self.book.as_ref().filter(|b| b.who == who);
        let action = if code == "open" || book.is_none() {
            Action::Open
        } else if let Some(book) = book {
            let revision = book.revision;
            let i = index as usize;
            match code {
                "alarm-toggle" => Action::Reminders {
                    enabled: !book.scheduled,
                },
                "schedule" => {
                    let Ok(minutes) = ui.get_alarm_delay().trim().parse() else {
                        notice(ui, "请输入有效分钟数", true);
                        return;
                    };
                    Action::Schedule {
                        text: ui.get_alarm_text().to_string(),
                        minutes,
                    }
                }
                "cancel" => {
                    let Some(a) = book.reminders.get(i) else {
                        return;
                    };
                    Action::Cancel {
                        number: a.number,
                        id: a.id,
                    }
                }
                "category" | "keep" | "hide" => {
                    let Some(cat) = book.categories.get(i) else {
                        return;
                    };
                    let change = match code {
                        "category" => {
                            ui.set_recall_category(index);
                            ui.set_category_text(
                                cat.record
                                    .as_ref()
                                    .map(|m| m.content.as_str())
                                    .unwrap_or_default()
                                    .into(),
                            );
                            return;
                        }
                        "keep" => Edit::Island {
                            island: cat.kind,
                            text: ui.get_category_text().to_string(),
                        },
                        _ => {
                            let Some(record) = &cat.record else { return };
                            if record.available_at(epoch_ms()) {
                                Edit::Forget { id: record.id }
                            } else {
                                Edit::Restore { id: record.id }
                            }
                        }
                    };
                    Action::Edit {
                        stamp: book.stamp.clone(),
                        change,
                    }
                }
                "merge" => {
                    let Some(first) = book.records.get(ui.get_recall_edit() as usize) else {
                        return;
                    };
                    let Some(second) = book.records.get(i) else {
                        return;
                    };
                    Action::Edit {
                        stamp: book.stamp.clone(),
                        change: Edit::Merge {
                            target: first.id,
                            source: second.id,
                        },
                    }
                }
                "search" => Action::Search {
                    text: ui.get_recall_query().to_string(),
                },
                "warm" => Action::Warm,
                "index" => Action::Index,
                "unload" => Action::Unload,
                "adjust" => {
                    let Some(opt) = book.options.get(i) else {
                        return;
                    };
                    Action::Adjust {
                        revision,
                        key: opt.key.clone(),
                        delta,
                    }
                }
                "original" => Action::Original { revision },
                "save" => Action::Save {
                    revision,
                    name: ui.get_recall_preset().to_string(),
                },
                "load" => {
                    let Some(name) = book.profiles.get(i) else {
                        return;
                    };
                    Action::Load {
                        revision,
                        name: name.clone(),
                    }
                }
                _ => {
                    let stamp = book.stamp.clone();
                    let change = if code == "write" {
                        let Some(&priority) = LEVELS.get(delta as usize) else {
                            return;
                        };
                        let text = ui.get_recall_text().to_string();
                        if index < 0 {
                            Edit::Add { text, priority }
                        } else {
                            let Some(m) = book.records.get(i) else { return };
                            Edit::Update {
                                id: m.id,
                                text,
                                priority,
                            }
                        }
                    } else {
                        let Some(m) = book.records.get(i) else { return };
                        let id = m.id;
                        match code {
                            "edit" => {
                                ui.set_recall_edit(index);
                                ui.set_recall_text(m.content.as_str().into());
                                ui.set_recall_priority(
                                    LEVELS
                                        .iter()
                                        .position(|p| *p == m.priority)
                                        .unwrap_or_default()
                                        as i32,
                                );
                                return;
                            }
                            "protect" => Edit::Protect {
                                id,
                                protected: !m.protected,
                            },
                            "state" if m.available_at(epoch_ms()) => Edit::Forget { id },
                            "state" => Edit::Restore { id },
                            "expiry" => Edit::Expire {
                                id,
                                days: if m.expires_at_unix_ms.is_some() {
                                    0
                                } else {
                                    30
                                },
                            },
                            "remove" => Edit::Delete { id },
                            _ => return,
                        }
                    };
                    Action::Edit { stamp, change }
                }
            }
        } else {
            return;
        };
        ui.set_busy(true);
        ui.set_recall_status("正在处理本机记忆…".into());
        notice(ui, "", false);
        self.dispatch(
            Job::Recall(who, code == "write"),
            Query::Recall { who, action },
        );
    }
}
