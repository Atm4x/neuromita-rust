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
    voice_set::{ReferenceKind, ResolvedAudioReference},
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

    pub fn family(&self) -> &str {
        &self.family
    }

    pub fn reference_kind(&self) -> Option<ReferenceKind> {
        super::voice_set::VoiceRequirements::for_package(&self.family, false)
            .and_then(|requirements| requirements.reference)
    }

    pub fn requires_conversion(&self, enabled: bool) -> bool {
        super::voice_set::VoiceRequirements::for_package(&self.family, enabled)
            .is_some_and(|requirements| requirements.rvc)
    }

    pub async fn synthesize(
        &self,
        request: NativeSynthesisRequest<'_>,
        reference: Option<ResolvedAudioReference>,
        options: &crate::settings::WorkerInferenceOptions,
    ) -> Result<AudioArtifact, String> {
        self.check(
            request.model_id,
            super::native_registry::parse_sha256(request.manifest_sha256)
                .map_err(|error| error.to_string())?,
        )?;
        if request.text.is_empty()
            || request.text.len() > 16_384
            || request.text.contains('\0')
            || request.volume_percent > 100
        {
            return Err("TTS requires valid text and volume".into());
        }
        let mut guard = self.worker.lock().await;
        let worker = guard.as_mut().ok_or("Indexed TTS worker stopped")?;
        use crate::settings::InferenceParameter;
        let (result, sample_rate, version, output) = match self.family.as_str() {
            "silero-tts" => {
                let voice = request
                    .character
                    .map(|character| options.voice(request.model_id, character))
                    .unwrap_or_default();
                let (speaker, rate) = worker.silero_source_speaker(&voice.speaker).await?;
                let payload = json!({"silero_version":1,"input":{"kind":"text","text":request.text},"speaker":speaker,"sample_rate":rate});
                (worker.infer(payload).await, rate, "silero_version", "audio")
            }
            "fish-speech-1.5" | "f5-tts" | "omnivoice" => {
                let reference = reference.ok_or("VoiceSet reference audio is missing")?;
                let mut payload = json!({"tts_version":1,"text":request.text,"reference_text":reference.transcript});
                let rate = if self.family == "fish-speech-1.5" {
                    payload["max_new_tokens"] =
                        json!(options.value(InferenceParameter::TokenLimit));
                    44100
                } else {
                    payload["steps"] = json!(options.value(InferenceParameter::Steps));
                    payload["seed"] = json!(options.value(InferenceParameter::Seed));
                    if self.family == "omnivoice" && !matches!(request.language, "auto" | "") {
                        payload["language"] = json!(request.language);
                    }
                    24000
                };
                (
                    worker.infer_wav(payload, "reference", &reference.wav).await,
                    rate,
                    "tts_version",
                    "output",
                )
            }
            _ => return Err("No indexed TTS adapter for this package".into()),
        };
        self.observed.send_replace(worker.snapshot());
        let result = result?;
        if result[version] != 1 || result["sample_rate_hz"] != sample_rate {
            return Err("Invalid native TTS output descriptor".into());
        }
        let wav = worker.read_output(&result[output])?;
        if !valid_wav(&wav, sample_rate) {
            return Err("Invalid native TTS WAV output".into());
        }
        scale_volume(
            AudioArtifact {
                format: AudioFormat::Wave,
                bytes: wav.into(),
            },
            request.volume_percent,
        )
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

pub(super) fn scale_volume(audio: AudioArtifact, volume: u8) -> Result<AudioArtifact, String> {
    if volume > 100
        || audio.format != AudioFormat::Wave
        || !audio.bytes.get(24..28).is_some_and(|rate| {
            valid_wav(&audio.bytes, u32::from_le_bytes(rate.try_into().unwrap()))
        })
    {
        return Err("Invalid PCM WAV or volume".into());
    }
    if volume == 100 {
        return Ok(audio);
    }
    let mut wav = audio.bytes.to_vec();
    for sample in wav[44..].as_chunks_mut::<2>().0 {
        let pcm = i32::from(i16::from_le_bytes(*sample));
        let pcm = (pcm * i32::from(volume) / 100) as i16;
        sample.copy_from_slice(&pcm.to_le_bytes());
    }
    Ok(AudioArtifact {
        format: AudioFormat::Wave,
        bytes: wav.into(),
    })
}
