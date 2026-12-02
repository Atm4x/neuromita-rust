use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use neuromita::{
    audio::controller::SpeechSessionPhase,
    character::CharacterId,
    presentation::{ConversationHistoryPage, ConversationSnapshot},
    request::{ProcessingStage, RequestId, RequestOutcome, RequestState},
    timeline::domain::MessageRole,
    timeline::{ContextAnchor, domain::ProjectedMessage, selection::TimelineSelection},
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{
    runtime::{ChatOrigin, Command, DesktopRuntime, Update},
    view::{
        AppWindow, CaptureUi, CharacterCatalog, CharacterOption, ChatRow, ChatStatus,
        ConversationUi, MemoryUi, SettingsUi,
    },
};

const HISTORY_PAGE_SIZE: usize = 200;

#[derive(Default)]
pub(super) struct HistoryPager {
    owner: Option<ChatOrigin>,
    at: Option<ContextAnchor>,
    selection: Option<TimelineSelection>,
    total: usize,
    visible: usize,
    next_ticket: u64,
    pending: Option<(u64, usize)>,
}

impl HistoryPager {
    #[cfg(test)]
    pub(super) fn visible(&self) -> usize {
        self.visible
    }

    fn reset(&mut self) {
        self.owner = None;
        self.at = None;
        self.selection = None;
        self.total = 0;
        self.visible = 0;
        self.pending = None;
    }

    pub(super) fn observe(
        &mut self,
        owner: ChatOrigin,
        at: ContextAnchor,
        selection: TimelineSelection,
        total: usize,
    ) {
        let same_selection = self.owner == Some(owner)
            && self.selection == Some(selection)
            && self
                .at
                .is_some_and(|previous| previous.branch_id == at.branch_id);
        if !same_selection {
            self.reset();
            self.visible = total.min(HISTORY_PAGE_SIZE);
        } else if self.at != Some(at) || self.total != total {
            self.pending = None;
            self.visible = self
                .visible
                .saturating_add(total.saturating_sub(self.total));
        }
        self.owner = Some(owner);
        self.at = Some(at);
        self.selection = Some(selection);
        self.total = total;
        self.visible = self.visible.min(self.total);
    }

    pub(super) fn request(
        &mut self,
        origin: ChatOrigin,
    ) -> Option<(u64, ContextAnchor, TimelineSelection, usize)> {
        if self.owner != Some(origin) || self.pending.is_some() || self.visible >= self.total {
            return None;
        }
        self.next_ticket = self.next_ticket.checked_add(1)?;
        self.pending = Some((self.next_ticket, self.visible));
        Some((self.next_ticket, self.at?, self.selection?, self.visible))
    }

    fn accept(&mut self, origin: ChatOrigin, ticket: u64, page: &ConversationHistoryPage) -> bool {
        if self.owner != Some(origin)
            || self.at != Some(page.at)
            || self.selection != Some(page.selection)
            || page.character != origin.character
            || self.pending != Some((ticket, page.offset))
            || self.total != page.total
            || page.messages.len() > HISTORY_PAGE_SIZE
            || page.messages.len() > self.total.saturating_sub(page.offset)
        {
            return false;
        }
        self.pending = None;
        self.visible += page.messages.len();
        true
    }

    fn fail(&mut self, origin: ChatOrigin, ticket: u64) -> bool {
        if self.owner != Some(origin) || !self.pending.is_some_and(|(pending, _)| pending == ticket)
        {
            return false;
        }
        self.pending = None;
        true
    }
}

fn pager_status(window: &AppWindow, pager: &HistoryPager) {
    window.set_chat_has_older(pager.at.is_some() && pager.visible < pager.total);
    window.set_chat_older_loading(pager.pending.is_some());
}

pub(super) fn bind_history_actions(
    window: &AppWindow,
    dispatch: Rc<dyn Fn(Command)>,
    revision: Arc<AtomicU64>,
    pager: Arc<Mutex<HistoryPager>>,
) {
    let weak = window.as_weak();
    window.on_chat_load_older(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let Some(origin) = current_origin(&window, &revision) else {
            return;
        };
        let command = pager
            .lock()
            .expect("history pager mutex poisoned")
            .request(origin);
        if let Some((ticket, at, selection, offset)) = command {
            pager_status(
                &window,
                &pager.lock().expect("history pager mutex poisoned"),
            );
            dispatch(Command::LoadOlder(origin, ticket, at, selection, offset));
        }
    });
}

pub fn attach(
    window: &AppWindow,
    directory: PathBuf,
    model: Option<String>,
) -> std::io::Result<DesktopRuntime> {
    let memory_editor =
        std::sync::Arc::new(std::sync::Mutex::new(super::memory::MemoryEditor::default()));
    let editor = memory_editor.clone();
    window.set_chat_model_input(model.clone().unwrap_or_default().into());
    let weak = window.as_weak();
    let selection_revision = Arc::new(AtomicU64::new(0));
    let update_revision = selection_revision.clone();
    let pager = Arc::new(Mutex::new(HistoryPager::default()));
    let hub_catalog = Arc::new(Mutex::new(super::ai_hub::HubCatalogState::default()));
    let update_pager = pager.clone();
    let runtime = DesktopRuntime::spawn(directory, model, move |update| {
        let catalog = hub_catalog.clone();
        let editor = editor.clone();
        let update_revision = update_revision.clone();
        let update_pager = update_pager.clone();
        let _ = weak.upgrade_in_event_loop(move |window| {
            apply_with_catalog(
                &window,
                update,
                &editor,
                &update_revision,
                Some(&update_pager),
                &mut catalog.lock().expect("AI Hub catalog mutex poisoned"),
            );
        });
    })?;
    let weak = window.as_weak();
    let commands = runtime.commands.clone();
    let queue_editor = memory_editor.clone();
    let queue_pager = pager.clone();
    let dispatch = std::rc::Rc::new(move |command| {
        if let Err(error) = commands.try_send(command)
            && let Some(window) = weak.upgrade()
        {
            match error.into_inner() {
                Command::MemoryEdit(edit_id, ..) => super::memory::failed(
                    &window,
                    &queue_editor,
                    edit_id,
                    "Desktop command queue is full or closed".into(),
                ),
                Command::MemoryRecall(request_id, ..) => super::memory::recalled(
                    &window,
                    &queue_editor,
                    request_id,
                    Err("Desktop command queue is full or closed".into()),
                ),
                Command::GraphPreview(request_id, ..) => super::memory::graph_previewed(
                    &window,
                    &queue_editor,
                    request_id,
                    Err("Desktop command queue is full or closed".into()),
                ),
                Command::GraphApply(request_id, ..) => super::memory::graph_applied(
                    &window,
                    &queue_editor,
                    request_id,
                    Err("Desktop command queue is full or closed".into()),
                ),
                Command::LoadOlder(origin, ticket, ..) => {
                    let mut pager = queue_pager.lock().expect("history pager mutex poisoned");
                    pager.fail(origin, ticket);
                    pager_status(&window, &pager);
                }
                Command::Chess(_) => super::chess::render(
                    &window,
                    Err("Desktop command queue is full or closed".into()),
                ),
                Command::SaveCharacterProfile(character, ..)
                | Command::RetryCharacterProfileSave(character) => {
                    let ui = window.global::<SettingsUi>();
                    if ui.get_character_draft_id() == character.index() as i32 {
                        ui.set_character_profile_pending(false);
                        ui.set_character_profile_error(
                            "Desktop command queue is full or closed".into(),
                        );
                    }
                }
                _ => {}
            }
            window.set_chat_sending(false);
            window.set_core_connecting(false);
            window.set_chat_error("Desktop command queue is full or closed".into());
            window
                .global::<SettingsUi>()
                .set_settings_error("Desktop command queue is full or closed".into());
        }
    });
    super::settings::bind(window, dispatch.clone());
    super::chess::bind(window, dispatch.clone());
    super::ai_engine::bind(window, dispatch.clone());
    super::voice::bind(window, dispatch.clone());
    super::asr::bind(window, dispatch.clone());
    super::ai_hub::bind(window, dispatch.clone());
    super::releases::bind(window, dispatch.clone());
    super::memory::bind(window, dispatch.clone(), &memory_editor);
    bind_chat_actions(window, dispatch.clone(), selection_revision.clone());
    bind_history_actions(
        window,
        dispatch.clone(),
        selection_revision.clone(),
        pager.clone(),
    );
    let send = dispatch.clone();
    window.on_chat_refresh(move || send(Command::Refresh));
    window.on_chat_set_volume(move |value| {
        if let Ok(value) = u8::try_from(value) {
            dispatch(Command::Volume(value));
        }
    });
    let weak = window.as_weak();
    window.on_chat_dismiss_error(move || {
        if let Some(window) = weak.upgrade() {
            window.set_chat_error("".into());
        }
    });
    Ok(runtime)
}

fn render_chat_selection(
    window: &AppWindow,
    revision: &AtomicU64,
    selected: neuromita::presentation::ChatSelection,
) {
    revision.store(selected.revision, Ordering::Release);
    window.set_chat_character(selected.character.index() as i32);
    window.set_chat_has_older(false);
    window.set_chat_older_loading(false);
    reconcile_rows(window, Vec::new());
    let conversation = window.global::<ConversationUi>();
    conversation.set_confirmation(0);
    conversation.set_diagnostics("".into());
    conversation.set_history(false);
    conversation.set_edit_target("".into());
    conversation.set_edit_draft("".into());
    conversation.set_copy_open(false);
    conversation.set_copy_text("".into());
    window.set_chat_sending(false);
    window.set_chat_active_request_id("".into());
    window.set_chat_error("".into());
}

pub(super) fn bind_chat_actions(
    window: &AppWindow,
    dispatch: std::rc::Rc<dyn Fn(Command)>,
    selection_revision: Arc<AtomicU64>,
) {
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_copy_message(move |text| {
        if let Some(window) = weak.upgrade()
            && current_origin(&window, &revision).is_some()
            && !text.is_empty()
        {
            let conversation = window.global::<ConversationUi>();
            conversation.set_copy_text(text);
            conversation.set_copy_open(true);
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.global::<ConversationUi>().on_preview(move |kind| {
        let operation = match kind {
            1 => neuromita::presentation::ConversationChange::ClearMessages,
            2 => neuromita::presentation::ConversationChange::ResetContext,
            _ => return,
        };
        if let Some(window) = weak.upgrade()
            && let Some(origin) = current_origin(&window, &revision)
        {
            send(Command::Preview(origin, operation));
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window
        .global::<ConversationUi>()
        .on_revise(move |target, content| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            match (
                current_origin(&window, &revision),
                uuid::Uuid::parse_str(&target),
            ) {
                (Some(origin), Ok(id)) => send(Command::Preview(
                    origin,
                    neuromita::presentation::ConversationChange::ReviseMessage(
                        neuromita::timeline::EventId(id),
                        content.to_string(),
                    ),
                )),
                (None, _) => window.set_chat_error("Unknown chat character selection".into()),
                (_, Err(error)) => window.set_chat_error(error.to_string().into()),
            }
        });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.global::<ConversationUi>().on_confirm(move || {
        if let Some(window) = weak.upgrade()
            && let Some(origin) = current_origin(&window, &revision)
        {
            send(Command::Confirm(origin));
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.global::<ConversationUi>().on_abort(move || {
        if let Some(window) = weak.upgrade()
            && let Some(origin) = current_origin(&window, &revision)
        {
            send(Command::Abort(origin));
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.global::<ConversationUi>().on_trace(move || {
        if let Some(window) = weak.upgrade()
            && let Some(origin) = current_origin(&window, &revision)
        {
            send(Command::Diagnostics(origin));
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_send(move |text| {
        if let Some(window) = weak.upgrade() {
            if let Some(origin) = current_origin(&window, &revision) {
                window.set_chat_sending(true);
                send(Command::Send(origin, text.into()));
            } else {
                window.set_chat_error("Unknown chat character selection".into());
            }
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_draft_changed(move |text| {
        if let Some(window) = weak.upgrade()
            && let Some(origin) = current_origin(&window, &revision)
        {
            send(Command::DraftChanged(origin, text.into()));
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_attach(move |text, path| {
        if let Some(window) = weak.upgrade() {
            if let Some(origin) = current_origin(&window, &revision) {
                window.set_chat_sending(true);
                send(Command::AttachFile(origin, text.into(), path.into()));
            } else {
                window.set_chat_error("Unknown chat character selection".into());
            }
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    let capture = Rc::new(move |action| {
        if let Some(window) = weak.upgrade()
            && let Some(origin) = current_origin(&window, &revision)
        {
            send(Command::Capture(origin, action));
        }
    });
    let ui = window.global::<CaptureUi>();
    let run = Rc::clone(&capture);
    ui.on_list_cameras(move || run(super::capture::Action::ListCameras));
    let run = Rc::clone(&capture);
    ui.on_grab_screen(move |count| {
        if let Ok(count) = u8::try_from(count) {
            run(super::capture::Action::Screen(count));
        }
    });
    let run = Rc::clone(&capture);
    ui.on_grab_camera(move |inventory, index, count| {
        if let (Ok(inventory), Ok(index), Ok(count)) = (
            uuid::Uuid::parse_str(&inventory),
            usize::try_from(index),
            u8::try_from(count),
        ) {
            run(super::capture::Action::Camera(inventory, index, count));
        }
    });
    let run = Rc::clone(&capture);
    ui.on_discard(move || run(super::capture::Action::Discard));
    ui.on_save(move |text| capture(super::capture::Action::Save(text.into())));
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_select_character(move |id| {
        let Some(character) = CharacterId::from_index(id) else {
            return;
        };
        let Some(window) = weak.upgrade() else {
            return;
        };
        if let Some(origin) = current_origin(&window, &revision) {
            send(Command::Select(origin, character));
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_hide_message(move |id| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        match (
            current_origin(&window, &revision),
            uuid::Uuid::parse_str(&id),
        ) {
            (Some(origin), Ok(id)) => send(Command::Preview(
                origin,
                neuromita::presentation::ConversationChange::HideMessage(
                    neuromita::timeline::EventId(id),
                ),
            )),
            (None, _) => window.set_chat_error("Unknown chat character selection".into()),
            (_, Err(error)) => window.set_chat_error(error.to_string().into()),
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_microphone_toggle(move |enabled| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        match current_origin(&window, &revision) {
            Some(origin) => send(Command::ChatSpeechToggle(origin, enabled)),
            None => window.set_chat_error("Unknown chat character selection".into()),
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_retry(move |id| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        match (
            current_origin(&window, &revision),
            uuid::Uuid::parse_str(&id),
        ) {
            (Some(origin), Ok(id)) => send(Command::Retry(origin, RequestId(id))),
            (None, _) => window.set_chat_error("Unknown chat character selection".into()),
            (_, Err(error)) => window.set_chat_error(error.to_string().into()),
        }
    });
    let send = dispatch.clone();
    let weak = window.as_weak();
    let revision = selection_revision.clone();
    window.on_chat_cancel(move |id| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        match (
            current_origin(&window, &revision),
            uuid::Uuid::parse_str(&id),
        ) {
            (Some(origin), Ok(id)) => send(Command::Cancel(origin, RequestId(id))),
            (None, _) => window.set_chat_error("Unknown chat character selection".into()),
            (_, Err(error)) => window.set_chat_error(error.to_string().into()),
        }
    });
}

fn current_origin(window: &AppWindow, revision: &AtomicU64) -> Option<ChatOrigin> {
    Some(ChatOrigin {
        character: CharacterId::from_index(window.get_chat_character())?,
        selection_revision: revision.load(Ordering::Acquire),
    })
}

fn matches_origin(window: &AppWindow, origin: ChatOrigin, revision: &AtomicU64) -> bool {
    super::runtime::chat_fence::accepts(
        origin.character.index() as i32,
        origin.selection_revision,
        window.get_chat_character(),
        revision.load(Ordering::Acquire),
    )
}

pub(super) fn render_catalog(
    window: &AppWindow,
    catalog: Vec<neuromita::character::CharacterDefinition>,
) {
    let entries = catalog
        .into_iter()
        .enumerate()
        .map(|(index, item)| CharacterOption {
            index: index as i32,
            id: item.id.as_str().into(),
            name: item.name.source().into(),
            name_key: item.name.id().into(),
            conversation_name: item.conversation_name.source().into(),
            conversation_key: item.conversation_name.id().into(),
            initial: item.id.as_str().chars().next().unwrap().to_string().into(),
        })
        .collect::<Vec<_>>();
    window
        .global::<CharacterCatalog>()
        .set_entries(ModelRc::new(VecModel::from(entries)));
}

#[cfg(test)]
pub(super) fn apply(
    window: &AppWindow,
    update: Update,
    memory_editor: &super::memory::EditorState,
    revision: &Arc<AtomicU64>,
) {
    apply_with_pager(window, update, memory_editor, revision, None);
}

#[cfg(test)]
pub(super) fn apply_with_pager(
    window: &AppWindow,
    update: Update,
    memory_editor: &super::memory::EditorState,
    revision: &Arc<AtomicU64>,
    pager: Option<&Arc<Mutex<HistoryPager>>>,
) {
    apply_with_catalog(
        window,
        update,
        memory_editor,
        revision,
        pager,
        &mut Default::default(),
    );
}

fn apply_with_catalog(
    window: &AppWindow,
    update: Update,
    memory_editor: &super::memory::EditorState,
    revision: &Arc<AtomicU64>,
    pager: Option<&Arc<Mutex<HistoryPager>>>,
    hub: &mut super::ai_hub::HubCatalogState,
) {
    match update {
        Update::Selection(selected) => {
            if current_origin(window, revision).is_none_or(|current| {
                current.character != selected.character
                    || current.selection_revision != selected.revision
            }) {
                render_chat_selection(window, revision, selected);
            }
        }
        Update::SpeechPartial(_) => {},
        Update::SpeechDraft(snapshot) => {
            if matches_origin(
                window,
                ChatOrigin {
                    character: snapshot.selection.character,
                    selection_revision: snapshot.selection.revision,
                },
                revision,
            ) {
                window.set_chat_draft(snapshot.draft.into());
            }
        }
        Update::SpeechSessionStatus(snapshot) => {
            window.set_chat_microphone_phase(match snapshot.phase {
                SpeechSessionPhase::Stopped => 0,
                SpeechSessionPhase::Starting => 1,
                SpeechSessionPhase::Listening => 2,
                SpeechSessionPhase::Stopping => 3,
                SpeechSessionPhase::Failed => 4,
            });
            super::asr::session_status(window, &snapshot);
        }
        Update::MicrophoneTestStatus(snapshot) => {
            let ui = window.global::<super::view::AsrUi>();
            ui.set_testing(snapshot.running);
            ui.set_mic_level(i32::from(snapshot.level));
            ui.set_mic_peak(i32::from(snapshot.peak));
            ui.set_monitored_device(
                ui.get_device_entries()
                    .iter()
                    .find(|entry| entry.id == snapshot.device.as_str())
                    .map(|entry| entry.caption)
                    .unwrap_or_else(|| snapshot.device.into()),
            );
            if let Some(error) = snapshot.error {
                window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into());
            }
        }
        Update::TelegramAuth { phase, status } => {
            let ui = window.global::<super::view::VoiceUi>();
            ui.set_telegram_auth_phase(phase);
            ui.set_telegram_status(status.into());
            if phase == 3 {
                ui.set_telegram_api_hash("".into());
                ui.set_telegram_code("".into());
                ui.set_telegram_password("".into());
            }
        }
        Update::RemoteVoices(config) => super::voice::render_remote(window, &config),
        Update::RemoteVoiceState(status, busy) => {
            super::voice::remote_status(window, &status, busy)
        }
        Update::Mcp(status) => {
            let ui = window.global::<SettingsUi>();
            ui.set_mcp_active(status.active);
            ui.set_mcp_error(status.error.unwrap_or_default().into());
        }
        Update::McpConfiguration(settings) => {
            let ui = window.global::<SettingsUi>();
            ui.set_mcp_enabled(settings.enabled);
            ui.set_mcp_endpoint(settings.endpoint.into());
            ui.set_mcp_allow_write(settings.allow_write);
            ui.set_mcp_allow_content(settings.allow_content);
        }
        Update::RuntimeStatus(snapshot) => {
            super::voice::runtime_status(window, &snapshot);
            super::asr::runtime_status(window, &snapshot);
            super::ai_engine::runtime_status(window, &snapshot);
        }
        Update::CharacterCatalog(catalog) => render_catalog(window, catalog),
        Update::NativeRuntimeCleaned(result) => super::ai_engine::runtime_cleaned(window, result),
        Update::NativeModels(snapshot) => super::ai_hub::native_models(window, *snapshot),
        Update::IndexedCatalog(catalog) => super::ai_hub::indexed_catalog(window, hub, *catalog),
        Update::VoiceSet(result) => super::voice::voice_set_update(window, result),
        Update::WorkerBrowser(result) => super::ai_hub::worker_browser(window, result),
        Update::NativeReleaseCatalog(releases, overview) => {
            super::ai_hub::native_release_catalog(window, hub, releases, overview)
        }
        Update::NativeError(error) => super::ai_hub::native_error(window, error),
        Update::NativeInstallPlan(plan) => super::ai_hub::native_install_plan(window, plan),
        Update::NativeDownloadStatus {
            summary,
            percent,
            active,
        } => {
            let ui = window.global::<super::view::VoiceUi>();
            ui.set_distribution_download_active(active);
            ui.set_distribution_download_status(summary.as_str().into());
            super::ai_hub::native_download_status(window, summary, percent, active);
        }
        Update::SpeechDevices(devices) => {
            super::voice::initialize_options(window);
            super::asr::inventory(window, &devices);
            window.set_ai_hub_can_refresh(true);
        }
        Update::Releases(snapshot) => super::releases::render(window, &snapshot),
        Update::ReleaseError(error) => window.set_release_error(error.into()),
        Update::Memory(page) => super::memory::render(window, memory_editor, &page),
        Update::MemoryError(error) => window.global::<MemoryUi>().set_error(error.into()),
        Update::MemorySaved(edit_id) => super::memory::saved(window, memory_editor, edit_id),
        Update::MemoryEditError(edit_id, error) => {
            super::memory::failed(window, memory_editor, edit_id, error)
        }
        Update::MemoryRecallResult(request_id, result) => {
            super::memory::recalled(window, memory_editor, request_id, result)
        }
        Update::GraphCapability(available) => {
            let ui = window.global::<MemoryUi>();
            ui.set_graph_reindex_available(available);
            if !available && ui.get_graph_reindex_confirmation() && !ui.get_graph_applying() {
                ui.invoke_graph_cancel();
            }
        }
        Update::GraphPreviewResult(request_id, result) => {
            super::memory::graph_previewed(window, memory_editor, request_id, result)
        }
        Update::GraphApplyResult(request_id, result) => {
            super::memory::graph_applied(window, memory_editor, request_id, result)
        }
        Update::Confirmation(origin, preview) => {
            if !matches_origin(window, origin, revision) {
                return;
            }
            let ui = window.global::<ConversationUi>();
            match preview {
                Some((operation, count)) => {
                    if matches!(
                        &operation,
                        neuromita::presentation::ConversationChange::ReviseMessage(_, _)
                    ) {
                        ui.set_edit_target("".into());
                        ui.set_edit_draft("".into());
                    }
                    ui.set_count(i32::try_from(count).unwrap_or(i32::MAX));
                    ui.set_confirmation(match operation {
                        neuromita::presentation::ConversationChange::ClearMessages => 1,
                        neuromita::presentation::ConversationChange::ResetContext => 2,
                        neuromita::presentation::ConversationChange::HideMessage(_) => 3,
                        neuromita::presentation::ConversationChange::ReviseMessage(_, _) => 4,
                    });
                }
                None => ui.set_confirmation(0),
            }
        }
        Update::Diagnostics(origin, value) => {
            if !matches_origin(window, origin, revision) {
                return;
            }
            window.global::<ConversationUi>().set_history(false);
            window
                .global::<ConversationUi>()
                .set_diagnostics(value.into());
        }
        Update::Hardware(snapshot) => super::ai_engine::render(window, snapshot),
        Update::Connections(snapshot) => {
            window.set_chat_clients(i32::try_from(snapshot.connected_clients).unwrap_or(i32::MAX));
            window.set_chat_server_running(snapshot.running);
        }
        Update::CharacterDebug {
            character,
            fields,
            error,
        } => {
            super::settings::render_character_debug(window, character, &fields, error.as_deref());
        }
        Update::Administration(snapshot) => {
            if !window.get_onboarding_guide_saving() && !window.get_onboarding_guide_save_failed() {
                super::binding::sync_guide_position(
                    window,
                    snapshot.settings.values.onboarding.guide_level,
                    snapshot.settings.values.onboarding.guide_page,
                );
            }
            super::settings::render(window, &snapshot);
            super::voice::render(window, &snapshot.settings.values.speech);
            super::asr::render(window, &snapshot.settings.values.speech);
        }
        Update::SpeechSelection(selector, result) => {
            use super::runtime::SpeechSelector;
            use super::view::{AsrUi, LocalModelChoice, VoiceUi};
            use neuromita::ai_runtime::AiService;

            match result {
                Ok(speech) => {
                    super::voice::render(window, &speech);
                    super::asr::render(window, &speech);
                    super::settings::saved(window, None);
                }
                Err(error) => window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into()),
            }
            let matches = |pending: LocalModelChoice, id: &str, revision: &str| {
                pending.model_id == id && pending.revision == revision
            };
            let asr = window.global::<AsrUi>();
            let voice = window.global::<VoiceUi>();
            match selector {
                SpeechSelector::Model(AiService::Asr, model)
                    if matches(
                        asr.get_pending_recognizer(),
                        &model.model_id,
                        model.revision.as_deref().unwrap_or_default(),
                    ) =>
                {
                    asr.set_pending_recognizer(Default::default());
                }
                SpeechSelector::Model(AiService::Tts, model)
                    if matches(
                        voice.get_pending_local_model(),
                        &model.model_id,
                        model.revision.as_deref().unwrap_or_default(),
                    ) =>
                {
                    voice.set_pending_local_model(Default::default());
                }
                SpeechSelector::VoiceSet(set)
                    if matches(voice.get_pending_voice_set(), &set.id, &set.revision) =>
                {
                    voice.set_pending_voice_set(Default::default());
                }
                _ => {}
            }
        }
        Update::PresetCreated(id, record) => super::settings::created(window, id, &record),
        Update::AdminError(error) | Update::InterfaceLanguageError(error) => {
            window.global::<SettingsUi>().set_preset_pending_save(false);
            window
                .global::<SettingsUi>()
                .set_settings_error(error.into());
        }
        Update::CharacterProfileError(character, error) => {
            let ui = window.global::<SettingsUi>();
            if ui.get_character_draft_id() == character.index() as i32 {
                ui.set_character_profile_pending(false);
                ui.set_character_profile_error(error.into());
            }
        }
        Update::AdminSaved => super::settings::saved(window, None),
        Update::InterfaceLanguage(language) => {
            window.invoke_apply_language(language.locale().as_str().into())
        }
        Update::Chess(result) => super::chess::render(window, result),
        Update::GuidePersisted { request_id, change } => {
            if window.get_onboarding_guide_saving()
                && window.get_onboarding_guide_request_id() as u64 == request_id
            {
                window.set_onboarding_guide_saving(false);
                window.set_onboarding_guide_save_failed(false);
                match change {
                    neuromita::onboarding::GuideChange::Page(page) => {
                        let level = neuromita::onboarding::guide::GuideLevel::from_index(
                            window.get_onboarding_guide_level(),
                        );
                        super::binding::sync_guide_position(window, level, page);
                    }
                    neuromita::onboarding::GuideChange::Level(level) => {
                        super::binding::sync_guide_position(window, level, 0);
                    }
                    neuromita::onboarding::GuideChange::Language(language) => {
                        let locale = language.locale();
                        let code = locale.as_str();
                        if window.get_onboarding_language().as_str() != code {
                            super::binding::reset_guide_image_view(window);
                        }
                        window.set_onboarding_language(code.into());
                        window.set_onboarding_eula_text(
                            neuromita::onboarding::eula_text(code).into(),
                        );
                        super::binding::update_guide(window, window.get_onboarding_guide_page());
                        window.invoke_apply_language(code.into());
                    }
                    neuromita::onboarding::GuideChange::Complete => {
                        window.set_onboarding_guide_visible(false);
                    }
                    neuromita::onboarding::GuideChange::MarkIncomplete => {}
                }
            }
        }
        Update::GuideFailed { request_id, error } => {
            if window.get_onboarding_guide_saving()
                && window.get_onboarding_guide_request_id() as u64 == request_id
            {
                window.set_onboarding_guide_saving(false);
                window.set_onboarding_guide_save_failed(true);
                window.set_notice(format!("Guide change not saved; retry: {error}").into());
            }
        }
        Update::GuideRejected { request_id, error } => {
            if window.get_onboarding_guide_saving()
                && window.get_onboarding_guide_request_id() as u64 == request_id
            {
                window.set_onboarding_guide_saving(false);
                window.set_onboarding_guide_save_failed(false);
                window.set_notice(format!("Guide change rejected: {error}").into());
            }
        }
        Update::PresetSaved(id) => super::settings::saved(window, Some(id)),
        #[cfg(feature = "rune-ui")]
        Update::NativeUpdatePrepared(..) => {},
        Update::NativeUpdateChecked(..) | Update::NativeUpdateDownloaded(..) | Update::Dataset(..) | Update::DatasetExported(..) | Update::AssetInventory(..) | Update::BeatProgress(..) | Update::BeatFinished(..) => {},
        #[cfg(feature = "rune-ui")]
        Update::CharacterInspector(..) => {},
        Update::PresetEditor(..) | Update::PresetChecked(..) | Update::CharacterHistory(..) | Update::CharacterMemory(..) | Update::CharacterHistoryAction(..) => {},
        Update::Stopped => {
            if window.get_onboarding_guide_saving() {
                window.set_onboarding_guide_saving(false);
                window.set_onboarding_guide_save_failed(true);
                window.set_notice(
                    "Guide change was not confirmed before Core stopped; retry after restart"
                        .into(),
                );
            }
            super::ai_hub::stopped(window);
            let stopped = neuromita::ai_runtime::runtime_status::RuntimeSnapshot::default();
            super::voice::runtime_status(window, &stopped);
            super::asr::runtime_status(window, &stopped);
            super::ai_engine::runtime_status(window, &stopped);
            super::asr::session_status(window, &Default::default());
            window.set_core_connected(false);
            window.set_core_connecting(false);
            window.set_chat_sending(false);
            window.set_chat_active_request_id("".into());
            window.set_chat_microphone_phase(0);
        }
        Update::Connecting => {
            window.set_core_connecting(true);
            window.set_chat_error("".into());
        }
        Update::Connected(address) => {
            window.set_core_connecting(false);
            window.set_core_connected(true);
            window.set_chat_address(address.into());
        }
        Update::Snapshot(origin, snapshot) => {
            if matches_origin(window, origin, revision) {
                let limit = if let Some(pager) = pager {
                    let mut state = pager.lock().expect("history pager mutex poisoned");
                    state.observe(
                        origin,
                        snapshot.at,
                        snapshot.selection,
                        snapshot.messages.len(),
                    );
                    pager_status(window, &state);
                    state.visible
                } else {
                    HISTORY_PAGE_SIZE
                };
                render(window, &snapshot, limit);
            }
        }
        Update::OlderPage(origin, ticket, result) => {
            let Some(pager) = pager else {
                return;
            };
            if !matches_origin(window, origin, revision) {
                return;
            }
            let mut state = pager.lock().expect("history pager mutex poisoned");
            match result {
                Ok(page) if state.accept(origin, ticket, &page) => {
                    let mut updated = page.messages.iter().map(history_row).collect::<Vec<_>>();
                    let model = window.get_chat_messages();
                    let mut existing = (0..model.row_count())
                        .filter_map(|index| model.row_data(index))
                        .collect::<Vec<_>>();
                    let seen: HashSet<String> = existing
                        .iter()
                        .filter(|row| !row.event_id.is_empty())
                        .map(|row| row.event_id.to_string())
                        .collect();
                    updated.retain(|row| !seen.contains(row.event_id.as_str()));
                    updated.append(&mut existing);
                    reconcile_rows(window, updated);
                }
                Err(error) if state.fail(origin, ticket) => {
                    window.set_chat_error(error.into());
                }
                _ => {}
            }
            pager_status(window, &state);
        }
        #[cfg(feature = "rune-ui")]
        Update::ScreenSendCancelled(..) => {},
        Update::Sent(origin, text) => {
            if matches_origin(window, origin, revision) {
                window.set_chat_sending(false);
                window.set_chat_error("".into());
                if window.get_chat_draft() == text {
                    window.set_chat_draft("".into());
                }
            }
        }
        Update::FileAttached(origin, text, path) => {
            if matches_origin(window, origin, revision) {
                window.set_chat_sending(false);
                window.set_chat_error("".into());
                if window.get_chat_draft() == text {
                    window.set_chat_draft("".into());
                }
                if window.get_chat_attachment_path() == path {
                    window.set_chat_attachment_path("".into());
                }
            }
        }
        Update::VideoCapture(view) => {
            let ui = window.global::<CaptureUi>();
            ui.set_available(view.available);
            ui.set_busy(view.busy);
            ui.set_status(view.status.into());
            let camera_inventory: slint::SharedString = view.camera_inventory.to_string().into();
            let old = ui.get_cameras();
            if ui.get_camera_inventory() != camera_inventory
                || old.row_count() != view.cameras.len()
                || old
                    .iter()
                    .zip(&view.cameras)
                    .any(|(old, new)| old.as_str() != new)
            {
                ui.set_camera_index(-1);
                ui.set_camera_inventory(camera_inventory);
                ui.set_cameras(ModelRc::new(VecModel::from(
                    view.cameras
                        .into_iter()
                        .map(Into::into)
                        .collect::<Vec<slint::SharedString>>(),
                )));
            }
            ui.set_frames(ModelRc::new(VecModel::from(
                view.frames
                    .iter()
                    .filter_map(|frame| {
                        slint::Image::load_from_data(frame.bytes(), Some("jpg")).ok()
                    })
                    .collect::<Vec<_>>(),
            )));
        }
        Update::ChatError(origin, error) => {
            if matches_origin(window, origin, revision) {
                window.set_chat_sending(false);
                window.set_chat_error(error.into());
            }
        }
        Update::ConversationError(origin, error) => {
            if matches_origin(window, origin, revision) {
                window.set_chat_error(error.into());
            }
        }
        Update::Error(error) => {
            if !window.get_core_connected() {
                window
                    .global::<SettingsUi>()
                    .set_settings_error(error.as_str().into());
            }
            window.set_core_connecting(false);
            window.set_chat_sending(false);
            window.set_chat_error(error.into());
        }
    }
}

fn render(window: &AppWindow, snapshot: &ConversationSnapshot, visible: usize) {
    window.set_chat_character(snapshot.character.index() as i32);
    window.set_chat_generation_ready(snapshot.model.is_ok());
    match &snapshot.model {
        Ok(model) => {
            window.set_chat_model(match &snapshot.preset_name {
                Some(name) => format!("{name} ({model})").into(),
                None => model.as_str().into(),
            });
            window.set_chat_generation_error("".into());
        }
        Err(error) => {
            window.set_chat_model("".into());
            window.set_chat_generation_error(error.to_string().into());
        }
    }
    window.set_chat_preset(format!("#{}", snapshot.preset.0).into());
    window.set_chat_anchor(
        format!(
            "branch: {}\nthrough: {}",
            snapshot.at.branch_id, snapshot.at.through
        )
        .into(),
    );
    window.set_chat_volume(i32::from(snapshot.settings.values.voice.volume.get()));
    window.set_chat_attitude(format!("{:.1}", snapshot.state.attitude).into());
    window.set_chat_boredom(format!("{:.1}", snapshot.state.boredom).into());
    window.set_chat_stress(format!("{:.1}", snapshot.state.stress).into());
    window.set_chat_accepted(snapshot.state.accepted_replies.to_string().into());
    let mut ongoing = snapshot.requests.requests.iter().filter(|request| {
        request.metadata.character_id == snapshot.character && !request.snapshot.state.is_terminal()
    });
    window.set_chat_active(ongoing.clone().count() as i32);
    window.set_chat_active_request_id(
        ongoing
            .rfind(|request| request.snapshot.can_cancel())
            .map(|request| request.metadata.id.to_string())
            .unwrap_or_default()
            .into(),
    );
    reconcile_rows(window, rows(snapshot, visible));
    if let Some(error) = &snapshot.requests.discovery_error {
        window.set_chat_error(error.to_string().into());
    }
}

fn same_row_identity(current: &ChatRow, next: &ChatRow) -> bool {
    if !current.request_id.is_empty() || !next.request_id.is_empty() {
        return !current.request_id.is_empty() && current.request_id == next.request_id;
    }
    !current.sequence.is_empty()
        && current.sequence == next.sequence
        && current.user == next.user
        && current.speaker == next.speaker
}

pub(super) fn reconcile_rows(window: &AppWindow, next: Vec<ChatRow>) {
    let model = window.get_chat_messages();
    let Some(rows) = model.as_any().downcast_ref::<VecModel<ChatRow>>() else {
        window.set_chat_messages(ModelRc::new(VecModel::from(next)));
        return;
    };
    for (index, desired) in next.iter().enumerate() {
        match rows.row_data(index) {
            Some(current) if same_row_identity(&current, desired) => {
                if current != *desired {
                    rows.set_row_data(index, desired.clone());
                }
            }
            Some(_) => {
                if let Some(later) = ((index + 1)..rows.row_count()).find(|&position| {
                    rows.row_data(position)
                        .is_some_and(|row| same_row_identity(&row, desired))
                }) {
                    for _ in index..later {
                        rows.remove(index);
                    }
                    if rows.row_data(index).is_some_and(|row| row != *desired) {
                        rows.set_row_data(index, desired.clone());
                    }
                } else {
                    rows.insert(index, desired.clone());
                }
            }
            None => rows.push(desired.clone()),
        }
    }
    while rows.row_count() > next.len() {
        rows.remove(next.len());
    }
}

fn history_row(message: &ProjectedMessage) -> ChatRow {
    ChatRow {
        text: message.content.clone().into(),
        attachment_summary: message
            .fields
            .get("content")
            .and_then(|content| neuromita::timeline::domain::parse_message_content(content).ok())
            .map(|parts| {
                parts
                    .into_iter()
                    .filter_map(|part| {
                        part.asset()
                            .map(|asset| format!("{} · {} bytes", asset.media_type, asset.size))
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .unwrap_or_default()
            .into(),
        user: message.speaker.as_deref() == Some("player")
            || (message.speaker.is_none() && message.role == MessageRole::User),
        speaker: message.speaker.as_deref().unwrap_or_default().into(),
        character_index: message
            .speaker
            .as_deref()
            .and_then(CharacterId::parse)
            .map(|id| id.index() as i32)
            .unwrap_or(-1),
        sequence: format!("#{}", message.sequence).into(),
        event_id: message.event_id.0.to_string().into(),
        can_hide: message.role != MessageRole::System,
        status: ChatStatus::History,
        ..Default::default()
    }
}

fn rows(snapshot: &ConversationSnapshot, visible: usize) -> Vec<ChatRow> {
    let committed: HashSet<_> = snapshot
        .messages
        .iter()
        .filter(|m| m.role == MessageRole::Assistant)
        .filter_map(|m| m.request_id)
        .collect();
    let requests = snapshot
        .requests
        .requests
        .iter()
        .filter(|row| row.metadata.character_id == snapshot.character)
        .collect::<Vec<_>>();
    let latest = requests.last().map(|request| request.metadata.id);
    let latest_visible_player = snapshot
        .messages
        .last()
        .filter(|message| message.kind == neuromita::timeline::domain::EventKind::PlayerMessage)
        .map(|message| message.event_id);
    let accepted = requests
        .iter()
        .filter_map(|request| match &request.snapshot.state {
            RequestState::Finished(
                RequestOutcome::Success(response)
                | RequestOutcome::VoiceGenerationFailed { response, .. },
            ) => Some((response.event_id, *request)),
            _ => None,
        })
        .collect::<HashMap<_, _>>();
    let mut rows = snapshot
        .messages
        .iter()
        .rev()
        .take(visible)
        .rev()
        .map(|message| {
            let mut row = history_row(message);
            if let Some(request) = accepted.get(&message.event_id) {
                row.status = ChatStatus::Success;
                if let RequestState::Finished(RequestOutcome::VoiceGenerationFailed {
                    error, ..
                }) = &request.snapshot.state
                {
                    row.status = ChatStatus::VoiceError;
                    row.detail = error.to_string().into();
                }
            }
            row
        })
        .collect::<Vec<_>>();
    for request in requests {
        if committed.contains(&request.metadata.id) {
            continue;
        }
        let mut row = ChatRow {
            request_id: request.metadata.id.to_string().into(),
            character_index: request.metadata.character_id.index() as i32,
            can_cancel: request.snapshot.can_cancel(),
            can_retry: latest == Some(request.metadata.id)
                && request.metadata.source == neuromita::request::RequestSource::Presenter
                && matches!(request.metadata.intent, neuromita::request::TurnIntent::Reply(target) if Some(target) == latest_visible_player)
                && matches!(
                    request.snapshot.state,
                    RequestState::Cancelled
                        | RequestState::Finished(RequestOutcome::TextGenerationFailed(_))
                        | RequestState::Finished(RequestOutcome::InternalError(_))
                ),
            ..Default::default()
        };
        if let Some(tool) = &request.snapshot.tool_activity {
            row.tool_name = tool.name.as_ref().into();
            row.tool_args = tool.args.as_ref().into();
            row.tool_json = tool.json.as_ref().into();
            row.tool_executing = tool.executing;
        }
        row.text = request
            .snapshot
            .provisional_text()
            .or(request.snapshot.streamed_text.as_deref())
            .unwrap_or_default()
            .into();
        row.status = match &request.snapshot.state {
            RequestState::Pending => ChatStatus::Pending,
            RequestState::Processing(ProcessingStage::GeneratingText) => ChatStatus::Text,
            RequestState::Processing(ProcessingStage::TextReady { .. }) => ChatStatus::TextReady,
            RequestState::Processing(ProcessingStage::GeneratingVoice { .. }) => ChatStatus::Voice,
            RequestState::Processing(ProcessingStage::Accepting { .. }) => ChatStatus::Accepting,
            RequestState::Cancelled => ChatStatus::Cancelled,
            RequestState::Finished(RequestOutcome::TextGenerationFailed(error)) => {
                row.detail = error.to_string().into();
                ChatStatus::TextError
            }
            RequestState::Finished(RequestOutcome::InternalError(error)) => {
                row.detail = error.to_string().into();
                row.text = error.partial_text.as_deref().unwrap_or_default().into();
                ChatStatus::InternalError
            }
            RequestState::Finished(
                RequestOutcome::Success(_) | RequestOutcome::VoiceGenerationFailed { .. },
            ) => continue,
        };
        if let Some(error) = &request.observation_error {
            row.detail = error.to_string().into();
        }
        rows.push(row);
    }
    rows
}
