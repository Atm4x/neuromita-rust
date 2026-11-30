//! Application-owned, revision-fenced chat selection. All GUI and MCP clients
//! observe and change this state only through the same Presenter API.
use std::{path::PathBuf, sync::Arc};

use super::SettingsPresenter;
use tokio::sync::{Mutex, watch};

use crate::{app::SharedSpeechCapture, character::CharacterId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ChatSelection {
    pub character: CharacterId,
    pub revision: u64,
}

pub struct ChatSelectionPresenter {
    value: watch::Sender<ChatSelection>,
    mutation: Mutex<()>,
    speech_capture: SharedSpeechCapture,
    settings: Arc<SettingsPresenter>,
}

enum CaptureTrigger {
    VoiceActivity,
    Configured { press_on_start: bool },
}

impl ChatSelectionPresenter {
    pub(crate) fn new(
        speech_capture: SharedSpeechCapture,
        settings: Arc<SettingsPresenter>,
    ) -> Self {
        let selected = ChatSelection {
            character: CharacterId::Crazy,
            revision: 0,
        };
        let (value, _) = watch::channel(selected);
        Self {
            value,
            mutation: Mutex::new(()),
            speech_capture,
            settings,
        }
    }

    pub fn snapshot(&self) -> ChatSelection {
        *self.value.borrow()
    }

    pub fn observe(&self) -> watch::Receiver<ChatSelection> {
        self.value.subscribe()
    }

    /// Capture admission and push-to-talk are one selection-fenced operation.
    /// The mutex is held until the microphone controller has accepted the entire request.
    pub async fn start_capture(
        &self,
        expected: ChatSelection,
        ffmpeg: std::path::PathBuf,
        ffplay: std::path::PathBuf,
    ) -> Result<(), String> {
        self.start_capture_and_press(expected, ffmpeg, ffplay, false)
            .await
    }

    /// The persisted input policy determines whether capture starts with a press.
    pub async fn start_capture_from_settings(
        &self,
        expected: ChatSelection,
        ffmpeg: PathBuf,
        ffplay: PathBuf,
    ) -> Result<(), String> {
        let mode = self.settings.asr.preferences.get().input_mode;
        self.start_capture_and_press(expected, ffmpeg, ffplay, requires_initial_press(&mode))
            .await
    }

    pub async fn start_vad_capture(&self, expected: ChatSelection) -> Result<(), String> {
        self.start_capture_with_trigger(
            expected,
            PathBuf::new(),
            PathBuf::new(),
            CaptureTrigger::VoiceActivity,
        )
        .await
    }

    pub async fn start_capture_and_press(
        &self,
        expected: ChatSelection,
        ffmpeg: std::path::PathBuf,
        ffplay: std::path::PathBuf,
        press_on_start: bool,
    ) -> Result<(), String> {
        self.start_capture_with_trigger(
            expected,
            ffmpeg,
            ffplay,
            CaptureTrigger::Configured { press_on_start },
        )
        .await
    }

    async fn start_capture_with_trigger(
        &self,
        expected: ChatSelection,
        ffmpeg: PathBuf,
        ffplay: PathBuf,
        trigger: CaptureTrigger,
    ) -> Result<(), String> {
        let _mutation = self.mutation.lock().await;
        if self.snapshot() != expected {
            return Err("chat selection revision conflict".into());
        }
        self.speech_capture
            .start(
                expected.character,
                expected.revision,
                ffmpeg,
                ffplay,
                matches!(trigger, CaptureTrigger::VoiceActivity),
            )
            .await?;
        if matches!(
            trigger,
            CaptureTrigger::Configured {
                press_on_start: true
            }
        ) && let Err(error) = self.speech_capture.press(true).await
        {
            self.speech_capture.stop().await;
            return Err(error);
        }
        Ok(())
    }

    pub async fn press(&self, pressed: bool) -> Result<(), String> {
        let _mutation = self.mutation.lock().await;
        self.speech_capture.press(pressed).await
    }

    pub async fn stop_capture(&self) {
        let _mutation = self.mutation.lock().await;
        self.speech_capture.stop().await;
    }

    /// Execute a synchronous mutation while the selected-character CAS gate is held.
    pub(crate) async fn run_fenced<T>(
        &self,
        expected: ChatSelection,
        action: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let _mutation = self.mutation.lock().await;
        if self.snapshot() != expected {
            return Err("chat selection revision conflict".into());
        }
        action()
    }

    pub async fn select(
        &self,
        expected: ChatSelection,
        character: CharacterId,
    ) -> Result<ChatSelection, String> {
        let _mutation = self.mutation.lock().await;
        let previous = self.snapshot();
        if previous != expected {
            return Err("chat selection revision conflict".into());
        }
        if previous.character == character {
            return Ok(previous);
        }
        let revision = previous
            .revision
            .checked_add(1)
            .ok_or("chat selection revision exhausted")?;
        self.speech_capture.stop().await;
        let updated = ChatSelection {
            character,
            revision,
        };
        self.value.send_replace(updated);
        Ok(updated)
    }
}

fn requires_initial_press(mode: &str) -> bool {
    matches!(mode, "radio" | "push_to_talk")
}

#[cfg(test)]
mod tests {
    use super::requires_initial_press;

    #[test]
    fn capture_input_policy_belongs_to_presenter() {
        assert!(requires_initial_press("radio"));
        assert!(requires_initial_press("push_to_talk"));
        assert!(!requires_initial_press("continuous"));
        assert!(!requires_initial_press(""));
    }
}
