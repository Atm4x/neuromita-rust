use super::{Direct, GameRuntimeContext, Value, cappie};
use crate::character::CharacterId;
use crate::game_context::VisionFocus;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const MAX_ENCODED: usize = (2 * 1024 * 1024usize).div_ceil(3) * 4;

fn valid_size(w: u32, h: u32) -> bool {
    (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 32_000_000
}

// Read only bounded header metadata, never decode pixels or follow EXIF
// references. Native emits baseline JPEG. Accept progressive frames as well.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut tail = bytes.strip_prefix(b"\xff\xd8")?.strip_suffix(b"\xff\xd9")?;
    while !tail.is_empty() {
        tail = tail.strip_prefix(&[0xff])?;
        while tail.first() == Some(&0xff) {
            tail = &tail[1..];
        }
        let (&marker, segment) = tail.split_first()?;
        let len = u16::from_be_bytes(segment.get(..2)?.try_into().ok()?) as usize;
        if len < 2 || len > segment.len() {
            return None;
        }
        if matches!(marker, 0xc0..=0xc2) && len >= 8 {
            let h = u16::from_be_bytes([segment[3], segment[4]]);
            let w = u16::from_be_bytes([segment[5], segment[6]]);
            return Some((u32::from(w), u32::from(h)));
        }
        if marker == 0xda {
            return None;
        }
        tail = &segment[len..];
    }
    None
}

/// Validate a local preview or a single game-supplied image without decoding a path.
pub fn verified_image(frame: &str) -> Option<(Arc<str>, (u32, u32))> {
    let frame = frame.trim();
    let (declared, data) = if let Some(img) = frame.strip_prefix("data:image/") {
        let (kind, raw) = img.split_once(";base64,")?;
        (Some(kind), raw)
    } else {
        (None, frame)
    };
    if !(24..=MAX_ENCODED).contains(&data.len()) {
        return None;
    }
    let bytes = STANDARD.decode(data).ok()?;
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }

    let (format, size) = if let Some(size) = jpeg_size(&bytes) {
        ("jpeg", size)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && bytes.ends_with(b"IEND\xaeB\x60\x82")
        && bytes.len() >= 45
    {
        (
            "png",
            (
                u32::from_be_bytes(bytes[16..20].try_into().ok()?),
                u32::from_be_bytes(bytes[20..24].try_into().ok()?),
            ),
        )
    } else {
        return None;
    };
    if !valid_size(size.0, size.1) || declared.is_some_and(|s| s != format) {
        return None;
    }
    Some((
        Arc::from(format!("data:image/{format};base64,{data}")),
        size,
    ))
}

struct PendingCapture {
    actor: CharacterId,
    started: Instant,
    topics: VisionFocus,
}

#[derive(Default)]
pub(super) struct Camera {
    pub enabled: bool,
    requested: Option<PendingCapture>,
}

impl Camera {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            requested: None,
        }
    }

    pub fn cancel_for(&mut self, actor: Option<CharacterId>) {
        if actor.is_none_or(|a| self.requested.as_ref().is_some_and(|p| p.actor == a)) {
            self.requested = None;
        }
    }

    pub async fn prepare_game(
        &mut self,
        req: &Value,
        runtime: &mut GameRuntimeContext,
        hub: Option<&Arc<crate::panel::Hub>>,
    ) -> Result<Option<Direct>, &'static str> {
        let order = self.prepare(req, runtime, hub)?;
        // The shipped Native20 decoder drops camera_snapshot as an unknown
        // legacy command. Resolve it before committing any placeholder line.
        #[cfg(windows)]
        if let Some(h) = hub
            && order
                .as_ref()
                .is_some_and(|o| o.segment.commands == ["camera_snapshot"])
            && h.uses_native_preview()
        {
            let actor = runtime.native.actor.ok_or("Missing camera owner")?;
            self.cancel_for(Some(actor));
            let Some(revision) = h.native_camera_revision(actor) else {
                return Ok(Some(Direct::explain("游戏镜头与当前角色尚未同步。")));
            };
            let options = h.options();
            let count = if runtime.native.vision_focus.motion {
                options.send_frames.clamp(1, 3) as usize
            } else {
                1
            };
            let series = tokio::task::spawn_blocking(move || {
                let frames = crate::panel::preview::capture_series(actor, count)?;
                let mut valid = Vec::new();
                let mut size = None;
                for bytes in frames {
                    let (image, dimensions) = verified_image(&STANDARD.encode(bytes))?;
                    if *size.get_or_insert(dimensions) != dimensions {
                        return None;
                    }
                    if valid.last() != Some(&image) {
                        valid.push(image);
                    }
                }
                Some((valid, size?))
            })
            .await
            .ok()
            .flatten();
            if h.native_camera_revision(actor) != Some(revision) {
                return Ok(Some(Direct::explain("镜头或设置刚刚变了，这次没发图。")));
            }
            let Some((images, size)) = series else {
                tracing::warn!(%actor, "Native camera unavailable: no matching fresh game preview");
                return Ok(Some(Direct::explain("未收到当前角色的游戏画面。")));
            };
            return Ok(Some(Self::attach(
                req,
                runtime,
                hub,
                options.direct,
                images,
                size,
            )));
        }
        Ok(order)
    }

    fn attach(
        req: &Value,
        runtime: &mut GameRuntimeContext,
        hub: Option<&Arc<crate::panel::Hub>>,
        direct: bool,
        mut valid: Vec<Arc<str>>,
        size: (u32, u32),
    ) -> Direct {
        let path = if direct {
            "对话模型直读"
        } else {
            "Gemini 描述"
        };
        let trace = hub.and_then(|h| h.record(req, &valid, size, path));
        let Some(last) = valid.pop() else {
            tracing::warn!("Native camera frame unavailable or rejected");
            return Direct::explain("本次游戏画面传输失败。");
        };
        tracing::info!(
            encoded_bytes = last.len(),
            count = valid.len() + 1,
            width = size.0,
            height = size.1,
            "Native camera received"
        );
        runtime.native.camera = Some(last);
        runtime.native.preceding_frames = valid;
        runtime.native.direct_camera = direct;
        runtime.native.camera_trace = trace;
        Direct::default()
    }

    pub fn prepare(
        &mut self,
        req: &Value,
        runtime: &mut GameRuntimeContext,
        hub: Option<&Arc<crate::panel::Hub>>,
    ) -> Result<Option<Direct>, &'static str> {
        let context = &req["context"];
        let result = req["type"] == "camera_snapshot_result";
        let actor = runtime.native.actor.ok_or("Missing camera owner")?;
        let text = super::control_input(req).unwrap_or_default();
        let opt = hub
            .map(|h| h.options())
            .unwrap_or_else(|| crate::panel::model::Options {
                camera: self.enabled,
                ..Default::default()
            });
        let pending = self
            .requested
            .as_ref()
            .is_some_and(|p| p.actor == actor && p.started.elapsed() < Duration::from_secs(60));
        let explicit = cappie::wants_camera(text);
        let items = context["image_base64_list"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let source = context["image_source"].as_str().unwrap_or("");
        let head = source.eq_ignore_ascii_case("mita_camera")
            || (source.is_empty() && context["mita_camera"] == true);
        if result {
            if !self.enabled || !opt.camera || !opt.on_demand || !pending {
                return Err("No pending in-game camera request");
            }
            if let Some(request) = self.requested.take() {
                runtime.native.vision_focus = request.topics;
            }
        } else if explicit {
            runtime.native.vision_focus = VisionFocus::from_question(text);
        } else {
            self.cancel_for(Some(actor));
            if let Some(direct) = cappie::direct(text, runtime) {
                return Ok(Some(direct));
            }
            if !opt.continuous
                || !opt.camera
                || !self.enabled
                || !head
                || items.is_empty()
                || text.starts_with('/')
                || cappie::restricted(context)
            {
                return Ok(None);
            }
        }
        // Remove every physical cue before invoking a vision-capable model.
        runtime.capabilities.clear();
        runtime.world.remove("换装选项");
        if !self.enabled || !opt.camera || cappie::restricted(context) {
            return Ok(Some(Direct::explain("当前游戏镜头不可用。")));
        }
        if !result && pending && explicit {
            return Ok(Some(Direct::explain("上一次拍摄仍在等待游戏回传。")));
        }
        runtime.native.vision_detail = opt.vision_detail;
        if result || !items.is_empty() {
            let mut size = (0, 0);
            let mut valid = Vec::new();
            if head && items.len() <= opt.send_frames as usize && items.len() <= 3 {
                for (index, item) in items.iter().enumerate() {
                    if let Some((frame, dimensions)) = item.as_str().and_then(verified_image) {
                        size = dimensions;
                        if valid.last() != Some(&frame) {
                            valid.push(frame);
                        }
                    } else if index + 1 == items.len() {
                        // Never present an older frame as the current view.
                        valid.clear();
                        size = (0, 0);
                    }
                }
            }
            return Ok(Some(Self::attach(
                req, runtime, hub, opt.direct, valid, size,
            )));
        }
        let available = context["camera_ready"] == true
            || context["runtime_rules"].as_str().is_some_and(|r| {
                r.contains("camera_snapshot") && r.contains("camera is available")
            });
        if !opt.on_demand || !available {
            return Ok(Some(Direct::explain("游戏镜头尚未开启。")));
        }
        let mut order = Direct::explain("已请求游戏画面，等待回传。");
        order.segment.commands.push("camera_snapshot".into());
        self.requested = Some(PendingCapture {
            actor,
            started: Instant::now(),
            topics: runtime.native.vision_focus,
        });
        Ok(Some(order))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn vision_topics_follow_only_the_matching_capture() {
        let mut camera = Camera::new(true);
        let req = json!({"type":"answer","character":"Cappie","data":{"message":"/看图 私密备注，我的发型和衣服？"},"context":{"camera_ready":true}});
        let mut scene = cappie::player_scene(&req["context"]);
        camera.prepare(&req, &mut scene, None).unwrap();
        let result = json!({"type":"camera_snapshot_result","character":"Cappie","context":{}});
        let mut next = cappie::player_scene(&result["context"]);
        camera.prepare(&result, &mut next, None).unwrap();
        assert_eq!(
            next.native.vision_focus,
            VisionFocus::from_question("发型、衣服")
        );
        assert!(next.native.vision_focus.face && next.native.vision_focus.outfit);
        assert!(!next.native.vision_focus.hands);
        assert!(camera.prepare(&result, &mut next, None).is_err());
    }

    #[test]
    fn lens_explicit_questions_require_game_camera_and_respect_restrictions() {
        for text in [
            "你现在能看见吗？",
            "我现在是什么表情？",
            "我的发型是什么样的？",
            "画面里有几个人？",
            "我左手拿着什么？",
            "我侧身举的是哪只手？",
            "我背对你时举的是哪只手？",
            "连续看看我的左右手",
            "我闭眼了吗",
            "我的袖口是什么颜色",
            "我换了个位置，你看得见我了吗？",
            "我穿的什么颜色的衣服？",
            "我的头发是什么颜色？",
            "看看我的衣服",
            "我再去调整一下吧，问题有点大。你现在能看见吗？",
            "现在你看得见了吗？",
            "现在看得见吗",
            "能看到画面吗？",
            "你能看到我吗？",
            "你看到什么？",
            "我穿着什么颜色的衣服？",
            "／看图 这是什么？",
        ] {
            assert!(cappie::wants_camera(text), "{text}");
            let req = json!({"type":"answer","character":"Cappie","data":{"message":text},"context":{"camera_ready":true}});
            let mut scene = cappie::player_scene(&req["context"]);
            let mut camera = Camera::new(true);
            let result = camera.prepare(&req, &mut scene, None).unwrap().unwrap();
            assert_eq!(result.segment.commands, ["camera_snapshot"]);
            assert!(
                camera
                    .prepare(&req, &mut scene, None)
                    .unwrap()
                    .unwrap()
                    .segment
                    .commands
                    .is_empty()
            );
        }
        for text in [
            "你还记得我穿了什么吗",
            "如果你看到什么",
            "明天能看见吗？",
            "先别上传，看看我的衣服",
            "我明天穿什么衣服好？",
            "你换上猫咪乐章吧",
            "你现在穿的什么衣服？",
            "先别拍。你现在能看见吗？",
            "别拍，我穿着什么不重要",
            "你能看到我的屏幕吗",
            "你喜欢什么颜色",
            "别看我手里拿着什么",
            "先别拍，我现在是什么表情？",
            "如果我左手拿着什么？",
        ] {
            assert!(!cappie::wants_camera(text), "{text}");
        }
        for ctx in [
            json!({}),
            json!({"camera_ready":true,"sequence_active":true}),
        ] {
            let req = json!({"type":"answer","character":"Cappie","data":{"message":"/看图"},"context":ctx});
            let mut scene = cappie::player_scene(&ctx);
            let order = Camera::new(true)
                .prepare(&req, &mut scene, None)
                .unwrap()
                .unwrap();
            assert!(order.segment.commands.is_empty());
        }
    }
}
