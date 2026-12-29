//! The camera has separate local and server streams. Following and taking a
//! still only change the Native shared-memory command, never the conversation.
use super::{
    present::{clock, notice},
    preview::{Capture, Preview},
    view::Studio,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use neuromita::{
    character::CharacterId,
    panel::model::{Lens, Query, epoch_ms, label},
};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use std::io::Cursor;

pub fn decode(bytes: &[u8]) -> Option<(Image, u32, u32)> {
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let (width, height) = (image.width(), image.height());
    // Keep the original encoded still for explicit identification. Avoid
    // uploading the entire decoded bitmap to the GPU for a small preview.
    let scaled = if width > 1280 || height > 1536 {
        image.thumbnail(1280, 1536)
    } else {
        image
    }
    .to_rgb8();
    let buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
        scaled.as_raw(),
        scaled.width(),
        scaled.height(),
    );
    Some((Image::from_rgb8(buf), width, height))
}

#[derive(Default)]
pub struct Camera {
    map: Option<Preview>,
    owner: Option<(CharacterId, u32)>,
    retry: u64,
    next: u64,
    wait: Option<(u32, u64)>,
    // Keep the encoded bytes paired with the displayed pixels. Confirmation
    // freezes this exact frame, even if Unity has already advanced.
    displayed: Option<Capture>,
    manual: String,
    server: String,
    pub last: String,
    pub generation: u64,
}

impl Camera {
    fn describe(&self, ui: &Studio) {
        let text = match (self.manual.is_empty(), self.server.is_empty()) {
            (false, false) => format!("{}\n{}", self.manual, self.server),
            (false, true) => self.manual.clone(),
            (true, false) => self.server.clone(),
            (true, true) => {
                "点击「单次识别」定格当前画面，确认后发送。也可以在游戏对话中输入「/看图 你眼前有什么？」。".into()
            }
        };
        ui.set_camera_text(text.into());
    }
    fn clear_local(&mut self, ui: &Studio) {
        self.wait = None;
        self.displayed = None;
        self.manual.clear();
        ui.set_local_image(false);
        ui.set_local_photo(Image::default());
        ui.set_local_tag("等待镜头".into());
        ui.set_local_info("本地跟随 · 不调用模型".into());
        ui.set_waiting(false);
        ui.set_frozen(false);
        ui.set_saved(false);
        ui.set_confirm_photo(false);
    }
    pub fn clear(&mut self, ui: &Studio) {
        self.map = None;
        self.owner = None;
        self.generation = self.generation.wrapping_add(1);
        self.clear_local(ui);
        ui.set_previewing(false);
        self.show_server(ui, Lens::default(), None);
    }
    fn display(&mut self, ui: &Studio, frame: Capture, manual: bool) {
        let Some((picture, w, h)) = decode(&frame.data) else {
            if manual {
                notice(ui, "游戏返回的本地画面不完整，请继续跟随。", true)
            }
            return;
        };
        ui.set_local_photo(picture);
        ui.set_local_image(true);
        ui.set_local_tag(if manual { "已定格" } else { "跟随中" }.into());
        ui.set_local_info(
            format!(
                "{}  ·  {w} × {h}  ·  {}",
                label(frame.actor),
                clock(frame.stamp)
            )
            .into(),
        );
        self.displayed = Some(frame);
        if manual {
            ui.set_frozen(true);
            notice(ui, "已定格在本机内存，尚未发送给模型。", false);
        }
    }
    pub fn tick(&mut self, ui: &Studio, now: u64, actor: CharacterId) {
        if self.map.is_none() && now >= self.retry {
            match Preview::open(now) {
                Ok(m) => self.map = Some(m),
                Err(msg) => {
                    self.retry = now + 3500;
                    notice(ui, msg, true);
                }
            }
        }
        let current = self
            .map
            .as_mut()
            .and_then(|map| map.live(now))
            .filter(|p| p.0 == actor);
        if self.owner != current {
            self.owner = current;
            self.generation = self.generation.wrapping_add(1);
            self.clear_local(ui);
            self.describe(ui);
            self.next = 0;
        }
        ui.set_previewing(current.is_some());
        let Some(key) = current else { return };
        let Some(map) = self.map.as_mut() else { return };
        if self
            .wait
            .is_some_and(|(_, at)| now.saturating_sub(at) > 4300)
        {
            self.wait = None;
            ui.set_waiting(false);
            notice(ui, "未等到对应的拍照帧，已恢复本地跟随。", true)
        }
        if ui.get_frozen() {
            return;
        }
        if self.wait.is_none() && now >= self.next {
            map.request();
            self.next = now + 1250;
        }
        let Some(frame) = map.read(now) else { return };
        if (frame.actor, frame.epoch) != key {
            return;
        }
        let manual = if let Some((id, _)) = self.wait {
            if frame.request != id {
                return;
            }
            self.wait = None;
            ui.set_waiting(false);
            true
        } else {
            false
        };
        self.display(ui, frame, manual);
    }
    pub fn control(&mut self, ui: &Studio, action: &str, actor: CharacterId) -> Option<Query> {
        let now = epoch_ms();
        let live = self.map.as_mut().and_then(|m| m.live(now));
        if live != self.owner || !live.is_some_and(|p| p.0 == actor) {
            self.clear(ui);
            notice(ui, "当前角色镜头未就绪，未发送图片。", true);
            return None;
        }
        match action {
            "capture" => {
                self.clear_local(ui);
                self.describe(ui);
                let id = self.map.as_mut()?.request();
                self.wait = Some((id, now));
                ui.set_waiting(true);
                ui.set_local_tag("拍摄中".into());
            }
            "save" if ui.get_frozen() && !ui.get_saved() => {
                let frame = self.displayed.as_ref()?;
                if live != Some((frame.actor, frame.epoch)) {
                    return None;
                }
                match super::album::save(frame) {
                    Ok(()) => {
                        ui.set_saved(true);
                        notice(ui, "已保存到本机 Photos 文件夹。", false)
                    }
                    Err(e) => notice(ui, e, true),
                }
            }
            "follow" => {
                self.clear_local(ui);
                self.describe(ui);
                self.next = 0;
            }
            "cancel" => ui.set_confirm_photo(false),
            "ask" if self.wait.is_none() && self.displayed.is_some() => {
                ui.set_frozen(true);
                ui.set_local_tag("已定格".into());
                ui.set_confirm_photo(true);
            }
            "send" if ui.get_confirm_photo() => {
                ui.set_confirm_photo(false);
                let still = self.displayed.as_ref()?;
                if live != Some((still.actor, still.epoch)) {
                    return None;
                }
                if still.data.len() > 2 * 1024 * 1024 {
                    notice(ui, "这张预览超过 2 MB，本次没有发送。", true);
                    return None;
                }
                return Some(Query::Identify {
                    image: STANDARD.encode(&still.data),
                    who: actor,
                });
            }
            _ => {}
        }
        None
    }
    pub fn identified(&mut self, ui: &Studio, ok: bool, text: &str) {
        self.manual = if ok {
            String::new()
        } else {
            format!("单帧识别  ·  {text}")
        };
        self.describe(ui);
        notice(
            ui,
            if ok {
                "单帧识别已完成，未写入对话。"
            } else {
                "单帧识别未完成，请查看识别记录。"
            },
            !ok,
        );
    }
    pub fn show_server(&mut self, ui: &Studio, mut lens: Lens, actor: Option<CharacterId>) {
        if actor.is_none() || CharacterId::parse(&lens.actor) != actor {
            lens = Lens::default()
        }
        if lens.id.is_empty() || lens.id != self.last {
            self.last = lens.id.clone();
            let picture = lens
                .frame
                .as_deref()
                .map(|s| s.split_once(";base64,").map_or(s, |(_, d)| d))
                .and_then(|data| STANDARD.decode(data).ok())
                .and_then(|bytes| decode(&bytes));
            ui.set_server_image(picture.is_some());
            ui.set_server_photo(picture.map(|t| t.0).unwrap_or_default());
        }
        if lens.id.is_empty() {
            ui.set_server_tag("等待发送".into());
            ui.set_server_info("单次识别或游戏对话附图后更新".into());
            self.server.clear();
        } else {
            ui.set_server_tag(lens.label.into());
            ui.set_server_info(
                format!(
                    "{} × {}  ·  {} / {} 帧  ·  {}",
                    lens.width,
                    lens.height,
                    lens.count,
                    lens.total,
                    clock(lens.received)
                )
                .into(),
            );
            self.server = format!(
                "{}  ·  {}  ·  {} ms",
                lens.result_kind, lens.phase, lens.elapsed
            );
            if !lens.description.is_empty() {
                self.server.push_str(&format!("\n{}", lens.description))
            }
        }
        self.describe(ui)
    }
}
