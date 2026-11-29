use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Mutex, watch};

use crate::voice::{AudioArtifact, AudioFormat};

use super::{
    native_model::NativeModelSnapshot,
    native_revisions::NativeRevisionChoice,
    native_service::NativeSynthesisRequest,
    native_speech::{NativeSpeechKind, valid_wav},
    native_worker_package::IndexedWorkerSession,
    native_workflow::NativeServiceWorkerSnapshot,
    service_workers::WorkerClaim,
    speech::Transcript,
    voice_profile::VoiceProfileStore,
};

pub(super) struct IndexedSpeechSession {
    worker: Mutex<Option<IndexedWorkerSession>>,
    choice: NativeRevisionChoice,
    family: String,
    observed: watch::Sender<NativeModelSnapshot>,
    _claim: WorkerClaim,
}

impl IndexedSpeechSession {
    pub fn new(
        worker: IndexedWorkerSession,
        choice: NativeRevisionChoice,
        family: String,
        claim: WorkerClaim,
    ) -> Self {
        Self {
            observed: watch::channel(worker.snapshot()).0,
            worker: Mutex::new(Some(worker)),
            choice,
            family,
            _claim: claim,
        }
    }

    pub fn snapshot(&self, service: NativeSpeechKind) -> NativeServiceWorkerSnapshot {
        if let Ok(mut guard) = self.worker.try_lock()
            && let Some(worker) = guard.as_mut()
        {
            self.observed.send_replace(worker.poll_liveness());
        }
        NativeServiceWorkerSnapshot {
            service,
            choice: self.choice.clone(),
            worker: Some(self.observed.borrow().clone()),
        }
    }

    pub fn check(&self, model_id: &str, digest: [u8; 32]) -> Result<(), String> {
        if self.choice.model_id != model_id || self.choice.manifest_sha256 != digest {
            return Err("Indexed speech selection differs from the active model".into());
        }
        Ok(())
    }

    pub async fn stop(&self) -> Result<(), String> {
        if let Some(worker) = self.worker.lock().await.take() {
            worker.stop().await.map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub async fn synthesize(
        &self,
        request: NativeSynthesisRequest<'_>,
        root: &Path,
    ) -> Result<AudioArtifact, String> {
        self.check(
            request.model_id,
            super::native_registry::parse_sha256(request.manifest_sha256)
                .map_err(|error| error.to_string())?,
        )?;
        if request.voice.is_empty()
            || request.voice.len() > 128
            || request.text.is_empty()
            || request.text.len() > 16_384
            || request.text.contains('\0')
            || request.volume_percent > 100
        {
            return Err("TTS requires a valid voice ID and text".into());
        }
        let reference = if self.family == "silero-tts" {
            None
        } else {
            Some(self.reference_request(&request, root).await?)
        };
        let mut guard = self.worker.lock().await;
        let worker = guard.as_mut().ok_or("Indexed TTS worker stopped")?;
        let (result, sample_rate, version, output) = if let Some((wav, payload)) = reference {
            let rate = if self.family == "fish-speech-1.5" {
                44100
            } else {
                24000
            };
            (
                worker.infer_wav(payload, "reference", &wav).await,
                rate,
                "tts_version",
                "output",
            )
        } else {
            let payload = json!({"silero_version":1,"input":{"kind":"text","text":request.text},"speaker":request.voice,"sample_rate":8000});
            (worker.infer(payload).await, 8000, "silero_version", "audio")
        };
        self.observed.send_replace(worker.snapshot());
        let result = result?;
        if result[version] != 1 || result["sample_rate_hz"] != sample_rate {
            return Err("Invalid native TTS output descriptor".into());
        }
        let mut wav = worker.read_output(&result[output])?;
        if !valid_wav(&wav, sample_rate) {
            return Err("Invalid native TTS WAV output".into());
        }
        for sample in wav[44..].as_chunks_mut::<2>().0 {
            let pcm = i32::from(i16::from_le_bytes(*sample));
            let pcm = (pcm * i32::from(request.volume_percent) / 100) as i16;
            sample.copy_from_slice(&pcm.to_le_bytes());
        }
        Ok(AudioArtifact {
            format: AudioFormat::Wave,
            bytes: wav.into(),
        })
    }

    async fn reference_request(
        &self,
        request: &NativeSynthesisRequest<'_>,
        root: &Path,
    ) -> Result<(Vec<u8>, Value), String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct FishSettings {
            max_new_tokens: usize,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct DiffusionSettings {
            steps: usize,
            seed: u64,
        }

        let profiles = VoiceProfileStore {
            root: root.join("AIData/VoiceProfiles"),
        };
        let profile = profiles
            .load(request.voice)
            .await
            .map_err(|error| error.to_string())?;
        if profile.plugin_id != request.model_id
            || profile.model_revision != request.manifest_sha256
        {
            return Err(
                "Voice profile does not match the selected installed model revision".into(),
            );
        }
        let wav = profile
            .read_reference_audio(8 * 1024 * 1024)
            .await
            .map_err(|error| error.to_string())?;
        if wav.len() < 44 || !wav.starts_with(b"RIFF") || &wav[8..12] != b"WAVE" {
            return Err("Native voice profiles require a WAV reference".into());
        }
        let transcript = profile
            .reference_text
            .ok_or("The voice profile needs a reference transcript")?;
        let settings = Value::Object(profile.settings);
        let mut payload = json!({"tts_version":1,"text":request.text,"reference_text":transcript});
        match self.family.as_str() {
            "fish-speech-1.5" => {
                let settings: FishSettings =
                    serde_json::from_value(settings).map_err(|error| error.to_string())?;
                payload["max_new_tokens"] = json!(settings.max_new_tokens);
            }
            "f5-tts" | "omnivoice" => {
                let settings: DiffusionSettings =
                    serde_json::from_value(settings).map_err(|error| error.to_string())?;
                payload["steps"] = json!(settings.steps);
                payload["seed"] = json!(settings.seed);
                if self.family == "omnivoice" && !matches!(request.language, "auto" | "") {
                    payload["language"] = json!(request.language);
                }
            }
            _ => return Err("No indexed TTS adapter for this package".into()),
        }
        Ok((wav, payload))
    }

    pub async fn transcribe(
        &self,
        model_id: &str,
        revision: &str,
        wav: &[u8],
        language: &str,
    ) -> Result<Transcript, String> {
        self.check(
            model_id,
            super::native_registry::parse_sha256(revision).map_err(|error| error.to_string())?,
        )?;
        if wav.len() > 8 * 1024 * 1024 || crate::audio::wave::mono_pcm16(wav, 16_000).is_err() {
            return Err("Indexed ASR requires 16 kHz PCM WAV".into());
        }
        let (payload, actual_language) = match self.family.as_str() {
            "whisper" => (json!({"asr_version":1,"language":language}), None),
            "gigaam-v3" if matches!(language, "auto" | "ru") => {
                (json!({"gigaam_version":1,"kind":"asr"}), Some("ru"))
            }
            _ => {
                return Err(
                    "The installed ASR model does not support the requested language".into(),
                );
            }
        };
        let mut guard = self.worker.lock().await;
        let worker = guard.as_mut().ok_or("Indexed ASR worker stopped")?;
        let result = worker.infer_wav(payload, "input", wav).await;
        self.observed.send_replace(worker.snapshot());
        let result = result?;
        let text = result["text"]
            .as_str()
            .filter(|text| text.len() <= 65_536 && !text.contains('\0'))
            .ok_or("Invalid indexed ASR transcript")?;
        let language = actual_language
            .or_else(|| result.get("language").and_then(Value::as_str))
            .map(str::to_owned);
        Ok(Transcript {
            text: text.into(),
            language,
        })
    }
}
