//! Desktop speech policy. The editor never receives a key, provider voice
//! identifier, file path or arbitrary endpoint. Speakers are Core characters.
mod engine;
use super::{
    Hub,
    model::{Reply, epoch_ms, label},
};
use crate::{
    character::CharacterId,
    fish_voice::FishVoice,
    settings::Volume,
    voice::{AudioArtifact, VoiceError, VoiceFuture, VoiceOptions, VoicePlan, VoiceProvider},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::process::Child;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    System,
    Local,
    Api,
}
impl Engine {
    pub const ALL: [Self; 3] = [Self::System, Self::Local, Self::Api];
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Windows 朗读",
            Self::Local => "本地 Fish Speech",
            Self::Api => "Fish Audio API",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub revision: Uuid,
    pub game: bool,
    pub chat: bool,
    pub engine: Engine,
    pub volume: u8,
    pub speed: u16,
    pub timeout: u16,
    pub speakers: BTreeMap<CharacterId, CharacterId>,
}
impl Options {
    pub fn binding(&self, actor: CharacterId) -> CharacterId {
        self.speakers.get(&actor).copied().unwrap_or(actor)
    }
    fn voice_options(&self) -> Result<VoiceOptions, VoiceError> {
        Ok(VoiceOptions {
            voice: self.revision.to_string(),
            volume: Volume::new(self.volume).map_err(|_| VoiceError::Unavailable)?,
        })
    }
    fn valid(&self) -> bool {
        !self.revision.is_nil()
            && self.volume <= 100
            && (50..=200).contains(&self.speed)
            && (5..=45).contains(&self.timeout)
    }
}
#[derive(Serialize, Deserialize)]
pub struct View {
    pub options: Options,
    pub speakers: Vec<CharacterId>,
    pub detail: String,
    pub state: String,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Open,
    Change {
        revision: Uuid,
        setting: Setting,
    },
    Preview {
        revision: Uuid,
        who: CharacterId,
        text: String,
    },
    Unload,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case", deny_unknown_fields)]
pub enum Setting {
    Game {
        on: bool,
    },
    Chat {
        on: bool,
    },
    Engine {
        engine: Engine,
    },
    Volume {
        value: u8,
    },
    Speed {
        value: u16,
    },
    Timeout {
        value: u16,
    },
    Bind {
        actor: CharacterId,
        speaker: CharacterId,
    },
}
pub(crate) struct Speech {
    api: Option<FishVoice>,
    root: PathBuf,
    data: PathBuf,
    worker: tokio::sync::Mutex<Option<Child>>,
    config: Mutex<Options>,
    last: Mutex<String>,
    sampling: Value,
}
impl Speech {
    fn open(data: &Path, settings: &Path) -> Result<Self, String> {
        if !settings.is_absolute() || settings.parent().is_none() {
            return Err("语音资源目录无效".into());
        }
        std::fs::create_dir_all(data).map_err(|_| "无法创建语音设置目录")?;
        let api = FishVoice::load(&settings.join("remote_voice.json")).ok();
        let config: Options = match std::fs::read(data.join("desktop-speech.json")) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| "语音设置损坏，已保留原文件")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Options {
                revision: Uuid::new_v4(),
                game: false,
                chat: false,
                engine: Engine::System,
                speed: 100,
                volume: 80,
                timeout: 30,
                speakers: BTreeMap::new(),
            },
            _ => return Err("无法读取语音设置".into()),
        };
        if !config.valid() {
            return Err("语音参数超出范围，已保留原设置".into());
        }
        Ok(Self {
            api,
            root: super::local_models()?,
            data: data.into(),
            worker: Default::default(),
            config: Mutex::new(config),
            last: Default::default(),
            sampling: engine::sampling(settings),
        })
    }
    fn options(&self) -> Options {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    fn available(&self, engine: Engine) -> Vec<CharacterId> {
        match engine {
            Engine::Api => self
                .api
                .as_ref()
                .map(FishVoice::speakers)
                .unwrap_or_default(),
            Engine::System => Vec::new(),
            Engine::Local => CharacterId::ALL
                .into_iter()
                .filter(|who| {
                    engine::reference(*who).is_some_and(|name| {
                        let f = self.root.join("Models").join(name);
                        f.with_extension("txt").is_file() && f.with_extension("wav").is_file()
                    }) && crate::panel::model_python().is_some()
                        && self
                            .root
                            .join("checkpoints/fish-speech-1.5/model.pth")
                            .is_file()
                })
                .collect(),
        }
    }
    fn view(&self) -> View {
        let options = self.options();
        let speakers = self.available(options.engine);
        let detail = match options.engine {
            Engine::System => "使用 Windows 已安装的系统语音，优先中文。无需网络或显卡。".into(),
            Engine::Api => self
                .api
                .as_ref()
                .map(|p| {
                    format!(
                        "原版预设 · {} · {} 个角色音色。试听和朗读会发送文本并可能计费。",
                        p.model(),
                        speakers.len()
                    )
                })
                .unwrap_or_else(|| "未找到可用的原版 Fish Audio 预设，请检查原版配置。".into()),
            Engine::Local => format!(
                "本机 1.5 · {} 个角色音色 · 首次合成需要加载模型，建议先试听。",
                speakers.len()
            ),
        };
        View {
            options,
            speakers,
            detail,
            state: self.last.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        }
    }
    async fn change(&self, revision: Uuid, setting: Setting) -> Result<Options, String> {
        let mut next = self.options();
        if next.revision != revision {
            return Err("语音设置已更改，请刷新".into());
        }
        match setting {
            Setting::Game { on } => next.game = on,
            Setting::Chat { on } => next.chat = on,
            Setting::Volume { value } => next.volume = value,
            Setting::Speed { value } => next.speed = value,
            Setting::Timeout { value } => next.timeout = value,
            Setting::Engine { engine } => {
                if next.engine == engine {
                    return Ok(next);
                }
                next.engine = engine;
                // Switching providers never opts a user into remote billing.
                next.game = false;
                next.chat = false;
                next.speed = if engine == Engine::Api {
                    self.api
                        .as_ref()
                        .map_or(100, |p| (p.speed() * 100.).round() as u16)
                } else {
                    100
                };
            }
            Setting::Bind { actor, speaker } => {
                if !self.available(next.engine).contains(&speaker) {
                    return Err("当前引擎没有该音色".into());
                }
                next.speakers.insert(actor, speaker);
            }
        }
        if (next.game || next.chat)
            && next.engine != Engine::System
            && self.available(next.engine).is_empty()
        {
            return Err("没有可用音色，请检查引擎和音色资源".into());
        }
        if !next.valid() {
            return Err("语音参数超出允许范围".into());
        }
        next.revision = Uuid::new_v4();
        let bytes = serde_json::to_vec_pretty(&next).map_err(|_| "无法编码语音参数")?;
        let tmp = self.data.join(format!("{}.voice.tmp", next.revision));
        let result = async {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)
                .await?;
            f.write_all(&bytes).await?;
            f.sync_all().await?;
            drop(f);
            tokio::fs::rename(&tmp, self.data.join("desktop-speech.json")).await
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err("无法保存语音设置，原配置已保留".into());
        }
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
        if next.engine != Engine::Local
            && let Ok(mut worker) = self.worker.try_lock()
        {
            worker.take();
        }
        Ok(next)
    }
    async fn speak(
        &self,
        who: CharacterId,
        text: &str,
        options: &Options,
        preview: bool,
    ) -> Result<AudioArtifact, VoiceError> {
        let now = epoch_ms();
        let result = if options.engine != Engine::System
            && !self
                .available(options.engine)
                .contains(&options.binding(who))
        {
            Err(VoiceError::Generation(
                "此角色尚未绑定可用音色，请在语音面板选择。".into(),
            ))
        } else {
            self.generate(who, text, options, preview).await
        };
        if self.options().revision != options.revision {
            return Err(VoiceError::Generation("语音配置已切换".into()));
        }
        let summary = match &result {
            Ok(_) => format!(
                "{} · {} · {} ms",
                label(who),
                options.engine.label(),
                epoch_ms().saturating_sub(now)
            ),
            Err(err) => format!("{} · {err}", label(who)),
        };
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = summary;
        result
    }
}
impl VoiceProvider for Speech {
    fn desktop_plan(&self, game: bool) -> Option<VoicePlan> {
        let opt = self.options();
        let enabled = if game { opt.game } else { opt.chat };
        Some(if enabled {
            VoicePlan::Synthesize(opt.voice_options().ok()?)
        } else {
            VoicePlan::Disabled
        })
    }
    fn synthesize(&self, _text: Arc<str>, _options: VoiceOptions) -> VoiceFuture<'_> {
        Box::pin(async { Err(VoiceError::Unavailable) })
    }
    fn synthesize_for(
        &self,
        who: CharacterId,
        text: Arc<str>,
        options: VoiceOptions,
    ) -> VoiceFuture<'_> {
        Box::pin(async move {
            let opt = self.options();
            if opt.revision.to_string() != options.voice {
                return Err(VoiceError::Unavailable);
            }
            self.speak(who, &text, &opt, false).await
        })
    }
}
impl Hub {
    pub fn configure_speech(
        &self,
        data: &Path,
        settings: &Path,
    ) -> Result<Arc<dyn VoiceProvider>, String> {
        let service = Arc::new(Speech::open(data, settings)?);
        self.speech
            .set(service.clone())
            .map_err(|_| "语音服务已启动")?;
        let mut desk = self.lock();
        let opt = service.options();
        desk.snapshot.tts = opt.game || opt.chat;
        desk.note(if opt.game || opt.chat {
            "已恢复语音设置"
        } else {
            "语音默认关闭，可在设置中试听"
        });
        Ok(service)
    }
    pub(crate) fn speech_configured(&self) -> bool {
        self.speech.get().is_some()
    }
    pub(crate) fn game_voice(&self) -> bool {
        self.speech.get().is_some_and(|s| s.options().game)
    }
    pub(crate) async fn speech_action(&self, action: Action) -> Reply {
        let Some(service) = self.speech.get() else {
            return Reply::err("当前后端未启用语音服务，请用新版启动器启动。");
        };
        let mut reply = Reply::ok("");
        match action {
            Action::Open => {}
            Action::Change { revision, setting } => {
                let _guard = self.saving.lock().await;
                let next = match service.change(revision, setting).await {
                    Ok(n) => n,
                    Err(e) => return Reply::err(e),
                };
                let mut d = self.lock();
                d.snapshot.tts = next.game || next.chat;
                d.revision = d.revision.saturating_add(1);
                d.note("已保存语音设置");
                if let Some(p) = &d.player
                    && p.sender
                        .try_send(super::settings(
                            &d.snapshot.options,
                            json!(d.revision),
                            next.game,
                        ))
                        .is_err()
                {
                    reply.message = "设置已保存，游戏重连后同步。".into()
                } else {
                    reply.message = "已保存语音设置。".into()
                }
            }
            Action::Preview {
                who,
                text,
                revision,
            } => {
                let opt = service.options();
                if opt.revision != revision {
                    return Reply::err("请刷新后再试听。");
                }
                if text.trim().is_empty() || text.chars().count() > 120 {
                    return Reply::err("试听内容限 1 至 120 字。");
                }
                let Ok(_guard) = self.charging.try_lock() else {
                    return Reply::err("已有请求正在处理。");
                };
                match service.speak(who, &text, &opt, true).await {
                    Ok(audio) => {
                        reply.wave = Some(STANDARD.encode(audio.bytes));
                        reply.message = "已返回试听音频。".into()
                    }
                    Err(e) => reply = Reply::err(e.to_string()),
                }
            }
            Action::Unload => {
                service.worker.lock().await.take();
                reply.message = "已释放本地语音模型。".into()
            }
        }
        reply.speech = Some(service.view());
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[tokio::test]
    async fn policy_is_opt_in_persistent_and_does_not_disclose_presets() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let settings = root.join("Settings");
        let save = root.join("Save");
        fs::create_dir_all(&settings).unwrap();
        let voice = Uuid::new_v4().to_string();
        let preset = json!({"active_id":"test","presets":[{"id":"test","api_key":"fixture-secret","template_id":"fish_audio","model":"test","speed":1.0,"character_voices":[{"character_id":"Cappie","voice_id":voice}]}]});
        fs::write(settings.join("remote_voice.json"), preset.to_string()).unwrap();
        let s = Speech::open(&save, &settings).unwrap();
        assert_eq!(s.desktop_plan(false), Some(VoicePlan::Disabled));
        let rev = s.options().revision;
        let game = s.change(rev, Setting::Game { on: true }).await.unwrap();
        assert_eq!(s.desktop_plan(false), Some(VoicePlan::Disabled));
        assert!(matches!(
            s.desktop_plan(true),
            Some(VoicePlan::Synthesize(_))
        ));
        assert!(s.change(rev, Setting::Chat { on: true }).await.is_err());
        assert!(
            s.change(game.revision, Setting::Volume { value: 101 })
                .await
                .is_err()
        );
        let opt = s
            .change(
                game.revision,
                Setting::Engine {
                    engine: Engine::Api,
                },
            )
            .await
            .unwrap();
        assert!(!opt.game && !opt.chat);
        assert_eq!(s.view().speakers, vec![CharacterId::Cappie]);
        let public = serde_json::to_string(&s.view()).unwrap();
        let saved = fs::read_to_string(save.join("desktop-speech.json")).unwrap();
        for text in [saved, public] {
            assert!(!text.contains("fixture-secret") && !text.contains(&voice));
        }
        let restored = Speech::open(&save, &settings).unwrap().options();
        assert_eq!(restored.revision, opt.revision);
        assert_eq!(restored.engine, Engine::Api);
        fs::write(save.join("desktop-speech.json"), b"broken").unwrap();
        assert!(Speech::open(&save, &settings).is_err());
        assert_eq!(
            fs::read(save.join("desktop-speech.json")).unwrap(),
            b"broken"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
