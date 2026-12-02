use super::{sandbox_projection::{DraftSync, HistoryWindow}, state::{Connection, Page, State}};
use crate::desktop_common::{
    capture::{Action, View},
    runtime::{ChatOrigin, Command},
};
use neuromita::{presentation::ConversationChange, request::TimelineFence, timeline::{EventId, domain::MessageRole}};
use rune::{AppHandle, Image, ImageCache};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
enum Pending {
    Send(ChatOrigin, String),
    AutoSend(ChatOrigin, String, Uuid),
    File(ChatOrigin, String, String),
    Capture(ChatOrigin, String, Uuid),
}

impl Pending {
    fn origin(&self) -> ChatOrigin {
        match self {
            Self::Send(o, _) | Self::AutoSend(o, ..) | Self::File(o, ..) | Self::Capture(o, ..) => *o,
        }
    }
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
    Finishing { confirm: bool, failed: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChangeFlow {
    pub origin: ChatOrigin,
    pub kind: ChangeKind,
    pub phase: ChangePhase,
}

pub(super) struct StagedFile {
    pub path: String,
    pub preview: Option<Image>,
}

pub(super) struct SandboxUi {
    pub inspector: InspectorTab,
    pub inspector_open: bool,
    pub chat_at_bottom: bool,
    pub history: HistoryWindow,
    pub messages: super::sandbox_messages::MessageUi,
    pub message_timezone: Option<chrono_tz::Tz>,
    pub character_menu: bool,
    pub roster_edit: Option<Vec<neuromita::character::CharacterId>>,
    pub roster_pending: Option<neuromita::presentation::ChatRoster>,
    pub scope_pending: bool,
    pub change: Option<ChangeFlow>,
    pub diagnostics: super::sandbox_diagnostics::DiagnosticsUi,
    pub capture: Option<View>,
    pub capture_open: bool,
    pub capture_preview_open: bool,
    pub count: u8,
    pub analysis_interval_secs: u32,
    pub images: Vec<Image>,
    pub file: Option<StagedFile>,
    cache: ImageCache,
    decoded_id: Option<Uuid>,
    capture_pending: bool,
    buffer_requested: bool,
    pending: Option<Pending>,
    pub draft_sync: DraftSync,
}

impl Default for SandboxUi {
    fn default() -> Self {
        Self {
            inspector: InspectorTab::Session,
            inspector_open: false,
            chat_at_bottom: true,
            history: HistoryWindow::default(),
            messages: Default::default(),
            message_timezone: iana_time_zone::get_timezone().ok().and_then(|zone|zone.parse().ok()),
            character_menu: false,
            roster_edit:None,
            roster_pending:None,
            scope_pending:false,
            change: None,
            diagnostics: Default::default(),
            capture: None,
            capture_open: false,
            capture_preview_open: false,
            count: 1,
            analysis_interval_secs: 30,
            images: Vec::new(),
            file: None,
            cache: ImageCache::new(Arc::new(|| {})),
            decoded_id: None,
            capture_pending: false,
            buffer_requested: false,
            pending: None,
            draft_sync: DraftSync::default(),
        }
    }
}

impl SandboxUi {
    pub(super) fn decode_inspection_image(&self, bytes: Vec<u8>) -> Image {
        self.cache.load_scaled_with_limits(bytes, 400.0, 1.0, rune::ImageLimits::new().with_max_pixels(16*1024*1024).with_max_alloc(64*1024*1024))
    }
    pub fn install_waker(&mut self, handle: AppHandle<State>) {
        self.cache = ImageCache::new(Arc::new(move || handle.update(|_, _| {})));
    }

    pub fn observe_capture(&mut self, view: View, origin: Option<ChatOrigin>) {
        if (view.preview_origin.is_some() && view.preview_origin != origin) || view.buffers.iter().any(|buffer| Some(buffer.origin) != origin) {
            return;
        }
        if self.decoded_id != view.preview_id {
            self.capture_preview_open = false;
            self.images = view
                .frames
                .iter()
                .map(|frame| self.cache.load_scaled(frame.bytes(), 240.0, 1.0))
                .collect();
            self.decoded_id = view.preview_id;
        }
        if matches!(self.pending, Some(Pending::Capture(..)))
            && (!view.status.is_empty() || view.preview_id.is_none())
        {
            self.pending = None;
        }
        self.capture_pending = false;
        self.capture = Some(view);
    }

    pub fn selection_changed(&mut self) {
        self.inspector_open = false;
        self.character_menu = false;
        self.roster_edit=None;
        self.roster_pending=None;
        self.scope_pending=true;
        self.messages.selection_changed();
        self.change = None;
        self.diagnostics = Default::default();
        self.pending = None;
        self.draft_sync.reset_selection();
        self.file = None;
        self.capture_pending = false;
        self.buffer_requested = false;
        self.decoded_id = None;
        self.capture_preview_open = false;
        self.images.clear();
        if self
            .capture
            .as_ref()
            .is_some_and(|v| v.busy || v.preview_id.is_some() || !v.buffers.is_empty())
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
    pub fn auto_send_ticket(&self) -> Option<Uuid> {
        match self.pending { Some(Pending::AutoSend(_, _, ticket)) => Some(ticket), _ => None }
    }
    pub fn ack_auto_cancel(&mut self, origin: ChatOrigin, ticket: Uuid) -> bool {
        if matches!(self.pending, Some(Pending::AutoSend(o, _, id)) if o == origin && id == ticket) {
            self.pending = None;
            true
        } else { false }
    }
    pub fn buffering(&self) -> bool {
        self.capture.as_ref().is_some_and(|v| !v.buffers.is_empty())
    }

    pub fn capture_busy(&self) -> bool {
        self.capture_pending || self.capture.as_ref().is_some_and(|v| v.busy)
    }
    pub fn has_preview(&self) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|v| v.preview_id.is_some())
    }
    pub fn media_idle(&self) -> bool {
        self.change.is_none() && !self.message_pending() && !self.capture_busy() && !self.has_preview()
    }

    pub fn observe_confirmation(&mut self, origin: ChatOrigin, value: Option<(ConversationChange, usize)>) {
        let Some(flow) = self.change.as_mut().filter(|flow| flow.origin == origin) else { return; };
        match value {
            None => {
                if matches!(flow.phase,ChangePhase::Finishing{confirm:true,failed:false}) && matches!(flow.kind,ChangeKind::Revise(_)) {
                    self.messages.edit=None;
                }
                self.change = None;
            }
            Some((operation, count)) if flow.phase == ChangePhase::Preview => {
                if flow.kind.matches(&operation) { flow.phase = ChangePhase::Confirm(count); }
            }
            _ => {}
        }
    }
    pub fn observe_change_error(&mut self, origin: ChatOrigin) {
        if let Some(flow)=self.change.as_mut().filter(|flow|flow.origin==origin)
            && let ChangePhase::Finishing{failed,..}=&mut flow.phase { *failed=true; }
    }

    pub fn decoded(&self) -> bool {
        !self.images.is_empty()
            && self
                .images
                .iter()
                .all(|i| i.is_ready() && i.error().is_none())
    }

    pub fn ack_sent(&mut self, origin: ChatOrigin, text: &str) -> bool {
        if !matches!(&self.pending, Some(Pending::Send(o, t) | Pending::AutoSend(o, t, _) | Pending::Capture(o, t, _)) if *o == origin && t == text)
        {
            return false;
        }
        self.pending = None;
        true
    }

    pub fn ack_file(&mut self, origin: ChatOrigin, text: &str, path: &str) -> bool {
        if !matches!(&self.pending, Some(Pending::File(o, t, p)) if *o == origin && t == text && p == path)
        {
            return false;
        }
        self.pending = None;
        if self.file.as_ref().is_some_and(|file|file.path==path) {
            self.file = None;
        }
        true
    }

    pub fn message_failed(&mut self, origin: ChatOrigin) {
        if self.pending.as_ref().is_some_and(|p| p.origin() == origin) {
            self.pending = None;
        }
    }
}

impl State {
    pub fn sandbox_live(&self) -> bool {
        !self.preview
            && self.origin().is_some()
            && !self.sandbox_ui.scope_pending
            && self.sandbox_ui.roster_pending.is_none()
            && matches!(self.connection, Connection::Connected(_))
    }

    pub fn group_busy(&self)->bool { self.conversation.as_ref().and_then(|v|v.group.as_ref()).and_then(|g|g.turn.as_ref()).is_some_and(|t|t.busy()) }
    pub fn group_mode(&self)->bool { self.conversation.as_ref().is_some_and(|snapshot|snapshot.group.is_some()) }
    pub fn chat_roster(&self)->Option<neuromita::presentation::ChatRoster> {
        self.conversation.as_ref().map(|snapshot|snapshot.group.as_ref().map_or_else(||neuromita::presentation::ChatRoster::single(snapshot.character),|group|group.roster))
    }
    pub fn sandbox_select_roster(&mut self, roster:neuromita::presentation::ChatRoster) {
        if !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() || self.chat_roster()==Some(roster) {return;}
        if let Some(origin)=self.origin() && self.dispatch(Command::SelectRoster(origin,roster)) {
            self.sandbox_ui.roster_pending=Some(roster);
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
        if (self.group_mode() && matches!(kind, ChangeKind::Reset)) || self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() || self.conversation.is_none() {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        let Some(operation) = kind.command() else { return; };
        let snapshot = self.conversation.as_ref().expect("live conversation");
        let fence = TimelineFence { at:snapshot.at, selection:snapshot.selection };
        if self.dispatch(Command::PreviewAt(origin, fence, operation)) {
            self.sandbox_ui.inspector_open = false;
            self.sandbox_ui.change = Some(ChangeFlow { origin, kind, phase: ChangePhase::Preview });
        }
    }

    pub fn sandbox_open_image(&mut self, id: EventId, part: usize) {
        if !self.sandbox_live() || self.page != Page::Sandbox { return; }
        let Some(snapshot) = &self.conversation else { return; };
        let Some(asset) = snapshot.messages.iter().find(|message|message.event_id==id).and_then(|message|super::sandbox_messages::image_reference(message,part)) else { return; };
        let fence = TimelineFence { at:snapshot.at, selection:snapshot.selection };
        let origin = self.origin().expect("live sandbox");
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::ReadMessageImage(origin,fence,id,part,ticket)) {
            self.sandbox_ui.messages.image = Some(super::sandbox_messages::MessageImage { event:id, part, asset, ticket, result:None });
        }
    }

    pub fn sandbox_image_result(&mut self, ticket: Uuid, result: Result<Vec<u8>, String>) -> bool {
        let fence = self.conversation.as_ref().map(|s| TimelineFence { at:s.at, selection:s.selection });
        let ui = &mut self.sandbox_ui;
        let limits = rune::ImageLimits::new().with_max_pixels(16*1024*1024).with_max_alloc(64*1024*1024);
        if let Some(image) = ui.messages.image.as_mut().filter(|image|image.ticket==ticket) {
            image.result = Some(result.map(|bytes|ui.cache.load_scaled_with_limits(bytes,1280.0,1.0,limits)));
            return true;
        }
        ui.messages.thumbnails.receive(ticket,fence,||result.map(|bytes|ui.cache.load_scaled_with_limits(bytes,400.0,1.0,limits)))
    }

    pub fn sandbox_thumbnail_visibility(&mut self, origin: Option<ChatOrigin>, selection: neuromita::timeline::selection::TimelineSelection, key: super::sandbox_thumbnails::ThumbnailKey, visible: bool) {
        if self.page != Page::Sandbox || !self.sandbox_live() || self.origin() != origin { return; }
        let Some(snapshot) = &self.conversation else { return; };
        if snapshot.selection != selection || (visible && !key.matches(&snapshot.messages)) { return; }
        self.sandbox_ui.messages.thumbnails.visibility(key,visible);
        self.queue_thumbnail();
    }

    pub fn sandbox_message_edit(&mut self, id: EventId) {
        if self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() { return; }
        let Some(snapshot) = &self.conversation else { return; };
        let Some(message) = snapshot.messages.iter().find(|message| snapshot.actionable_messages.contains(&id) && message.event_id == id && message.role == MessageRole::User && message.speaker.as_deref() == Some("player") && message.fields.get("content").is_some_and(serde_json::Value::is_string)) else { return; };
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
        let Some(snapshot)=&self.conversation else { return; };
        let same_original=snapshot.selection==edit.fence.selection && snapshot.actionable_messages.contains(&edit.event) && snapshot.messages.iter().any(|m|m.event_id==edit.event && m.content==edit.original && m.fields.get("content").is_some_and(serde_json::Value::is_string));
        if !same_original { self.error=Some("Original message changed; cancel and reopen the editor".into()); return; }
        let (id, fence, text) = (edit.event, TimelineFence{at:snapshot.at,selection:snapshot.selection}, edit.text.text.clone());
        self.sandbox_message_change(ChangeKind::Revise(id), fence, ConversationChange::ReviseMessage(id, text));
    }

    pub fn sandbox_hide_message(&mut self, id: EventId, fence: TimelineFence) {
        self.sandbox_message_change(ChangeKind::Hide(id), fence, ConversationChange::HideMessage(id));
    }

    fn sandbox_message_change(&mut self, kind: ChangeKind, fence: TimelineFence, operation: ConversationChange) -> bool {
        if self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() { return false; }
        let Some(snapshot) = &self.conversation else { return false; };
        if snapshot.at != fence.at || snapshot.selection != fence.selection {
            self.error = Some("Conversation changed; review the message again".into());
            return false;
        }
        if matches!(kind, ChangeKind::Hide(id) | ChangeKind::Revise(id) if !snapshot.actionable_messages.contains(&id)) { return false; }
        let origin = self.origin().expect("live sandbox");
        if self.dispatch(Command::PreviewAt(origin, fence, operation)) {
            self.sandbox_ui.inspector_open = false;
            self.sandbox_ui.change = Some(ChangeFlow { origin, kind, phase: ChangePhase::Preview });
            true
        } else { false }
    }

    pub fn sandbox_decide_change(&mut self, confirm: bool) {
        let Some(flow) = self.sandbox_ui.change else { return; };
        if self.origin() != Some(flow.origin) || matches!(flow.phase,ChangePhase::Finishing{..}) ||
            (confirm && !matches!(flow.phase, ChangePhase::Confirm(_))) { return; }
        let cmd = if confirm { Command::Confirm(flow.origin) } else { Command::Abort(flow.origin) };
        if self.dispatch(cmd) {
            self.sandbox_ui.change = Some(ChangeFlow { phase: ChangePhase::Finishing{confirm,failed:false}, ..flow });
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
            && !self.group_busy()
            && self.sandbox_ui.media_idle()
            && self.sandbox_ui.file.is_none()
            && !self.sandbox_ui.draft_sync.rejected()
            && !self.draft.text.trim().is_empty()
    }

    pub fn submit_message(&mut self) {
        if !self.can_send_draft() {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        let text = self.draft.text.clone();
        let auto = self.settings.as_ref().is_some_and(|v| v.values.capture.auto_attach_screen);
        let (command, pending) = if auto {
            let ticket = Uuid::new_v4();
            (Command::SendWithScreen(origin, ticket, text.clone()), Pending::AutoSend(origin, text, ticket))
        } else {
            (Command::Send(origin, text.clone()), Pending::Send(origin, text))
        };
        if self.dispatch(command) { self.sandbox_ui.pending = Some(pending); }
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
                let preview=neuromita::timeline::file_attachments::file_media_type(std::path::Path::new(&path)).starts_with("image/")
                    .then(||self.sandbox_ui.cache.file(&path,64.0,1.0));
                self.sandbox_ui.file=Some(StagedFile{path,preview});
            },
            Err(_) => self.error = Some("File path is not valid Unicode".into()),
        }
    }

    pub fn commit_file(&mut self) {
        if self.group_busy() || !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.draft_sync.rejected() {
            return;
        }
        let Some(path) = self.sandbox_ui.file.as_ref().map(|file|file.path.clone()) else {
            return;
        };
        let origin = self.origin().expect("live sandbox");
        let text = self.draft.text.clone();
        if self.dispatch(Command::AttachFile(origin, text.clone(), path.clone())) {
            self.sandbox_ui.pending = Some(Pending::File(origin, text, path));
        }
    }

    pub(super) fn stop_capture_buffers_on_leave(&mut self) -> bool {
        if !self.sandbox_ui.buffer_requested && !self.sandbox_ui.buffering() { return true; }
        if let Some(origin) = self.origin() {
            if !self.dispatch(Command::Capture(origin, Action::StopBuffers)) { return false; }
        }
        self.sandbox_ui.buffer_requested = false;
        true
    }

    pub fn capture_action(&mut self, action: Action) {
        if matches!(&action, Action::StopBuffer(_) | Action::StopBuffers | Action::StopAnalysis(_)) {
            if let Some(origin) = self.origin() {
                let all = matches!(&action, Action::StopBuffers);
                if self.dispatch(Command::Capture(origin, action)) && all { self.sandbox_ui.buffer_requested = false; }
            }
            return;
        }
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
            #[cfg(feature = "gui")]
            Action::Save(_) => false,
            _ => view.available && self.sandbox_ui.media_idle() && self.sandbox_ui.file.is_none(),
        };
        let starting = matches!(&action, Action::StartScreenBuffer | Action::StartCameraBuffer(..));
        if allowed && self.dispatch(Command::Capture(origin, action)) {
            if starting { self.sandbox_ui.buffer_requested = true; }
            self.sandbox_ui.capture_pending = true;
        }
    }

    pub fn commit_capture(&mut self, expected: Uuid) {
        if self.group_busy() || !self.sandbox_live()
            || self.sandbox_ui.message_pending()
            || self.sandbox_ui.change.is_some()
            || self.sandbox_ui.capture_busy()
            || !self.sandbox_ui.decoded()
            || self.sandbox_ui.draft_sync.rejected()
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
        let text = self.draft.text.clone();
        if self.dispatch(Command::Capture(
            origin,
            Action::Commit(expected, text.clone()),
        )) {
            self.sandbox_ui.pending = Some(Pending::Capture(origin, text, expected));
            self.sandbox_ui.capture_pending = true;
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
    fn attachment_ack_is_bound_to_origin_text_and_path_and_failure_preserves_file() {
        let mut ui = SandboxUi::default();
        ui.file = Some(StagedFile{path:"one.jpg".into(),preview:None});
        ui.pending = Some(Pending::File(origin(7), "draft".into(), "one.jpg".into()));
        assert!(!ui.ack_file(origin(9), "draft", "one.jpg"));
        assert!(!ui.ack_file(origin(7), "draft", "two.jpg"));
        assert!(!ui.ack_sent(origin(7), "draft"));
        ui.message_failed(origin(9));
        assert!(ui.message_pending());
        ui.message_failed(origin(7));
        assert_eq!(ui.file.as_ref().map(|f|f.path.as_str()), Some("one.jpg"));
        assert!(!ui.message_pending());
        ui.pending = Some(Pending::File(origin(7), "draft".into(), "one.jpg".into()));
        assert!(ui.ack_file(origin(7), "draft", "one.jpg"));
        assert!(ui.file.is_none());
    }

    #[test]
    fn automatic_capture_cancellation_requires_exact_origin_and_ticket() {
        let mut ui = SandboxUi::default();
        let ticket = Uuid::new_v4();
        ui.pending = Some(Pending::AutoSend(origin(7), "draft".into(), ticket));
        assert!(!ui.ack_auto_cancel(origin(8), ticket));
        assert!(!ui.ack_auto_cancel(origin(7), Uuid::new_v4()));
        assert_eq!(ui.auto_send_ticket(), Some(ticket));
        assert!(ui.ack_auto_cancel(origin(7), ticket));
        assert!(!ui.message_pending());
        assert!(!ui.ack_auto_cancel(origin(7), ticket));
    }

    #[test]
    fn selection_change_invalidates_pending_attachments() {
        let mut ui = SandboxUi::default();
        ui.pending = Some(Pending::Capture(origin(1), "same".into(), Uuid::new_v4()));
        ui.file = Some(StagedFile{path:"file.jpg".into(),preview:None});
        ui.selection_changed();
        assert!(!ui.ack_sent(origin(1), "same"));
        assert!(ui.file.is_none());
        assert!(!ui.message_pending());
    }
}
