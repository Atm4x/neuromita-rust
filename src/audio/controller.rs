//! Application-owned microphone session coordination. The audio and ASR pipeline
//! remains in `SpeechInputHandler`; this component owns its task and controls.

use std::{path::PathBuf, sync::Arc};

use thiserror::Error;
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

use crate::settings::AsrPreferences;

use super::{
    device::{CaptureBackend, FfmpegCapture, FfplayOutput},
    segment::{SegmentConfig, SpeechMode, SpeechSegmenter},
    session::{AsrCaptureHealth, SpeechControl, SpeechInputHandler, SpeechSessionError},
    vad::{EarshotVad, VoiceThreshold},
};

const FRAME_MS: usize = 16;
const CAPTURE_LOG_TARGET: &str = "neuromita::diagnostics::capture";

fn failure_kind(error: &SpeechSessionError) -> &'static str {
    match error {
        SpeechSessionError::Audio(_) => "audio_device",
        SpeechSessionError::Segment(_) => "segment",
        SpeechSessionError::Asr(_) => "asr",
        SpeechSessionError::AsrTransport(_) => "asr_transport",
        SpeechSessionError::Conversation(_) => "conversation",
        SpeechSessionError::DispatchClosed => "dispatch_closed",
        SpeechSessionError::QueueFull => "queue_full",
        SpeechSessionError::Task(_) => "task",
    }
}

/// Display only trusted operation names and a normalized integer deadline, never
/// a freeform worker response or arbitrary text after a recognized prefix.
pub fn asr_timeout_details(error: &str) -> Option<(&'static str, u32)> {
    let (operation, deadline) = error.strip_prefix("ASR failed: native worker timed out during ")?
        .split_once(" after ")?;
    let operation = match operation {
        "infer" => "infer",
        "stream_start" => "stream_start",
        "stream_push" => "stream_push",
        "stream_finish" => "stream_finish",
        "stream_cancel" => "stream_cancel",
        _ => return None,
    };
    let deadline = deadline.strip_suffix('s')?;
    if deadline.is_empty() || deadline.len() > 5 || !deadline.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((operation, deadline.parse().ok()?))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechSessionPhase {
    Stopped,
    Starting,
    Listening,
    Stopping,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechSessionSnapshot {
    pub phase: SpeechSessionPhase,
    pub last_error: Option<String>,
}

impl Default for SpeechSessionSnapshot {
    fn default() -> Self {
        Self {
            phase: SpeechSessionPhase::Stopped,
            last_error: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum SpeechCaptureError {
    #[error("application speech capture owner stopped")]
    Stopped,
    #[error("speech session is already running")]
    AlreadyRunning,
    #[error("speech session is not running")]
    NotRunning,
    #[error("suspended speech session was invalidated by another stop or model change")]
    StaleSuspension,
    #[error("invalid speech capture configuration: {0}")]
    Invalid(String),
    #[error(transparent)]
    Session(#[from] SpeechSessionError),
    #[error("speech session task failed: {0}")]
    Task(String),
}

#[derive(Clone)]
pub struct SpeechCaptureConfig {
    pub native_host: Option<String>,
    pub ffmpeg: PathBuf,
    pub ffplay: PathBuf,
    pub backend: CaptureBackend,
    pub device: String,
    pub threshold: VoiceThreshold,
    pub segment: SegmentConfig,
    pub radio_mode: bool,
}

impl SpeechCaptureConfig {
    pub(crate) fn with_voice_activity(mut self) -> Self {
        self.segment.mode = SpeechMode::Automatic;
        self.radio_mode = false;
        self
    }

    pub fn from_preferences(
        preferences: &AsrPreferences,
        ffmpeg: PathBuf,
        ffplay: PathBuf,
    ) -> Result<Self, SpeechCaptureError> {
        let backend = CaptureBackend::from_name(&preferences.audio_backend)
            .map_err(|error| SpeechCaptureError::Invalid(error.to_string()))?;
        let mode = match preferences.input_mode.as_str() {
            "continuous" => SpeechMode::Automatic,
            "radio" | "push_to_talk" => SpeechMode::PushToTalk,
            other => {
                return Err(SpeechCaptureError::Invalid(format!(
                    "unsupported input mode: {other}"
                )));
            }
        };
        if backend != CaptureBackend::Native
            && (!ffmpeg.is_absolute()
                || !ffplay.is_absolute()
                || !ffmpeg.is_file()
                || !ffplay.is_file())
        {
            return Err(SpeechCaptureError::Invalid(
                "explicit FFmpeg and FFplay binaries are required".into(),
            ));
        }
        if preferences.device_id.is_empty()
            || preferences.device_id.len() > 512
            || preferences.device_id.contains('\0')
        {
            return Err(SpeechCaptureError::Invalid(
                "explicit audio input identity required".into(),
            ));
        }
        let threshold = VoiceThreshold::new(f32::from(preferences.vad_threshold_milli) / 1000.0)
            .map_err(|error| SpeechCaptureError::Invalid(error.to_string()))?;
        let frames = |ms: u32| -> usize { (ms as usize).div_ceil(FRAME_MS) };
        let max_frames = frames(preferences.max_speech_ms);
        let min_frames = frames(preferences.min_speech_ms).max(1);
        let segment = SegmentConfig {
            mode,
            pre_roll_frames: frames(preferences.pre_buffer_ms),
            start_voice_frames: 3,
            end_silence_frames: frames(preferences.silence_ms).max(1),
            min_segment_frames: min_frames,
            max_segment_frames: max_frames,
        };
        if segment.min_segment_frames > segment.max_segment_frames
            || segment.pre_roll_frames > segment.max_segment_frames
            || preferences.chunk_size == 0
        {
            return Err(SpeechCaptureError::Invalid(
                "incompatible segmentation limits".into(),
            ));
        }
        Ok(Self {
            native_host: (backend == CaptureBackend::Native)
                .then(|| preferences.audio_backend.clone()),
            ffmpeg,
            ffplay,
            backend,
            device: preferences.device_id.clone(),
            threshold,
            segment,
            radio_mode: preferences.input_mode == "radio",
        })
    }
}

struct ActiveSession {
    restart: SuspendedCapture,
    stop: CancellationToken,
    control: mpsc::Sender<SpeechControl>,
    task: JoinHandle<()>,
}

#[derive(Clone)]
pub struct SuspendedCapture {
    epoch: uuid::Uuid,
    handler: SpeechInputHandler,
    stop: CancellationToken,
    config: SpeechCaptureConfig,
}

pub struct SpeechSessionController {
    epoch: uuid::Uuid,
    sender: watch::Sender<SpeechSessionSnapshot>,
    active: Option<ActiveSession>,
}

impl Default for SpeechSessionController {
    fn default() -> Self {
        let (sender, _) = watch::channel(SpeechSessionSnapshot::default());
        Self {
            epoch: uuid::Uuid::new_v4(),
            sender,
            active: None,
        }
    }
}

impl SpeechSessionController {
    pub fn observe(&self) -> watch::Receiver<SpeechSessionSnapshot> {
        self.sender.subscribe()
    }

    pub fn snapshot(&self) -> SpeechSessionSnapshot {
        self.sender.borrow().clone()
    }

    pub async fn start(
        &mut self,
        handler: SpeechInputHandler,
        stop: CancellationToken,
        config: SpeechCaptureConfig,
    ) -> Result<(), SpeechCaptureError> {
        self.reap().await;
        if self.active.is_some() {
            return Err(SpeechCaptureError::AlreadyRunning);
        }
        if stop.is_cancelled() {
            return Err(SpeechCaptureError::Invalid(
                "application is shutting down".into(),
            ));
        }
        self.sender.send_replace(SpeechSessionSnapshot {
            phase: SpeechSessionPhase::Starting,
            last_error: None,
        });
        let capture_session_id = uuid::Uuid::new_v4();
        let mode = config.segment.mode;
        let native_capture = config.native_host.is_some();
        let started = std::time::Instant::now();
        let restart = SuspendedCapture {
            epoch: self.epoch,
            handler: handler.clone(),
            stop: stop.clone(),
            config: config.clone(),
        };
        let setup = (|| {
            let capture: Box<dyn super::device::AudioCapture> =
                if let Some(host) = &config.native_host {
                    Box::new(
                        super::native::NativeCapture::start(host, &config.device)
                            .map_err(SpeechSessionError::from)?,
                    )
                } else {
                    Box::new(
                        FfmpegCapture::start(config.ffmpeg, config.backend, &config.device)
                            .map_err(SpeechSessionError::from)?,
                    )
                };
            let segmenter =
                SpeechSegmenter::new(EarshotVad::new(config.threshold), config.segment)?;
            Ok::<_, SpeechSessionError>((capture, segmenter))
        })();
        let (capture, segmenter) = match setup {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(target: CAPTURE_LOG_TARGET, %capture_session_id,
                    ?mode, native_capture, kind = failure_kind(&error), "capture setup failed");
                self.sender.send_replace(SpeechSessionSnapshot {
                    phase: SpeechSessionPhase::Failed,
                    last_error: Some(error.to_string()),
                });
                return Err(error.into());
            }
        };
        let (control, receive) = mpsc::channel(8);
        if config.radio_mode {
            control
                .try_send(SpeechControl::PushToTalk(true))
                .map_err(|error| SpeechCaptureError::Invalid(error.to_string()))?;
        }
        self.sender.send_replace(SpeechSessionSnapshot {
            phase: SpeechSessionPhase::Listening,
            last_error: None,
        });
        let sender = self.sender.clone();
        let run_stop = stop.child_token();
        let session_stop = run_stop.clone();
        tracing::info!(target: CAPTURE_LOG_TARGET, %capture_session_id, ?mode, native_capture, "capture listening");
        let span = tracing::info_span!(target: CAPTURE_LOG_TARGET, "capture_session", %capture_session_id);
        use tracing::Instrument as _;
        let task = tokio::spawn(async move {
            let result = handler
                .run_with_health(capture, segmenter, receive, run_stop.child_token(),
                    std::time::Duration::from_secs(30), |health| {
                        if run_stop.is_cancelled() { return; }
                        tracing::info!(target: CAPTURE_LOG_TARGET, %capture_session_id, ?health, "ASR stream health changed");
                        let last_error = match health {
                            AsrCaptureHealth::Recovering => Some("ASR recovering; recording remains open".to_owned()),
                            AsrCaptureHealth::Healthy => None,
                            AsrCaptureHealth::Unavailable => Some("ASR unavailable; reinitialize before another recording".to_owned()),
                        };
                        sender.send_replace(SpeechSessionSnapshot { phase: SpeechSessionPhase::Listening, last_error });
                    })
                .await;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            match &result {
                Err(error) if !run_stop.is_cancelled() => tracing::warn!(target: CAPTURE_LOG_TARGET,
                    %capture_session_id, elapsed_ms, kind = failure_kind(error), "capture session failed"),
                _ => tracing::info!(target: CAPTURE_LOG_TARGET, %capture_session_id,
                    elapsed_ms, cancelled = run_stop.is_cancelled(), "capture session finished"),
            }
            sender.send_replace(match result {
                Ok(()) => SpeechSessionSnapshot::default(),
                Err(_error) if run_stop.is_cancelled() => SpeechSessionSnapshot::default(),
                Err(error) => SpeechSessionSnapshot {
                    phase: SpeechSessionPhase::Failed,
                    last_error: Some(error.to_string()),
                },
            });
        }.instrument(span));
        self.active = Some(ActiveSession {
            restart,
            stop: session_stop,
            control,
            task,
        });
        Ok(())
    }

    pub async fn press(&mut self, pressed: bool) -> Result<(), SpeechCaptureError> {
        self.reap().await;
        let active = self.active.as_ref().ok_or(SpeechCaptureError::NotRunning)?;
        active
            .control
            .send(SpeechControl::PushToTalk(pressed))
            .await
            .map_err(|_| SpeechCaptureError::NotRunning)
    }

    pub async fn suspend(&mut self) -> Option<SuspendedCapture> {
        self.reap().await;
        let mut restart = self.active.as_ref()?.restart.clone();
        self.stop().await;
        restart.epoch = self.epoch;
        Some(restart)
    }

    pub async fn resume(&mut self, suspended: SuspendedCapture) -> Result<(), SpeechCaptureError> {
        if suspended.epoch != self.epoch {
            return Err(SpeechCaptureError::StaleSuspension);
        }
        self.start(suspended.handler, suspended.stop, suspended.config)
            .await
    }

    pub async fn stop(&mut self) {
        self.epoch = uuid::Uuid::new_v4();
        if let Some(active) = self.active.take() {
            self.sender.send_replace(SpeechSessionSnapshot {
                phase: SpeechSessionPhase::Stopping,
                last_error: None,
            });
            active.stop.cancel();
            if let Err(error) = active.task.await {
                tracing::warn!(target: CAPTURE_LOG_TARGET, panicked = error.is_panic(),
                    cancelled = error.is_cancelled(), "capture task join failed while stopping");
            }
            self.sender.send_replace(SpeechSessionSnapshot::default());
        }
    }

    async fn reap(&mut self) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.task.is_finished())
            && let Some(active) = self.active.take()
        {
            if let Err(error) = active.task.await {
                tracing::warn!(target: CAPTURE_LOG_TARGET, panicked = error.is_panic(),
                    cancelled = error.is_cancelled(), "capture task join failed while reaping");
                self.sender.send_replace(SpeechSessionSnapshot {
                    phase: SpeechSessionPhase::Failed,
                    last_error: Some("speech task failed".to_owned()),
                });
            }
        }
    }
}

impl Drop for SpeechSessionController {
    fn drop(&mut self) {
        if let Some(active) = self.active.take() {
            active.stop.cancel();
            active.task.abort();
        }
    }
}

pub fn playback(config: &SpeechCaptureConfig) -> Arc<dyn super::device::AudioPlayback> {
    if config.native_host.is_some() {
        return Arc::new(super::monitor::NativePlayback);
    }
    Arc::new(FfplayOutput {
        binary: config.ffplay.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn session_begins_stopped_and_rejects_ptt_without_capture() {
        let mut owner = SpeechSessionController::default();
        assert_eq!(owner.snapshot().phase, SpeechSessionPhase::Stopped);
        assert!(matches!(
            owner.press(true).await,
            Err(SpeechCaptureError::NotRunning)
        ));
        owner.stop().await;
        assert_eq!(owner.snapshot().phase, SpeechSessionPhase::Stopped);
    }

    #[test]
    fn capture_profile_preserves_configured_duration_and_modes() {
        let binary = std::env::current_exe().unwrap();
        let mut settings = AsrPreferences {
            device_id: "mic0".into(),
            audio_backend: "pulse".into(),
            input_mode: "continuous".into(),
            ..Default::default()
        };
        let automatic =
            SpeechCaptureConfig::from_preferences(&settings, binary.clone(), binary.clone())
                .unwrap();
        assert_eq!(automatic.segment.mode, SpeechMode::Automatic);
        assert_eq!(
            automatic.segment.max_segment_frames,
            (settings.max_speech_ms as usize).div_ceil(FRAME_MS)
        );
        settings.max_speech_ms = 600_000;
        let long = SpeechCaptureConfig::from_preferences(&settings, binary.clone(), binary.clone())
            .unwrap();
        assert_eq!(long.segment.max_segment_frames, 37_500);
        assert!(SpeechSegmenter::new(EarshotVad::new(long.threshold), long.segment).is_ok());
        assert_eq!(automatic.segment.pre_roll_frames, 25);
        settings.input_mode = "radio".into();
        let radio =
            SpeechCaptureConfig::from_preferences(&settings, binary.clone(), binary.clone())
                .unwrap();
        assert!(radio.radio_mode);
        assert_eq!(radio.segment.mode, SpeechMode::PushToTalk);
        let automatic = radio.with_voice_activity();
        assert_eq!(automatic.segment.mode, SpeechMode::Automatic);
        assert!(!automatic.radio_mode);
        settings.input_mode = "push_to_talk".into();
        let held = SpeechCaptureConfig::from_preferences(&settings, binary.clone(), binary.clone())
            .unwrap();
        assert!(!held.radio_mode);
        assert_eq!(held.segment.mode, SpeechMode::PushToTalk);
        settings.audio_backend = "unsupported".into();
        assert!(SpeechCaptureConfig::from_preferences(&settings, binary.clone(), binary).is_err());
    }
    #[test]
    fn device_identity_is_not_guessed() {
        let settings = AsrPreferences {
            device_id: String::new(),
            ..Default::default()
        };
        let result =
            SpeechCaptureConfig::from_preferences(&settings, PathBuf::new(), PathBuf::new());
        assert!(matches!(result, Err(SpeechCaptureError::Invalid(_))));
    }
}

#[cfg(test)]
mod asr_diagnostic_tests {
    use super::*;

    #[test]
    fn only_a_native_timeout_is_shown_with_safe_details() {
        assert_eq!(asr_timeout_details("ASR failed: native worker timed out during stream_finish after 10s"), Some(("stream_finish", 10)));
        assert_eq!(asr_timeout_details("ASR failed: native worker timed out during infer after 45s"), Some(("infer", 45)));
        assert_eq!(asr_timeout_details("ASR failed: native worker timed out during stream_push after 10s token=private"), None);
        assert_eq!(asr_timeout_details("ASR failed: native worker timed out during private after 10s"), None);
        assert_eq!(asr_timeout_details("ASR failed: worker returned raw error"), None);
        assert_eq!(asr_timeout_details("speech dispatch drain exceeded 30 seconds"), None);
    }
}
