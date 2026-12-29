//! Opt-in adapter for a Fish Audio character preset. Credentials stay in memory.
use crate::{
    character::CharacterId,
    voice::{AudioArtifact, AudioFormat, VoiceError, VoiceFuture, VoiceOptions, VoiceProvider},
};
use serde::Deserialize;
use std::{path::Path, sync::Arc, time::Duration};

const HZ: u32 = 44100;
const MAX_BYTES: usize = HZ as usize * 2 * 180;

#[derive(Deserialize)]
struct Speaker {
    character_id: String,
    voice_id: String,
}

#[derive(Deserialize)]
struct Preset {
    id: String,
    template_id: String,
    api_key: String,
    model: String,
    speed: f64,
    character_voices: Vec<Speaker>,
}

pub struct FishVoice {
    client: reqwest::Client,
    preset: Preset,
}

fn failure(message: &str) -> VoiceError {
    VoiceError::Generation(message.into())
}

impl FishVoice {
    pub fn load(path: &Path) -> Result<Self, VoiceError> {
        let bytes =
            std::fs::read(path).map_err(|_| failure("cannot read remote voice configuration"))?;
        let config: serde_json::Value =
            serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
                .map_err(|_| failure("invalid remote voice configuration"))?;
        let active = config["active_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| failure("missing active voice preset"))?;
        let selected = match &config["presets"] {
            serde_json::Value::Array(items) => items.iter().find(|item| item["id"] == active),
            items => items.get(active),
        }
        .ok_or_else(|| failure("active voice preset not found"))?;
        let preset: Preset = serde_json::from_value(selected.clone())
            .map_err(|_| failure("invalid Fish Audio preset"))?;
        if preset.id != active
            || preset.template_id != "fish_audio"
            || preset.api_key.trim().is_empty()
            || preset.model.is_empty()
            || !(0.5..=2.0).contains(&preset.speed)
        {
            return Err(failure("invalid Fish Audio settings"));
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(45))
            .connect_timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| failure("cannot initialize voice client"))?;
        Ok(Self { client, preset })
    }

    pub(crate) fn speakers(&self) -> Vec<CharacterId> {
        CharacterId::ALL
            .into_iter()
            .filter(|a| {
                self.preset.character_voices.iter().any(|s| {
                    s.character_id == a.as_str() && uuid::Uuid::parse_str(&s.voice_id).is_ok()
                })
            })
            .collect()
    }
    pub(crate) fn model(&self) -> &str {
        &self.preset.model
    }
    pub(crate) fn speed(&self) -> f64 {
        self.preset.speed
    }
    pub(crate) async fn generate(
        &self,
        character: CharacterId,
        text: &str,
        options: VoiceOptions,
        speed: f64,
    ) -> Result<AudioArtifact, VoiceError> {
        let speaker = self
            .preset
            .character_voices
            .iter()
            .find(|s| s.character_id == character.as_str())
            .filter(|s| uuid::Uuid::parse_str(&s.voice_id).is_ok())
            .ok_or(VoiceError::Unavailable)?;
        let mut response = self
            .client
            .post("https://api.fish.audio/v1/tts")
            .bearer_auth(&self.preset.api_key)
            .header("model", &self.preset.model)
            .json(&serde_json::json!({
                "text":text, "reference_id":speaker.voice_id, "format":"pcm",
                "sample_rate":HZ, "prosody":{"speed":speed,"normalize_loudness":true}
            }))
            .send()
            .await
            .map_err(|_| failure("voice service connection failed"))?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(VoiceError::Generation(format!(
                "Fish Audio HTTP {}",
                response.status()
            )));
        }
        let kind = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        if !matches!(kind, "audio/pcm" | "application/octet-stream" | "audio/raw") {
            return Err(failure("expected PCM audio"));
        }
        let mut pcm = Vec::new();
        while let Some(bytes) = response
            .chunk()
            .await
            .map_err(|_| failure("incomplete voice stream"))?
        {
            if bytes.len() > MAX_BYTES - pcm.len() {
                return Err(failure("voice response exceeds 180 seconds"));
            }
            pcm.extend_from_slice(&bytes);
        }
        wave(pcm, options.volume.get())
    }
}

impl VoiceProvider for FishVoice {
    fn synthesize(&self, _: Arc<str>, _: VoiceOptions) -> VoiceFuture<'_> {
        Box::pin(async { Err(VoiceError::Unavailable) })
    }

    fn synthesize_for(
        &self,
        character: CharacterId,
        text: Arc<str>,
        options: VoiceOptions,
    ) -> VoiceFuture<'_> {
        Box::pin(async move {
            self.generate(character, &text, options, self.preset.speed)
                .await
        })
    }
}

fn wave(pcm: Vec<u8>, volume: u8) -> Result<AudioArtifact, VoiceError> {
    pcm_wave(pcm, volume, HZ)
}
pub(crate) fn pcm_wave(pcm: Vec<u8>, volume: u8, hz: u32) -> Result<AudioArtifact, VoiceError> {
    if !(8000..=96000).contains(&hz) {
        return Err(failure("invalid sample rate"));
    }
    if pcm.is_empty() || !pcm.len().is_multiple_of(2) || pcm.len() > MAX_BYTES {
        return Err(failure("invalid PCM length"));
    }
    let size = pcm.len() as u32;
    let mut wav = Vec::with_capacity(pcm.len() + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(size + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 1, 0]);
    wav.extend_from_slice(&hz.to_le_bytes());
    wav.extend_from_slice(&(hz * 2).to_le_bytes());
    wav.extend_from_slice(&[2, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    for pair in pcm.as_chunks::<2>().0 {
        let sample = i16::from_le_bytes([pair[0], pair[1]]);
        let scaled = i32::from(sample) * i32::from(volume) / 100;
        wav.extend_from_slice(&(scaled as i16).to_le_bytes());
    }
    Ok(AudioArtifact {
        format: AudioFormat::Wave,
        bytes: wav.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pcm_is_mono_pcm16_and_honors_volume() {
        assert!(wave(vec![], 80).is_err());
        assert!(wave(vec![1], 80).is_err());
        let audio = wave(vec![0, 128, 0, 64], 50).unwrap();
        assert_eq!(&audio.bytes[24..28], &HZ.to_le_bytes());
        assert_eq!(&audio.bytes[40..44], &4u32.to_le_bytes());
        assert_eq!(&audio.bytes[44..], &[0, 192, 0, 32]);
    }
}
