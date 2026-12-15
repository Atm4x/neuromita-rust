use super::{
    capture::{Completion, State},
    contracts::{ChatOrigin, Update, capture::Action},
};
use neuromita::presentation::{ChatSelection, GuiPresenter};
use std::path::PathBuf;
use uuid::Uuid;

pub(super) struct MediaTasks<'a> {
    api: &'a GuiPresenter,
    capture: State,
}

impl<'a> MediaTasks<'a> {
    pub(super) fn new(api: &'a GuiPresenter) -> Self {
        Self {
            api,
            capture: State::new(api.conversation.clone()),
        }
    }

    pub(super) fn publish(&self, publish: &impl Fn(Update)) {
        publish(Update::VideoCapture(self.capture.view()));
    }

    pub(super) fn clear(&mut self, publish: &impl Fn(Update)) {
        self.capture.clear();
        self.publish(publish);
    }

    pub(super) fn revoke_disabled(
        &mut self,
        settings: &neuromita::settings::CaptureSettings,
        publish: &impl Fn(Update),
    ) {
        if self.capture.revoke_disabled(settings) {
            self.publish(publish);
        }
    }

    pub(super) async fn next(&mut self) -> Completion {
        self.capture.next().await
    }

    pub(super) fn complete(&mut self, completion: Completion, publish: &impl Fn(Update)) {
        self.capture.complete(completion);
        self.publish(publish);
    }

    pub(super) async fn speech_session_enabled(
        &mut self,
        enabled: bool,
        selection: ChatSelection,
        publish: &impl Fn(Update),
    ) {
        let result = if enabled {
            self.api
                .selection
                .start_capture_from_settings(selection, PathBuf::new(), PathBuf::new())
                .await
        } else {
            self.api.selection.stop_capture().await;
            Ok(())
        };
        if let Err(error) = result {
            publish(Update::AdminError(error));
        }
        publish(Update::SpeechSessionStatus(self.api.speech.snapshot()));
    }

    pub(super) async fn chat_speech_toggle(
        &mut self,
        origin: ChatOrigin,
        enabled: bool,
        selected: ChatSelection,
        publish: &impl Fn(Update),
    ) {
        if origin.selection() != selected {
            return;
        }
        let result = if enabled {
            self.api
                .selection
                .start_vad_capture(origin.selection())
                .await
        } else {
            self.api.selection.stop_capture().await;
            Ok(())
        };
        if let Err(error) = result {
            publish(Update::ChatError(origin, error));
        }
        publish(Update::SpeechSessionStatus(self.api.speech.snapshot()));
    }

    pub(super) async fn speech_push_to_talk(&mut self, pressed: bool, publish: &impl Fn(Update)) {
        if let Err(error) = self.api.selection.press(pressed).await
            && pressed
        {
            publish(Update::AdminError(error));
        }
    }

    pub(super) async fn microphone_test(
        &mut self,
        enabled: bool,
        backend: String,
        device: String,
        publish: &impl Fn(Update),
    ) {
        let result = if enabled {
            self.api.audio_input.start_test(&backend, &device).await
        } else {
            self.api.audio_input.stop_test().await
        };
        if let Err(error) = result {
            publish(Update::AdminError(error.to_string()));
        }
    }

    #[cfg(feature = "rune-ui")]
    pub(super) async fn capture_at(
        &mut self,
        ticket: Uuid,
        origin: ChatOrigin,
        action: Action,
        selected: ChatSelection,
        publish: &impl Fn(Update),
    ) {
        let expected = origin.selection();
        let result = if origin.selection() != selected || self.api.selection.snapshot() != expected
        {
            Err("Chat selection changed before capture".into())
        } else {
            let committing = matches!(action, super::contracts::capture::Action::Commit(..));
            let sent = self
                .capture
                .action(origin, action, &self.api.speech_chat)
                .await;
            let view = self.capture.view();
            let result = if !view.status.is_empty() {
                Err(view.status.clone())
            } else if committing && sent.is_none() {
                Err("Capture commit did not complete".into())
            } else {
                Ok(())
            };
            publish(Update::VideoCapture(view));
            result
        };
        publish(Update::CaptureReceipt(ticket, origin, result));
    }

    pub(super) async fn capture(
        &mut self,
        origin: ChatOrigin,
        action: Action,
        selected: ChatSelection,
        publish: &impl Fn(Update),
    ) {
        if origin.selection() == selected {
            if self.api.selection.snapshot() != origin.selection() {
                publish(Update::ChatError(
                    origin,
                    "Chat selection changed before capture".into(),
                ));
                self.capture.clear();
                publish(Update::VideoCapture(self.capture.view()));
                return;
            }
            if let Some(text) = self
                .capture
                .action(origin, action, &self.api.speech_chat)
                .await
            {
                publish(Update::Sent(origin, text));
            }
            publish(Update::VideoCapture(self.capture.view()));
        }
    }
}
