//! Application-owned speech transcript composition and submission.
//! Slint and MCP are views/controllers of the same Presenter, not event owners.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::{
    audio::{
        device::AudioPlayback,
        monitor::NativePlayback,
        transcript_bridge::{RoutedTranscript, SpeechTranscriptHub},
    },
    character::CharacterId,
    request::{RequestHandle, RequestId, RequestOutcome, RequestSource, RequestState},
};

use super::{ChatPresenter, ChatRoster, ChatScope, ChatSelection, ChatSelectionPresenter, SettingsPresenter, group_dialogue::GroupDialogue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechDraftSnapshot {
    pub selection: ChatSelection,
    pub draft: String,
    pub revision: u64,
}

#[derive(Default)]
struct DraftState {
    per_roster: HashMap<ChatRoster, String>,
    revision: u64,
}

#[derive(Clone)]
pub struct SpeechChatPresenter {
    state: Arc<Mutex<DraftState>>,
    updates: watch::Sender<SpeechDraftSnapshot>,
    selection: Arc<ChatSelectionPresenter>,
    chat: ChatPresenter,
    settings: Arc<SettingsPresenter>,
    stop: CancellationToken,
    playback: mpsc::Sender<(ChatSelection, RequestHandle)>,
    group: GroupDialogue,
}

impl SpeechChatPresenter {
    pub(crate) fn new(
        chat: ChatPresenter,
        selection: Arc<ChatSelectionPresenter>,
        settings: Arc<SettingsPresenter>,
        transcripts: Arc<SpeechTranscriptHub>,
        stop: CancellationToken,
    ) -> Self {
        let (updates, _) = watch::channel(SpeechDraftSnapshot {
            selection: selection.snapshot(),
            draft: String::new(),
            revision: 0,
        });
        let (playback, receive_playback) = mpsc::channel(32);
        tokio::spawn(run_chat_playback(
            receive_playback,
            selection.observe(),
            settings.clone(),
            stop.clone(),
            NativePlayback,
        ));
        let presenter = Self {
            state: Arc::new(Mutex::new(DraftState::default())),
            updates,
            selection: selection.clone(),
            chat,
            settings,
            stop: stop.clone(),
            playback,
            group:GroupDialogue::new(),
        };
        let mut incoming = transcripts.subscribe();
        let mut selected = selection.observe();
        let worker = presenter.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    event = incoming.recv() => match event {
                        Ok(transcript) => worker.ingest(transcript).await,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            tracing::warn!(dropped=n, "speech transcript receiver lagged");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    },
                    changed = selected.changed() => {
                        if changed.is_err() { break; }
                        selected.borrow_and_update();
                        worker.publish_selected();
                    },
                }
            }
        });
        presenter
    }

    pub fn snapshot(&self) -> SpeechDraftSnapshot {
        self.updates.borrow().clone()
    }

    pub fn observe(&self) -> watch::Receiver<SpeechDraftSnapshot> {
        self.updates.subscribe()
    }

    fn publish_locked(&self, state: &DraftState, selection: ChatSelection) {
        let scope=self.selection.scope();
        if scope.selection!=selection {return;}
        self.updates.send_replace(SpeechDraftSnapshot {
            selection,
            draft: state
                .per_roster
                .get(&scope.roster)
                .cloned()
                .unwrap_or_default(),
            revision: state.revision,
        });
    }

    fn publish_selected(&self) {
        let state = self.state.lock().expect("speech draft mutex poisoned");
        self.publish_locked(&state, self.selection.snapshot());
    }

    pub async fn set_draft(&self, expected: ChatSelection, draft: String) -> Result<SpeechDraftSnapshot, String> {
        if draft.len() > 65_536 {
            return Err("chat draft is too long".into());
        }
        self.selection
            .run_fenced(expected, || {
                let mut state = self.state.lock().expect("speech draft mutex poisoned");
                if state
                    .per_roster
                    .get(&self.selection.scope().roster)
                    .is_some_and(|old| old == &draft)
                    || (draft.is_empty() && !state.per_roster.contains_key(&self.selection.scope().roster))
                {
                    self.publish_locked(&state, expected);
                    return Ok(self.snapshot());
                }
                state.revision = state
                    .revision
                    .checked_add(1)
                    .ok_or("speech draft revision exhausted")?;
                if draft.is_empty() {
                    state.per_roster.remove(&self.selection.scope().roster);
                } else {
                    state.per_roster.insert(self.selection.scope().roster, draft);
                }
                self.publish_locked(&state, expected);
                Ok(self.snapshot())
            })
            .await
    }

    pub async fn send(
        &self,
        expected: ChatSelection,
        text: String,
    ) -> Result<RequestHandle, String> {
        self.selection
            .run_fenced(expected, || {
                if self.selection.scope().roster.is_group(){return Err("Use the group dialogue submission contract".into());}
                let handle = self
                    .chat
                    .reply(expected.character, text.clone())
                    .map_err(|error| error.to_string())?;
                let mut state = self.state.lock().expect("speech draft mutex poisoned");
                if state.per_roster.get(&self.selection.scope().roster) == Some(&text) {
                    state.per_roster.remove(&self.selection.scope().roster);
                    state.revision = state.revision.saturating_add(1);
                    self.publish_locked(&state, expected);
                }
                self.play_admitted_reply(expected, &handle);
                Ok(handle)
            })
            .await
    }

    pub fn group_snapshot(&self)->Option<super::GroupTurn>{self.group.snapshot()}
    pub fn observe_group(&self)->watch::Receiver<Option<super::GroupTurn>>{self.group.observe()}
    pub async fn send_group(&self,expected:ChatSelection,conversation:&super::ConversationPresenter,text:String)->Result<crate::identity::EventId,String>{
        self.selection.run_fenced(expected,||{
            let event=self.group.start(self.selection.scope(),text.clone(),self.chat.clone(),conversation.clone(),self.selection.clone(),self.stop.clone(),self.playback.clone())?;
            let mut state=self.state.lock().expect("speech draft mutex poisoned");
            let roster=self.selection.scope().roster;
            if state.per_roster.get(&roster)==Some(&text){state.per_roster.remove(&roster);state.revision=state.revision.saturating_add(1);self.publish_locked(&state,expected);}
            Ok(event)
        }).await
    }
    pub async fn cancel_group(&self,expected:ChatSelection)->Result<(),String>{self.selection.run_fenced(expected,||self.group.cancel(expected)).await}

    pub async fn attach_file(
        &self,
        expected: ChatSelection,
        conversation: &super::ConversationPresenter,
        text: String,
        source: &std::path::Path,
    ) -> Result<crate::identity::EventId, String> {
        self.commit_attachment(expected, &text, || {
            let fence = conversation.current_fence()?;
            conversation.attach_file(expected.character, text.clone(), source, fence)
        })
        .await
    }

    pub async fn commit_capture(
        &self,
        expected: ChatSelection,
        conversation: &super::ConversationPresenter,
        preview: &super::CapturePreview,
        text: String,
    ) -> Result<crate::identity::EventId, String> {
        self.commit_attachment(expected, &text, || {
            conversation.commit_capture(preview, text.clone())
        })
        .await
    }

    async fn commit_attachment(
        &self,
        expected: ChatSelection,
        text: &str,
        commit: impl FnOnce() -> Result<crate::identity::EventId, String>,
    ) -> Result<crate::identity::EventId, String> {
        self.selection
            .run_fenced(expected, || {
                if self.selection.scope().roster.is_group(){return Err("Attachments are not yet available in group dialogue".into());}
                let event = commit()?;
                let mut state = self.state.lock().expect("speech draft mutex poisoned");
                if state
                    .per_roster
                    .get(&self.selection.scope().roster)
                    .is_some_and(|draft| draft == text)
                {
                    state.per_roster.remove(&self.selection.scope().roster);
                    state.revision = state.revision.saturating_add(1);
                    self.publish_locked(&state, expected);
                }
                Ok(event)
            })
            .await
    }

    /// Only locally submitted chat requests own a desktop playback job.
    /// A snapshot refresh, game reply or direct microphone session never enqueues one.
    pub fn play_admitted_reply(&self, expected: ChatSelection, handle: &RequestHandle) {
        let snapshot = handle.snapshot();
        if snapshot.metadata.source != RequestSource::Presenter
            || snapshot.metadata.character_id != expected.character
            || self.selection.snapshot() != expected
        {
            return;
        }
        if let Err(error) = self.playback.try_send((expected, handle.clone())) {
            tracing::warn!(
                request_id = %handle.id(),
                %error,
                "chat playback queue rejected request"
            );
        }
    }

    pub(crate) async fn ingest(&self, event: RoutedTranscript) {
        let expected = ChatSelection {
            character: event.character,
            revision: event.selection_revision,
        };
        let text = event.transcript.text.trim();
        if text.is_empty() || text.len() > 65_536 || self.stop.is_cancelled() {
            return;
        }
        let preferences = self.settings.asr.preferences.get();
        let outcome = self
            .selection
            .run_fenced(expected, || {
                if self.selection.scope().roster.is_group(){return Err("Speech input is not yet available in group dialogue".into());}
                let mut state = self.state.lock().expect("speech draft mutex poisoned");
                let previous = state
                    .per_roster
                    .get(&self.selection.scope().roster)
                    .map(String::as_str)
                    .unwrap_or("");
                let combined = compose(previous, text, preferences.merge_chat);
                if combined.len() > 65_536 {
                    return Err("speech draft length exceeded".to_owned());
                }
                state.revision = state
                    .revision
                    .checked_add(1)
                    .ok_or("speech draft revision exhausted")?;
                state
                    .per_roster
                    .insert(self.selection.scope().roster, combined.clone());
                self.publish_locked(&state, expected);
                Ok((combined, state.revision))
            })
            .await;
        let Ok((combined, revision)) = outcome else {
            return;
        };
        if preferences.instant_send {
            let delay = if preferences.delayed_send {
                Duration::from_millis(u64::from(preferences.send_delay_ms))
            } else {
                Duration::ZERO
            };
            let owner = self.clone();
            tokio::spawn(async move {
                tokio::select! {
                    _ = owner.stop.cancelled() => {},
                    _ = tokio::time::sleep(delay) => owner.send_if_unchanged(expected, revision, combined).await,
                }
            });
        }
    }

    async fn send_if_unchanged(&self, expected: ChatSelection, revision: u64, text: String) {
        let outcome = self
            .selection
            .run_fenced(expected, || {
                let mut state = self.state.lock().expect("speech draft mutex poisoned");
                if self.selection.scope().roster.is_group() || state.revision != revision
                    || state.per_roster.get(&self.selection.scope().roster) != Some(&text)
                    || self.chat.snapshot().requests.iter().rev().any(|row| {
                        row.metadata.character_id == expected.character
                            && !row.snapshot.state.is_terminal()
                    })
                {
                    return Ok(());
                }
                match self.chat.reply(expected.character, text) {
                    Ok(handle) => {
                        self.play_admitted_reply(expected, &handle);
                        state.per_roster.remove(&self.selection.scope().roster);
                        state.revision = state.revision.saturating_add(1);
                        self.publish_locked(&state, expected);
                    }
                    Err(error) => tracing::warn!(%error, "automatic ASR chat submission rejected"),
                }
                Ok(())
            })
            .await;
        if let Err(error) = outcome {
            tracing::debug!(%error, "stale ASR transcript rejected");
        }
    }
}

async fn run_chat_playback(
    mut jobs: mpsc::Receiver<(ChatSelection, RequestHandle)>,
    mut selected: watch::Receiver<ChatScope>,
    settings: Arc<SettingsPresenter>,
    stop: CancellationToken,
    playback: impl AudioPlayback,
) {
    loop {
        let job = tokio::select! {
            biased;
            _ = stop.cancelled() => return,
            job = jobs.recv() => job,
        };
        let Some((expected, handle)) = job else {
            return;
        };
        let id = handle.id();
        let completed = while_selected(&mut selected, expected, &stop, async {
            match handle.wait().await {
                Ok(snapshot) => {
                    play_chat_result(
                        &playback,
                        id,
                        &snapshot.state,
                        settings.voice.in_launcher.get(),
                        stop.child_token(),
                    )
                    .await;
                }
                Err(error) => {
                    tracing::warn!(request_id = %id, %error, "chat reply observation failed")
                }
            }
        })
        .await;
        if !completed {
            tracing::debug!(request_id = %id, "chat playback cancelled by selection or shutdown");
        }
    }
}

async fn while_selected(
    selected: &mut watch::Receiver<ChatScope>,
    expected: ChatSelection,
    stop: &CancellationToken,
    action: impl std::future::Future<Output = ()>,
) -> bool {
    if selected.borrow_and_update().selection != expected || stop.is_cancelled() {
        return false;
    }
    tokio::select! {
        biased;
        _ = stop.cancelled() => false,
        _ = selected.changed() => false,
        () = action => true,
    }
}

async fn play_chat_result(
    playback: &impl AudioPlayback,
    id: RequestId,
    state: &RequestState,
    enabled: bool,
    stop: CancellationToken,
) {
    if !enabled {
        tracing::debug!(request_id = %id, "chat playback disabled");
        return;
    }
    let audio = match state {
        RequestState::Finished(RequestOutcome::Success(response)) => response.audio.clone(),
        RequestState::Finished(RequestOutcome::VoiceGenerationFailed { .. }) => {
            tracing::warn!(request_id = %id, "chat voice synthesis failed; see request diagnostics");
            return;
        }
        _ => return,
    };
    let Some(audio) = audio else {
        tracing::warn!(request_id = %id, "chat reply has no audio artifact");
        return;
    };
    tracing::info!(request_id = %id, bytes = audio.bytes.len(), "chat playback started");
    match playback.play(audio, stop).await {
        Ok(()) => tracing::info!(request_id = %id, "chat playback completed"),
        Err(error) => tracing::warn!(request_id = %id, %error, "chat playback failed"),
    }
}

fn compose(previous: &str, recognized: &str, merge: bool) -> String {
    if previous.trim().is_empty() {
        recognized.to_owned()
    } else {
        format!("{previous}{}{recognized}", if merge { " " } else { "\n" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        audio::device::DeviceFuture,
        character::{AcceptedResponse, CharacterState},
        timeline::{ContextAnchor, EventId},
        voice::{AudioArtifact, AudioFormat},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct RecordingPlayback(AtomicUsize);

    impl AudioPlayback for RecordingPlayback {
        fn play<'a>(
            &'a self,
            audio: AudioArtifact,
            _stop: CancellationToken,
        ) -> DeviceFuture<'a, ()> {
            Box::pin(async move {
                assert_eq!(audio.bytes.as_ref(), &[1, 2, 3]);
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(())
            })
        }
    }

    fn finished_reply(audio: Option<AudioArtifact>) -> RequestState {
        RequestState::Finished(RequestOutcome::Success(AcceptedResponse {
            text: Arc::from("reply"),
            segments: Vec::new().into(),
            effects: Vec::new().into(),
            state_after: CharacterState {
                accepted_replies: 1,
                revision: 1,
                attitude: 60.0,
                boredom: 10.0,
                stress: 5.0,
            },
            event_id: EventId::new(),
            context: ContextAnchor {
                branch_id: uuid::Uuid::new_v4(),
                through: 1,
            },
            audio,
            game_invite: None,
        }))
    }

    #[tokio::test]
    async fn accepted_chat_audio_reaches_playback_only_when_enabled() {
        let output = RecordingPlayback::default();
        let id = RequestId::new();
        let reply = finished_reply(Some(AudioArtifact {
            format: AudioFormat::Wave,
            bytes: vec![1, 2, 3].into(),
        }));
        for (state, enabled) in [
            (&reply, false),
            (&RequestState::Cancelled, true),
            (&finished_reply(None), true),
        ] {
            play_chat_result(&output, id, state, enabled, CancellationToken::new()).await;
        }
        assert_eq!(output.0.load(Ordering::Relaxed), 0);
        play_chat_result(&output, id, &reply, true, CancellationToken::new()).await;
        assert_eq!(output.0.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn chat_playback_does_not_survive_selection_revision_or_shutdown() {
        let initial = ChatSelection {
            character: CharacterId::Crazy,
            revision: 0,
        };
        let (send, mut selected) = watch::channel(ChatScope{selection:initial,roster:ChatRoster::single(initial.character)});
        let stop = CancellationToken::new();
        let action = while_selected(&mut selected, initial, &stop, std::future::pending());
        let change = async {
            tokio::task::yield_now().await;
            send.send_replace(ChatScope{selection:ChatSelection {revision:1,..initial},roster:ChatRoster::single(initial.character)});
        };
        let (completed, ()) = tokio::join!(action, change);
        assert!(!completed);
        assert!(
            !while_selected(&mut selected, initial, &stop, async {
                panic!("stale playback must not start");
            })
            .await
        );
        stop.cancel();
        let current = selected.borrow().selection;
        assert!(
            !while_selected(&mut selected, current, &stop, async {
                panic!("shutdown playback must not start");
            })
            .await
        );
    }

    #[test]
    fn transcript_composition_is_not_a_gui_decision() {
        assert_eq!(compose("draft", "voice", true), "draft voice");
        assert_eq!(compose("draft", "voice", false), "draft\nvoice");
        assert_eq!(compose(" ", "voice", true), "voice");
    }
}
