use super::*;
use std::sync::Weak;

#[derive(Clone)]
pub(crate) struct Trace {
    owner: Weak<Hub>,
    id: String,
}
impl PartialEq for Trace {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.owner.ptr_eq(&other.owner)
    }
}
impl Trace {
    pub(crate) fn phase(&self, status: &str, description: Option<&str>) {
        if let Some(owner) = self.owner.upgrade() {
            let mut desk = owner.lock();
            if desk.lens.id == self.id {
                desk.lens.phase = status.to_string();
                desk.lens.elapsed = epoch_ms().saturating_sub(desk.lens.received);
                if let Some(body) = description {
                    desk.lens.description =
                        body.chars().filter(|c| !c.is_control()).take(500).collect();
                }
            }
        }
    }
}
impl Desk {
    fn watching(&self, owner: CharacterId) -> bool {
        self.snapshot.options.camera
            && self.snapshot.controls
            && self.snapshot.scene.actor == Some(owner)
            && self
                .subscription
                .is_some_and(|s| s.elapsed() <= Duration::from_secs(6))
    }

    fn received(&mut self, owner: CharacterId, mut lens: Lens) -> String {
        lens.id = Uuid::new_v4().to_string();
        lens.actor = owner.to_string();
        lens.received = epoch_ms();
        self.lens = lens;
        self.lens.id.clone()
    }
}

impl Hub {
    pub(super) fn observe(self: &Arc<Self>, last: &str, subscribe: bool) -> Reply {
        let mut d = self.lock();
        if !subscribe || !d.snapshot.options.camera {
            d.subscription = None;
            d.lens = Lens::default();
            return Reply::ok("诊断帧已清空。");
        }
        let weak = Arc::downgrade(self);
        if d.subscription.is_none() {
            d.preview_epoch = d.preview_epoch.wrapping_add(1);
            let epoch = d.preview_epoch;
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    let Some(hub) = weak.upgrade() else { break };
                    let mut d = hub.lock();
                    if d.preview_epoch != epoch {
                        break;
                    }
                    if d.subscription
                        .is_none_or(|at| at.elapsed() > Duration::from_secs(6))
                    {
                        d.lens = Lens::default();
                        d.subscription = None;
                        break;
                    }
                }
            });
        }
        d.subscription = Some(Instant::now());
        let mut lens = d.lens.clone();
        if lens.id == last {
            lens.frame = None
        }
        Reply {
            camera: Some(lens),
            ..Reply::ok("")
        }
    }
    pub(crate) fn record(
        self: &Arc<Self>,
        req: &Value,
        valid: &[Arc<str>],
        size: (u32, u32),
        route: &str,
    ) -> Option<Trace> {
        let mut d = self.lock();
        let owner = req["character"].as_str().and_then(CharacterId::native)?;
        if !d.watching(owner) {
            return None;
        }
        let supplied = req["context"]["image_base64_list"]
            .as_array()
            .map_or(0, Vec::len);
        let id = d.received(
            owner,
            Lens {
                frame: valid.last().cloned(),
                height: size.1,
                width: size.0,
                count: valid.len(),
                total: supplied.max(valid.len()),
                label: match req["type"].as_str() {
                    Some("camera_snapshot_result") => "按需拍摄",
                    _ if supplied == 0 => "按需拍摄",
                    _ => "对话附图",
                }
                .into(),
                result_kind: route.into(),
                phase: if valid.is_empty() {
                    "没有有效画面"
                } else {
                    "已收到游戏画面"
                }
                .into(),
                ..Default::default()
            },
        );
        Some(Trace {
            owner: Arc::downgrade(self),
            id,
        })
    }

    pub(super) async fn identify(&self, image: String, who: CharacterId) -> Reply {
        let Ok(_permit) = self.charging.try_lock() else {
            return Reply::err("已经有一项识别或对话请求。");
        };
        let Some((frame, (width, height))) = crate::game_link::verified_image(&image) else {
            return Reply::err("预览帧无效、过大或已失效。");
        };
        let (id, session, epoch, revision, chat, route, detail) = {
            let mut d = self.lock();
            if !d.watching(who) || d.player.is_none() || matches!(d.route, NativeVision::Off) {
                return Reply::err("角色或相机状态已变化，本次不发送。");
            }
            let direct = d.snapshot.options.direct;
            let route = if direct {
                NativeVision::Dialogue
            } else {
                d.route.clone()
            };
            // Record the verified bytes before awaiting the provider. A transport
            // failure is distinct from a frame that never reached this process.
            let id = d.received(
                who,
                Lens {
                    frame: Some(frame.clone()),
                    width,
                    height,
                    count: 1,
                    total: 1,
                    label: "单次识别".into(),
                    result_kind: if direct {
                        "对话模型直读"
                    } else {
                        "Gemini 描述"
                    }
                    .into(),
                    phase: "后端已收到，正在识别".into(),
                    ..Default::default()
                },
            );
            (
                id,
                d.player.as_ref().unwrap().session,
                d.preview_epoch,
                d.revision,
                d.chat.clone(),
                route,
                d.snapshot.options.vision_detail,
            )
        };
        let result = route.test_once(&chat, &frame, detail).await;
        let mut d = self.lock();
        if !d.owner(session)
            || !d.watching(who)
            || d.preview_epoch != epoch
            || d.revision != revision
            || d.lens.id != id
        {
            return Reply::err("画面或场景已切换，未保留本次结果。");
        }
        d.lens.elapsed = epoch_ms().saturating_sub(d.lens.received);
        match result {
            Ok(text) => {
                d.lens.phase = "单帧识别完成".into();
                d.lens.description = text.clone();
                d.note("已完成单帧识别 · 未写入对话");
                Reply::ok(text)
            }
            Err(error) => {
                use crate::generation::GenerationError;
                let reason = match error {
                    GenerationError::Http(code) => format!("识图请求失败（HTTP {code}）"),
                    GenerationError::Transport(_) => "识图服务连接失败或超时".into(),
                    _ => "识图服务不可用或未返回有效描述".into(),
                };
                d.lens.phase = reason.clone();
                d.note("单帧识别失败，未重试");
                Reply::err(format!(
                    "{reason}。请检查所选模型的图像能力和连接，未自动重试。"
                ))
            }
        }
    }
}
