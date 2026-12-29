use super::*;
use crate::{
    request::{ReplyRequest, RequestOutcome, RequestSource, RequestState},
    timeline::conversation::{ConversationMessage, ConversationSpeaker},
};

pub(crate) fn settings(opt: &Options, revision: Value, voice: bool) -> Value {
    json!({"type":"loaded_settings","body":{"settings_revision":revision,
        "settings":{"GM_ON":false,"MIC_ACTIVE":false,"ASR_INPUT_MODE":"radio","IMAGE_TRANSPORT_MODE":"socket",
        "ENABLE_IMAGE_ANALYSIS":opt.camera,"MITA_CAMERA_ENABLED":opt.camera,
        "MITA_CAMERA_ON_DEMAND":opt.camera&&opt.on_demand,"MITA_CAMERA_CONTINUOUS":opt.camera&&opt.continuous,
        "MITA_CAMERA_USE_FILE_TRANSFER":false,"MITA_CAMERA_FRAMES_TO_SEND":opt.send_frames,
        "MITA_CAMERA_MAX_FRAMES":opt.buffer,"MITA_CAMERA_INTERVAL":opt.interval,"MITA_CAMERA_JPEG_QUALITY":opt.quality,
        "MITA_DIALOGUE_AUTO":opt.game.automatic,"DIALOGUE_AUTO_ROUNDS":opt.game.rounds,
        "DIALOGUE_MAX_CHAIN_TURNS":opt.game.turns,"DIALOGUE_MAX_CONTINUES":opt.game.continues,
        "VOICE_ON":voice},"characters_stats":{}}})
}

impl Hub {
    pub(crate) fn live_settings(&self, revision: Value) -> Value {
        let mut d = self.lock();
        d.revision = d.revision.max(revision.as_u64().unwrap_or(1));
        settings(&d.snapshot.options, json!(d.revision), self.game_voice())
    }
    async fn apply_options(&self, opt: Options) -> Reply {
        let _serial = self.saving.lock().await;
        if let Err(message) = opt.validate() {
            return Reply::err(message);
        }
        if opt.camera && matches!(self.lock().route, NativeVision::Off) {
            return Reply::err("当前以关闭视觉模式启动。请退出游戏后从默认启动器开启视觉。");
        }
        if !opt.direct && opt.camera && matches!(self.lock().route, NativeVision::Dialogue) {
            return Reply::err("当前只加载了 DeepSeek 直读。切到 Gemini 需用默认启动器。");
        }
        let tmp = self
            .path
            .with_file_name(format!("{}.panel.tmp", Uuid::new_v4()));
        let Ok(content) = serde_json::to_vec_pretty(&opt) else {
            return Reply::err("无法编码面板设置。");
        };
        let saved = async {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)
                .await?;
            f.write_all(&content).await?;
            f.sync_all().await?;
            drop(f);
            tokio::fs::rename(&tmp, &self.path).await
        }
        .await;
        if saved.is_err() {
            let _ = tokio::fs::remove_file(tmp).await;
            return Reply::err("无法写入面板设置，已有设置未变。");
        }
        let mut d = self.lock();
        d.snapshot.options = opt;
        d.revision = d.revision.saturating_add(1);
        d.lens = Lens::default();
        if !d.snapshot.options.camera {
            d.subscription = None
        }
        d.note("已保存面板设置");
        if let Some(p) = &d.player
            && p.sender
                .try_send(settings(
                    &d.snapshot.options,
                    json!(d.revision),
                    self.game_voice(),
                ))
                .is_err()
        {
            return Reply::err("已保存。游戏连接暂不可写，重连游戏后应用。");
        }
        Reply::ok(if d.player.is_some() {
            "已保存并发送给游戏。"
        } else {
            "设置已保存，对话参数从下一次请求生效。"
        })
    }
    async fn reload_presets(&self, api: &ApiBindings, revision: Uuid) -> Reply {
        let _guard = self.saving.lock().await;
        let mode = {
            let d = self.lock();
            if d.snapshot.preset_revision.is_none() {
                return Reply::err("当前服务由外部管理，未更改模型。");
            }
            d.snapshot.vision.clone()
        };
        let Some(root) = self
            .path
            .parent()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
        else {
            return Reply::err("找不到安装目录。");
        };
        let result = tokio::task::spawn_blocking(move || {
            let book = presets::Book::open(&root)?;
            if book.revision() != revision {
                return Err("预设已变更，请重新打开设置。".into());
            }
            book.runtime(&mode)
        })
        .await;
        let pair = match result {
            Ok(Ok(p)) => p,
            Ok(Err(msg)) => return Reply::err(msg),
            Err(_) => return Reply::err("无法加载本机预设。"),
        };
        let mut d = self.lock();
        if !api.presets.set_native_service(pair.chat.clone()) {
            return Reply::err("当前后端无法热切换预设，原模型仍在使用。");
        }
        d.snapshot.model = pair.chat.model().into();
        d.snapshot.preset_revision = Some(revision);
        d.chat = pair.chat;
        d.route = pair.vision;
        d.revision = d.revision.saturating_add(1);
        d.lens = Lens::default();
        d.note("已更新 API 预设");
        let mut reply = Reply::ok("预设已生效。");
        drop(d);
        reply.snapshot = self.status(0).snapshot;
        reply
    }
    fn history(api: &ApiBindings, who: CharacterId) -> Reply {
        use crate::timeline::domain::EventKind;
        let Ok(timeline) = api.timeline.lock() else {
            return Reply::err("当前无法打开对话记录。");
        };
        let Ok(messages) = timeline.conversation_only(who) else {
            return Reply::err("当前无法读取此角色的对话记录。");
        };
        drop(timeline);
        let mut rows = messages
            .into_iter()
            .rev()
            .filter_map(|m| {
                let (player, author) = match m.kind {
                    EventKind::PlayerMessage => (true, "我"),
                    EventKind::CharacterMessage
                        if m.speaker.as_deref().and_then(CharacterId::parse) == Some(who) =>
                    {
                        (false, model::label(who))
                    }
                    _ => return None,
                };
                let content = m.content.trim();
                if content.is_empty() || content.contains("data:image/") {
                    return None;
                }
                Some(Turn {
                    actor: Some(who),
                    who: author.into(),
                    player,
                    time: 0,
                    body: content.chars().take(1600).collect(),
                })
            })
            .take(180)
            .collect::<Vec<_>>();
        rows.reverse();
        Reply {
            history: Some(rows),
            ..Reply::ok("")
        }
    }
    fn status(&self, since: u64) -> Reply {
        let d = self.lock();
        let mut out = Reply::ok("");
        if d.snapshot.seq != since || since == 0 {
            let mut snapshot = d.snapshot.clone();
            snapshot.scene.age_ms = d
                .player
                .as_ref()
                .and_then(|p| p.seen)
                .map_or(0, |t| t.elapsed().as_millis() as u64);
            out.snapshot = Some(snapshot);
        }
        out
    }
    // Return the verified identity with the acknowledgement, so a quick click
    // cannot issue the next command against the previous actor.
    async fn synchronize(&self, kind: &str, who: Option<CharacterId>) -> Reply {
        let mut reply = self.player(kind, who, "").await;
        reply.snapshot = self.status(0).snapshot;
        reply
    }
    async fn sandbox(&self, api: &ApiBindings, who: CharacterId, text: String) -> Reply {
        if self.lock().player.is_some() {
            return Reply::err("已连接游戏，请使用游戏对话以保持角色状态同步。");
        }
        if text.starts_with('/') {
            return Reply::err("单独聊天只接收普通文字。游戏指令请在「米塔选择」里使用。");
        }
        let Ok(_guard) = self.charging.try_lock() else {
            return Reply::err("还有一条请求正在处理。");
        };
        let msg = ConversationMessage::new(
            Uuid::new_v4().to_string(),
            ConversationSpeaker::Player,
            json!(text),
            [who],
        );
        let Ok(event) = api.chat.publish_conversation_message(msg) else {
            return Reply::err("无法保存这条消息。");
        };
        self.lock().turn(Some(who), "我", &text, true);
        let Ok(request) = api
            .chat
            .send(ReplyRequest::new(who, event, RequestSource::Presenter))
        else {
            return Reply::err("消息已保存，角色当前无法回应。");
        };
        let Ok(Ok(snapshot)) = tokio::time::timeout(Duration::from_secs(85), request.wait()).await
        else {
            let _ = request.cancel();
            return Reply::err("等待回复超时，已停止等待，没有自动重试。");
        };
        match &snapshot.state {
            RequestState::Finished(
                RequestOutcome::Success(answer)
                | RequestOutcome::VoiceGenerationFailed {
                    response: answer, ..
                },
            ) => {
                self.lock()
                    .turn(Some(who), model::label(who), &answer.text, false);
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                let failed = matches!(
                    &snapshot.state,
                    RequestState::Finished(RequestOutcome::VoiceGenerationFailed { .. })
                );
                let mut reply = Reply::ok(if failed {
                    "已收到文字回复，语音失败。请查看语音设置。"
                } else {
                    "已收到回复。"
                });
                reply.wave = answer
                    .audio
                    .as_ref()
                    .map(|audio| STANDARD.encode(&audio.bytes));
                reply
            }
            _ => Reply::err("模型未返回有效回应。请检查连接和预设。"),
        }
    }
    pub(crate) async fn dispatch(self: &Arc<Self>, packet: Value, api: &ApiBindings) -> Reply {
        if packet["key"].as_str().and_then(|k| Uuid::parse_str(k).ok()) != Some(self.secret) {
            return Reply::err("请通过本目录的面板连接。");
        }
        let Ok(q) = serde_json::from_value::<Query>(packet["query"].clone()) else {
            return Reply::err("面板请求无效。");
        };
        match q {
            Query::Speech { action } => self.speech_action(action).await,
            #[cfg(feature = "sqlite-system")]
            Query::Recall { who, action } => self.recall_action(api, who, action).await,
            Query::Status { since } => self.status(since),
            Query::Target { who } => self.synchronize("target", who).await,
            Query::ReloadPresets { revision } => self.reload_presets(api, revision).await,
            Query::History { who } => Self::history(api, who),
            Query::Sync => self.synchronize("scene", None).await,
            Query::Lens { last, subscribe } => self.observe(&last, subscribe),
            Query::Identify { image, who } => self.identify(image, who).await,
            Query::Options { settings } => self.apply_options(settings).await,
            Query::Submit { who, text } | Query::Sandbox { who, text } => {
                let text = text.trim();
                if text.is_empty() || text.encode_utf16().count() > 1500 || text.contains('\0') {
                    return Reply::err("请输入 1 至 1500 字的内容。");
                }
                if packet["query"]["op"] == "submit" {
                    self.player("submit", Some(who), text).await
                } else {
                    self.sandbox(api, who, text.into()).await
                }
            }
        }
    }
}
