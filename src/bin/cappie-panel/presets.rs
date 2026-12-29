//! Local editor. Reading a preset only gives Slint its public fields. The eye
//! button is the single path that places a saved key into the secret field.
use super::view::{PresetMeta, PresetRow, Studio};
use neuromita::panel::presets::{Book, Card, Fields, TEMPLATES, UseFor};
use slint::{ModelRc, VecModel};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use uuid::Uuid;

type Detection = Result<&'static str, String>;

#[derive(Default)]
pub struct Editor {
    book: Option<Book>,
    selected: String,
    previous: Option<String>,
    touched: bool,
    hide_at: Option<Instant>,
    checking: Option<Receiver<Detection>>,
}

fn hint(ui: &Studio, text: &str, failed: bool) {
    ui.set_api_hint(text.into());
    ui.set_api_failed(failed);
}

fn fields(ui: &Studio) -> Fields {
    Fields {
        name: ui.get_api_name().to_string(),
        url: ui.get_api_address().to_string(),
        model: ui.get_api_model().to_string(),
    }
}

fn active(card: &Card) -> bool {
    card.chat || card.camera
}

fn list(ui: &Studio, cards: &[Card]) {
    let filter = ui.get_api_filter().trim().to_lowercase();
    let rows = cards
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            [
                c.fields.name.as_str(),
                c.fields.model.as_str(),
                TEMPLATES[c.kind].label,
            ]
            .iter()
            .any(|v| v.to_lowercase().contains(&filter))
        })
        .map(|(i, c)| PresetRow {
            index: i as i32,
            name: c.fields.name.as_str().into(),
            model: c.fields.model.as_str().into(),
            tag: match (c.chat, c.camera) {
                (true, true) => "对话 · 识图",
                (true, false) => "对话",
                (false, true) => "识图",
                _ => "",
            }
            .into(),
            kind: c.kind as i32,
        })
        .collect::<Vec<_>>();
    ui.set_api_entries(ModelRc::new(VecModel::from(rows)));
}

impl Editor {
    pub fn open(&mut self, ui: &Studio) {
        if ui.get_api_dirty() || ui.get_api_working() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if let Some(root) = exe.parent() {
            self.load(ui, root);
        }
    }
    pub fn load(&mut self, ui: &Studio, root: &Path) {
        ui.set_api_templates(ModelRc::new(VecModel::from(
            TEMPLATES.iter().map(|t| t.label.into()).collect::<Vec<_>>(),
        )));
        ui.set_api_filter("".into());
        self.previous = None;
        let opened = Book::open(root);
        let error = opened.as_ref().err().cloned();
        self.book = opened.ok();
        ui.set_api_available(self.book.is_some());
        self.select(ui, None);
        if let Some(msg) = error {
            hint(ui, &msg, true);
        }
    }
    pub fn hide(&mut self, ui: &Studio) {
        self.hide_at = None;
        ui.set_api_reveal(false);
        if !self.touched {
            ui.set_api_secret("".into());
        }
    }
    pub fn leave(&mut self, ui: &Studio) {
        self.hide(ui);
        ui.set_api_confirmed(false);
        if !ui.get_api_dirty() && !ui.get_api_working() {
            self.book = None;
        }
    }
    fn select(&mut self, ui: &Studio, id: Option<&str>) {
        let cards = self.book.as_ref().map(Book::cards).unwrap_or_default();
        let item = if let Some(id) = id {
            cards.iter().position(|r| r.id == id)
        } else {
            cards
                .iter()
                .position(|c| c.chat)
                .or_else(|| (!cards.is_empty()).then_some(0))
        };
        let card = item.map(|i| &cards[i]);
        let data = card.map(|c| c.fields.clone()).unwrap_or_default();
        self.selected = card.map(|c| c.id.clone()).unwrap_or_default();
        self.touched = false;
        self.hide(ui);
        ui.set_api_confirmed(false);
        ui.set_api_dirty(false);
        ui.set_api_name(data.name.into());
        ui.set_api_address(data.url.into());
        ui.set_api_model(data.model.into());
        ui.set_api_active(item.map_or(-1, |i| i as i32));
        ui.set_api_kind(card.map_or(0, |c| c.kind as i32));
        ui.set_api_meta(card.map_or_else(
            || PresetMeta {
                title: "新建预设".into(),
                ..Default::default()
            },
            |c| PresetMeta {
                title: c.fields.name.as_str().into(),
                chat: c.chat,
                camera: c.camera,
                has_key: c.has_key,
                can_see: c.can_see,
                original: c.imported,
                modified: c.modified,
                can_remove: c.modified && (c.imported || !active(c)),
            },
        ));
        list(ui, &cards);
        hint(
            ui,
            if card.is_some_and(|c| c.imported && !c.modified) {
                "来自原版。修改只保存在本机，不改动原文件。"
            } else {
                "密钥由当前 Windows 用户加密保存。"
            },
            false,
        );
    }
    fn edit(&mut self, ui: &Studio, code: &str) {
        if code == "key" {
            self.touched = true;
        }
        if code == "address" {
            self.touched = false;
            self.hide(ui);
        }
        let mut meta = ui.get_api_meta();
        let original = self
            .book
            .as_ref()
            .and_then(|b| b.cards().into_iter().find(|c| c.id == self.selected));
        let current = fields(ui);
        let same = original
            .as_ref()
            .is_some_and(|v| v.fields.url == current.url);
        meta.has_key = !self.touched && same && original.as_ref().is_some_and(|v| v.has_key);
        ui.set_api_meta(meta);
        let dirty = self.touched
            || original
                .as_ref()
                .map(|v| &v.fields)
                .cloned()
                .unwrap_or_default()
                != current;
        ui.set_api_dirty(dirty);
        if !same && original.as_ref().is_some_and(|v| v.has_key) && !self.touched {
            hint(ui, "地址已修改，请为新地址重新输入密钥。", false);
        } else {
            hint(
                ui,
                if dirty {
                    "修改尚未保存。"
                } else {
                    "原文件保持不变。"
                },
                false,
            );
        }
    }
    pub fn tick(&mut self, ui: &Studio) {
        if self
            .hide_at
            .is_some_and(|t| Instant::now() >= t || !focused())
        {
            self.hide(ui);
        }
        let Some(rx) = &self.checking else { return };
        let result = match rx.try_recv() {
            Ok(res) => res,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("检测已中断。".into()),
        };
        self.checking = None;
        ui.set_api_working(false);
        match result {
            Ok(msg) => hint(ui, msg, false),
            Err(msg) => hint(ui, &msg, true),
        }
    }
    pub fn complete(ui: &Studio, applied: bool, message: &str) {
        ui.set_api_working(false);
        if applied {
            hint(ui, "已保存并应用，下条对话开始生效。", false);
        } else {
            hint(ui, &format!("已保存，尚未应用。{message}"), true);
        }
    }
    pub fn action(&mut self, ui: &Studio, code: &str, index: i32) -> Option<Uuid> {
        match self.perform(ui, code, index) {
            Ok(revision) => revision,
            Err(msg) => {
                hint(ui, &msg, true);
                None
            }
        }
    }
    fn perform(&mut self, ui: &Studio, code: &str, index: i32) -> Result<Option<Uuid>, String> {
        if code == "mask" {
            self.hide(ui);
            return Ok(None);
        }
        if ui.get_api_working() && code != "filter" {
            return Ok(None);
        }
        if ui.get_api_dirty() && matches!(code, "select" | "new" | "chat" | "camera" | "remove") {
            return Err("请先保存或取消正在编辑的预设。".into());
        }
        let confirmed = ui.get_api_confirmed();
        if code != "filter" {
            ui.set_api_confirmed(false);
        }
        let book = self.book.as_mut().ok_or("请检查同目录的 Cappie.json。")?;
        let id = self.selected.clone();
        let key = ui.get_api_secret();
        let input = self.touched.then(|| key.as_str().trim());
        match code {
            "edit" | "key" | "address" => self.edit(ui, code),
            "filter" => list(ui, &book.cards()),
            "select" => {
                let cards = book.cards();
                let Some(card) = cards.get(index as usize) else {
                    return Ok(None);
                };
                self.previous = None;
                self.select(ui, Some(&card.id));
            }
            "new" => {
                if !id.is_empty() {
                    self.previous = Some(id);
                }
                ui.set_api_filter("".into());
                self.select(ui, Some(""));
            }
            "cancel" => {
                let target = if id.is_empty() {
                    self.previous.take()
                } else {
                    Some(id)
                };
                self.select(ui, target.as_deref());
            }
            "template" => {
                let Some(template) = TEMPLATES.get(index as usize) else {
                    return Ok(None);
                };
                ui.set_api_kind(index);
                if !template.url.is_empty() && ui.get_api_address().as_str() != template.url {
                    ui.set_api_address(template.url.into());
                    self.edit(ui, "address");
                }
            }
            "eye" => {
                if ui.get_api_reveal() {
                    self.hide(ui);
                } else {
                    if !self.touched
                        && ui.get_api_meta().has_key
                        && let Some(k) = book.secret(&id)
                    {
                        ui.set_api_secret(k.expose().into());
                    }
                    ui.set_api_reveal(true);
                    self.hide_at = Some(Instant::now() + Duration::from_secs(20));
                }
            }
            "probe" => {
                let probe = book.probe(&id, &fields(ui), input)?;
                self.hide(ui);
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("preset-check".into())
                    .spawn(move || {
                        let result = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|_| "无法初始化本机检测。".to_owned())
                            .and_then(|runtime| runtime.block_on(probe.check()));
                        let _ = tx.send(result);
                    })
                    .map_err(|_| "无法启动检测。")?;
                self.checking = Some(rx);
                ui.set_api_working(true);
                hint(ui, "正在获取模型列表…", false);
            }
            "save" | "chat" | "camera" | "remove" => {
                if ui.get_busy() || ui.get_service_busy() {
                    return Err("请等当前操作完成再保存。".into());
                }
                let selected = match code {
                    "save" => book.save(&id, fields(ui), input)?,
                    "chat" | "camera" => {
                        book.activate(
                            &id,
                            if code == "chat" {
                                UseFor::Chat
                            } else {
                                UseFor::Camera
                            },
                        )?;
                        id
                    }
                    _ if !confirmed => {
                        ui.set_api_confirmed(true);
                        hint(
                            ui,
                            if ui.get_api_meta().original {
                                "再点一次还原原版预设，清除本机修改。"
                            } else {
                                "再点一次删除这条本机预设。"
                            },
                            false,
                        );
                        return Ok(None);
                    }
                    _ => {
                        book.remove_edit(&id)?;
                        id
                    }
                };
                let cards = book.cards();
                let row = cards.iter().find(|r| r.id == selected);
                let apply = row.is_some_and(active);
                let revision = book.revision();
                self.previous = None;
                ui.set_api_filter("".into());
                self.select(ui, row.map(|r| r.id.as_str()));
                if apply && ui.get_online() {
                    ui.set_api_working(true);
                    hint(ui, "正在应用预设…", false);
                    return Ok(Some(revision));
                }
                hint(
                    ui,
                    if apply {
                        "已保存。后端启动时生效。"
                    } else if code == "remove" && row.is_none() {
                        "已删除本机预设。"
                    } else if code == "remove" {
                        "已还原原版预设。"
                    } else {
                        "已保存。选中「用于对话」或「用于识图」后生效。"
                    },
                    false,
                );
            }
            _ => {}
        }
        Ok(None)
    }
}

fn focused() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    let mut pid = 0;
    // SAFETY: foreground HWND is queried only, and pid points to a local u32.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
    }
    pid == std::process::id()
}
