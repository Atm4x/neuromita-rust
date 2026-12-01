use super::{sandbox_projection::{DraftSync, HistoryWindow}, state::{Connection, Page, State}};
use crate::desktop_common::{
    capture::{Action, View},
    runtime::{ChatOrigin, Command},
};
use neuromita::presentation::ConversationChange;
use rune::{AppHandle, Image, ImageCache};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
enum Pending {
    Send(ChatOrigin, String),
    File(ChatOrigin, String, String),
    Capture(ChatOrigin, String, Uuid),
}

impl Pending {
    fn origin(&self) -> ChatOrigin {
        match self {
            Self::Send(o, _) | Self::File(o, ..) | Self::Capture(o, ..) => *o,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum InspectorTab {
    #[default]
    Session,
    State,
    Debug,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChangeKind {
    Clear,
    Reset,
}

impl ChangeKind {
    fn command(self) -> ConversationChange {
        match self {
            Self::Clear => ConversationChange::ClearMessages,
            Self::Reset => ConversationChange::ResetContext,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChangePhase {
    Preview,
    Confirm(usize),
    Finishing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChangeFlow {
    pub origin: ChatOrigin,
    pub kind: ChangeKind,
    pub phase: ChangePhase,
}

pub(super) struct SandboxUi {
    pub inspector: InspectorTab,
    pub inspector_collapsed: bool,
    pub chat_at_bottom: bool,
    pub history: HistoryWindow,
    pub character_menu: bool,
    pub change: Option<ChangeFlow>,
    pub diagnostics: Option<String>,
    pub diagnostics_pending: bool,
    pub capture: Option<View>,
    pub capture_open: bool,
    pub count: u8,
    pub images: Vec<Image>,
    pub file: Option<String>,
    cache: ImageCache,
    decoded_id: Option<Uuid>,
    capture_pending: bool,
    pending: Option<Pending>,
    pub draft_sync: DraftSync,
}

impl Default for SandboxUi {
    fn default() -> Self {
        Self {
            inspector: InspectorTab::Session,
            inspector_collapsed: false,
            chat_at_bottom: true,
            history: HistoryWindow::default(),
            character_menu: false,
            change: None,
            diagnostics: None,
            diagnostics_pending: false,
            capture: None,
            capture_open: false,
            count: 1,
            images: Vec::new(),
            file: None,
            cache: ImageCache::new(Arc::new(|| {})),
            decoded_id: None,
            capture_pending: false,
            pending: None,
            draft_sync: DraftSync::default(),
        }
    }
}

impl SandboxUi {
    pub fn install_waker(&mut self, handle: AppHandle<State>) {
        self.cache = ImageCache::new(Arc::new(move || handle.update(|_, _| {})));
    }

    pub fn observe_capture(&mut self, view: View, origin: Option<ChatOrigin>) {
        if view.preview_origin.is_some() && view.preview_origin != origin {
            return;
        }
        if self.decoded_id != view.preview_id {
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
        self.character_menu = false;
        self.chat_at_bottom = true;
        self.history = HistoryWindow::default();
        self.change = None;
        self.diagnostics = None;
        self.diagnostics_pending = false;
        self.pending = None;
        self.draft_sync.reset_selection();
        self.file = None;
        self.capture_pending = false;
        self.decoded_id = None;
        self.images.clear();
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
            None => self.change = None,
            Some((operation, count)) if flow.phase == ChangePhase::Preview => {
                let same = matches!((flow.kind, operation),
                    (ChangeKind::Clear, ConversationChange::ClearMessages) |
                    (ChangeKind::Reset, ConversationChange::ResetContext));
                if same { flow.phase = ChangePhase::Confirm(count); }
            }
            _ => {}
        }
    }
    pub fn decoded(&self) -> bool {
        !self.images.is_empty()
            && self
                .images
                .iter()
                .all(|i| i.is_ready() && i.error().is_none())
    }

    pub fn ack_sent(&mut self, origin: ChatOrigin, text: &str) -> bool {
        if !matches!(&self.pending, Some(Pending::Send(o, t) | Pending::Capture(o, t, _)) if *o == origin && t == text)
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
        if self.file.as_deref() == Some(path) {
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
            && matches!(self.connection, Connection::Connected(_))
    }

    pub fn sandbox_change(&mut self, kind: ChangeKind) {
        if !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.file.is_some() || self.conversation.is_none() {
            return;
        }
        let origin = self.origin().expect("live sandbox");
        if self.dispatch(Command::Preview(origin, kind.command())) {
            self.sandbox_ui.change = Some(ChangeFlow { origin, kind, phase: ChangePhase::Preview });
        }
    }

    pub fn sandbox_decide_change(&mut self, confirm: bool) {
        let Some(flow) = self.sandbox_ui.change else { return; };
        if self.origin() != Some(flow.origin) || flow.phase == ChangePhase::Finishing ||
            (confirm && !matches!(flow.phase, ChangePhase::Confirm(_))) { return; }
        let cmd = if confirm { Command::Confirm(flow.origin) } else { Command::Abort(flow.origin) };
        if self.dispatch(cmd) {
            self.sandbox_ui.change = Some(ChangeFlow { phase: ChangePhase::Finishing, ..flow });
        }
    }

    pub fn sandbox_diagnostics(&mut self) {
        if !self.sandbox_live() || self.sandbox_ui.diagnostics_pending { return; }
        let origin = self.origin().expect("live sandbox");
        if self.dispatch(Command::Diagnostics(origin)) {
            self.sandbox_ui.inspector = InspectorTab::Debug;
            self.sandbox_ui.inspector_collapsed = false;
            self.sandbox_ui.diagnostics = None;
            self.sandbox_ui.diagnostics_pending = true;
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
        if self.dispatch(Command::Send(origin, text.clone())) {
            self.sandbox_ui.pending = Some(Pending::Send(origin, text));
        }
    }

    pub fn stage_file(&mut self, origin: ChatOrigin, path: PathBuf) {
        if self.page != Page::Sandbox
            || self.origin() != Some(origin)
            || !self.sandbox_live()
            || !self.sandbox_ui.media_idle()
        {
            return;
        }
        match path.into_os_string().into_string() {
            Ok(path) => self.sandbox_ui.file = Some(path),
            Err(_) => self.error = Some("File path is not valid Unicode".into()),
        }
    }

    pub fn commit_file(&mut self) {
        if !self.sandbox_live() || !self.sandbox_ui.media_idle() || self.sandbox_ui.draft_sync.rejected() {
            return;
        }
        let Some(path) = self.sandbox_ui.file.clone() else {
            return;
        };
        let origin = self.origin().expect("live sandbox");
        let text = self.draft.text.clone();
        if self.dispatch(Command::AttachFile(origin, text.clone(), path.clone())) {
            self.sandbox_ui.pending = Some(Pending::File(origin, text, path));
        }
    }

    pub fn capture_action(&mut self, action: Action) {
        if !self.sandbox_live() || self.sandbox_ui.message_pending() || self.sandbox_ui.change.is_some() {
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
        if allowed && self.dispatch(Command::Capture(origin, action)) {
            self.sandbox_ui.capture_pending = true;
        }
    }

    pub fn commit_capture(&mut self, expected: Uuid) {
        if !self.sandbox_live()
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
        ui.file = Some("one.jpg".into());
        ui.pending = Some(Pending::File(origin(7), "draft".into(), "one.jpg".into()));
        assert!(!ui.ack_file(origin(9), "draft", "one.jpg"));
        assert!(!ui.ack_file(origin(7), "draft", "two.jpg"));
        assert!(!ui.ack_sent(origin(7), "draft"));
        ui.message_failed(origin(9));
        assert!(ui.message_pending());
        ui.message_failed(origin(7));
        assert_eq!(ui.file.as_deref(), Some("one.jpg"));
        assert!(!ui.message_pending());
        ui.pending = Some(Pending::File(origin(7), "draft".into(), "one.jpg".into()));
        assert!(ui.ack_file(origin(7), "draft", "one.jpg"));
        assert!(ui.file.is_none());
    }

    #[test]
    fn selection_change_invalidates_pending_attachments() {
        let mut ui = SandboxUi::default();
        ui.pending = Some(Pending::Capture(origin(1), "same".into(), Uuid::new_v4()));
        ui.file = Some("file.jpg".into());
        ui.selection_changed();
        assert!(!ui.ack_sent(origin(1), "same"));
        assert!(ui.file.is_none());
        assert!(!ui.message_pending());
    }
}
