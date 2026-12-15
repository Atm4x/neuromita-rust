use super::{image_policy::{physical_side, static_limits}, sandbox_projection::{ComposerUi, ConversationUi}, state::{Connection, Page, State}};
use crate::desktop_common::{
    contracts::capture::{Action, View},
    contracts::{ChatOrigin, ChatSubmission, Command},
};
use neuromita::{presentation::ConversationChange, request::TimelineFence, timeline::{EventId, domain::MessageRole}};
use rune::{AppHandle, Image, ImageCache};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
enum SubmissionKind {
    Text,
    File(String),
    Capture(Uuid),
}

#[derive(Debug, PartialEq, Eq)]
struct Pending {
    ticket: Uuid,
    origin: ChatOrigin,
    text: String,
    kind: SubmissionKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum InspectorTab {
    #[default]
    Session,
    State,
    Debug,
    Actions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChangeKind {
    Clear,
    Reset,
    Hide(EventId),
    Revise(EventId),
}

impl ChangeKind {
    fn command(self) -> Option<ConversationChange> {
        match self {
            Self::Clear => Some(ConversationChange::ClearMessages),
            Self::Reset => Some(ConversationChange::ResetContext),
            _ => None,
        }
    }

    fn matches(self, operation: &ConversationChange) -> bool {
        match (self, operation) {
            (Self::Clear, ConversationChange::ClearMessages) | (Self::Reset, ConversationChange::ResetContext) => true,
            (Self::Hide(id), ConversationChange::HideMessage(other)) |
            (Self::Revise(id), ConversationChange::ReviseMessage(other, _)) => id == *other,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChangePhase {
    Preview,
    Confirm(usize),
    Finishing { confirm: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChangeFlow {
    pub ticket: Uuid,
    pub origin: ChatOrigin,
    pub kind: ChangeKind,
    pub phase: ChangePhase,
}

pub(super) struct StagedFile {
    pub path: String,
    pub preview: Option<Image>,
}

const THUMB_CAP: u32 = 512;
const TIMELINE_SOURCE_PIXELS: u64 = 16 * 1024 * 1024;
const LOCAL_SOURCE_PIXELS: u64 = 8192 * 8192;

#[derive(Clone, Copy, PartialEq, Eq)]
struct MediaScale { tile: u32, capture: u32, file: u32 }
impl MediaScale {
    fn new(scale: f32) -> Self {
        Self { tile: physical_side(128.0, scale, THUMB_CAP), capture: physical_side(120.0, scale, THUMB_CAP), file: physical_side(64.0, scale, THUMB_CAP) }
    }
}

#[derive(Default)]
struct MediaReadiness { capture: usize, file: bool, dialog: bool }

pub(super) struct SandboxUi {
    pub inspector: InspectorTab,
    pub inspector_open: bool,
    pub chat_at_bottom: bool,
    pub conversation: ConversationUi,
    pub messages: super::sandbox_messages::MessageUi,
    pub thumbnail_retry: super::sandbox_thumbnails::ThumbnailRetry,
    pub message_timezone: Option<chrono_tz::Tz>,
    pub character_menu: bool,
    pub roster_edit: Option<Vec<neuromita::character::CharacterId>>,
    roster_pending: Option<Uuid>,
    pub scope_pending: bool,
    pub change: Option<ChangeFlow>,
    pub diagnostics: super::sandbox_diagnostics::DiagnosticsUi,
    pub capture: Option<View>,
    pub attach_menu_open: bool,
    pub capture_preview_open: bool,
    pub images: Vec<Image>,
    pub file: Option<StagedFile>,
    cache: ImageCache,
    waker: rune::Waker,
    media_scale: MediaScale,
    readiness: MediaReadiness,
    decoded_id: Option<Uuid>,
    capture_pending: Option<(Uuid, ChatOrigin)>,
    pending: Option<Pending>,
    pub composer: ComposerUi,
}

impl Default for SandboxUi {
    fn default() -> Self {
        Self {
            inspector: InspectorTab::Session,
            inspector_open: false,
            chat_at_bottom: true,
            conversation: ConversationUi::default(),
            messages: Default::default(),
            thumbnail_retry: Default::default(),
            message_timezone: iana_time_zone::get_timezone().ok().and_then(|zone|zone.parse().ok()),
            character_menu: false,
            roster_edit:None,
            roster_pending:None,
            scope_pending:false,
            change: None,
            diagnostics: Default::default(),
            capture: None,
            attach_menu_open: false,
            capture_preview_open: false,
            images: Vec::new(),
            file: None,
            cache: ImageCache::new(Arc::new(|| {})),
            waker: Arc::new(|| {}),
            media_scale: MediaScale::new(1.0),
            readiness: MediaReadiness::default(),
            decoded_id: None,
            capture_pending: None,
            pending: None,
            composer: ComposerUi::default(),
        }
    }
}

impl SandboxUi {
    pub fn install_waker(&mut self, handle: AppHandle<State>) {
        self.waker = Arc::new(move || handle.wake());
        self.cache = ImageCache::new(self.waker.clone());
    }

    fn file_preview(&self, path: &str) -> Option<Image> {
        neuromita::timeline::file_attachments::file_media_type(std::path::Path::new(path)).starts_with("image/")
            .then(|| ImageCache::new(self.waker.clone()).file_scaled_with_limits(path, self.media_scale.file as f32, 1.0, static_limits(THUMB_CAP, LOCAL_SOURCE_PIXELS)))
    }

    fn refresh_capture_images(&mut self) {
        self.images = self.capture.as_ref().filter(|v| v.preview_id.is_some()).into_iter()
            .flat_map(|v| v.frames.iter())
            .map(|frame| self.cache.load_scaled_with_limits(frame.bytes(), self.media_scale.capture as f32, 1.0, static_limits(THUMB_CAP, LOCAL_SOURCE_PIXELS)))
            .collect();
        self.readiness.capture = self.images.iter().filter(|image| image.is_ready()).count();
    }

    fn refresh_file_preview(&mut self) {
        if let Some(file) = &self.file {
            let preview = self.file_preview(&file.path);
            self.readiness.file = preview.as_ref().is_some_and(Image::is_ready);
            self.file.as_mut().unwrap().preview = preview;
        }
    }

    pub fn enter_media(&mut self) {
        self.refresh_capture_images();
        self.refresh_file_preview();
    }

    pub fn leave_media(&mut self) {
        self.images.clear();
        if let Some(file) = &mut self.file { file.preview = None; }
        self.readiness = MediaReadiness::default();
    }

    pub fn set_media_scale(&mut self, scale: f32) -> bool {
        let next = MediaScale::new(scale);
        let old = std::mem::replace(&mut self.media_scale, next);
        if old == next { return false; }
        if old.tile != next.tile { self.messages.thumbnails.invalidate_decodes(); }
        if old.capture != next.capture { self.refresh_capture_images(); }
        if old.file != next.file { self.refresh_file_preview(); }
        true
    }

    pub fn poll_media_ready(&mut self) -> bool {
        let capture = self.images.iter().filter(|image| image.is_ready()).count();
        let file = self.file.as_ref().and_then(|file| file.preview.as_ref()).is_some_and(Image::is_ready);
        let dialog = self.messages.image.as_ref().and_then(|slot| slot.result.as_ref()).and_then(|result| result.as_ref().ok()).is_some_and(Image::is_ready);
        let changed = capture > self.readiness.capture || (file && !self.readiness.file) || (dialog && !self.readiness.dialog);
        self.readiness = MediaReadiness { capture, file, dialog };
        changed | self.messages.thumbnails.poll_ready()
    }

    pub fn observe_capture(&mut self, view: View, origin: Option<ChatOrigin>, active: bool) -> bool {
        if view.preview_origin.is_some() && view.preview_origin != origin {
            return false;
        }
        // Immutable preview frames are shared by the capture owner. Never compare JPEG payloads.
        if self.decoded_id==view.preview_id && self.capture.as_ref().is_some_and(|old| {
                old.available==view.available && old.cameras==view.cameras && old.camera_ids==view.camera_ids
                    && old.camera_inventory==view.camera_inventory && old.busy==view.busy
                    && old.preview_id==view.preview_id && old.preview_origin==view.preview_origin
                    && old.status==view.status && (Arc::ptr_eq(&old.frames,&view.frames) || (old.frames.is_empty()&&view.frames.is_empty()))
            }) { return false; }
        let changed = self.decoded_id != view.preview_id;
        if changed {
            self.capture_preview_open = false;
            self.decoded_id = view.preview_id;
        }
        self.capture = Some(view);
        if changed && active { self.refresh_capture_images(); }
        true
    }

    pub fn selection_changed(&mut self) {
        self.attach_menu_open = false;
        self.inspector_open = false;
        self.character_menu = false;
        self.roster_edit=None;
        self.roster_pending=None;
        self.scope_pending=true;
        self.messages.selection_changed();
        self.thumbnail_retry.reset();
        self.change = None;
        self.diagnostics = Default::default();
        self.pending = None;
        self.composer.reset_selection();
        self.file = None;
        self.capture_pending = None;
        self.decoded_id = None;
        self.capture_preview_open = false;
        self.images.clear();
        self.readiness = MediaReadiness::default();
        if self
            .capture
            .as_ref()
            .is_some_and(|v| v.busy || v.preview_id.is_some())
        {
            self.capture = None;
        }
    }

    pub fn interrupted(&mut self) {
        self.selection_changed();
        self.capture = None;
    }

    pub fn message_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn capture_busy(&self) -> bool {
        self.capture_pending.is_some() || self.capture.as_ref().is_some_and(|v| v.busy)
    }
    pub fn has_preview(&self) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|v| v.preview_id.is_some())
    }
    pub fn media_idle(&self) -> bool {
        self.change.is_none() && !self.message_pending() && !self.capture_busy() && !self.has_preview()
    }

    pub fn finish_preview(&mut self, ticket: Uuid, origin: ChatOrigin, result: Result<(ConversationChange, usize), String>) -> Option<Result<(), String>> {
        let flow = self.change.as_mut().filter(|flow| flow.ticket == ticket && flow.origin == origin && flow.phase == ChangePhase::Preview)?;
        match result {
            Ok((operation, count)) if flow.kind.matches(&operation) => { flow.phase = ChangePhase::Confirm(count); Some(Ok(())) }
            Ok(_) => None,
            Err(error) => { self.change = None; Some(Err(error)) }
        }
    }
    pub fn finish_change(&mut self, ticket: Uuid, origin: ChatOrigin, result: Result<(), String>) -> Option<Result<(), String>> {
        let flow = self.change.filter(|flow| flow.ticket == ticket && flow.origin == origin)?;
        let ChangePhase::Finishing { confirm } = flow.phase else { return None; };
        if result.is_ok() && confirm && matches!(flow.kind, ChangeKind::Revise(_)) { self.messages.edit = None; }
        self.change = None;
        Some(result)
    }

    pub fn decoded(&self) -> bool {
        !self.images.is_empty()
            && self
                .images
                .iter()
                .all(|i| i.is_ready() && i.error().is_none())
    }

    pub fn finish_submission(&mut self, ticket: Uuid, origin: ChatOrigin, capture: bool, result: Result<(), String>) -> Option<Result<String, String>> {
        if !self.pending.as_ref().is_some_and(|pending| pending.ticket == ticket && pending.origin == origin
            && matches!(pending.kind, SubmissionKind::Capture(_)) == capture) { return None; }
        let pending = self.pending.take().expect("matching submission");
        Some(result.map(|()| {
            if let SubmissionKind::File(path) = pending.kind
                && self.file.as_ref().is_some_and(|file| file.path == path) {
                self.file = None;
            }
            pending.text
        }))
    }

    pub fn finish_capture(&mut self, ticket: Uuid, origin: ChatOrigin, result: Result<(), String>) -> Option<Result<Option<String>, String>> {
        if self.capture_pending != Some((ticket, origin)) { return None; }
        self.capture_pending = None;
        Some(if self.pending.as_ref().is_some_and(|pending| pending.ticket == ticket) {
            self.finish_submission(ticket, origin, true, result).expect("matching capture submission").map(Some)
        } else { result.map(|()| None) })
    }

    pub fn finish_roster(&mut self, ticket: Uuid, origin: ChatOrigin, result: &Result<neuromita::presentation::ChatSelection, String>) -> bool {
        if self.roster_pending != Some(ticket) { return false; }
        if result.as_ref().is_ok_and(|selected| selected.revision != origin.selection_revision || selected.character != origin.character) {
            // A real change is settled by the canonical selection observation.
            return false;
        }
        self.roster_pending = None;
        true
    }

}

impl State {
    /// One ingress for conversation observations. Domain identity remains in Presenter.
    pub(super) fn observe_conversation(&mut self, origin: ChatOrigin, next: Box<neuromita::presentation::ConversationSnapshot>) -> Option<super::sandbox_projection::ConversationObservation> {
        if self.origin() != Some(origin) { return None; }
        let ui = &mut self.sandbox_ui;
        let mut observation = ui.conversation.observe(next);
        let was_pending = std::mem::take(&mut ui.scope_pending);
        observation.changed |= was_pending;
        observation.stream_text_only &= !was_pending;
        if observation.reset { ui.chat_at_bottom = true; ui.thumbnail_retry.reset(); }
        if observation.reset || observation.timeline_changed {
            let next = ui.conversation.snapshot().expect("admitted snapshot");
            let fence = TimelineFence { at: next.at, selection: next.selection };
            ui.messages.observe(next, ui.conversation.history(), observation.reset, fence);
        }
        Some(observation)
    }

    pub fn sandbox_live(&self) -> bool {
        !self.preview
            && self.origin().is_some()
            && !self.sandbox_ui.scope_pending
            && self.sandbox_ui.roster_pending.is_none()
            && matches!(self.connection, Connection::Connected(_))
    }

    pub(super) fn camera_controls_ready(&self) -> bool {
        self.sandbox_live()
            && self.sandbox_ui.capture.as_ref().is_some_and(|view| view.available)
            && self.sandbox_ui.media_idle()
            && self.sandbox_ui.file.is_none()
    }

    pub fn group_busy(&self)->bool { self.sandbox_ui.conversation.snapshot().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|t.busy()) }
    pub fn group_mode(&self)->bool { self.sandbox_ui.conversation.snapshot().is_some_and(|snapshot|snapshot.group.is_some()) }
    pub fn chat_roster(&self)->Option<neuromita::presentation::ChatRoster> {
        self.sandbox_ui.conversation.snapshot().map(|snapshot|snapshot.group.as_ref().map_or_else(||neuromita::presentation::ChatRoster::single(snapshot.character),|group|group.roster))
    }
    pub fn sandbox_select_roster(&mut self, roster:neuromita::presentation::ChatRoster) {
        if !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() || self.chat_roster()==Some(roster) {return;}
        let ticket = Uuid::new_v4();
        if let Some(origin)=self.origin() && self.dispatch(Command::SelectRoster(ticket,origin,roster)) {
            self.sandbox_ui.roster_pending=Some(ticket);
        }
    }

    pub fn sandbox_finish_roster(&mut self) {
        if !self.sandbox_ui.character_menu {return;}
        self.sandbox_ui.character_menu=false;
        let roster=self.sandbox_ui.roster_edit.take().and_then(|members|neuromita::presentation::ChatRoster::new(members).ok())
            .or_else(||self.selection.map(|v|neuromita::presentation::ChatRoster::single(v.character)));
        if let Some(roster)=roster {self.sandbox_select_roster(roster);}
    }

    pub fn sandbox_change(&mut self, kind: ChangeKind) {
        if (self.group_mode() && matches!(kind, ChangeKind::Reset)) || self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() || self.sandbox_ui.conversation.snapshot().is_none() {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        let Some(operation) = kind.command() else { return; };
        let snapshot = self.sandbox_ui.conversation.snapshot().expect("live conversation");
        let fence = TimelineFence { at:snapshot.at, selection:snapshot.selection };
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::PreviewAt(ticket, origin, fence, operation)) {
            self.sandbox_ui.inspector_open = false;
            self.sandbox_ui.change = Some(ChangeFlow { ticket, origin, kind, phase: ChangePhase::Preview });
        }
    }

    pub fn sandbox_open_image(&mut self, id: EventId, part: usize) {
        if !self.sandbox_live() || self.page != Page::Sandbox { return; }
        let Some(snapshot) = self.sandbox_ui.conversation.snapshot() else { return; };
        let Some(asset) = self.sandbox_ui.conversation.history().message(snapshot,id).and_then(|message|super::sandbox_messages::image_reference(message,part)) else { return; };
        let fence = TimelineFence { at:snapshot.at, selection:snapshot.selection };
        let origin = self.origin().expect("live sandbox");
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::ReadMessageImage(origin,fence,id,part,ticket)) {
            self.sandbox_ui.readiness.dialog = false;
            self.sandbox_ui.messages.image = Some(super::sandbox_messages::MessageImage { event:id, part, asset, ticket, result:None });
        }
    }

    pub fn sandbox_image_result(&mut self, ticket: Uuid, result: Result<Vec<u8>, String>) -> bool {
        let fence = self.sandbox_ui.conversation.snapshot().map(|s| TimelineFence { at:s.at, selection:s.selection });
        let ui = &mut self.sandbox_ui;
        let limits = static_limits(1280, TIMELINE_SOURCE_PIXELS);
        if let Some(image) = ui.messages.image.as_mut().filter(|image|image.ticket==ticket) {
            image.result = Some(result.map(|bytes|ui.cache.load_scaled_with_limits(bytes,1280.0,1.0,limits)));
            ui.readiness.dialog = image.result.as_ref().and_then(|result| result.as_ref().ok()).is_some_and(Image::is_ready);
            return true;
        }
        ui.messages.thumbnails.receive(ticket,fence,||result.map(|bytes|ui.cache.load_scaled_with_limits(bytes,ui.media_scale.tile as f32,1.0,static_limits(THUMB_CAP, TIMELINE_SOURCE_PIXELS))))
    }

    pub fn sandbox_thumbnail_visibility(&mut self, origin: Option<ChatOrigin>, selection: neuromita::timeline::selection::TimelineSelection, key: super::sandbox_thumbnails::ThumbnailKey, visible: bool) {
        if self.page != Page::Sandbox || !self.sandbox_live() || self.origin() != origin { return; }
        let Some(snapshot) = self.sandbox_ui.conversation.snapshot() else { return; };
        if snapshot.selection != selection || (visible && !key.matches(self.sandbox_ui.conversation.history().message(snapshot,key.event))) { return; }
        self.sandbox_ui.messages.thumbnails.visibility(key,visible);
        self.queue_thumbnail();
    }

    pub fn sandbox_message_edit(&mut self, id: EventId) {
        if self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() { return; }
        let Some(snapshot) = self.sandbox_ui.conversation.snapshot() else { return; };
        let Some(message) = self.sandbox_ui.conversation.history().message(snapshot,id).filter(|message|snapshot.actionable_messages.contains(&id) && message.role==MessageRole::User && message.speaker.as_deref()==Some("player") && message.fields.get("content").is_some_and(serde_json::Value::is_string)) else { return; };
        self.sandbox_ui.messages.edit = Some(super::sandbox_messages::MessageEdit {
            event: id,
            fence: TimelineFence { at: snapshot.at, selection: snapshot.selection },
            original: message.content.clone(),
            text: rune::TextEdit::new(&message.content),
        });
    }

    pub fn sandbox_save_message_edit(&mut self) {
        let Some(edit) = self.sandbox_ui.messages.edit.as_ref() else { return; };
        if edit.text.text.trim().is_empty() || edit.text.text == edit.original { return; }
        let Some(snapshot)=self.sandbox_ui.conversation.snapshot() else { return; };
        let same_original=snapshot.selection==edit.fence.selection && snapshot.actionable_messages.contains(&edit.event) && self.sandbox_ui.conversation.history().message(snapshot,edit.event).is_some_and(|m|m.content==edit.original && m.fields.get("content").is_some_and(serde_json::Value::is_string));
        if !same_original { self.error=Some("Original message changed; cancel and reopen the editor".into()); return; }
        let (id, fence, text) = (edit.event, TimelineFence{at:snapshot.at,selection:snapshot.selection}, edit.text.text.clone());
        self.sandbox_message_change(ChangeKind::Revise(id), fence, ConversationChange::ReviseMessage(id, text));
    }

    pub fn sandbox_hide_message(&mut self, id: EventId, fence: TimelineFence) {
        self.sandbox_message_change(ChangeKind::Hide(id), fence, ConversationChange::HideMessage(id));
    }

    fn sandbox_message_change(&mut self, kind: ChangeKind, fence: TimelineFence, operation: ConversationChange) -> bool {
        if self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() { return false; }
        let Some(snapshot) = self.sandbox_ui.conversation.snapshot() else { return false; };
        if snapshot.at != fence.at || snapshot.selection != fence.selection {
            self.error = Some("Conversation changed; review the message again".into());
            return false;
        }
        if matches!(kind, ChangeKind::Hide(id) | ChangeKind::Revise(id) if !snapshot.actionable_messages.contains(&id)) { return false; }
        let origin = self.origin().expect("live sandbox");
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::PreviewAt(ticket, origin, fence, operation)) {
            self.sandbox_ui.inspector_open = false;
            self.sandbox_ui.change = Some(ChangeFlow { ticket, origin, kind, phase: ChangePhase::Preview });
            true
        } else { false }
    }

    pub fn sandbox_decide_change(&mut self, confirm: bool) {
        let Some(flow) = self.sandbox_ui.change else { return; };
        if self.origin() != Some(flow.origin) || matches!(flow.phase,ChangePhase::Finishing{..}) ||
            (confirm && !matches!(flow.phase, ChangePhase::Confirm(_))) { return; }
        let cmd = Command::DecideChangeAt(flow.ticket, flow.origin, confirm);
        if self.dispatch(cmd) {
            self.sandbox_ui.change = Some(ChangeFlow { phase: ChangePhase::Finishing{confirm}, ..flow });
        }
    }

    pub fn sandbox_diagnostics(&mut self) {
        if !self.sandbox_live() { return; }
        let origin = self.origin().expect("live sandbox");
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::DiagnosticView(origin, ticket)) {
            self.sandbox_ui.inspector = InspectorTab::Debug;
            self.sandbox_ui.inspector_open = false;
            self.sandbox_ui.diagnostics.begin(ticket);
        }
    }

    pub fn sandbox_open_character_settings(&mut self, history: bool) {
        let Some(selection) = self.selection else { return; };
        self.navigate(Page::Settings);
        self.select_settings_tab(super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Characters));
        self.character_select(selection.character);
        if history && self.characters_ui.selected == selection.character {
            self.character_history(0, true);
        }
    }

    pub fn can_send_draft(&self) -> bool {
        self.sandbox_live()
            && self.inline_speech_partial().is_none()
            && !self.group_busy()
            && self.sandbox_ui.media_idle()
            && self.sandbox_ui.file.is_none()
            && !self.sandbox_ui.composer.rejected()
            && !self.sandbox_ui.composer.editor.text.trim().is_empty()
    }

    pub fn submit_message(&mut self) {
        if !self.can_send_draft() {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        let text = self.sandbox_ui.composer.editor.text.clone();
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::SubmitChat(ticket, origin, ChatSubmission::Text(text.clone()))) {
            self.sandbox_ui.attach_menu_open = false;
            self.sandbox_ui.pending = Some(Pending { ticket, origin, text, kind: SubmissionKind::Text });
        }
    }

    pub(super) fn can_attach(&self) -> bool {
        self.page == Page::Sandbox && !self.onboarding.requires_consent && !self.onboarding.requires_guide
            && self.sandbox_live() && !self.group_busy() && self.sandbox_ui.media_idle() && self.sandbox_ui.file.is_none()
    }

    pub(super) fn choose_sandbox_file(&mut self, epoch: u64, title: String, tx: &mut rune::Tx) {
        if self.navigation_epoch() != epoch || !self.can_attach() { tx.live_only(); return; }
        let Some(origin) = self.origin() else { tx.live_only(); return; };
        self.sandbox_ui.attach_menu_open = false;
        tx.open_file(rune::FileDialogOptions { title, ..Default::default() }, move |s: &mut State, result, tx| {
            if s.navigation_epoch() != epoch || s.origin() != Some(origin) || !s.can_attach() { tx.live_only(); return; }
            match result {
                Ok(Some(path)) => s.stage_file(origin, path),
                Ok(None) => tx.live_only(),
                Err(error) => s.error = Some(error.to_string()),
            }
        });
    }

    pub fn stage_file(&mut self, origin: ChatOrigin, path: PathBuf) {
        if self.group_busy() || self.page != Page::Sandbox
            || self.origin() != Some(origin)
            || !self.sandbox_live()
            || !self.sandbox_ui.media_idle()
        {
            return;
        }
        match path.into_os_string().into_string() {
            Ok(path) => {
                let preview=self.sandbox_ui.file_preview(&path);
                self.sandbox_ui.readiness.file = preview.as_ref().is_some_and(Image::is_ready);
                self.sandbox_ui.file=Some(StagedFile{path,preview});
            },
            Err(_) => self.error = Some("File path is not valid Unicode".into()),
        }
    }

    pub fn commit_file(&mut self) {
        if self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.composer.rejected() {
            return;
        }
        let Some(path) = self.sandbox_ui.file.as_ref().map(|file|file.path.clone()) else {
            return;
        };
        let origin = self.origin().expect("live sandbox");
        let text = self.sandbox_ui.composer.editor.text.clone();
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::SubmitChat(ticket, origin, ChatSubmission::File(text.clone(), path.clone()))) {
            self.sandbox_ui.pending = Some(Pending { ticket, origin, text, kind: SubmissionKind::File(path) });
        }
    }

    pub fn capture_action(&mut self, action: Action) {
        if self.group_busy() || !self.sandbox_live() || self.sandbox_ui.message_pending() || self.sandbox_ui.change.is_some() {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        let Some(view) = &self.sandbox_ui.capture else {
            return;
        };
        let allowed = match &action {
            Action::Discard => self.sandbox_ui.capture_busy() || self.sandbox_ui.has_preview(),
            Action::Commit(..) => false,
            Action::Screen(_) if !self.settings.as_ref().is_some_and(|v| v.values.capture.screen_allowed) => false,
            Action::SelectedCamera if !self.settings.as_ref().is_some_and(|v| v.values.capture.webcam_allowed) => false,
            #[cfg(feature = "gui")]
            Action::Save(_) => false,
            _ => view.available && self.sandbox_ui.media_idle() && self.sandbox_ui.file.is_none(),
        };
        let ticket = Uuid::new_v4();
        if allowed && self.dispatch(Command::CaptureAt(ticket, origin, action)) {
            self.sandbox_ui.attach_menu_open = false;
            self.sandbox_ui.capture_pending = Some((ticket, origin));
        }
    }

    pub fn commit_capture(&mut self, expected: Uuid) {
        if self.group_busy() || !self.sandbox_live()
            || self.sandbox_ui.message_pending()
            || self.sandbox_ui.change.is_some()
            || self.sandbox_ui.capture_busy()
            || !self.sandbox_ui.decoded()
            || self.sandbox_ui.composer.rejected()
        {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        if !self
            .sandbox_ui
            .capture
            .as_ref()
            .is_some_and(|v| v.preview_id == Some(expected) && v.preview_origin == Some(origin))
        {
            return;
        }
        let text = self.sandbox_ui.composer.editor.text.clone();
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::CaptureAt(
            ticket, origin, Action::Commit(expected, text.clone()),
        )) {
            self.sandbox_ui.pending = Some(Pending { ticket, origin, text, kind: SubmissionKind::Capture(expected) });
            self.sandbox_ui.capture_pending = Some((ticket, origin));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::character::CharacterId;
    fn origin(revision: u64) -> ChatOrigin {
        ChatOrigin {
            character: CharacterId::Crazy,
            selection_revision: revision,
        }
    }

    #[test]
    fn attachment_receipts_are_bound_to_ticket_and_origin_and_failure_preserves_file() {
        let mut ui = SandboxUi::default();
        ui.file = Some(StagedFile{path:"one.jpg".into(),preview:None});
        let first = Uuid::new_v4();
        ui.pending = Some(Pending { ticket:first, origin:origin(7), text:"draft".into(), kind:SubmissionKind::File("one.jpg".into()) });
        assert!(ui.finish_submission(first, origin(9), false, Ok(())).is_none());
        assert!(ui.finish_submission(Uuid::new_v4(), origin(7), false, Ok(())).is_none());
        assert!(ui.finish_submission(first, origin(7), true, Ok(())).is_none());
        assert!(ui.message_pending());
        assert_eq!(ui.finish_submission(first, origin(7), false, Err("failed".into())), Some(Err("failed".into())));
        assert_eq!(ui.file.as_ref().map(|f|f.path.as_str()), Some("one.jpg"));
        assert!(!ui.message_pending());
        let second = Uuid::new_v4();
        ui.pending = Some(Pending { ticket:second, origin:origin(7), text:"draft".into(), kind:SubmissionKind::File("one.jpg".into()) });
        assert!(ui.finish_submission(first, origin(7), false, Ok(())).is_none());
        assert!(ui.finish_submission(first, origin(7), false, Err("old failure".into())).is_none());
        assert_eq!(ui.finish_submission(second, origin(7), false, Ok(())), Some(Ok("draft".into())));
        assert!(ui.file.is_none());
    }

    #[test]
    fn selection_change_invalidates_pending_attachments() {
        let mut ui = SandboxUi::default();
        let ticket = Uuid::new_v4();
        ui.pending = Some(Pending { ticket, origin:origin(1), text:"same".into(), kind:SubmissionKind::Capture(Uuid::new_v4()) });
        ui.capture_pending = Some((ticket,origin(1)));
        ui.file = Some(StagedFile{path:"file.jpg".into(),preview:None});
        ui.selection_changed();
        assert!(ui.finish_capture(ticket,origin(1),Ok(())).is_none());
        assert!(ui.file.is_none());
        assert!(!ui.message_pending());
    }

    #[test]
    fn capture_observation_cannot_finish_a_command_or_reused_draft() {
        let mut ui=SandboxUi::default();
        let ticket=Uuid::new_v4();
        let owner=origin(1);
        ui.capture_pending=Some((ticket,owner));
        let view=|status:&str| View{available:true,cameras:vec![],camera_ids:vec![],camera_inventory:Uuid::nil(),busy:false,frames:Arc::from([]),preview_id:None,preview_origin:None,status:status.into()};
        assert!(ui.observe_capture(view("initial"),Some(owner),false));
        assert!(ui.observe_capture(view("later observation"),Some(owner),false));
        assert!(ui.capture_busy());
        assert!(ui.finish_capture(ticket,origin(2),Ok(())).is_none());
        assert!(ui.finish_capture(Uuid::new_v4(),owner,Ok(())).is_none());
        assert_eq!(ui.finish_capture(ticket,owner,Ok(())),Some(Ok(None)));
        assert!(!ui.capture_busy());
        let second=Uuid::new_v4();
        ui.capture_pending=Some((second,owner));
        assert!(ui.finish_capture(ticket,owner,Err("old".into())).is_none());
        assert!(ui.capture_busy());
        assert_eq!(ui.finish_capture(second,owner,Err("failed".into())),Some(Err("failed".into())));
        assert!(!ui.capture_busy());
    }

    #[test]
    fn roster_and_confirmation_receipts_have_terminal_and_interruption_paths() {
        let mut ui=SandboxUi::default();
        let owner=origin(1);
        let roster=Uuid::new_v4();
        ui.roster_pending=Some(roster);
        let same=neuromita::presentation::ChatSelection{character:owner.character,revision:owner.selection_revision};
        assert!(!ui.finish_roster(Uuid::new_v4(),owner,&Ok(same)));
        assert!(ui.finish_roster(roster,owner,&Ok(same)));
        assert!(ui.roster_pending.is_none());
        ui.roster_pending=Some(roster);
        assert!(!ui.finish_roster(roster,owner,&Ok(neuromita::presentation::ChatSelection{revision:2,..same})));
        ui.selection_changed();
        assert!(ui.roster_pending.is_none());
        let ticket=Uuid::new_v4();
        ui.change=Some(ChangeFlow{ticket,origin:owner,kind:ChangeKind::Clear,phase:ChangePhase::Preview});
        assert_eq!(ui.finish_preview(ticket,owner,Err("stale fence".into())),Some(Err("stale fence".into())));
        assert!(ui.change.is_none());
        let second=Uuid::new_v4();
        ui.change=Some(ChangeFlow{ticket:second,origin:owner,kind:ChangeKind::Clear,phase:ChangePhase::Finishing{confirm:false}});
        assert!(ui.finish_preview(second,owner,Ok((ConversationChange::ClearMessages,1))).is_none());
        assert!(ui.finish_change(ticket,owner,Ok(())).is_none());
        assert_eq!(ui.finish_change(second,owner,Ok(())),Some(Ok(())));
        ui.change=Some(ChangeFlow{ticket:second,origin:owner,kind:ChangeKind::Clear,phase:ChangePhase::Finishing{confirm:true}});
        assert_eq!(ui.finish_change(second,owner,Err("stale preview".into())),Some(Err("stale preview".into())));
        ui.change=Some(ChangeFlow{ticket:second,origin:owner,kind:ChangeKind::Clear,phase:ChangePhase::Preview});
        ui.roster_pending=Some(roster);
        ui.pending=Some(Pending{ticket,origin:owner,text:"draft".into(),kind:SubmissionKind::Text});
        ui.capture_pending=Some((ticket,owner));
        ui.interrupted();
        assert!(ui.change.is_none() && ui.roster_pending.is_none() && !ui.message_pending() && !ui.capture_busy());
        assert!(ui.finish_submission(ticket,owner,false,Ok(())).is_none());
        assert!(ui.finish_capture(ticket,owner,Ok(())).is_none());
        assert!(ui.finish_preview(second,owner,Ok((ConversationChange::ClearMessages,1))).is_none());
        assert!(!ui.finish_roster(roster,owner,&Ok(same)));
    }

    #[test]
    fn staged_preview_is_bounded_dpi_aware_and_released_without_losing_path() {
        let path = std::env::temp_dir().join(format!("rune-staged-{}.png", Uuid::new_v4()));
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }
        let _cleanup = Cleanup(path.clone());
        rune::render::write_png(&path, 800, 400, &vec![255; 800 * 400 * 4]).unwrap();
        let mut ui = SandboxUi::default();
        let path_text = path.to_str().unwrap().to_owned();
        ui.file = Some(StagedFile { path: path_text.clone(), preview: None });
        ui.enter_media();
        let first = ui.file.as_ref().unwrap().preview.as_ref().unwrap().clone();
        assert_eq!(first.wait().unwrap(), [64, 32]);
        ui.readiness.file = false; // completion since last observation
        assert!(ui.poll_media_ready());
        assert!(!ui.poll_media_ready());
        assert!(ui.set_media_scale(1.25));
        assert_eq!(ui.file.as_ref().unwrap().preview.as_ref().unwrap().wait().unwrap(), [80, 40]);
        assert!(!ui.set_media_scale(1.25));
        ui.leave_media();
        assert!(ui.file.as_ref().unwrap().preview.is_none());
        assert_eq!(ui.file.as_ref().unwrap().path, path_text);
        rune::render::write_png(&path, 400, 800, &vec![255; 400 * 800 * 4]).unwrap();
        ui.enter_media();
        assert_eq!(ui.file.as_ref().unwrap().preview.as_ref().unwrap().wait().unwrap(), [40, 80]);
        assert_eq!(first.size(), Some([64, 32]));
        assert!(ui.set_media_scale(100.0));
        assert_eq!(ui.file.as_ref().unwrap().preview.as_ref().unwrap().wait().unwrap(), [256, 512]);
        ui.leave_media();
        assert!(ui.file.as_ref().unwrap().preview.is_none());
        assert!(!ui.poll_media_ready());
    }

}
