use std::sync::{Arc, Mutex};

use thiserror::Error;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::{BoundProperty, CharactersPresenter, ChatModel, ChatPresenter, PresenterError};
use crate::{
    character::{CharacterError, CharacterId, CharacterState},
    generation::{PresetCatalog, PresetCatalogError, PresetCatalogSnapshot, PresetId},
    request::{CancelResult, RequestHandle, RequestId, TimelineFence},
    settings::{PresetSelection, SettingsError, SettingsOwner, SettingsSnapshot, Volume},
    timeline::{
        ContextAnchor, SessionTimeline,
        domain::{MessageRole, ProjectedMessage},
        selection::TimelineSelection,
    },
    video_capture::{CameraDevice, CaptureError, CapturedJpeg, VideoCapture, VideoSource},
};

#[derive(Debug, Error)]
pub enum ConversationError {
    #[error(transparent)]
    Character(#[from] CharacterError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Preset(#[from] PresetCatalogError),
    #[error("timeline is unavailable")]
    TimelineUnavailable,
    #[error(transparent)]
    Timeline(#[from] crate::timeline::domain::TimelineError),
    #[error("conversation changed after confirmation was prepared; review the action again")]
    StalePreview,
    #[error("visible history export exceeds its 10000 message or 8 MiB limit")]
    HistoryExportLimit,
    #[error("unable to serialize visible history: {0}")]
    HistoryExportSerialization(#[from] serde_json::Error),
    #[error("message is not visible to the selected character at this timeline position")]
    MessageNotVisible,
    #[error("only non-empty text-only visible messages can be revised")]
    InvalidMessageEdit,
    #[error("failed input is no longer the last visible player message")]
    RetrySuperseded,
    #[error(
        "regenerate target is not the latest visible canonically accepted reply to a player event"
    )]
    RegenerateUnavailable,
    #[error(transparent)]
    Presenter(#[from] PresenterError),
}

#[derive(Debug, Clone)]
pub enum ConversationChange {
    ClearMessages,
    ResetContext,
    HideMessage(crate::identity::EventId),
    ReviseMessage(crate::identity::EventId, String),
}

pub struct ConversationChangePreview {
    character: CharacterId,
    at: ContextAnchor,
    selection: TimelineSelection,
    operation: ConversationChange,
    targets: Vec<crate::identity::EventId>,
    observers: super::ChatRoster,
}

impl ConversationChangePreview {
    pub fn character(&self) -> CharacterId { self.character }

    pub fn timeline_fence(&self) -> TimelineFence {
        TimelineFence {
            at: self.at,
            selection: self.selection,
        }
    }
    pub fn operation(&self) -> ConversationChange {
        self.operation.clone()
    }
    pub fn message_count(&self) -> usize {
        self.targets.len()
    }
}

/// Read-only accepted-reply provenance bound to one exact Timeline snapshot.
/// It does not mutate, enqueue, or promise that destructive regeneration is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegeneratePreview {
    character: CharacterId,
    accepted_message: crate::identity::EventId,
    accepted_request: RequestId,
    original_input: crate::identity::EventId,
    at: ContextAnchor,
    selection: TimelineSelection,
    visible_downstream: usize,
}

impl RegeneratePreview {
    pub fn character(&self) -> CharacterId {
        self.character
    }

    pub fn accepted_message(&self) -> crate::identity::EventId {
        self.accepted_message
    }

    pub fn accepted_request(&self) -> RequestId {
        self.accepted_request
    }

    pub fn original_input(&self) -> crate::identity::EventId {
        self.original_input
    }

    pub fn timeline_fence(&self) -> TimelineFence {
        TimelineFence {
            at: self.at,
            selection: self.selection,
        }
    }

    pub fn visible_downstream(&self) -> usize {
        self.visible_downstream
    }
}

/// Unique, verified retained assets across every local branch; external archives are not scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetInventorySummary {
    pub image_count: usize,
    pub image_bytes: u128,
    pub retained_count: usize,
    pub retained_bytes: u128,
    pub candidate_count: usize,
    pub candidate_bytes: u128,
}

pub struct ConversationHistoryPage {
    pub character: CharacterId,
    pub at: ContextAnchor,
    pub selection: TimelineSelection,
    pub offset: usize,
    pub total: usize,
    pub messages: Vec<ProjectedMessage>,
}

pub struct GroupConversation {
    pub roster: super::ChatRoster,
    pub turn: Option<super::GroupTurn>,
}

pub struct ConversationSnapshot {
    pub group: Option<GroupConversation>,
    pub character: CharacterId,
    pub at: ContextAnchor,
    pub selection: TimelineSelection,
    pub state: CharacterState,
    pub messages: Vec<ProjectedMessage>,
    /// Message actions remain scoped to the selected character even in the launcher view.
    pub actionable_messages: std::collections::HashSet<crate::identity::EventId>,
    pub participants: super::ParticipantHistory,
    /// Committed effects of visible accepted replies, not the raw model output.
    pub accepted_replies: std::collections::BTreeMap<crate::identity::EventId, crate::character::AcceptedReplyDetails>,
    pub requests: Arc<ChatModel>,
    pub settings: Arc<SettingsSnapshot>,
    pub preset: PresetId,
    pub preset_name: Option<String>,
    pub model: Result<String, PresetCatalogError>,
}

#[derive(Clone)]
struct LauncherHistory {
    messages: Vec<ProjectedMessage>,
    accepted_replies: std::collections::BTreeMap<crate::identity::EventId, crate::character::AcceptedReplyDetails>,
    participants: super::ParticipantHistory,
}

enum ImageProjection {
    Launcher(Arc<LauncherHistory>),
    Character(Vec<ProjectedMessage>),
}
impl AsRef<[ProjectedMessage]> for ImageProjection {
    fn as_ref(&self) -> &[ProjectedMessage] {
        match self { Self::Launcher(history) => &history.messages, Self::Character(messages) => messages }
    }
}

#[derive(Clone)]
pub struct CaptureBufferScope {
    character: CharacterId,
    selection: TimelineSelection,
    source: VideoSource,
    settings_revision: u64,
    settings: crate::settings::CaptureSettings,
}

impl CaptureBufferScope {
    pub(crate) fn character(&self) -> CharacterId { self.character }
    pub fn settings_revision(&self) -> u64 { self.settings_revision }
    pub fn interval(&self) -> std::time::Duration {
        let millis = match &self.source {
            VideoSource::Camera(_) => self.settings.camera.interval_ms,
            _ => self.settings.interval_ms,
        };
        std::time::Duration::from_millis(u64::from(millis))
    }
}

pub struct CapturePreview {
    character: CharacterId,
    fence: TimelineFence,
    pub(crate) settings_revision: u64,
    buffered: bool,
    frames: Arc<[CapturedJpeg]>,
}

impl CapturePreview {
    pub fn character(&self) -> CharacterId { self.character }
    pub fn frames(&self) -> Arc<[CapturedJpeg]> {
        Arc::clone(&self.frames)
    }
}

#[derive(Clone)]
pub struct ConversationPresenter {
    chat: ChatPresenter,
    characters: CharactersPresenter,
    timeline: Arc<Mutex<SessionTimeline>>,
    settings: Arc<SettingsOwner>,
    presets: Arc<PresetCatalog>,
    volume: BoundProperty<Volume>,
    assets: Option<Arc<crate::timeline::storage::assets::TimelineAssetStore>>,
    video_capture: Option<VideoCapture>,
    launcher_history: Arc<Mutex<Option<(ContextAnchor, Arc<LauncherHistory>)>>>,
}

impl ConversationPresenter {
    pub async fn preview_change(
        &self,
        character: CharacterId,
        operation: ConversationChange,
    ) -> Result<ConversationChangePreview, ConversationError> {
        let (at, selection) = {
            let timeline = self
                .timeline
                .lock()
                .map_err(|_| ConversationError::TimelineUnavailable)?;
            (timeline.anchor(), timeline.selection())
        };
        let view = self.characters.context(character, at).await?;
        let visible = view.view.messages();
        let targets = match &operation {
            ConversationChange::HideMessage(id) => {
                if !visible.iter().any(|message| message.event_id == *id) {
                    return Err(ConversationError::MessageNotVisible);
                }
                vec![*id]
            }
            ConversationChange::ReviseMessage(id, content) => {
                let message = visible
                    .iter()
                    .find(|message| message.event_id == *id)
                    .ok_or(ConversationError::MessageNotVisible)?;
                if content.trim().is_empty()
                    || !message
                        .fields
                        .get("content")
                        .is_some_and(serde_json::Value::is_string)
                {
                    return Err(ConversationError::InvalidMessageEdit);
                }
                vec![*id]
            }
            _ => visible
                .into_iter()
                .map(|message| message.event_id)
                .collect(),
        };
        Ok(ConversationChangePreview {
            character,
            at,
            selection,
            operation,
            targets,
            observers: super::ChatRoster::single(character),
        })
    }

    pub fn apply_change(
        &self,
        preview: ConversationChangePreview,
    ) -> Result<(), ConversationError> {
        let mut timeline = self
            .timeline
            .lock()
            .map_err(|_| ConversationError::TimelineUnavailable)?;
        if timeline.anchor() != preview.at || timeline.selection() != preview.selection {
            return Err(ConversationError::StalePreview);
        }
        let id = crate::identity::EventId(uuid::Uuid::new_v4());
        match preview.operation {
            ConversationChange::ClearMessages if !preview.targets.is_empty() => {
                timeline.change_message_for(
                    preview.selection,
                    preview.observers.members(),
                    id,
                    crate::timeline::message_actions::MessageAction::Hide {
                        targets: preview.targets,
                    },
                )?;
            }
            ConversationChange::ClearMessages => {}
            ConversationChange::HideMessage(_) => {
                timeline.change_message_for(
                    preview.selection,
                    preview.observers.members(),
                    id,
                    crate::timeline::message_actions::MessageAction::Hide {
                        targets: preview.targets,
                    },
                )?;
            }
            ConversationChange::ResetContext => {
                timeline.reset_character_context(preview.selection, preview.character, id)?;
            }
            ConversationChange::ReviseMessage(target, content) => {
                let mut changes = serde_json::Map::new();
                changes.insert("content".into(), serde_json::Value::String(content));
                timeline.change_message_for(
                    preview.selection,
                    preview.observers.members(),
                    id,
                    crate::timeline::message_actions::MessageAction::Revise { target, changes },
                )?;
            }
        }
        Ok(())
    }

    pub(crate) fn new(
        chat: ChatPresenter,
        characters: CharactersPresenter,
        timeline: Arc<Mutex<SessionTimeline>>,
        settings: Arc<SettingsOwner>,
        presets: Arc<PresetCatalog>,
    ) -> Self {
        let volume = super::SettingsPresenter::new(Arc::clone(&settings))
            .voice
            .volume;
        Self {
            chat,
            characters,
            timeline,
            settings,
            presets,
            volume,
            assets: None,
            video_capture: None,
            launcher_history: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn with_attachment_store(
        mut self,
        assets: Option<Arc<crate::timeline::storage::assets::TimelineAssetStore>>,
    ) -> Self {
        self.assets = assets;
        self
    }

    pub(crate) fn with_video_capture(mut self, capture: Option<VideoCapture>) -> Self {
        self.video_capture = capture;
        self
    }

    pub fn can_capture_video(&self) -> bool {
        self.video_capture.is_some() && self.assets.is_some()
    }

    pub fn inspect_assets(&self) -> Result<AssetInventorySummary, String> {
        #[cfg(feature = "sqlite-system")]
        {
            let repository = self.timeline.lock().map_err(|_| "Timeline mutex poisoned")?
                .dispatch_repository().ok_or("Persistent Timeline repository unavailable")?;
            let assets = self.assets.as_ref().ok_or("Timeline asset owner unavailable")?;
            let inventory = crate::timeline::storage::archive::inventory_sqlite(&repository, assets, &[])
                .map_err(|error| error.to_string())?;
            let images = inventory.retained.iter().filter(|asset|asset.media_type.starts_with("image/"));
            Ok(AssetInventorySummary {
                image_count: images.clone().count(), image_bytes: images.map(|asset|u128::from(asset.size)).sum(),
                retained_count: inventory.retained.len(), retained_bytes: inventory.retained.iter().map(|asset|u128::from(asset.size)).sum(),
                candidate_count: inventory.orphan_candidates.len(), candidate_bytes: inventory.orphan_candidates.iter().map(|asset|u128::from(asset.size)).sum(),
            })
        }
        #[cfg(not(feature = "sqlite-system"))]
        Err("Persistent Timeline repository unavailable".into())
    }

    pub async fn list_cameras(
        &self,
        cancelled: &CancellationToken,
    ) -> Result<Vec<CameraDevice>, CaptureError> {
        self.video_capture
            .as_ref()
            .ok_or(CaptureError::Unavailable)?
            .cameras(cancelled)
            .await
    }

    pub fn capture_buffer_scope(&self, character: CharacterId, source: VideoSource) -> Result<CaptureBufferScope, String> {
        if !self.can_capture_video() { return Err(CaptureError::Unavailable.to_string()); }
        let settings = self.settings.snapshot::<crate::settings::CaptureSettings>().map_err(|error| error.to_string())?;
        if let VideoSource::Camera(camera) = &source {
            if settings.value.camera.device_id.as_deref() != Some(camera.id()) {
                return Err("Select the camera in settings before buffering".into());
            }
        }
        Ok(CaptureBufferScope { character, selection: self.current_fence()?.selection, source, settings_revision: settings.revision, settings: settings.value })
    }

    fn check_buffer_scope(&self, scope: &CaptureBufferScope) -> Result<(TimelineFence, u64), String> {
        let settings = self.settings.snapshot::<crate::settings::CaptureSettings>().map_err(|error| error.to_string())?;
        let fence = self.current_fence()?;
        if fence.selection != scope.selection || settings.revision != scope.settings_revision {
            return Err("Capture selection or settings changed; start a new buffer".into());
        }
        Ok((fence, settings.revision))
    }

    pub async fn capture_buffer_frame(&self, scope: &CaptureBufferScope, cancelled: &CancellationToken) -> Result<CapturedJpeg, String> {
        self.check_buffer_scope(scope)?;
        let capture = self.video_capture.as_ref().ok_or_else(|| CaptureError::Unavailable.to_string())?;
        let mut frames = capture.capture(&scope.source, 1, &scope.settings, cancelled).await.map_err(|error| error.to_string())?;
        self.check_buffer_scope(scope)?;
        frames.pop().ok_or_else(|| CaptureError::InvalidFrame.to_string())
    }

    pub fn stage_capture_buffer(&self, scope: &CaptureBufferScope, frames: Vec<CapturedJpeg>) -> Result<CapturePreview, String> {
        if frames.is_empty() || frames.len() > usize::from(crate::video_capture::MAX_CAPTURE_FRAMES) {
            return Err(CaptureError::InvalidCount.to_string());
        }
        let (fence, settings_revision) = self.check_buffer_scope(scope)?;
        Ok(CapturePreview { character: scope.character, fence, settings_revision, buffered: true, frames: frames.into() })
    }

    pub async fn prepare_capture(
        &self,
        character: CharacterId,
        source: VideoSource,
        count: u8,
        cancelled: &CancellationToken,
    ) -> Result<CapturePreview, String> {
        self.prepare_capture_inner(character, source, count, cancelled, false).await
    }

    pub async fn prepare_auto_capture(&self, character: CharacterId, cancelled: &CancellationToken) -> Result<CapturePreview, String> {
        self.prepare_capture_inner(character, VideoSource::Screen, 1, cancelled, true).await
    }

    async fn prepare_capture_inner(
        &self, character: CharacterId, source: VideoSource, count: u8,
        cancelled: &CancellationToken, require_auto: bool,
    ) -> Result<CapturePreview, String> {
        let capture = self
            .video_capture
            .as_ref()
            .filter(|_| self.assets.is_some())
            .ok_or_else(|| CaptureError::Unavailable.to_string())?;
        let settings = self
            .settings
            .snapshot::<crate::settings::CaptureSettings>()
            .map_err(|error| error.to_string())?;
        if require_auto && !settings.value.auto_attach_screen {
            return Err("Automatic screenshot attachment is disabled".into());
        }
        let fence = self.current_fence()?;
        let frames = capture
            .capture(&source, count, &settings.value, cancelled)
            .await
            .map_err(|error| error.to_string())?;
        self.check_attachment_fence(fence)?;
        Ok(CapturePreview {
            character,
            fence,
            settings_revision: settings.revision,
            buffered: false,
            frames: frames.into(),
        })
    }

    pub fn commit_capture(
        &self,
        preview: &CapturePreview,
        text: String,
    ) -> Result<crate::identity::EventId, String> {
        self.commit_capture_for(super::ChatRoster::single(preview.character), preview, text).map(|(id, _)| id)
    }

    pub(crate) fn commit_capture_for(
        &self, roster: super::ChatRoster, preview: &CapturePreview, text: String,
    ) -> Result<(crate::identity::EventId, TimelineFence), String> {
        let message = self.capture_message(roster, preview, text)?;
        self.commit_attachment(message, preview.fence)
    }

    pub(crate) fn reply_capture(&self, preview: &CapturePreview, text: String) -> Result<(crate::identity::EventId, RequestHandle), String> {
        let message = self.capture_message(super::ChatRoster::single(preview.character), preview, text)?;
        self.verify_attachment(&message)?;
        let event = message.id;
        let handle = self.chat.reply_with_message(preview.character, message, preview.fence).map_err(|error| error.to_string())?;
        Ok((event, handle))
    }

    pub(crate) fn reply_periodic_capture(&self, scope: &CaptureBufferScope, frames: Vec<CapturedJpeg>) -> Result<Option<RequestHandle>, String> {
        let preview = self.stage_capture_buffer(scope, frames)?;
        if self.chat.character_busy(scope.character) { return Ok(None); }
        let (source, instruction) = match &scope.source {
            VideoSource::Screen => ("screen", "[Automatic screen analysis] Observe the current desktop frames and respond to relevant changes."),
            VideoSource::Camera(_) => ("camera", "[Automatic webcam analysis] Observe the current webcam frames and respond to relevant changes."),
            #[cfg(test)]
            VideoSource::Fixture => return Err("Unsupported periodic capture source".into()),
        };
        let mut message = self.capture_message(super::ChatRoster::single(scope.character), &preview, instruction.into())?;
        message.message_id = format!("periodic-vision:{source}:{}", message.id.0);
        self.verify_attachment(&message)?;
        self.chat.reply_periodic_capture(scope.character, message, preview.fence, preview.settings_revision).map_err(|error| error.to_string())
    }

    fn capture_message(&self, roster: super::ChatRoster, preview: &CapturePreview, text: String) -> Result<crate::timeline::conversation::ConversationMessage, String> {
        if !roster.contains(preview.character) { return Err("Capture belongs to another audience".into()); }
        self.check_attachment_fence(preview.fence)?;
        if preview.buffered && self.settings.snapshot::<crate::settings::CaptureSettings>().map_err(|error| error.to_string())?.revision != preview.settings_revision {
            return Err("Capture settings changed; discard the buffered preview".into());
        }
        if text.len() > 64 * 1024 {
            return Err("attachment text exceeds 64 KiB".into());
        }
        let assets = self
            .assets
            .as_ref()
            .ok_or("Timeline asset owner is unavailable")?;
        let parts = preview
            .frames
            .iter()
            .map(|frame| {
                assets
                    .import("image/jpeg", frame.bytes())
                    .map(|asset| crate::timeline::domain::TimelineMessagePart::Image { asset })
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let mut message = crate::timeline::file_attachments::compose_attachment_message(
            preview.character,
            text,
            parts,
        )
        .map_err(|error| error.to_string())?;
        message.audience = roster.audience(crate::timeline::conversation::ConversationSpeaker::Player);
        Ok(message)
    }

    fn check_attachment_fence(&self, fence: TimelineFence) -> Result<(), String> {
        if self.current_fence()? != fence {
            return Err("Timeline selection changed before attachment commit".into());
        }
        Ok(())
    }

    /// Capture the current Timeline anchor and selection atomically for GUI commands.
    /// Remote clients can instead pass their previously observed version directly.
    pub fn current_fence(&self) -> Result<TimelineFence, String> {
        let timeline = self
            .timeline
            .lock()
            .map_err(|_| "Timeline mutex poisoned")?;
        Ok(TimelineFence {
            at: timeline.anchor(),
            selection: timeline.selection(),
        })
    }

    /// One selected Timeline event with verified binary references, shared by GUI/MCP.
    pub fn attach_file(
        &self,
        character: CharacterId,
        text: String,
        source: &std::path::Path,
        fence: TimelineFence,
    ) -> Result<crate::identity::EventId, String> {
        self.attach_file_for(super::ChatRoster::single(character), text, source, fence).map(|(id, _)| id)
    }

    pub(crate) fn attach_file_for(
        &self, roster: super::ChatRoster, text: String, source: &std::path::Path, fence: TimelineFence,
    ) -> Result<(crate::identity::EventId, TimelineFence), String> {
        use crate::timeline::file_attachments::{compose_local_file_message, import_local_file};
        let assets = self
            .assets
            .as_ref()
            .ok_or("Timeline asset owner is unavailable")?;
        if text.len() > 64 * 1024 {
            return Err("attachment text exceeds 64 KiB".into());
        }
        self.check_attachment_fence(fence)?;
        let part = import_local_file(assets, source).map_err(|e| e.to_string())?;
        let mut message = compose_local_file_message(roster.members().next().expect("nonempty roster"), text, part)
            .map_err(|e| e.to_string())?;
        message.audience = roster.audience(crate::timeline::conversation::ConversationSpeaker::Player);
        self.commit_attachment(message, fence)
    }

    fn verify_attachment(&self, message: &crate::timeline::conversation::ConversationMessage) -> Result<(), String> {
        let assets = self
            .assets
            .as_ref()
            .ok_or("Timeline asset owner is unavailable")?;
        let parts = crate::timeline::domain::parse_message_content(&message.content)
            .map_err(|e| e.to_string())?;
        if !parts.iter().any(|part| part.asset().is_some()) {
            return Err("attachment reference missing".into());
        }
        for part in parts {
            if let Some(reference) = part.asset() {
                assets.verify(reference).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn commit_attachment(
        &self, message: crate::timeline::conversation::ConversationMessage, fence: TimelineFence,
    ) -> Result<(crate::identity::EventId, TimelineFence), String> {
        self.verify_attachment(&message)?;
        let mut timeline = self
            .timeline
            .lock()
            .map_err(|_| "Timeline mutex poisoned")?;
        if timeline.anchor() != fence.at || timeline.selection() != fence.selection {
            return Err("Timeline selection changed before attachment commit".into());
        }
        let fact = timeline
            .publish_conversation_message(fence.selection, message)
            .map_err(|e| e.to_string())?;
        Ok((fact.draft.id, TimelineFence { at: timeline.anchor(), selection: timeline.selection() }))
    }

    pub(crate) fn publish_group_input(&self, roster:super::ChatRoster,text:String)->Result<(crate::identity::EventId,TimelineFence),String> {
        use crate::{request::UserInput,timeline::conversation::{ConversationMessage,ConversationSpeaker}};
        let input=UserInput::new(text).map_err(|e|e.to_string())?;
        let mut message=ConversationMessage::new(input.event_id().0.to_string(),ConversationSpeaker::Player,serde_json::json!(input.text().as_ref()),roster.members());
        message.id=input.event_id();
        message.audience=roster.audience(ConversationSpeaker::Player);
        let mut timeline=self.timeline.lock().map_err(|_|"Timeline mutex poisoned")?;
        let selection=timeline.selection();
        let fact=timeline.publish_conversation_message(selection,message).map_err(|e|e.to_string())?;
        Ok((fact.draft.id,TimelineFence{at:timeline.anchor(),selection}))
    }

    pub(crate) fn group_retry_plan(&self, turn: &super::GroupTurn) -> Result<(TimelineFence, Vec<CharacterId>), String> {
        use crate::timeline::domain::{CausalRelation, EventKind};
        let timeline = self.timeline.lock().map_err(|_| "Timeline mutex poisoned")?;
        let fence = TimelineFence { at: timeline.anchor(), selection: timeline.selection() };
        if fence.selection != turn.timeline { return Err("Timeline selection changed before group retry".into()); }
        let facts = timeline.read_prefix(fence.at).map_err(|e|e.to_string())?;
        let messages = crate::timeline::domain::launcher_messages(&facts);
        if !messages.iter().rev().find(|m| m.role == MessageRole::User && m.speaker.as_deref() == Some("player"))
            .is_some_and(|m| m.event_id == turn.input && turn.scope.roster.matches_message(m)) {
            return Err("Group input is no longer the latest player message".into());
        }
        let answered: std::collections::BTreeSet<_> = facts.iter().filter(|fact| {
            fact.draft.kind == EventKind::CharacterMessage && fact.draft.payload.get("request_id").is_some()
                && fact.draft.links.iter().any(|link| link.relation == CausalRelation::ReplyTo && link.event_id == turn.input)
        }).filter_map(|fact| fact.draft.actor.as_deref().and_then(CharacterId::parse)).collect();
        let remaining: Vec<_> = turn.scope.roster.members().filter(|id| !answered.contains(id)).collect();
        if remaining.is_empty() { return Err("All participants already answered".into()); }
        Ok((fence, remaining))
    }

    fn launcher_history_at(&self, at: ContextAnchor) -> Result<Arc<LauncherHistory>, ConversationError> {
        let mut cache = self.launcher_history.lock().map_err(|_| ConversationError::TimelineUnavailable)?;
        if let Some((cached_at, history)) = cache.as_ref().filter(|(cached_at, _)| *cached_at == at) {
            debug_assert_eq!(*cached_at, at);
            return Ok(history.clone());
        }
        use crate::timeline::domain::{self, KnownEvent};
        let facts = self.timeline.lock().map_err(|_| ConversationError::TimelineUnavailable)?.read_prefix(at)?;
        let messages = domain::launcher_messages(&facts);
        let speakers: std::collections::BTreeSet<_> = messages.iter()
            .filter(|m| m.role == MessageRole::Assistant && m.request_id.is_some())
            .filter_map(|m| m.speaker.as_deref().and_then(CharacterId::parse)).collect();
        let mut accepted_replies = std::collections::BTreeMap::new();
        if !speakers.is_empty() {
            let known: Vec<_> = facts.iter().map(|fact| KnownEvent { fact: fact.clone(), learned_at: fact.sequence }).collect();
            for speaker in speakers {
                let (_, deltas) = crate::character::projection::character_state_projection(&facts, speaker, 0)?;
                accepted_replies.extend(crate::character::project_accepted_replies(speaker, &known, &messages, &deltas)?);
            }
        }
        let participants = super::launcher_history::participant_history(&facts);
        let history = Arc::new(LauncherHistory { messages, accepted_replies, participants });
        *cache = Some((at, history.clone()));
        Ok(history)
    }

    /// Launcher chronology is independent of the selected model's subjective context.
    pub async fn snapshot_scope(&self,scope:super::ChatScope,turn:Option<super::GroupTurn>)->Result<ConversationSnapshot,ConversationError> {
        let mut snapshot=self.snapshot(scope.selection.character).await?;
        let history = self.launcher_history_at(snapshot.at)?;
        snapshot.messages = history.messages.clone();
        snapshot.accepted_replies = history.accepted_replies.clone();
        snapshot.participants = history.participants.clone();
        if scope.roster.is_group() {
            snapshot.actionable_messages = self.group_actionable(scope.roster, snapshot.at, &snapshot.messages).await?;
            snapshot.group=Some(GroupConversation{roster:scope.roster,turn:turn.filter(|turn|turn.scope==scope && turn.timeline==snapshot.selection && snapshot.messages.iter().rev().find(|m|m.role==MessageRole::User && scope.roster.matches_message(m)).is_some_and(|m|m.event_id==turn.input))});
        }
        Ok(snapshot)
    }

    pub fn characters(&self) -> &'static [CharacterId] {
        self.characters.available()
    }

    pub fn reply(
        &self,
        character: CharacterId,
        text: String,
    ) -> Result<RequestHandle, PresenterError> {
        self.chat.reply(character, text)
    }

    /// Re-admits the original player EventId without appending another user message.
    /// The immutable view is checked before admission and the same exact branch,
    /// generation, and head are asserted again inside the admission lock.
    pub async fn retry_failed(
        &self,
        character: CharacterId,
        source: RequestId,
    ) -> Result<RequestHandle, ConversationError> {
        let event = self.chat.retry_target(character, source)?;
        let (at, selection) = {
            let timeline = self
                .timeline
                .lock()
                .map_err(|_| ConversationError::TimelineUnavailable)?;
            (timeline.anchor(), timeline.selection())
        };
        let context = self.characters.context(character, at).await?;
        if !context.view.messages().last().is_some_and(|message| {
            message.event_id == event
                && message.role == MessageRole::User
                && message.speaker.as_deref() == Some("player")
        }) {
            return Err(ConversationError::RetrySuperseded);
        }
        Ok(self
            .chat
            .retry_failed_at(character, source, TimelineFence { at, selection })?)
    }

    /// Resolve the original Reply(EventId) from an accepted Timeline receipt.
    /// Regenerate is deliberately not admitted here: downstream effects and
    /// cross-observer branch semantics require a separate atomic owner operation.
    pub async fn preview_regenerate(
        &self,
        character: CharacterId,
        accepted: crate::identity::EventId,
        expected: TimelineFence,
    ) -> Result<RegeneratePreview, ConversationError> {
        {
            let timeline = self
                .timeline
                .lock()
                .map_err(|_| ConversationError::TimelineUnavailable)?;
            if timeline.anchor() != expected.at || timeline.selection() != expected.selection {
                return Err(ConversationError::StalePreview);
            }
        }

        let captured = self.characters.context(character, expected.at).await?;
        let visible = captured.view.messages();
        let latest = visible
            .iter()
            .rev()
            .find(|message| {
                message.role == MessageRole::Assistant
                    && message.speaker.as_deref() == Some(character.as_str())
            })
            .ok_or(ConversationError::RegenerateUnavailable)?;
        if latest.event_id != accepted {
            return Err(ConversationError::RegenerateUnavailable);
        }
        let request = latest
            .request_id
            .ok_or(ConversationError::RegenerateUnavailable)?;

        let timeline = self
            .timeline
            .lock()
            .map_err(|_| ConversationError::TimelineUnavailable)?;
        if timeline.anchor() != expected.at || timeline.selection() != expected.selection {
            return Err(ConversationError::StalePreview);
        }
        let receipt = timeline
            .accepted_reply_at(character, request, expected.at)?
            .filter(|fact| fact.draft.id == accepted)
            .ok_or(ConversationError::RegenerateUnavailable)?;
        let causes = receipt
            .draft
            .links
            .iter()
            .filter(|link| link.relation == crate::timeline::domain::CausalRelation::ReplyTo)
            .map(|link| link.event_id)
            .collect::<Vec<_>>();
        let [original_input] = causes.as_slice() else {
            return Err(ConversationError::RegenerateUnavailable);
        };
        let original_input = *original_input;
        let canonical_reply_to = original_input.0.to_string();
        if receipt
            .draft
            .payload
            .get("reply_to")
            .and_then(serde_json::Value::as_str)
            != Some(canonical_reply_to.as_str())
        {
            return Err(ConversationError::RegenerateUnavailable);
        }
        let cause = timeline.reaction_cause_at(
            character,
            crate::request::TurnIntent::Reply(original_input),
            expected.at,
        )?;
        if !cause.is_some_and(|fact| {
            fact.draft.kind == crate::timeline::domain::EventKind::PlayerMessage
                && fact.draft.actor.as_deref() == Some("player")
        }) {
            return Err(ConversationError::RegenerateUnavailable);
        }
        if !visible.iter().any(|message| {
            message.event_id == original_input
                && message.role == MessageRole::User
                && message.speaker.as_deref() == Some("player")
                && message.sequence < receipt.sequence
        }) {
            return Err(ConversationError::RegenerateUnavailable);
        }
        Ok(RegeneratePreview {
            character,
            accepted_message: accepted,
            accepted_request: request,
            original_input,
            at: expected.at,
            selection: expected.selection,
            visible_downstream: visible
                .iter()
                .filter(|message| message.sequence > receipt.sequence)
                .count(),
        })
    }

    pub fn cancel(&self, request: RequestId) -> Result<CancelResult, PresenterError> {
        self.chat.cancel(request)
    }

    pub fn set_volume(&self, value: Volume) -> Result<(), SettingsError> {
        self.volume.set(value)
    }

    pub fn observe_requests(&self) -> watch::Receiver<Arc<ChatModel>> {
        self.chat.observe()
    }

    pub fn observe_settings(
        &self,
    ) -> Result<watch::Receiver<Arc<SettingsSnapshot>>, SettingsError> {
        self.settings.observe()
    }

    pub fn observe_presets(&self) -> watch::Receiver<Arc<PresetCatalogSnapshot>> {
        self.presets.observe()
    }

    pub fn observe_selection(
        &self,
    ) -> Result<watch::Receiver<TimelineSelection>, ConversationError> {
        Ok(self
            .timeline
            .lock()
            .map_err(|_| ConversationError::TimelineUnavailable)?
            .observe_selection())
    }

    async fn group_actionable(&self, roster: super::ChatRoster, at: ContextAnchor, messages: &[ProjectedMessage]) -> Result<std::collections::HashSet<crate::identity::EventId>, ConversationError> {
        let mut eligible: std::collections::HashSet<_> = messages.iter()
            .filter(|message| roster.matches_message(message)).map(|message| message.event_id).collect();
        for member in roster.members() {
            if eligible.is_empty() { break; }
            let context = self.characters.context(member, at).await?;
            let known: std::collections::HashSet<_> = context.view.messages().iter().map(|message| message.event_id).collect();
            eligible.retain(|id| known.contains(id));
        }
        Ok(eligible)
    }

    /// Group mutations change the presentation for all current participants in one guarded fact.
    /// A context reset is a personal memory operation, not a group message action.
    pub async fn preview_scope_change(&self, scope: super::ChatScope, fence: TimelineFence, operation: ConversationChange) -> Result<ConversationChangePreview, ConversationError> {
        if !scope.roster.is_group() {
            return self.preview_history_change(scope.selection.character, fence, operation).await;
        }
        self.require_history_fence(fence)?;
        let history = self.launcher_history_at(fence.at)?;
        let eligible = self.group_actionable(scope.roster, fence.at, &history.messages).await?;
        let targets = match &operation {
            ConversationChange::HideMessage(id) if eligible.contains(id) => vec![*id],
            ConversationChange::ReviseMessage(id, text) if eligible.contains(id) => {
                let valid = history.messages.iter().any(|m| m.event_id == *id && m.role == MessageRole::User
                    && m.speaker.as_deref() == Some("player") && m.fields.get("content").is_some_and(serde_json::Value::is_string));
                if text.trim().is_empty() || !valid { return Err(ConversationError::InvalidMessageEdit); }
                vec![*id]
            }
            ConversationChange::ClearMessages => history.messages.iter().filter(|m| eligible.contains(&m.event_id)).map(|m|m.event_id).collect(),
            _ => return Err(ConversationError::MessageNotVisible),
        };
        self.require_history_fence(fence)?;
        Ok(ConversationChangePreview { character: scope.selection.character, at: fence.at, selection: fence.selection, operation, targets, observers: scope.roster })
    }

    /// Settings mutations must be reviewed against the displayed page, not a newer head.
    pub async fn preview_history_change(&self, character: CharacterId, fence: TimelineFence, operation: ConversationChange) -> Result<ConversationChangePreview, ConversationError> {
        let preview = self.preview_change(character, operation).await?;
        if preview.timeline_fence() != fence { return Err(ConversationError::StalePreview); }
        self.require_history_fence(fence)?;
        Ok(preview)
    }

    /// One character-scoped inspection snapshot, independent of the selected chat.
    pub async fn inspect_character_data(&self, character: CharacterId) -> Result<super::character_inspector::InspectorSnapshot, ConversationError> {
        let fence = {
            let timeline = self.timeline.lock().map_err(|_| ConversationError::TimelineUnavailable)?;
            TimelineFence { at: timeline.anchor(), selection: timeline.selection() }
        };
        let variables = self.characters.get(character)?.user_variables().await?;
        if variables.anchor() != fence.at { return Err(ConversationError::StalePreview); }
        let captured = self.characters.context(character, fence.at).await?;
        let messages = captured.view.messages();
        let cache = crate::api::KnowledgeCacheApi::preview().map_err(|e| e.to_string());
        let result = super::character_inspector::InspectorSnapshot::new(variables, fence, &messages, cache);
        self.require_history_fence(fence)?;
        Ok(result)
    }

    /// Only read an image visible to the inspected character at the displayed prefix.
    pub async fn read_character_image(&self, character: CharacterId, fence: TimelineFence, image: super::character_inspector::ImageId) -> Result<Vec<u8>, String> {
        self.require_history_fence(fence).map_err(|e|e.to_string())?;
        let captured = self.characters.context(character, fence.at).await.map_err(|e|e.to_string())?;
        self.read_inspected_image(fence, ImageProjection::Character(captured.view.messages()), image.event, image.part).await
    }

    /// Read a specific attachment in the launcher projection, at the exact displayed prefix.
    /// This privileged presenter API is not the character-visible asset read used by generation.
    pub async fn read_launcher_message_image(&self, fence: TimelineFence, event: crate::identity::EventId, part: usize) -> Result<Vec<u8>, String> {
        self.require_history_fence(fence).map_err(|e|e.to_string())?;
        let history = self.launcher_history_at(fence.at).map_err(|e|e.to_string())?;
        self.read_inspected_image(fence, ImageProjection::Launcher(history), event, part).await
    }


    async fn read_inspected_image(&self, fence: TimelineFence, messages: ImageProjection, event: crate::identity::EventId, part: usize) -> Result<Vec<u8>, String> {
        use crate::timeline::domain::{TimelineMessagePart, parse_message_content};
        let reference = messages.as_ref().iter().find(|message| message.event_id == event)
            .and_then(|message| message.fields.get("content").and_then(|content|parse_message_content(content).ok()))
            .and_then(|parts|parts.into_iter().nth(part))
            .and_then(|part|match part { TimelineMessagePart::Image { asset } => Some(asset), _ => None })
            .ok_or("Image is not visible in the selected history")?;
        if reference.size > 16 * 1024 * 1024 || !matches!(reference.media_type.as_str(), "image/jpeg" | "image/png" | "image/webp" | "image/gif") {
            return Err("Unsupported image preview type or image exceeds 16 MiB".into());
        }
        let assets = self.assets.clone().ok_or("Timeline asset owner is unavailable")?;
        let bytes = tokio::task::spawn_blocking(move || assets.read_projected(messages.as_ref(),event,&reference))
            .await.map_err(|e|e.to_string())?.map_err(|e|e.to_string())?;
        self.require_history_fence(fence).map_err(|e|e.to_string())?;
        Ok(bytes)
    }

    fn require_history_fence(&self, fence: TimelineFence) -> Result<(), ConversationError> {
        let timeline = self.timeline.lock().map_err(|_| ConversationError::TimelineUnavailable)?;
        if timeline.anchor() != fence.at || timeline.selection() != fence.selection { return Err(ConversationError::StalePreview); }
        Ok(())
    }

    /// A bounded, read-only text projection, deliberately not a restorable SessionArchive.
    pub async fn export_visible_history(&self, character: CharacterId, fence: TimelineFence) -> Result<Vec<u8>, ConversationError> {
        self.require_history_fence(fence)?;
        let captured = self.characters.context(character, fence.at).await?;
        if captured.view.count() > 10_000 { return Err(ConversationError::HistoryExportLimit); }
        let mut bytes = serde_json::to_vec(&serde_json::json!({
            "format":"neuromita-visible-history-text", "version":1, "character":character,
            "anchor":fence.at, "selection_generation":fence.selection.generation,
        }))?;
        bytes.pop(); bytes.extend_from_slice(b",\"messages\":[");
        for (index, m) in captured.view.messages().iter().enumerate() {
            let role = match m.role { MessageRole::User=>"user", MessageRole::Assistant=>"assistant", MessageRole::System=>"system" };
            if m.content.len() > 8 * 1024 * 1024 { return Err(ConversationError::HistoryExportLimit); }
            let record = serde_json::to_vec(&serde_json::json!({"event_id":m.event_id,"sequence":m.sequence,"learned_at":m.learned_at,"role":role,"speaker":m.speaker,"content":m.content}))?;
            if bytes.len().saturating_add(record.len()).saturating_add(5)>8*1024*1024 { return Err(ConversationError::HistoryExportLimit); }
            if index>0 {bytes.push(b',');} bytes.extend(record);
        }
        bytes.extend_from_slice(b"]}\n");
        self.require_history_fence(fence)?;
        Ok(bytes)
    }

    /// Settings history is independent of the selected chat character. A first
    /// page captures the current Timeline fence; subsequent pages retain it.
    pub async fn character_history_page(
        &self,
        character: CharacterId,
        fence: Option<(ContextAnchor, TimelineSelection)>,
        offset: usize,
    ) -> Result<ConversationHistoryPage, ConversationError> {
        let (at, selection) = match fence {
            Some(fence) => fence,
            None => {
                let timeline = self.timeline.lock().map_err(|_| ConversationError::TimelineUnavailable)?;
                (timeline.anchor(), timeline.selection())
            }
        };
        self.history_page(character, at, selection, offset).await
    }

    /// Reads at most 200 older visible messages from one immutable Timeline prefix.
    /// Both the branch head and its selection generation must match at both ends
    /// of the asynchronous capture; a stale page is never silently rebased.
    pub async fn history_page(
        &self,
        character: CharacterId,
        at: ContextAnchor,
        expected: TimelineSelection,
        offset: usize,
    ) -> Result<ConversationHistoryPage, ConversationError> {
        {
            let timeline = self
                .timeline
                .lock()
                .map_err(|_| ConversationError::TimelineUnavailable)?;
            if timeline.anchor() != at || timeline.selection() != expected {
                return Err(ConversationError::StalePreview);
            }
        }
        let captured = self.characters.context(character, at).await?;
        let timeline = self
            .timeline
            .lock()
            .map_err(|_| ConversationError::TimelineUnavailable)?;
        if timeline.anchor() != at || timeline.selection() != expected {
            return Err(ConversationError::StalePreview);
        }
        let total = captured.view.count();
        Ok(ConversationHistoryPage {
            character,
            at,
            selection: expected,
            offset,
            total,
            messages: captured.view.message_page(200, offset),
        })
    }

    /// Returns a fixed-prefix character view and independent request observations.
    /// A terminal request alone does not prove membership in the selected branch.
    pub async fn snapshot(
        &self,
        character: CharacterId,
    ) -> Result<ConversationSnapshot, ConversationError> {
        let requests = self.chat.snapshot();
        let (at, selection) = {
            let timeline = self
                .timeline
                .lock()
                .map_err(|_| ConversationError::TimelineUnavailable)?;
            (timeline.anchor(), timeline.selection())
        };
        let view = self.characters.context(character, at).await?;
        let settings = self.settings.snapshot_all()?;
        let assigned = settings
            .values
            .characters
            .for_character(character)
            .presets
            .reply;
        let preset = match assigned {
            PresetSelection::Active => settings.values.presets.active,
            PresetSelection::Specific(id) => id,
        };
        let model = self
            .presets
            .get(preset)
            .and_then(|value| value.ok_or(PresetCatalogError::NotFound(preset)))
            .map(|resolved| resolved.template().model().to_owned());
        let preset_name = self
            .presets
            .observe()
            .borrow()
            .entries
            .get(&preset)
            .map(|record| record.name.clone());
        let messages = view.view.messages();
        let actionable_messages = messages.iter().map(|m| m.event_id).collect();
        Ok(ConversationSnapshot {
            group:None,
            character,
            at,
            selection,
            state: view.state,
            messages,
            actionable_messages,
            participants: Default::default(),
            accepted_replies: view.accepted_replies,
            requests,
            settings,
            preset,
            preset_name,
            model,
        })
    }
}

#[cfg(all(test, feature = "sqlite-system"))]
mod capture_tests {
    use super::*;
    use crate::{
        app::{ApplicationConfig, ApplicationLifecycle, RuntimeLimits},
        generation::{GenerationProvider, ResponseGenerator, gemini::GeminiProvider},
        timeline::domain::parse_message_content,
    };

    #[tokio::test]
    #[ignore = "requires ffmpeg in PATH"]
    async fn synthetic_capture_stages_frames_then_commits_one_visible_message() {
        let directory =
            std::env::temp_dir().join(format!("neuromita-capture-{}", uuid::Uuid::new_v4()));
        let provider: Arc<dyn GenerationProvider> = Arc::new(GeminiProvider::new().unwrap());
        let limit = std::num::NonZeroUsize::new(8).unwrap();
        let mut config = ApplicationConfig::persistent_unconfigured(
            ResponseGenerator::new([provider]).unwrap(),
            RuntimeLimits {
                request_queue: limit,
                discovery_buffer: limit,
                character_commands: limit,
                presenter_updates: limit,
                retained_finished: limit,
            },
            "127.0.0.1:0".parse().unwrap(),
            &directory,
        )
        .unwrap();
        config.video_capture = Some(VideoCapture::test_ffmpeg());
        let app = ApplicationLifecycle::start(config).await.unwrap();
        let presenter = &app.presenter().conversation;
        let stop = CancellationToken::new();
        let before = presenter.current_fence().unwrap();
        let preview = presenter
            .prepare_capture(CharacterId::Crazy, VideoSource::Fixture, 3, &stop)
            .await
            .unwrap();
        assert_eq!(preview.frames().len(), 3);
        assert_eq!(presenter.current_fence().unwrap(), before);
        assert!(!directory.join("TimelineAssets/objects").exists());
        let event = presenter
            .commit_capture(&preview, "test frame".into())
            .unwrap();
        assert!(
            presenter
                .commit_capture(&preview, "stale frame".into())
                .is_err()
        );
        let event = presenter
            .snapshot(CharacterId::Crazy)
            .await
            .unwrap()
            .messages
            .into_iter()
            .find(|message| message.event_id == event)
            .unwrap();
        let parts = parse_message_content(&event.fields["content"]).unwrap();
        assert_eq!(
            parts.iter().filter(|part| part.asset().is_some()).count(),
            3
        );
        assert!(
            presenter
                .snapshot(CharacterId::Kind)
                .await
                .unwrap()
                .messages
                .is_empty()
        );
        stop.cancel();
        assert!(
            presenter
                .prepare_capture(CharacterId::Crazy, VideoSource::Fixture, 3, &stop)
                .await
                .is_err()
        );
        app.shutdown().await.unwrap();
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
