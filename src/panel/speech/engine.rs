use super::{AudioArtifact, CharacterId, Engine, Options, Speech, VoiceError};
use crate::fish_voice::pcm_wave;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};
pub(super) const MAX_AUDIO: usize = 10 * 1024 * 1024;
const LOCAL: &str = "Fish Speech 未能生成语音，请检查本机推理目录中的模型、角色音色和显存。";
const SYSTEM: &str = "Windows 朗读不可用，请检查本机语音包。";
fn failure(reason: &str) -> VoiceError {
    VoiceError::Generation(reason.into())
}
pub(super) fn reference(actor: CharacterId) -> Option<&'static str> {
    use CharacterId::*;
    Some(match actor {
        Crazy => "CrazyMita",
        Kind => "MitaKind",
        Cappie => "CappieMita",
        ShortHair => "ShorthairMita",
        Mila => "Mila",
        Sleepy => "SleepyMita",
        Ghost => "GhostMita",
        _ => return None,
    })
}
fn restricted(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear();
    for key in [
        "SystemRoot",
        "WINDIR",
        "PATH",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "PROGRAMDATA",
        "CUDA_VISIBLE_DEVICES",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "SystemDrive",
        "COMSPEC",
    ] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}
async fn system(text: &str, opt: &Options) -> Result<AudioArtifact, VoiceError> {
    let path = std::env::var_os("SystemRoot").ok_or(VoiceError::Unavailable)?;
    let exe = Path::new(&path).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = restricted(&exe)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("system.ps1"),
        ])
        .spawn()
        .map_err(|_| failure(SYSTEM))?;
    let request = json!({"text":text,"rate":(i32::from(opt.speed)-100)/10,"volume":opt.volume});
    let data = format!("{}\n", STANDARD.encode(request.to_string()));
    child
        .stdin
        .take()
        .ok_or(VoiceError::Unavailable)?
        .write_all(data.as_bytes())
        .await
        .map_err(|_| failure(SYSTEM))?;
    let output = child
        .wait_with_output()
        .await
        .map_err(|_| failure(SYSTEM))?;
    if !output.status.success() || !valid_wave(&output.stdout) {
        return Err(failure(SYSTEM));
    }
    Ok(AudioArtifact {
        format: crate::voice::AudioFormat::Wave,
        bytes: output.stdout.into(),
    })
}
pub(super) fn valid_wave(bytes: &[u8]) -> bool {
    (45..=MAX_AUDIO).contains(&bytes.len())
        && bytes.starts_with(b"RIFF")
        && &bytes[8..12] == b"WAVE"
        && bytes.windows(4).take(512).any(|w| w == b"data")
}
pub(super) fn sampling(settings: &Path) -> Value {
    let value = std::fs::read_to_string(settings.join("voice_model_settings.json"))
        .ok()
        .and_then(|txt| serde_json::from_str::<Value>(txt.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let number = |k: &str, default: f64, min: f64, max: f64| {
        let v = &value["medium"][k];
        v.as_f64()
            .or_else(|| v.as_str()?.parse().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(default)
            .clamp(min, max)
    };
    json!({"temperature":number("temperature",0.7,0.1,1.0),"top_p":number("top_p",0.7,0.1,1.0),
        "repetition_penalty":number("repetition_penalty",1.2,1.,2.),
        "max_new_tokens":number("max_new_tokens",1024.,128.,1024.) as usize,
        "chunk_length":number("chunk_length",200.,100.,300.) as usize})
}
impl Speech {
    async fn fish(
        &self,
        text: &str,
        opt: &Options,
        who: CharacterId,
    ) -> Result<AudioArtifact, VoiceError> {
        let speaker = reference(who).ok_or(VoiceError::Unavailable)?;
        let mut slot = self.worker.lock().await;
        // Check out the subprocess for the entire frame. Cancellation discards
        // the worker, so a delayed reply can never be played for another actor.
        let mut child: Child = match slot.take() {
            Some(child) => child,
            None => restricted(&crate::panel::model_python().ok_or_else(|| failure(LOCAL))?)
                .current_dir(&self.data)
                .args(["-I", "-B", "-S", "-u", "-c", include_str!("local.py")])
                .arg(&self.root)
                .spawn()
                .map_err(|_| failure(LOCAL))?,
        };
        let req = json!({"text":text,"speaker":speaker,"sampling":self.sampling});
        child
            .stdin
            .as_mut()
            .ok_or(VoiceError::Unavailable)?
            .write_all(format!("{req}\n").as_bytes())
            .await
            .map_err(|_| failure(LOCAL))?;
        let reader = child.stdout.as_mut().ok_or(VoiceError::Unavailable)?;
        let rate = reader.read_u32_le().await.map_err(|_| failure(LOCAL))?;
        let size = reader.read_u32_le().await.map_err(|_| failure(LOCAL))? as usize;
        if !(8000..=96000).contains(&rate)
            || !(2..=MAX_AUDIO - 44).contains(&size)
            || !size.is_multiple_of(2)
        {
            return Err(failure(LOCAL));
        }
        let mut pcm = vec![0; size];
        reader
            .read_exact(&mut pcm)
            .await
            .map_err(|_| failure(LOCAL))?;
        *slot = Some(child);
        pcm_wave(
            pcm,
            opt.volume,
            (rate * u32::from(opt.speed) / 100).clamp(8000, 96000),
        )
    }
    pub(super) async fn generate(
        &self,
        who: CharacterId,
        text: &str,
        opt: &Options,
        preview: bool,
    ) -> Result<AudioArtifact, VoiceError> {
        let voice = opt.binding(who);
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 800 || text.contains("data:image/") {
            return Err(failure("文本过长或格式不支持朗读"));
        }
        let task = async {
            match opt.engine {
                Engine::System => system(text, opt).await,
                Engine::Local => self.fish(text, opt, voice).await,
                Engine::Api => {
                    let fish = self.api.as_ref().ok_or(VoiceError::Unavailable)?;
                    fish.generate(
                        voice,
                        text,
                        opt.voice_options()?,
                        f64::from(opt.speed) / 100.,
                    )
                    .await
                }
            }
        };
        let seconds = if preview && opt.engine == Engine::Local {
            160
        } else if opt.engine == Engine::System {
            12
        } else {
            opt.timeout
        };
        let result = tokio::time::timeout(Duration::from_secs(seconds.into()), task)
            .await
            .map_err(|_| failure("语音生成超时。使用本地模型时请先试听预热。"))??;
        if !valid_wave(&result.bytes) {
            return Err(failure("语音文件过长或不是有效 WAV"));
        }
        Ok(result)
    }
}
