use super::*;
use crate::desktop_common::{contracts::capture::View, contracts::{SpeechSelector, VoiceSetAction, VoiceSetUpdate, HubWorkerAction, WorkerBrowserUpdate}};
use neuromita::{ai_runtime::{AiService, runtime_status::{LoadedModel, RuntimePhase, ServiceRuntimeStatus, RecoveryAttempts}, speech::{AsrCapabilities, AsrStreamingCapability}}, audio::{controller::{SpeechSessionPhase, SpeechSessionSnapshot}, input_catalog::AudioInputDevice}, settings::{SettingsArea, SpeechModelReference}};
use rune::{Env, Runtime};
use super::super::{game_windows::{Kind, Windows}, settings_state::Tab};

fn runtime(mut state: State) -> Runtime<State> {
    state.settings = Some(super::super::settings_state::fixture());
    let mut rt = Runtime::new(state, super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
    rt.add_font(include_bytes!("../../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
    settle(&mut rt);
    rt
}
fn settle(rt: &mut Runtime<State>) { rt.frame(0.016); rt.settle_all(); rt.frame(0.016); }
fn publish(rt: &mut Runtime<State>, update: Update) {
    rt.update_if(|s, tx| s.apply_rendered(update, tx));
    rt.frame(0.016);
}
fn tab(rt: &mut Runtime<State>, tab: Tab) {
    rt.update_if(|s,_| { s.navigate(Page::Settings); s.select_settings_tab(tab); true });
    settle(rt);
}
fn contains(rt: &Runtime<State>, text: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(text)))
}

#[test]
fn rune_reactivity_runtime_observation_is_consumer_specific() {
    let mut rt = runtime(State::fixture());
    let mut snapshot = RuntimeSnapshot::default();
    let initial = rt.stats.rebuilds;
    for i in 0..4 {
        snapshot.services.insert(AiService::Asr, ServiceRuntimeStatus { phase: RuntimePhase::Starting, generation: Some(uuid::Uuid::new_v4()), pending_model: Some(format!("model {i}")), ..Default::default() });
        publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
        assert_eq!(rt.stats.rebuilds, initial);
    }
    assert_eq!(rt.state.engine_ui.runtime_status, snapshot);
    assert!(rt.state.engine_ui.runtime_observed);
    tab(&mut rt, Tab::Section(SettingsArea::AiEngine));
    assert!(contains(&rt, "model 3"));
    let before = rt.stats.rebuilds;
    let generation = uuid::Uuid::new_v4();
    snapshot.services.get_mut(&AiService::Asr).unwrap().generation = Some(generation);
    snapshot.services.get_mut(&AiService::Asr).unwrap().recovery = Some(RecoveryAttempts { generation, attempted: 1, maximum: 3, exhausted: false });
    publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
    assert_eq!(rt.stats.rebuilds, before, "invisible lifecycle metadata rebuilt Engine");
    snapshot.services.get_mut(&AiService::Asr).unwrap().last_error = Some("visible engine fault".into());
    publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
    assert!(rt.stats.rebuilds > before);
    assert!(contains(&rt, "visible engine fault"));
    tab(&mut rt, Tab::Section(SettingsArea::Asr));
    let before = rt.stats.rebuilds;
    snapshot.services.insert(AiService::Embedding, ServiceRuntimeStatus { phase: RuntimePhase::Failed, last_error: Some("unrelated failure".into()), ..Default::default() });
    publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
    assert_eq!(rt.stats.rebuilds, before);
    snapshot.services.insert(AiService::Asr, ServiceRuntimeStatus { phase: RuntimePhase::ModelReady, active_model: Some(LoadedModel { plugin_id: "runtime-test-asr".into(), asset_revision: None }), asr_capabilities: Some(AsrCapabilities { streaming: Some(AsrStreamingCapability { sample_rate_hz: 16000, max_packet_samples: 1600, max_utterance_samples: 32000 }) }), ..Default::default() });
    publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
    assert!(rt.stats.rebuilds > before, "ASR model/capability changes must reach ASR settings");
    assert!(contains(&rt, "runtime-test-asr"));
    tab(&mut rt, Tab::Section(SettingsArea::Voice));
    let before = rt.stats.rebuilds;
    snapshot.services.get_mut(&AiService::Asr).unwrap().phase = RuntimePhase::Failed;
    publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
    assert_eq!(rt.stats.rebuilds, before);
    snapshot.services.insert(AiService::Tts, ServiceRuntimeStatus { phase: RuntimePhase::Starting, ..Default::default() });
    publish(&mut rt, Update::RuntimeStatus(snapshot.clone()));
    assert!(rt.stats.rebuilds > before);
    assert_eq!(rt.state.engine_ui.runtime_status, snapshot);
    println!("runtime: 4 hidden snapshots + Engine generation/recovery + foreign ASR/Voice service = 7 suppressed rebuilds; displayed error/model/phase rebuilds retained");
}

#[test]
fn rune_reactivity_background_catalog_and_receipts_reach_owners_without_root_rebuilds() {
    let mut state = State::fixture();
    state.preview = false;
    state.connection = Connection::Connected("fixture".into());
    let mut rt = runtime(state);
    let before = rt.stats.rebuilds;
    let device = AudioInputDevice { id: "device".into(), name: "background microphone".into(), backend: "test".into() };
    let selector = SpeechSelector::Model(AiService::Asr, SpeechModelReference::rust("model", "package"));
    let speech_ticket = uuid::Uuid::new_v4();
    rt.state.settings_ui.begin_speech_selection(speech_ticket, selector.clone());
    let updates = [
        Update::IndexedCatalog(Box::default()),
        Update::WorkerCatalogError("catalog unavailable".into()),
        Update::IndexedCatalog(Box::default()),
        Update::VoiceSetInventory(Err("voice inventory error".into())),
        Update::WorkerBrowserAt(uuid::Uuid::new_v4(), Ok(WorkerBrowserUpdate::UpdatesChecked)),
        Update::VoiceSetAt(uuid::Uuid::new_v4(), Ok(VoiceSetUpdate::Requested)),
        Update::NativeDownloadStatus { summary: "Installing".into(), percent: 5, active: true },
        Update::NativeDownloadStatus { summary: "Installed".into(), percent: 100, active: false },
        Update::SpeechDevices(vec![device.clone()]),
        Update::SpeechSessionStatus(SpeechSessionSnapshot { phase: SpeechSessionPhase::Failed, last_error: Some("capture failure".into()) }),
        Update::TelegramAuth { phase: 3, status: "authorized".into() },
        Update::RemoteVoiceObserved(neuromita::remote_voice::RemoteVoiceConfiguration { revision: 0, config: Default::default(), phase: "completed".into(), busy: false }),
        Update::Hardware(neuromita::presentation::hardware::HardwareView { devices: vec![], errors: vec!["hardware observation".into()] }),
        Update::Mcp(neuromita::mcp::McpStatus { active: true, endpoint: "fixture endpoint".into(), error: None }),
        Update::VideoCapture(View { available: true, cameras: vec!["background camera".into()], camera_ids: vec!["camera".into()], camera_inventory: uuid::Uuid::new_v4(), busy: false, frames: Arc::from([]), preview_id: None, preview_origin: None, status: "background capture".into() }),
        Update::SpeechSelectionAt(speech_ticket, selector.clone(), Ok(())),
    ];
    for update in updates { publish(&mut rt, update); assert_eq!(rt.stats.rebuilds, before); }
    assert!(rt.state.hub.loaded);
    assert!(!rt.state.hub.catalog_observation.awaiting());
    assert!(rt.state.hub.catalog_observation.error().is_none());
    assert!(matches!(rt.state.hub.voice_inventory, Some(Err(ref error)) if error == "voice inventory error"));
    assert!(!rt.state.hub.busy());
    assert_eq!(rt.state.asr_ui.devices, vec![device]);
    assert_eq!(rt.state.asr_ui.session.phase, SpeechSessionPhase::Failed);
    assert_eq!(rt.state.telegram_ui.telegram_phase, 3);
    assert_eq!(rt.state.cloud_voice_ui.status(), "Голос воспроизведён");
    assert_eq!(rt.state.engine_ui.hardware.as_ref().unwrap().errors, ["hardware observation"]);
    assert_eq!(rt.state.sandbox_ui.capture.as_ref().unwrap().cameras, ["background camera"]);
    tab(&mut rt, Tab::Mcp);
    assert!(contains(&rt, "fixture endpoint"));
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::Mcp(neuromita::mcp::McpStatus { active: false, endpoint: "new endpoint".into(), error: None }));
    assert!(rt.stats.rebuilds > before);
    assert!(contains(&rt, "new endpoint"));
    tab(&mut rt, Tab::Section(SettingsArea::Images));
    assert!(contains(&rt, "background capture"));
    let before = rt.stats.rebuilds;
    let previous = rt.state.sandbox_ui.capture.as_ref().unwrap();
    let capture = View { available: previous.available, cameras: previous.cameras.clone(), camera_ids: previous.camera_ids.clone(), camera_inventory: previous.camera_inventory, busy: previous.busy, frames: previous.frames.clone(), preview_id: previous.preview_id, preview_origin: previous.preview_origin, status: "visible capture receipt".into() };
    publish(&mut rt, Update::VideoCapture(capture));
    assert!(rt.stats.rebuilds > before);
    assert!(contains(&rt, "visible capture receipt"));
    rt.update_if(|s,_| { s.navigate(Page::Home); true }); settle(&mut rt);
    let before = rt.stats.rebuilds;
    let ticket = uuid::Uuid::new_v4();
    rt.state.settings_ui.begin_speech_selection(ticket, selector.clone());
    publish(&mut rt, Update::SpeechSelectionAt(ticket, selector, Err("global selection failure".into())));
    assert_eq!(rt.state.error.as_deref(), Some("global selection failure"));
    assert!(rt.stats.rebuilds > before, "shared errors cannot be suppressed by owner routing");
    println!("16 background catalog/device/worker/capture observations: 0 root rebuilds; visible MCP and Images receipts + shared error still invalidate");
}

#[test]
fn rune_reactivity_game_link_count_only_invalidates_connection_class() {
    let mut state = State::fixture();
    state.preview = false;
    state.connection = Connection::Connected("fixture".into());
    let mut rt = runtime(state);
    rt.update_if(|s,_| {
        Arc::make_mut(s.settings.as_mut().unwrap()).values.minigames.allow_with_unity = false;
        Arc::make_mut(s.settings.as_mut().unwrap()).values.game_link.enabled = true;
        Windows::attach_fixture(s); true
    }); settle(&mut rt);
    let rev = |rt: &Runtime<State>, kind| rt.state.game_windows.as_ref().unwrap().revision(kind);
    let initial = [rev(&rt, Kind::Chess), rev(&rt, Kind::SeaBattle)];
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::GameLinkSessions(Some(0)));
    assert_eq!([rev(&rt, Kind::Chess), rev(&rt, Kind::SeaBattle)], initial);
    publish(&mut rt, Update::GameLinkSessions(Some(1)));
    let blocked = [rev(&rt, Kind::Chess), rev(&rt, Kind::SeaBattle)];
    assert!(blocked[0] > initial[0] && blocked[1] > initial[1]);
    for n in 2..6 { publish(&mut rt, Update::GameLinkSessions(Some(n))); }
    assert_eq!([rev(&rt, Kind::Chess), rev(&rt, Kind::SeaBattle)], blocked);
    assert_eq!(rt.state.games_ui.link_sessions, Some(5));
    assert_eq!(rt.stats.rebuilds, before);
    rt.update_if(|s,_| { s.navigate(Page::Sandbox); true }); settle(&mut rt);
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::GameLinkSessions(Some(6)));
    assert_eq!(rt.stats.rebuilds, before);
    publish(&mut rt, Update::GameLinkSessions(Some(0)));
    assert_eq!(rt.stats.rebuilds, before, "closed inspector is not a game-link consumer");
    assert_eq!([rev(&rt, Kind::Chess), rev(&rt, Kind::SeaBattle)], [blocked[0]+1, blocked[1]+1]);
    rt.update(|s,_| { s.sandbox_ui.inspector_open = true; s.sandbox_ui.inspector = crate::desktop::sandbox_state::InspectorTab::Session; });
    settle(&mut rt);
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::GameLinkSessions(Some(1)));
    assert!(rt.stats.rebuilds > before, "mounted Session observes connection class");
    println!("game link: exact count admitted, nonzero count ticks do not republish either game or rebuild Sandbox");
}

fn administration(rt: &mut Runtime<State>, snapshot: &SettingsSnapshot, preset_revision: u64, prompt_sets: Vec<neuromita::prompts::PromptSetInfo>) {
    use crate::desktop_common::contracts::AdministrationSnapshot;
    use neuromita::presentation::PresetsView;
    publish(rt, Update::Administration(Box::new(AdministrationSnapshot {
        settings: Arc::new(snapshot.clone()),
        presets: PresetsView { revision: preset_revision, records: vec![], providers: vec![], parameters: vec![] },
        prompt_sets,
    })));
}

fn saved_edit(snapshot: &mut SettingsSnapshot, edit: impl FnOnce(&mut neuromita::settings::AppSettings)) {
    edit(&mut snapshot.values);
    snapshot.revision += 1;
    snapshot.persisted_revision = Some(snapshot.revision);
    snapshot.persistence = neuromita::settings::PersistenceState::Saved(snapshot.revision);
}

#[test]
fn rune_reactivity_administration_is_section_specific() {
    use SettingsArea as A;
    let mut rt = runtime(State::fixture());
    let mut snapshot = (*rt.state.settings.as_ref().unwrap().as_ref()).clone();
    administration(&mut rt, &snapshot, 20, vec![]);
    for (i, section) in [A::Language, A::Api, A::Characters, A::Voice, A::AiEngine, A::Games, A::Models, A::Images, A::Updates, A::Datasets].into_iter().enumerate() {
        tab(&mut rt, Tab::Section(section));
        let before = rt.stats.rebuilds;
        saved_edit(&mut snapshot, |v| v.speech.asr.send_delay_ms = 2000 + i as u32 * 100);
        administration(&mut rt, &snapshot, 20, vec![]);
        assert_eq!(rt.stats.rebuilds, before, "foreign ASR edit rebuilt {section:?}");
        assert_eq!(rt.state.settings.as_ref().unwrap().revision, snapshot.revision);
    }
    tab(&mut rt, Tab::Mcp);
    let before = rt.stats.rebuilds;
    saved_edit(&mut snapshot, |v| v.speech.asr.send_delay_ms = 3200);
    administration(&mut rt, &snapshot, 20, vec![]);
    assert_eq!(rt.stats.rebuilds, before);
    tab(&mut rt, Tab::Section(A::Asr));
    assert_eq!(rt.state.asr_ui.numbers[&super::super::asr_state::Number::Delay].text, "3.2");
    let before = rt.stats.rebuilds;
    saved_edit(&mut snapshot, |v| v.speech.tts.telegram_wait_seconds = 42);
    administration(&mut rt, &snapshot, 20, vec![]);
    assert_eq!(rt.stats.rebuilds, before);
    saved_edit(&mut snapshot, |v| v.speech.asr.send_delay_ms = 3300);
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.stats.rebuilds > before);
    assert_eq!(rt.state.asr_ui.numbers[&super::super::asr_state::Number::Delay].text, "3.3");
    tab(&mut rt, Tab::Section(A::Voice));
    assert_eq!(rt.state.telegram_ui.field(super::super::voice_state::Field::Wait).text, "42");
    let before = rt.stats.rebuilds;
    saved_edit(&mut snapshot, |v| v.speech.tts.telegram_wait_seconds = 43);
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.stats.rebuilds > before);
    println!("12 foreign saved edits across settings sections: zero root rebuilds; relevant ASR/TTS edits still rebuild");
}

#[test]
fn rune_reactivity_administration_preserves_shared_feedback_and_editor_dependencies() {
    use neuromita::settings::{PersistenceState, SettingsError};
    let mut rt = runtime(State::fixture());
    let mut snapshot = (*rt.state.settings.as_ref().unwrap().as_ref()).clone();
    administration(&mut rt, &snapshot, 20, vec![]);
    tab(&mut rt, Tab::Section(SettingsArea::Asr));
    let ticket = uuid::Uuid::new_v4();
    rt.update(|s, _| s.settings_ui.begin(ticket));
    settle(&mut rt);
    let before = rt.stats.rebuilds;
    snapshot.revision += 1;
    snapshot.values.interface.font_size = 18;
    snapshot.persistence = PersistenceState::Pending;
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.stats.rebuilds > before);
    assert!(rt.state.settings_locked());
    let before = rt.stats.rebuilds;
    snapshot.persisted_revision = Some(snapshot.revision);
    snapshot.persistence = PersistenceState::Saved(snapshot.revision);
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.stats.rebuilds > before);
    assert!(rt.state.settings_locked(), "durable observation is not the matching receipt");
    publish(&mut rt, Update::SettingsReceipt(ticket,Ok(snapshot.revision)));
    assert!(!rt.state.settings_locked());
    let before = rt.stats.rebuilds;
    snapshot.persistence = PersistenceState::Failed { revision: snapshot.revision, error: SettingsError::Storage("visible persistence error".into()) };
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.stats.rebuilds > before);
    assert!(contains(&rt, "visible persistence error"));
    snapshot.persistence = PersistenceState::Saved(snapshot.revision);
    administration(&mut rt, &snapshot, 20, vec![]);
    let before = rt.stats.rebuilds;
    administration(&mut rt, &snapshot, 21, vec![]);
    assert_eq!(rt.stats.rebuilds, before);
    tab(&mut rt, Tab::Section(SettingsArea::Api));
    let before = rt.stats.rebuilds;
    administration(&mut rt, &snapshot, 22, vec![]);
    assert!(rt.stats.rebuilds > before);
    let set = neuromita::prompts::PromptSetInfo { character: neuromita::character::CharacterId::Crazy, name: "external set".into(), author: "author".into(), version: "1".into(), description: "test".into() };
    let before = rt.stats.rebuilds;
    administration(&mut rt, &snapshot, 22, vec![set.clone()]);
    assert_eq!(rt.stats.rebuilds, before);
    tab(&mut rt, Tab::Section(SettingsArea::Characters));
    assert!(rt.state.characters_ui.available_sets().any(|s| s.name == "external set"));
    let before = rt.stats.rebuilds;
    administration(&mut rt, &snapshot, 22, vec![]);
    assert!(rt.stats.rebuilds > before);
    saved_edit(&mut snapshot, |v| v.interface.visibility.set_visible(SettingsArea::Characters, false));
    administration(&mut rt, &snapshot, 22, vec![]);
    assert_eq!(rt.state.settings_ui.tab, Tab::General);
    settle(&mut rt);
    let before = rt.stats.rebuilds;
    saved_edit(&mut snapshot, |v| v.speech.asr.send_delay_ms = 3900);
    administration(&mut rt, &snapshot, 22, vec![]);
    assert!(rt.stats.rebuilds > before, "General exposes revision");
}

#[test]
fn rune_reactivity_editor_receipts_are_scoped_and_stale_receipts_are_inert() {
    use neuromita::character::CharacterId;
    let mut rt = runtime(State::fixture());
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::CharacterDebug { character: CharacterId::Crazy, fields: vec![], error: Some("hidden debug error".into()) });
    publish(&mut rt, Update::GraphCapability(true));
    publish(&mut rt, Update::CharacterProfileReceipt(uuid::Uuid::new_v4(),CharacterId::Kind, Err("foreign".into())));
    publish(&mut rt, Update::PresetEditor(99, Err("stale".into())));
    rt.state.api_ui.checking = Some(23);
    publish(&mut rt, Update::PresetChecked(24, Err("stale".into())));
    assert_eq!(rt.state.api_ui.checking, Some(23));
    publish(&mut rt, Update::PresetChecked(23, Err("probe rejected".into())));
    assert!(rt.state.api_ui.checking.is_none());
    assert!(rt.state.api_ui.probe_result.as_ref().is_some_and(|v| v.as_ref().is_err_and(|e| e == "probe rejected")));
    assert_eq!(rt.stats.rebuilds, before);
    assert!(rt.state.characters_ui.graph_reindex);
    assert!(rt.state.characters_ui.debug.as_ref().is_some_and(|d| d.2.as_deref() == Some("hidden debug error")));
    tab(&mut rt, Tab::Section(SettingsArea::Characters));
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::GraphCapability(true));
    publish(&mut rt, Update::CharacterDebug { character: CharacterId::Kind, fields: vec![], error: Some("foreign".into()) });
    publish(&mut rt, Update::CharacterProfileReceipt(uuid::Uuid::new_v4(),CharacterId::Crazy, Err("no pending operation".into())));
    assert_eq!(rt.stats.rebuilds, before);
    publish(&mut rt, Update::CharacterDebug { character: CharacterId::Crazy, fields: vec![], error: Some("updated debug".into()) });
    publish(&mut rt, Update::GraphCapability(false));
    assert_eq!(rt.stats.rebuilds,before,"collapsed debug/absent maintenance must not rebuild");
    assert!(!rt.state.characters_ui.graph_reindex);
    assert_eq!(rt.state.characters_ui.debug.as_ref().unwrap().2.as_deref(),Some("updated debug"));
    rt.update(|s,_|{s.settings_ui.expanded.insert("characters-debug",true);});settle(&mut rt);
    assert!(contains(&rt,"updated debug"));
    let before=rt.stats.rebuilds;
    publish(&mut rt, Update::CharacterDebug { character: CharacterId::Crazy, fields: vec![], error: Some("updated debug".into()) });
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt, Update::CharacterDebug { character: CharacterId::Crazy, fields: vec![], error: Some("visible debug".into()) });
    settle(&mut rt);
    assert!(rt.stats.rebuilds > before);
    assert!(contains(&rt,"visible debug"));
    tab(&mut rt, Tab::Section(SettingsArea::Api));
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::PresetEditor(99, Err("stale".into())));
    publish(&mut rt, Update::PresetChecked(99, Err("stale".into())));
    assert_eq!(rt.stats.rebuilds, before);
    println!("6 hidden receipt observations, 3 stale/duplicate visible character receipts, 2 stale API receipts: zero root rebuilds");
}

#[test]
fn rune_reactivity_hidden_admin_navigation_still_publishes_shared_dispatch_error() {
    let mut rt = runtime(State::fixture());
    let mut snapshot = (*rt.state.settings.as_ref().unwrap().as_ref()).clone();
    administration(&mut rt, &snapshot, 20, vec![]);
    rt.state.settings_ui.tab = Tab::Section(SettingsArea::Api);
    rt.state.api_ui.checking = Some(42);
    rt.state.runtime = None;
    let before = rt.stats.rebuilds;
    saved_edit(&mut snapshot, |v| v.interface.visibility.set_visible(SettingsArea::Api, false));
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.state.error.is_some());
    assert!(rt.state.api_ui.checking.is_none());
    assert_eq!(rt.state.settings_ui.tab, Tab::General);
    assert!(rt.stats.rebuilds > before);
}

#[test]
fn rune_reactivity_dataset_owner_fences_dialogs_and_background_receipts() {
    use crate::desktop_common::contracts::dataset::{Action, DatasetView};
    let (mut state, mut rx) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    let mut rt = runtime(state);
    rt.update_if(|s, _| { s.refresh_dataset(); false });
    let Command::Dataset(ticket, Action::Refresh, _) = rx.try_recv().unwrap() else { panic!("expected query command") };
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::DatasetExported(ticket,Err("foreign export".into())));
    assert!(rt.state.dataset_ui.busy());
    assert!(rt.state.dataset_ui.export.is_none());
    publish(&mut rt, Update::Dataset(ticket,Ok(Box::new(DatasetView { config:None, default_directory:"original".into(), active:None }))));
    assert!(!rt.state.dataset_ui.busy());
    assert_eq!(rt.state.dataset_ui.draft.directory.text, "original");
    publish(&mut rt, Update::Dataset(ticket,Err("duplicate query".into())));
    assert!(rt.state.dataset_ui.view.as_ref().unwrap().is_ok());
    assert_eq!(rt.stats.rebuilds, before);
    rt.update_if(|s, _| { s.refresh_dataset(); false });
    let Command::Dataset(next_ticket, Action::Refresh, _) = rx.try_recv().unwrap() else { panic!("expected second query") };
    assert_ne!(next_ticket, ticket);
    publish(&mut rt, Update::Dataset(ticket, Err("stale same-kind query".into())));
    assert!(rt.state.dataset_ui.busy());
    assert!(rt.state.dataset_ui.view.as_ref().unwrap().is_ok());
    publish(&mut rt, Update::Dataset(next_ticket, Ok(Box::new(DatasetView { config:None, default_directory:"original".into(), active:None }))));
    assert!(!rt.state.dataset_ui.busy());
    assert_eq!(rt.stats.rebuilds, before);
    tab(&mut rt, Tab::Section(SettingsArea::Datasets));
    // Entering the page refreshes its owner. Complete that actual request.
    if rt.state.dataset_ui.busy() {
        let Command::Dataset(ticket, Action::Refresh, _) = rx.try_recv().unwrap() else { panic!("expected query command") };
        publish(&mut rt, Update::Dataset(ticket,Ok(Box::new(DatasetView { config:None, default_directory:"original".into(), active:None }))));
    }
    rt.update(|s, tx| s.choose_dataset_folder(tx)); settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Folder);
    assert!(rt.state.dataset_ui.folder_pending());
    rt.update(|s,_| s.dataset_ui.draft.directory.replace_text("new draft"));
    rt.resolve_file_dialog(Some("stale path".into())).unwrap(); settle(&mut rt);
    assert_eq!(rt.state.dataset_ui.draft.directory.text, "new draft");
    assert!(!rt.state.dataset_ui.folder_pending());
    rt.update(|s, tx| s.choose_dataset_folder(tx)); settle(&mut rt);
    rt.update(|s,_| s.navigate(Page::Home)); settle(&mut rt);
    assert!(!rt.state.dataset_ui.folder_pending());
    rt.resolve_file_dialog(Some("navigated path".into())).unwrap(); settle(&mut rt);
    assert_eq!(rt.state.dataset_ui.draft.directory.text, "new draft");
    tab(&mut rt, Tab::Section(SettingsArea::Datasets));
    if rt.state.dataset_ui.busy() {
        let Command::Dataset(ticket, Action::Refresh, _) = rx.try_recv().unwrap() else { panic!("expected query command") };
        publish(&mut rt, Update::Dataset(ticket,Ok(Box::new(DatasetView { config:None, default_directory:"original".into(), active:None }))));
    }
    rt.update(|s, tx| s.choose_dataset_folder(tx)); settle(&mut rt);
    rt.resolve_file_dialog(Some("current path".into())).unwrap(); settle(&mut rt);
    assert_eq!(rt.state.dataset_ui.draft.directory.text, "current path");
    assert!(!rt.state.dataset_ui.folder_pending());
}

#[test]
fn rune_reactivity_native_update_owner_admits_only_current_phase() {
    use neuromita::updater::check::{NativeDownloadResult as D, NativeUpdateResult as U};
    use crate::desktop_common::contracts::NativeUpdateOperation as Operation;
    let (mut state, mut rx) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    let mut rt = runtime(state);
    rt.update_if(|s,_| { s.check_update(); false });
    let Command::CheckNativeUpdate(check) = rx.try_recv().unwrap() else { panic!("expected check command") };
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::NativeUpdateDownloaded(check,Err("foreign".into())));
    assert_eq!(rt.state.update_ui.pending(), Some(Operation::Check(check)));
    publish(&mut rt, Update::NativeUpdateChecked(check,Ok(U::Available{tag:"v9.0.0".into(),asset_name:"fixture.zip".into()})));
    assert!(rt.state.update_ui.can_download());
    publish(&mut rt, Update::NativeUpdateChecked(check,Err("duplicate".into())));
    assert!(rt.state.update_ui.can_download());
    assert_eq!(rt.stats.rebuilds, before);
    rt.update_if(|s,_| { s.download_update(); false });
    let Command::DownloadNativeUpdate(download) = rx.try_recv().unwrap() else { panic!("expected download command") };
    publish(&mut rt, Update::NativeUpdateChecked(check,Err("late check".into())));
    assert_eq!(rt.state.update_ui.pending(), Some(Operation::Download(download)));
    let receipt=D::Verified{tag:"v9.0.0".into(),asset_name:"fixture.zip".into(),size:1234,sha256:"a".repeat(64),reused:true};
    publish(&mut rt, Update::NativeUpdateDownloaded(download,Ok(receipt.clone())));
    rt.update_if(|s,_| { s.review_update(); s.prepare_update(); false });
    let Command::PrepareNativeUpdate(ticket, actual) = rx.try_recv().unwrap() else { panic!("expected prepare command") };
    assert_eq!(actual, receipt);
    assert_eq!(rt.state.update_ui.pending(), Some(Operation::Prepare(ticket)));
    publish(&mut rt, Update::NativeUpdatePrepared(uuid::Uuid::new_v4(), Err("wrong ticket".into())));
    assert_eq!(rt.state.update_ui.pending(), Some(Operation::Prepare(ticket)));
    publish(&mut rt, Update::NativeUpdatePrepared(ticket, Err("background prepare failure".into())));
    assert_eq!(rt.state.update_ui.pending(), None);
    assert_eq!(rt.stats.rebuilds, before);
    assert_eq!(rt.state.update_ui.error.as_deref(), Some("background prepare failure"));
    tab(&mut rt, Tab::Section(SettingsArea::Updates));
    assert!(contains(&rt,"background prepare failure"));
    rt.update(|s,_| s.check_update());
    let Command::CheckNativeUpdate(next_check) = rx.try_recv().unwrap() else { panic!("expected second check command") };
    assert_ne!(check, next_check);
    publish(&mut rt, Update::NativeUpdateChecked(check,Ok(U::NotPublished)));
    assert_eq!(rt.state.update_ui.pending(), Some(Operation::Check(next_check)));
    publish(&mut rt, Update::Stopped);
    assert_eq!(rt.state.update_ui.pending(), None);
    publish(&mut rt, Update::NativeUpdateChecked(next_check,Ok(U::NotPublished)));
    assert!(matches!(rt.state.update_ui.checked,Some(Err(_))));
    rt.update(|s,_| { s.connection = Connection::Connected("fixture".into()); s.check_update(); });
    let Command::CheckNativeUpdate(retry) = rx.try_recv().unwrap() else { panic!("expected retry") };
    assert_ne!(retry,next_check);
    publish(&mut rt, Update::NativeUpdateChecked(next_check,Ok(U::NotPublished)));
    assert_eq!(rt.state.update_ui.pending(), Some(Operation::Check(retry)));
    publish(&mut rt, Update::NativeUpdateChecked(retry,Err("worker refused".into())));
    assert_eq!(rt.state.update_ui.pending(), None);
    assert!(matches!(&rt.state.update_ui.checked,Some(Err(e)) if e=="worker refused"));
}

#[test]
fn settings_native_tabs_manual_keyboard_skips_hidden_sections() {
    let mut rt = runtime(State::fixture());
    tab(&mut rt, Tab::General);
    rt.update(|s, tx| {
        Arc::make_mut(s.settings.as_mut().unwrap()).values.interface.visibility.set_visible(SettingsArea::Language,false);
        tx.focus("settings-tab-general", true);
    }); settle(&mut rt);
    assert!(rt.find("settings-tab-language").is_none());
    assert_eq!(rt.presented_focus_key(), Some("settings-tab-general"));
    rt.key(rune::KeyEvent { key:rune::Key::Right, mods:Default::default() }); settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("settings-tab-runtime"));
    assert_eq!(rt.state.settings_ui.tab,Tab::General);
    rt.key(rune::KeyEvent { key:rune::Key::Enter, mods:Default::default() }); settle(&mut rt);
    assert_eq!(rt.state.settings_ui.tab,Tab::Section(SettingsArea::Api));
    assert!(rt.accessibility_action("settings-tab-general",rune::accesskit::Action::Click,None)); settle(&mut rt);
    assert_eq!(rt.state.settings_ui.tab,Tab::General);
}

#[test]
fn native_provider_select_skips_disabled_and_scrolls_keyboard_focus() {
    use neuromita::generation::PresetId;
    use rune::{Key, KeyEvent};
    let mut state = State::fixture();
    let mut catalog = super::super::api_state::fixture();
    catalog.providers.iter_mut().find(|p| p.id == "mistral").unwrap().supported = false;
    state.api_ui.observe(catalog, None);
    state.api_ui.select(PresetId(3));
    let mut rt = runtime(state);
    tab(&mut rt, Tab::Section(SettingsArea::Api));
    rt.update(|_, tx| tx.focus("api-provider-trigger", true)); settle(&mut rt);
    let press = |rt: &mut Runtime<State>, key| {rt.key(KeyEvent { key, mods: Default::default() }); settle(rt);};
    let trigger = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("api-provider-trigger")).unwrap();
    assert_eq!(trigger.role, "combobox");
    assert!(trigger.focusable && trigger.label.is_some());
    assert_eq!(rt.presented("api-provider-trigger").unwrap().0[3], 40.0);
    press(&mut rt, Key::Down);
    assert!(rt.state.api_ui.provider_select.is_open());
    assert_eq!(rt.presented_focus_key(), Some("api-provider-option-compatible"));
    assert!(!rt.elements().iter().find(|e| e.key.as_deref() == Some("api-provider-option-mistral")).unwrap().focusable);
    press(&mut rt, Key::Down);
    assert_eq!(rt.presented_focus_key(), Some("api-provider-option-openrouter"));
    assert_eq!(rt.state.api_ui.template, "compatible");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.api_ui.provider_select.is_open());
    assert_eq!(rt.presented_focus_key(), Some("api-provider-trigger"));
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Text("oll".into()));
    assert_eq!(rt.presented_focus_key(), Some("api-provider-option-ollama"));
    let row = rt.presented("api-provider-option-ollama").unwrap().0;
    let viewport = rt.presented("select-scroll").unwrap().0;
    assert!(row[1] >= viewport[1] - 1.0 && row[1]+row[3] <= viewport[1]+viewport[3]+1.0, "focused row {row:?} outside viewport {viewport:?}");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.api_ui.template, "ollama");
    assert!(!rt.state.api_ui.provider_select.is_open());
    assert_eq!(rt.presented_focus_key(), Some("api-provider-trigger"));
}

#[test]
fn rune_reactivity_duplicate_mcp_status_is_not_a_visible_change() {
    let mut rt = runtime(State::fixture());
    let status = neuromita::mcp::McpStatus { active: true, endpoint: "fixture endpoint".into(), error: None };
    publish(&mut rt, Update::Mcp(status.clone()));
    tab(&mut rt, Tab::Mcp);
    let before=rt.stats.rebuilds;
    for _ in 0..4 { publish(&mut rt, Update::Mcp(status.clone())); }
    assert_eq!(rt.stats.rebuilds,before);
    let changed = neuromita::mcp::McpStatus { error: Some("fixture MCP fault".into()), ..status };
    publish(&mut rt, Update::Mcp(changed));
    assert!(rt.stats.rebuilds>before);
    assert_eq!(rt.state.mcp_ui.status.as_ref().unwrap().error.as_deref(),Some("fixture MCP fault"));
}

#[test]
fn rune_reactivity_numeric_rejection_does_not_clear_other_drafts() {
    use super::super::standard_state::Number;
    use neuromita::presentation::StandardSettingsEdit;
    let (mut state,mut commands)=State::fixture_with_command_channel();
    let snapshot=super::super::settings_state::fixture();
    let old=snapshot.values.interface.font_size.to_string();
    state.observe_standard(&snapshot.values);
    state.settings=Some(snapshot);
    state.connection=Connection::Connected("fixture".into());
    state.numeric_ui.get_mut(Number::BubbleWidth).unwrap().replace_text("777");
    state.numeric_ui.get_mut(Number::ChatFont).unwrap().replace_text("31");
    state.reminders_ui.zone.replace_text("Europe/Berlin");
    state.apply(Update::AdminError("unrelated failure".into()));
    assert_eq!(state.numeric_ui.get(Number::ChatFont).unwrap().text,"31");
    assert_eq!(state.numeric_ui.get(Number::BubbleWidth).unwrap().text,"777");
    assert_eq!(state.reminders_ui.zone.text,"Europe/Berlin");
    state.standard_number(Number::ChatFont,0);
    let Command::SettingsEdit(ticket, crate::desktop_common::contracts::SettingsMutation::Standard(_,StandardSettingsEdit::InterfaceFontSize(31))) = commands.try_recv().unwrap() else { panic!("expected numeric edit") };
    assert!(state.settings_ui.pending.is_some());
    state.apply(Update::AdminError("foreign failure while saving".into()));
    assert!(state.settings_ui.pending.is_some());
    assert_eq!(state.numeric_ui.get(Number::ChatFont).unwrap().text,"31");
    assert!(!state.apply(Update::SettingsReceipt(uuid::Uuid::new_v4(),Err("foreign receipt".into()))));
    assert!(state.settings_ui.pending.is_some());
    state.apply(Update::SettingsReceipt(ticket,Err("save rejected".into())));
    assert!(state.settings_ui.pending.is_none());
    assert_eq!(state.numeric_ui.get(Number::ChatFont).unwrap().text,old);
    assert_eq!(state.numeric_ui.get(Number::BubbleWidth).unwrap().text,"777");
    assert_eq!(state.reminders_ui.zone.text,"Europe/Berlin");
    // Closed transport must not leave an optimistic value with no pending command.
    drop(commands);
    state.numeric_ui.get_mut(Number::ChatFont).unwrap().replace_text("32");
    state.standard_number(Number::ChatFont,0);
    assert!(state.settings_ui.pending.is_none() && state.error.is_some());
    assert_eq!(state.numeric_ui.get(Number::ChatFont).unwrap().text,old);
    assert_eq!(state.numeric_ui.get(Number::BubbleWidth).unwrap().text,"777");
    assert_eq!(state.reminders_ui.zone.text,"Europe/Berlin");
}

#[test]
fn rune_reactivity_standard_picker_callbacks_revalidate_current_owners() {
    use neuromita::{settings::InstalledWorkerReference, presentation::StandardSettingsEdit};
    use super::super::hub_state::{CatalogObservation, Receipt};
    use crate::desktop_common::contracts::capture::View;
    use neuromita::character::CharacterId;
    let (mut state,mut commands)=State::fixture_with_command_channel();
    let settings=super::super::settings_state::fixture();
    state.observe_standard(&settings.values);
    state.settings=Some(settings);
    state.connection=Connection::Connected("fixture".into());
    state.hub=super::super::hub_fixture::fixture();
    state.hub.catalog_observation=CatalogObservation::Ready;
    let reference=InstalledWorkerReference { model_id:"embedding".into(),package_id:"semantic".into() };
    let receipt=Receipt { reference:reference.clone(),service:AiService::Embedding,selectable:true,selected:false,ready:true,rvc_available:false,rvc_required:false,rvc_enabled:false };
    state.navigate(Page::Settings);
    state.select_settings_tab(Tab::Section(SettingsArea::Models));
    let epoch=state.navigation_epoch();
    // The option was removed or is no longer selectable in the current inventory.
    state.choose_knowledge_model(epoch,AiService::Embedding,&reference);
    assert!(commands.try_recv().is_err());
    state.hub.packages[0].models[0].receipts.push(receipt.clone());
    state.navigate(Page::Home); state.navigate(Page::Settings);
    state.choose_knowledge_model(epoch,AiService::Embedding,&reference);
    assert!(commands.try_recv().is_err());
    let epoch=state.navigation_epoch();
    state.choose_knowledge_model(epoch,AiService::Reranker,&reference);
    assert!(commands.try_recv().is_err());
    state.hub.packages[0].models[0].receipts.last_mut().unwrap().selectable=false;
    state.choose_knowledge_model(epoch,AiService::Embedding,&reference);
    assert!(commands.try_recv().is_err());
    state.hub.packages[0].models[0].receipts.last_mut().unwrap().selectable=true;
    state.choose_knowledge_model(epoch,AiService::Embedding,&reference);
    assert!(matches!(commands.try_recv().unwrap(),Command::HubWorkerAt(_, HubWorkerAction::SelectKnowledge(AiService::Embedding,r)) if r==reference));
    state.hub.pending=None;
    state.select_settings_tab(Tab::Section(SettingsArea::Images));
    state.selection=Some(ChatSelection { character:CharacterId::Crazy,revision:1 });
    state.sandbox_ui.scope_pending=false;
    let inventory=uuid::Uuid::new_v4();
    state.sandbox_ui.capture=Some(View { available:true,cameras:vec!["Camera".into()],camera_ids:vec!["stable-id".into()],camera_inventory:inventory,busy:false,frames:Arc::from([]),preview_id:None,preview_origin:None,status:String::new() });
    assert!(state.camera_controls_ready());
    let epoch=state.navigation_epoch();
    state.choose_camera(epoch,uuid::Uuid::new_v4(),None);
    state.choose_camera(epoch,uuid::Uuid::new_v4(),Some(0));
    state.choose_camera(epoch,inventory,Some(1));
    state.sandbox_ui.scope_pending=true;
    state.choose_camera(epoch,inventory,Some(0));
    state.sandbox_ui.scope_pending=false;
    state.select_settings_tab(Tab::General); state.select_settings_tab(Tab::Section(SettingsArea::Images));
    state.choose_camera(epoch,inventory,Some(0));
    assert!(commands.try_recv().is_err());
    state.choose_camera(state.navigation_epoch(),inventory,Some(0));
    assert!(matches!(commands.try_recv().unwrap(),Command::SettingsEdit(_,crate::desktop_common::contracts::SettingsMutation::Standard(_,StandardSettingsEdit::Capture(c))) if c.camera.device_id.as_deref()==Some("stable-id")));
}

#[test]
fn rune_reactivity_release_feed_observes_only_visible_records_and_current_actions() {
    use neuromita::{presentation::ReleaseLoadState, releases::ReleaseRecord};
    let mut records: Vec<_> = (0..5).map(|i| ReleaseRecord {
        id: format!("feed-{i}"), title: format!("Release {i}"), date: "2026-12-10".into(),
        summary: format!("summary {i}"), details: format!("details {i}"),
        url: format!("https://example.invalid/{i}"), prerelease: false,
    }).collect();
    let snapshot = |records: &[ReleaseRecord], state| Arc::new(ReleasesSnapshot{closed:false,state,records:Arc::from(records.to_vec())});
    let mut s=State::fixture();
    s.release_ui.observe(snapshot(&records,ReleaseLoadState::Ready));
    let mut rt=runtime(s);
    let baseline=rt.stats.rebuilds;
    records[4].title="hidden record edited".into();
    publish(&mut rt,Update::Releases(snapshot(&records,ReleaseLoadState::Ready)));
    assert_eq!(rt.stats.rebuilds,baseline);
    records[0].details="details not displayed on Home".into();
    records[0].url="https://example.invalid/updated-url".into();
    publish(&mut rt,Update::Releases(snapshot(&records,ReleaseLoadState::Loading)));
    assert_eq!(rt.stats.rebuilds,baseline);
    let old_epoch=rt.state.navigation_epoch();
    rt.update(|_,tx|tx.focus("home-release-feed-0",true)); settle(&mut rt);
    assert_eq!(rt.presented_focus_key(),Some("home-release-feed-0"));
    rt.key(rune::KeyEvent{key:rune::Key::Enter,mods:Default::default()}); settle(&mut rt);
    assert_eq!(rt.take_url_requests(),vec!["https://example.invalid/updated-url"]);
    let baseline=rt.stats.rebuilds;
    records[0].title="visible record edited".into();
    publish(&mut rt,Update::Releases(snapshot(&records,ReleaseLoadState::Ready)));
    assert!(rt.stats.rebuilds>baseline);
    assert!(contains(&rt,"visible record edited"));
    rt.update(|s,_|s.navigate(Page::Releases));settle(&mut rt);
    rt.update(|s,tx|s.toggle_release_details(s.navigation_epoch(),"feed-4",tx));settle(&mut rt);
    assert_eq!(rt.state.release_ui.expanded(),Some("feed-4"));
    assert!(contains(&rt,"details 4"));
    rt.update(|s,_|s.navigate(Page::About));settle(&mut rt);
    let baseline=rt.stats.rebuilds;
    records.truncate(3);
    publish(&mut rt,Update::Releases(snapshot(&records,ReleaseLoadState::Ready)));
    assert_eq!(rt.state.release_ui.expanded(),None);
    assert_eq!(rt.stats.rebuilds,baseline);
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    rt.update(|s,tx|s.open_release(Page::Home,old_epoch,"feed-0",tx));settle(&mut rt);
    assert!(rt.take_url_requests().is_empty());
    rt.update(|s,tx|s.open_release(Page::Home,s.navigation_epoch(),"feed-4",tx));settle(&mut rt);
    assert!(rt.take_url_requests().is_empty());
    println!("hidden release changes and feed shrink: zero root rebuilds; current URL and stale navigation/removed ID fences verified");
}

#[test]
fn rune_reactivity_beat_folder_rejects_stale_native_dialog() {
    use neuromita::presentation::StandardSettingsEdit;
    let (mut s,mut rx)=State::fixture_with_command_channel();
    s.connection=Connection::Connected("fixture".into());
    let mut rt=runtime(s);
    tab(&mut rt,Tab::Section(SettingsArea::Games));
    assert!(matches!(rx.try_recv().unwrap(),Command::BeatCache(..)));
    let expected=rt.state.settings.as_ref().unwrap().values.beats.clone();
    let epoch=rt.state.navigation_epoch();
    rt.update(|s,tx|s.choose_beat_folder(epoch,expected.clone(),tx));settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Folder);
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    let before=rt.stats.rebuilds;
    rt.resolve_file_dialog(Some(std::path::PathBuf::from("unused-stale-folder"))).unwrap();settle(&mut rt);
    assert!(rx.try_recv().is_err());
    let stale_rebuilds=rt.stats.rebuilds-before;
    rt.update(|_,tx|tx.open_folder(rune::FileDialogOptions::default(),|_:&mut State,_,tx|tx.live_only()));settle(&mut rt);
    let before=rt.stats.rebuilds;
    rt.resolve_file_dialog(Some("ignored-control".into())).unwrap();settle(&mut rt);
    let control_rebuilds=rt.stats.rebuilds-before;
    assert_eq!(stale_rebuilds,control_rebuilds);
    println!("stale native folder receipt: {stale_rebuilds} rebuilds; empty native callback control: {control_rebuilds}");
    rt.update(|s,_|s.navigate(Page::Settings));settle(&mut rt);
    let epoch=rt.state.navigation_epoch();
    rt.update(|s,tx|s.choose_beat_folder(epoch,expected.clone(),tx));settle(&mut rt);
    let current=std::env::temp_dir().join("rune-beat-selected");
    rt.resolve_file_dialog(Some(current.clone())).unwrap();settle(&mut rt);
    assert!(matches!(rx.try_recv().unwrap(),Command::SettingsEdit(_,crate::desktop_common::contracts::SettingsMutation::Standard(_,StandardSettingsEdit::Beats(v))) if v.media_root==Some(current)));
    println!("stale native folder receipt: zero commands; current receipt issued exact settings command");
}

#[test]
fn rune_reactivity_hub_dialogs_revalidate_current_owner_and_draft() {
    use crate::desktop::hub_state::{Category, DetailTab};
    let (mut s,mut rx)=State::fixture_with_command_channel();
    s.connection=Connection::Connected("fixture".into());
    s.hub=crate::desktop::hub_fixture::fixture();
    s.page=Page::AiHub;
    s.hub.category=Category::Voices;
    let mut rt=runtime(s);
    rt.update(|s,tx|s.choose_hub_voice_import(s.navigation_epoch(),tx));settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Open);
    rt.update(|s,_|s.hub.category=Category::Tts);settle(&mut rt);
    rt.resolve_file_dialog(Some("ignored-voice".into())).unwrap();settle(&mut rt);
    assert!(rx.try_recv().is_err());
    rt.update(|s,_|{
        let package=s.hub.packages.iter_mut().find(|p|p.key.package_id=="f5-tts").unwrap();
        package.verified=true;
        for model in &mut package.models {model.artifacts=vec![("weights".into(),true)];}
        let key=package.key.clone();
        s.hub.select_package(key);
        s.hub.detail_tab=DetailTab::Resources;
    });settle(&mut rt);
    rt.update(|s,tx|s.choose_hub_artifact(s.navigation_epoch(),s.hub.detail_scope(),"weights".into(),None,tx));settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Open);
    rt.update(|s,_|{s.hub.paths.insert("weights".into(),"newer-draft".into());});settle(&mut rt);
    rt.resolve_file_dialog(Some("older-dialog".into())).unwrap();settle(&mut rt);
    assert_eq!(rt.state.hub.paths.get("weights").unwrap(),std::path::Path::new("newer-draft"));
    rt.update(|s,tx|s.choose_hub_artifact(s.navigation_epoch(),s.hub.detail_scope(),"weights".into(),s.hub.paths.get("weights").cloned(),tx));settle(&mut rt);
    rt.resolve_file_dialog(Some("current-weights".into())).unwrap();settle(&mut rt);
    assert_eq!(rt.state.hub.paths.get("weights").unwrap(),std::path::Path::new("current-weights"));
    rt.update(|s,tx|s.remove_hub_artifact(s.navigation_epoch(),&s.hub.detail_scope(),"weights",Some(&"newer-draft".into()),tx));settle(&mut rt);
    assert_eq!(rt.state.hub.paths.get("weights").unwrap(),std::path::Path::new("current-weights"));
    rt.update(|s,tx|s.remove_hub_artifact(s.navigation_epoch(),&s.hub.detail_scope(),"weights",s.hub.paths.get("weights").cloned().as_ref(),tx));settle(&mut rt);
    assert!(!rt.state.hub.paths.contains_key("weights"));
    rt.update(|s,_|{s.hub.selected=None;s.hub.category=Category::Voices;});settle(&mut rt);
    rt.update(|s,tx|s.choose_hub_voice_import(s.navigation_epoch(),tx));settle(&mut rt);
    rt.resolve_file_dialog(Some("current-voice".into())).unwrap();settle(&mut rt);
    assert!(matches!(rx.try_recv().unwrap(),Command::VoiceSetAt(_, VoiceSetAction::Import(p)) if p==std::path::Path::new("current-voice")));
}

#[test]
fn rune_reactivity_sandbox_file_dialog_rejects_reentry_and_existing_attachment() {
    let (mut s,mut rx)=State::fixture_with_command_channel();
    s.connection=Connection::Connected("fixture".into());
    s.selection=Some(ChatSelection{character:neuromita::character::CharacterId::Crazy,revision:1});
    s.navigate(Page::Sandbox);
    let mut rt=runtime(s);
    let open=|rt:&mut Runtime<State>| {
        rt.update(|s,tx|s.choose_sandbox_file(s.navigation_epoch(),"Choose".into(),tx));settle(rt);
        assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Open);
    };
    open(&mut rt);
    rt.update(|s,_|{s.navigate(Page::Home);s.navigate(Page::Sandbox);});settle(&mut rt);
    rt.resolve_file_dialog(Some("stale.txt".into())).unwrap();settle(&mut rt);
    assert!(rt.state.sandbox_ui.file.is_none());
    open(&mut rt);
    rt.update(|s,_|s.stage_file(s.origin().unwrap(),"newer.txt".into()));settle(&mut rt);
    rt.resolve_file_dialog(Some("older.txt".into())).unwrap();settle(&mut rt);
    assert_eq!(rt.state.sandbox_ui.file.as_ref().unwrap().path,"newer.txt");
    rt.update(|s,_|s.sandbox_ui.file=None);settle(&mut rt);
    open(&mut rt);
    rt.resolve_file_dialog(Some("current.txt".into())).unwrap();settle(&mut rt);
    assert_eq!(rt.state.sandbox_ui.file.as_ref().unwrap().path,"current.txt");
    assert!(rx.try_recv().is_err());
}

#[test]
fn rune_reactivity_cloud_watch_cannot_settle_or_retarget_commands() {
    use crate::desktop_common::contracts::{Command, RemoteVoiceAction};
    use neuromita::{remote_voice::{RemoteVoiceConfig,RemoteVoiceConfiguration},settings::TtsBackend};
    let (mut state,mut commands)=State::fixture_with_command_channel();
    state.connection=Connection::Connected("fixture".into());
    let mut rt=runtime(state);
    rt.update_if(|s,_| {Arc::make_mut(s.settings.as_mut().unwrap()).values.speech.tts.backend=TtsBackend::Api;true});
    tab(&mut rt,Tab::Section(SettingsArea::Voice));
    let mut config=RemoteVoiceConfig::default();
    let observed=|revision,config:RemoteVoiceConfig|Update::RemoteVoiceObserved(RemoteVoiceConfiguration{revision,config,phase:"saved".into(),busy:false});
    publish(&mut rt,observed(3,config.clone()));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::TelegramAuth { phase: 3, status: "hidden telegram".into() });
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.telegram_ui.telegram_phase,3);
    let scope=rt.state.cloud_scope(); assert!(scope.is_some());
    rt.update_if(|s,_| {s.remote_action(scope,RemoteVoiceAction::Add);true});
    let ticket=rt.state.cloud_voice_ui.pending_ticket().unwrap();
    assert!(std::iter::from_fn(||commands.try_recv().ok()).any(|c|matches!(c,Command::RemoteVoiceRequest(t,3,RemoteVoiceAction::Add) if t==ticket)));
    config.add().unwrap();
    publish(&mut rt,observed(4,config.clone()));
    assert_eq!(rt.state.cloud_voice_ui.pending_ticket(),Some(ticket));
    let before=rt.stats.rebuilds;
    publish(&mut rt,observed(4,config.clone()));
    publish(&mut rt,observed(3,RemoteVoiceConfig::default()));
    publish(&mut rt,Update::RemoteVoiceReceipt(uuid::Uuid::new_v4(),Ok(())));
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.cloud_voice_ui.pending_ticket(),Some(ticket));
    publish(&mut rt,Update::RemoteVoiceReceipt(ticket,Err("fixture command rejection".into())));
    assert!(!rt.state.cloud_voice_ui.pending());
    assert_eq!(rt.state.cloud_voice_ui.status(),"fixture command rejection");
    let before=rt.stats.rebuilds;
    publish(&mut rt,observed(4,config.clone()));
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.cloud_voice_ui.status(),"fixture command rejection");
    rt.update_if(|s,_| {s.remote_action(scope,RemoteVoiceAction::Delete);false});
    assert!(!rt.state.cloud_voice_ui.pending());
    assert!(!std::iter::from_fn(||commands.try_recv().ok()).any(|c|matches!(c,Command::RemoteVoiceRequest(..))));
    let scope=rt.state.cloud_scope();
    rt.update_if(|s,_| {s.remote_action(scope,RemoteVoiceAction::Delete);true});
    let next=rt.state.cloud_voice_ui.pending_ticket().unwrap();
    assert_ne!(ticket,next);
    assert!(std::iter::from_fn(||commands.try_recv().ok()).any(|c|matches!(c,Command::RemoteVoiceRequest(t,4,RemoteVoiceAction::Delete) if t==next)));
    rt.update_if(|s,_|{s.navigate(Page::Home);true});settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::RemoteVoiceReceipt(ticket,Ok(())));
    assert_eq!(rt.state.cloud_voice_ui.pending_ticket(),Some(next));
    publish(&mut rt,Update::RemoteVoiceReceipt(next,Ok(())));
    assert_eq!(rt.stats.rebuilds,before);
    assert!(!rt.state.cloud_voice_ui.pending());
    rt.update_if(|s,_|{s.cloud_voice_ui.interrupted("fixture shutdown");true});
    assert_eq!(rt.state.cloud_voice_ui.revision(),None);
    println!("cloud: coherent watch, duplicate/stale observations, wrong/previous ticket, hidden receipt and stale scope all fenced");
}

#[test]
fn rune_reactivity_settings_receipt_before_authoritative_observation() {
    use super::super::standard_state::Number;
    use neuromita::presentation::StandardSettingsEdit;
    let (mut state, mut commands) = State::fixture_with_command_channel();
    let mut snapshot = (*super::super::settings_state::fixture()).clone();
    state.connection = Connection::Connected("fixture".into());
    state.observe_standard(&snapshot.values);
    let old = snapshot.values.interface.font_size.to_string();
    let mut rt = runtime(state);
    administration(&mut rt, &snapshot, 20, vec![]);
    tab(&mut rt, Tab::General);
    rt.update(|s, _| {
        s.numeric_ui.get_mut(Number::BubbleWidth).unwrap().replace_text("777");
        s.numeric_ui.get_mut(Number::ChatFont).unwrap().replace_text("31");
        s.standard_number(Number::ChatFont, 0);
    });
    let Command::SettingsEdit(ticket, crate::desktop_common::contracts::SettingsMutation::Standard(_, StandardSettingsEdit::InterfaceFontSize(31))) = commands.try_recv().unwrap() else { panic!("expected numeric edit") };
    let accepted = snapshot.revision + 2;
    publish(&mut rt, Update::SettingsReceipt(ticket, Ok(accepted)));
    assert!(rt.state.settings_ui.pending.is_some());
    publish(&mut rt, Update::SettingsReceipt(ticket, Err("duplicate".into())));
    assert!(rt.state.settings_ui.pending.is_some());
    saved_edit(&mut snapshot, |_| {});
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.state.settings_ui.pending.is_some());
    assert_eq!(rt.state.numeric_ui.get(Number::ChatFont).unwrap().text, "31");
    saved_edit(&mut snapshot, |_| {});
    administration(&mut rt, &snapshot, 20, vec![]);
    assert!(rt.state.settings_ui.pending.is_none());
    assert_eq!(rt.state.numeric_ui.get(Number::ChatFont).unwrap().text, old);
    assert_eq!(rt.state.numeric_ui.get(Number::BubbleWidth).unwrap().text, "777");
}

#[test]
fn rune_reactivity_rvc_receipt_is_not_an_administration_ack() {
    use super::super::hub_state::{Pending, Receipt};
    use neuromita::settings::InstalledWorkerReference;
    let (mut state, mut commands) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    let reference = InstalledWorkerReference { model_id: "rvc".into(), package_id: "voice".into() };
    let receipt = Receipt { reference: reference.clone(), service: AiService::VoiceConversion, selectable: true, selected: false, ready: true, rvc_available: true, rvc_required: false, rvc_enabled: true };
    state.hub_select(receipt.clone());
    let Command::SelectRvcModelAt(first, selected) = commands.try_recv().unwrap() else { panic!("expected RVC command") };
    assert_eq!(selected, reference);
    state.apply(Update::AdminSaved);
    state.apply(Update::AdminError("unrelated error".into()));
    state.apply(Update::WorkerBrowserAt(uuid::Uuid::new_v4(), Ok(WorkerBrowserUpdate::UpdatesChecked)));
    assert_eq!(state.hub.pending_kind(), Some(Pending::RvcSelection));
    assert_eq!(state.hub.pending_ticket(), Some(first));
    assert!(!state.apply(Update::RvcSelected(uuid::Uuid::new_v4(), Ok(()))));
    assert!(state.apply(Update::RvcSelected(first, Ok(()))));
    assert!(state.hub.pending.is_none());
    state.hub_select(receipt);
    let Command::SelectRvcModelAt(second, _) = commands.try_recv().unwrap() else { panic!("expected second RVC command") };
    assert_ne!(first, second);
    assert!(!state.apply(Update::RvcSelected(first, Err("old failure".into()))));
    assert_eq!(state.hub.pending_kind(), Some(Pending::RvcSelection));
    assert_eq!(state.hub.pending_ticket(), Some(second));
    state.apply(Update::Stopped);
    assert!(state.hub.pending.is_none());
    assert!(!state.apply(Update::RvcSelected(second, Ok(()))));
}

#[test]
fn rune_reactivity_hub_and_settings_share_picker_admission_not_receipts() {
    use super::super::{hub_state::{Pending, Receipt}, settings_state::Edit};
    use neuromita::settings::InstalledWorkerReference;
    let (mut state, mut commands) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    state.settings = Some(super::super::settings_state::fixture());
    let receipt = Receipt { reference: InstalledWorkerReference { model_id: "new-tts".into(), package_id: "fixture".into() }, service: AiService::Tts, selectable: true, selected: false, ready: true, rvc_available: false, rvc_required: false, rvc_enabled: false };
    state.hub_select(receipt.clone());
    let Command::SpeechSelectAt(first, selector) = commands.try_recv().unwrap() else { panic!("expected Hub speech selection") };
    assert!(state.settings_ui.pending_speech_model(AiService::Tts).is_some());
    state.edit_settings(Edit::Model(AiService::Tts, SpeechModelReference::rust("other-tts", "fixture")));
    assert!(commands.try_recv().is_err());
    state.edit_settings(Edit::Model(AiService::Asr, SpeechModelReference::rust("other-asr", "fixture")));
    let Command::SpeechSelectAt(other, other_selector) = commands.try_recv().unwrap() else { panic!("expected independent ASR selection") };
    assert!(!state.apply(Update::SpeechSelectionAt(first, other_selector.clone(), Ok(()))));
    assert!(state.apply(Update::SpeechSelectionAt(other, other_selector, Ok(()))));
    assert_eq!(state.hub.pending_ticket(), Some(first));
    assert_eq!(state.hub.pending_kind(), Some(Pending::SpeechSelection));
    assert!(state.apply(Update::SpeechSelectionAt(first, selector.clone(), Ok(()))));
    assert!(state.hub.pending.is_none());
    assert!(state.settings_ui.pending_speech_model(AiService::Tts).is_none());
    state.edit_settings(Edit::Model(AiService::Tts, SpeechModelReference::rust("other-tts", "fixture")));
    let Command::SpeechSelectAt(second, second_selector) = commands.try_recv().unwrap() else { panic!("expected Settings selection") };
    state.hub_select(receipt);
    assert!(commands.try_recv().is_err());
    assert!(!state.apply(Update::SpeechSelectionAt(first, selector, Err("retired".into()))));
    assert!(state.settings_ui.pending_speech_model(AiService::Tts).is_some());
    state.apply(Update::Stopped);
    assert!(!state.apply(Update::SpeechSelectionAt(second, second_selector, Ok(()))));
    assert!(state.settings_ui.pending_speech_model(AiService::Tts).is_none());
}

#[test]
fn rune_reactivity_hub_catalog_and_voice_receipts_are_independent() {
    use super::super::hub_state::Pending;
    let (mut state, mut commands) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    state.hub_voice_set(VoiceSetAction::Refresh);
    let Command::VoiceSetAt(first, VoiceSetAction::Refresh) = commands.try_recv().unwrap() else { panic!("expected VoiceSet refresh") };
    assert!(!state.apply(Update::WorkerBrowserAt(first, Ok(WorkerBrowserUpdate::UpdatesChecked))));
    assert_eq!(state.hub.pending_ticket(), Some(first));
    assert!(state.apply(Update::VoiceSetAt(first, Ok(VoiceSetUpdate::Refreshed))));
    state.hub_check_updates();
    let Command::CheckWorkerUpdates(Some(second)) = commands.try_recv().unwrap() else { panic!("expected explicit refresh") };
    assert_ne!(first, second);
    state.apply(Update::IndexedCatalog(Box::default()));
    state.apply(Update::WorkerCatalogError("background catalog".into()));
    assert!(!state.apply(Update::VoiceSetAt(first, Err("retired".into()))));
    assert!(!state.apply(Update::WorkerBrowserAt(first, Ok(WorkerBrowserUpdate::UpdatesChecked))));
    assert_eq!(state.hub.pending_kind(), Some(Pending::Refresh));
    assert_eq!(state.hub.pending_ticket(), Some(second));
    assert!(state.apply(Update::WorkerBrowserAt(second, Ok(WorkerBrowserUpdate::UpdatesChecked))));
    assert!(state.hub.pending.is_none());
    assert!(!state.apply(Update::WorkerBrowserAt(second, Err("duplicate".into()))));
}

fn numeric_scope_fixture() -> (State, tokio::sync::mpsc::Receiver<Command>) {
    let (mut state, commands) = State::fixture_with_command_channel();
    let mut snapshot = (*super::super::settings_state::fixture()).clone();
    snapshot.values.speech.select_model(AiService::Asr, Some(SpeechModelReference::rust("whisper_large_v3_turbo", "whisper"))).unwrap();
    snapshot.values.speech.asr.min_speech_ms = 345;
    state.connection = Connection::Connected("numeric-fixture".into());
    state.hub = super::super::hub_fixture::fixture();
    state.observe_standard(&snapshot.values);
    state.asr_ui.observe(&snapshot.values.speech.asr);
    state.settings = Some(Arc::new(snapshot));
    state.navigate(Page::Settings);
    state.select_settings_tab(Tab::Section(SettingsArea::Asr));
    (state, commands)
}

#[test]
fn rune_reactivity_numeric_asr_step_does_not_publish_rejected_rounded_value() {
    use super::super::asr_state::Number;
    use crate::desktop_common::contracts::SettingsMutation;
    let (mut state, mut commands) = numeric_scope_fixture();
    let epoch = state.navigation_epoch();
    let field = Number::MinSpeech;
    let initial = field.format(345);
    assert!(state.asr_number_enabled(field));
    assert_eq!(state.asr_ui.numbers[&field].text, initial);
    state.commit_asr_number_at(epoch, field, 1);
    let Command::SettingsEdit(ticket, SettingsMutation::Asr(candidate, None)) = commands.try_recv().unwrap() else { panic!("expected ASR settings mutation") };
    assert_eq!(candidate.min_speech_ms, 395, "step from the exact observation, not rounded display");
    assert_eq!(state.asr_ui.numbers[&field].text, initial);
    assert!(state.apply(Update::SettingsReceipt(ticket, Err("injected rejection".into()))));
    assert!(state.settings_ui.pending.is_none());
    assert_eq!(state.asr_ui.numbers[&field].text, initial);
    state.apply_asr_numbers_at(epoch);
    assert!(commands.try_recv().is_err(), "rejected step must not become a new Apply draft");

    state.asr_ui.numbers.get_mut(&field).unwrap().replace_text("0,345000");
    state.commit_asr_number_at(epoch, field, 1);
    let Command::SettingsEdit(ticket, SettingsMutation::Asr(candidate, None)) = commands.try_recv().unwrap() else { panic!("expected ASR settings mutation") };
    assert_eq!(candidate.min_speech_ms, 395);
    assert!(state.apply(Update::SettingsReceipt(ticket, Err("second rejection".into()))));
    assert_eq!(state.asr_ui.numbers[&field].text, "0,345000");

    state.commit_asr_number_at(epoch, field, 1);
    let Command::SettingsEdit(ticket, SettingsMutation::Asr(candidate, None)) = commands.try_recv().unwrap() else { panic!("expected ASR settings mutation") };
    let mut next = (**state.settings.as_ref().unwrap()).clone();
    next.revision += 1;
    next.values.speech.asr = candidate;
    assert!(!state.apply(Update::SettingsReceipt(ticket, Ok(next.revision))));
    assert!(state.settings_ui.pending.is_some());
    assert_eq!(state.asr_ui.numbers[&field].text, "0,345000");
    state.apply(Update::Administration(Box::new(crate::desktop_common::contracts::AdministrationSnapshot {
        settings: Arc::new(next), presets: neuromita::presentation::PresetsView { revision: 1, records: vec![], providers: vec![], parameters: vec![] }, prompt_sets: vec![],
    })));
    assert!(state.settings_ui.pending.is_none());
    assert_eq!(state.asr_ui.numbers[&field].text, field.format(395));
}

#[test]
fn rune_reactivity_numeric_asr_apply_rejects_fractional_storage_units_atomically() {
    use super::super::asr_state::Number;
    use crate::desktop_common::contracts::SettingsMutation;
    let (mut state, mut commands) = numeric_scope_fixture();
    let epoch = state.navigation_epoch();
    let initial = state.settings.as_ref().unwrap().values.speech.asr.clone();
    state.asr_ui.numbers.get_mut(&Number::Delay).unwrap().replace_text("3,500");
    state.asr_ui.numbers.get_mut(&Number::Threshold).unwrap().replace_text("0.550000001");
    state.apply_asr_numbers_at(epoch);
    assert!(commands.try_recv().is_err());
    assert!(state.error.is_some());
    assert_eq!(state.asr_ui.numbers[&Number::Threshold].text, "0.550000001");
    assert_eq!(state.asr_ui.numbers[&Number::Delay].text, "3,500");
    state.asr_ui.numbers.get_mut(&Number::Threshold).unwrap().replace_text("0.550");
    state.navigate(Page::Home);
    state.navigate(Page::Settings);
    state.select_settings_tab(Tab::Section(SettingsArea::Asr));
    state.apply_asr_numbers_at(epoch);
    assert!(commands.try_recv().is_err(), "retired page generation applied a draft");
    let epoch = state.navigation_epoch();
    state.hub = super::super::hub_state::Hub::new();
    assert!(!state.asr_number_enabled(Number::Threshold));
    state.commit_asr_number_at(epoch, Number::Threshold, 1);
    state.apply_asr_numbers_at(epoch);
    assert!(commands.try_recv().is_err(), "unavailable model accepted an advanced edit");
    state.hub = super::super::hub_fixture::fixture();
    state.apply_asr_numbers_at(epoch);
    let Command::SettingsEdit(ticket, SettingsMutation::Asr(candidate, None)) = commands.try_recv().unwrap() else { panic!("expected atomic ASR mutation") };
    assert_eq!(candidate.send_delay_ms, 3500);
    assert_eq!(candidate.vad_threshold_milli, 550);
    assert_eq!(candidate.min_speech_ms, initial.min_speech_ms, "untouched rounded display changed the exact value");
    assert!(commands.try_recv().is_err());
    state.apply(Update::SettingsReceipt(ticket, Err("atomic apply rejected".into())));
    assert_eq!(state.asr_ui.numbers[&Number::Delay].text, "3,500");
    assert_eq!(state.asr_ui.numbers[&Number::Threshold].text, "0.550");
}

#[test]
fn rune_reactivity_numeric_standard_preserves_invalid_draft_and_scope() {
    use super::super::standard_state::Number;
    use crate::desktop_common::contracts::SettingsMutation;
    use neuromita::presentation::StandardSettingsEdit;
    let (mut state, mut commands) = numeric_scope_fixture();
    state.select_settings_tab(Tab::General);
    let epoch = state.navigation_epoch();
    state.numeric_ui.get_mut(Number::ChatFont).unwrap().replace_text("invalid");
    state.standard_number_at(epoch, Number::ChatFont, 0);
    assert!(state.error.is_some());
    assert_eq!(state.numeric_ui.get(Number::ChatFont).unwrap().text, "invalid");
    assert!(commands.try_recv().is_err());
    state.numeric_ui.get_mut(Number::ChatFont).unwrap().replace_text("31");
    state.select_settings_tab(Tab::Section(SettingsArea::Asr));
    state.select_settings_tab(Tab::General);
    state.standard_number_at(epoch, Number::ChatFont, 0);
    assert!(commands.try_recv().is_err());
    assert_eq!(state.numeric_ui.get(Number::ChatFont).unwrap().text, "31");
    state.standard_number_at(state.navigation_epoch(), Number::ChatFont, 0);
    let Command::SettingsEdit(_, SettingsMutation::Standard(_, StandardSettingsEdit::InterfaceFontSize(31))) = commands.try_recv().unwrap() else { panic!("expected exact font size mutation") };
}

#[test]
fn rune_reactivity_sandbox_settings_follow_mounted_consumers() {
    let mut state=State::fixture();
    state.preview=false;
    state.connection=Connection::Connected("fixture".into());
    state.navigate(Page::Sandbox);
    let mut rt=runtime(state);
    let mut snapshot=rt.state.settings.as_deref().unwrap().clone();
    administration(&mut rt,&snapshot,20,vec![]);
    settle(&mut rt);
    let baseline=rt.stats.rebuilds;
    for _ in 0..5 {
        saved_edit(&mut snapshot,|v|v.speech.asr.send_delay_ms+=1);
        administration(&mut rt,&snapshot,20,vec![]);
        assert_eq!(rt.stats.rebuilds,baseline,"invisible ASR setting rebuilt Sandbox");
        assert_eq!(rt.state.settings.as_ref().unwrap().revision,snapshot.revision);
    }
    saved_edit(&mut snapshot,|v|v.interface.font_size+=1);
    administration(&mut rt,&snapshot,20,vec![]);
    assert!(rt.stats.rebuilds>baseline);
    rt.update(|s,_| {s.sandbox_ui.inspector_open=true;s.sandbox_ui.inspector=crate::desktop::sandbox_state::InspectorTab::Debug;});
    settle(&mut rt);
    let baseline=rt.stats.rebuilds;
    saved_edit(&mut snapshot,|v|v.speech.asr.send_delay_ms+=1);
    administration(&mut rt,&snapshot,20,vec![]);
    assert!(rt.stats.rebuilds>baseline,"mounted revision diagnostics must observe the update");
    println!("5 hidden settings revisions suppressed; visible typography and mounted diagnostics rebuild");
}

#[test]
fn rune_reactivity_capture_rejects_foreign_and_duplicate_observations() {
    use neuromita::character::CharacterId;
    let mut state=State::fixture();
    state.preview=false;
    state.connection=Connection::Connected("fixture".into());
    state.selection=Some(ChatSelection{character:CharacterId::Crazy,revision:1});
    state.navigate(Page::Sandbox);
    let mut rt=runtime(state);
    let inventory=uuid::Uuid::new_v4();
    let current=rt.state.origin().unwrap();
    let view=|status:&str,origin:Option<ChatOrigin>,preview_id|View{available:true,cameras:vec!["camera".into()],camera_ids:vec!["id".into()],camera_inventory:inventory,busy:false,frames:Arc::from([]),preview_origin:origin,preview_id,status:status.into()};
    publish(&mut rt,Update::VideoCapture(view("ready",None,None)));settle(&mut rt);
    let baseline=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(view("ready",None,None)));
    publish(&mut rt,Update::VideoCapture(view("foreign",Some(ChatOrigin{selection_revision:current.selection_revision+1,..current}),Some(uuid::Uuid::new_v4()))));
    assert_eq!(rt.stats.rebuilds,baseline);
    assert_eq!(rt.state.sandbox_ui.capture.as_ref().unwrap().status,"ready");
    publish(&mut rt,Update::VideoCapture(view("changed",None,None)));
    assert!(rt.stats.rebuilds>baseline);
    println!("foreign and identical capture observations: no root rebuild; visible status change admitted");
}

#[test]
fn rune_reactivity_sandbox_voice_and_camera_follow_mounted_session() {
    let mut state=State::fixture();
    state.preview=false;
    state.connection=Connection::Connected("fixture".into());
    state.selection=Some(ChatSelection{character:neuromita::character::CharacterId::Crazy,revision:1});
    state.navigate(Page::Sandbox);
    let mut rt=runtime(state);
    let mut snapshot=RuntimeSnapshot::default();
    let baseline=rt.stats.rebuilds;
    let status=|phase|ServiceRuntimeStatus{phase,..Default::default()};
    snapshot.services.insert(AiService::Tts,status(RuntimePhase::Starting));
    publish(&mut rt,Update::RuntimeStatus(snapshot.clone()));
    assert_eq!(rt.stats.rebuilds,baseline);
    let inventory=uuid::Uuid::new_v4();
    let capture=|ids:Vec<String>|View{available:true,cameras:ids.clone(),camera_ids:ids,camera_inventory:inventory,busy:false,frames:Arc::from([]),preview_id:None,preview_origin:None,status:String::new()};
    publish(&mut rt,Update::VideoCapture(capture(vec!["chosen".into()])));
    assert_eq!(rt.stats.rebuilds,baseline);
    rt.update(|s,_|{
        let settings=Arc::make_mut(s.settings.as_mut().unwrap());
        settings.values.capture.webcam_allowed=true;
        settings.values.capture.camera.device_id=Some("chosen".into());
        s.sandbox_ui.inspector_open=true;
        s.sandbox_ui.inspector=crate::desktop::sandbox_state::InspectorTab::Session;
    });settle(&mut rt);
    let baseline=rt.stats.rebuilds;
    snapshot.services.insert(AiService::Tts,status(RuntimePhase::WorkerRunning));
    publish(&mut rt,Update::RuntimeStatus(snapshot.clone()));
    publish(&mut rt,Update::VideoCapture(capture(vec!["chosen".into(),"extra".into()])));
    assert_eq!(rt.stats.rebuilds,baseline);
    snapshot.services.insert(AiService::Tts,status(RuntimePhase::ModelReady));
    publish(&mut rt,Update::RuntimeStatus(snapshot));
    assert!(rt.stats.rebuilds>baseline);
    let baseline=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(capture(vec!["extra".into()])));
    assert!(rt.stats.rebuilds>baseline);
    println!("hidden TTS and camera inventory, same-class TTS and unrelated camera: no root rebuild; visible readiness and chosen camera loss invalidate");
}

#[test]
fn rune_reactivity_catalog_voice_hardware_duplicates_and_recovery() {
    use neuromita::{ai_runtime::voice_set::{VoiceSetInventory, VoiceSetSummary, VoiceSetReference}, presentation::hardware::{HardwareView, HardwareDeviceView}};
    let voice = |name: &str| Update::VoiceSetInventory(Ok(Box::new(VoiceSetInventory {
        installed: vec![VoiceSetSummary { identity: VoiceSetReference { id: "fixture".into(), revision: "a".repeat(64) }, name: name.into(), locale: "ru".into(), version: "1".into(), catalog_verified: true }],
        available: vec![], issues: vec![],
    })));
    let hardware = |memory: &str| Update::Hardware(HardwareView { devices: vec![HardwareDeviceView { name: "Fixture GPU".into(), vendor: "NVIDIA", cuda: "cuda:0".into(), capability: "SM 8.9".into(), memory: memory.into() }], errors: vec![] });
    let mut rt = runtime(State::fixture());
    let before = rt.stats.rebuilds;
    for event in [Update::IndexedCatalog(Box::default()), Update::IndexedCatalog(Box::default()), voice("first"), voice("first"), hardware("8 GiB"), hardware("8 GiB"), Update::WorkerCatalogError("fixture failure".into())] {
        publish(&mut rt,event);
        assert_eq!(rt.stats.rebuilds,before);
    }
    assert!(rt.state.hub.loaded);
    assert_eq!(rt.state.hub.catalog_observation.error(),Some("fixture failure"));
    assert_eq!(rt.state.engine_ui.hardware.as_ref().unwrap().devices[0].memory,"8 GiB");
    rt.update(|s,_|s.navigate(Page::AiHub));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::IndexedCatalog(Box::default()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert!(rt.state.hub.catalog_observation.error().is_none());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::IndexedCatalog(Box::default()));
    publish(&mut rt,voice("first"));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,voice("second"));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert_eq!(rt.state.hub.voice_inventory.as_ref().unwrap().as_ref().unwrap().installed[0].name,"second");
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::WorkerCatalogError("new failure".into()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::WorkerCatalogError("new failure".into()));
    publish(&mut rt,voice("second"));
    assert_eq!(rt.stats.rebuilds,before);
    tab(&mut rt,Tab::Section(SettingsArea::AiEngine));
    let before=rt.stats.rebuilds;
    publish(&mut rt,hardware("8 GiB"));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,hardware("16 GiB"));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert_eq!(rt.state.engine_ui.hardware.as_ref().unwrap().devices[0].memory,"16 GiB");
    rt.update(|s,_|s.engine_ui.refreshing=true);settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,hardware("16 GiB"));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert!(!rt.state.engine_ui.refreshing);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::ReleaseError("shared fault".into()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert_eq!(rt.state.error.as_deref(),Some("shared fault"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::AdminError("shared fault".into()));
    assert_eq!(rt.stats.rebuilds,before);
    println!("catalog/voice/hardware: hidden observations and visible exact duplicates suppressed; recovery, changed fields, refresh acknowledgement and shared error invalidate");
}

#[test]
fn rune_reactivity_telegram_and_settings_receipts_mounted_matrix() {
    use neuromita::{character::CharacterId, settings::TtsBackend};
    let mut state=State::fixture();
    state.preview=false;
    state.connection=Connection::Connected("fixture".into());
    state.selection=Some(ChatSelection{character:CharacterId::Crazy,revision:1});
    let mut rt=runtime(state);
    rt.update(|s,_| {
        let v=&mut Arc::make_mut(s.settings.as_mut().unwrap()).values;
        v.voice.in_launcher=true;
        v.speech.tts.enabled=true;
        v.speech.tts.backend=TtsBackend::Telegram;
        v.game_link.enabled=true;
    });settle(&mut rt);
    let before=rt.stats.rebuilds;
    let revision=rt.state.settings.as_ref().unwrap().revision;
    let ticket=uuid::Uuid::new_v4();rt.state.settings_ui.begin(ticket);
    publish(&mut rt,Update::TelegramAuth { phase: 1, status: "pending".into() });
    publish(&mut rt,Update::GameLinkSessions(Some(0)));
    publish(&mut rt,Update::SettingsReceipt(ticket,Ok(revision)));
    publish(&mut rt,Update::SettingsReceipt(ticket,Err("stale".into())));
    assert_eq!(rt.stats.rebuilds,before);
    assert!(rt.state.settings_ui.pending.is_none());
    assert_eq!(rt.state.telegram_ui.telegram_phase,1);
    rt.update(|s,_|{s.navigate(Page::Sandbox);s.sandbox_ui.inspector_open=true;s.sandbox_ui.inspector=crate::desktop::sandbox_state::InspectorTab::Session;});settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::TelegramAuth { phase: 2, status: "code".into() });
    publish(&mut rt,Update::GameLinkSessions(Some(0)));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,Update::TelegramAuth { phase: 3, status: "authorized".into() });settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::TelegramAuth { phase: 3, status: "authorized".into() });
    publish(&mut rt,Update::TelegramAuth { phase: 3, status: "authorized again".into() });
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.telegram_ui.telegram_phase,3);
    publish(&mut rt,Update::GameLinkSessions(Some(1)));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::GameLinkSessions(Some(2)));
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.games_ui.link_sessions,Some(2));
    let ticket=uuid::Uuid::new_v4();
    rt.update(|s,_|s.settings_ui.begin(ticket));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::SettingsReceipt(ticket,Ok(revision)));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert!(rt.state.settings_ui.pending.is_none());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::SettingsReceipt(ticket,Err("stale".into())));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    let ticket=uuid::Uuid::new_v4();rt.state.settings_ui.begin(ticket);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::SettingsReceipt(ticket,Err("hidden save fault".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert_eq!(rt.state.error.as_deref(),Some("hidden save fault"));
    assert!(rt.state.settings_ui.pending.is_none());
    println!("mounted Session: Telegram authorization, game-link classes and settings completion invalidate; identical/stale/hidden updates do not; hidden error propagates");
}

#[test]
fn rune_reactivity_native_sidebar_api_selection_and_secret_controls() {
    use neuromita::generation::PresetId;
    use rune::{Key,KeyEvent};
    let mut state=State::fixture();
    state.api_ui.observe(super::super::api_state::fixture(),None);
    let mut rt=runtime(state);
    let press=|rt:&mut Runtime<State>,key|{rt.key(KeyEvent{key,mods:Default::default()});settle(rt);};
    rt.update(|_,tx|tx.focus("nav-settings",true));settle(&mut rt);
    press(&mut rt,Key::Enter);
    assert_eq!(rt.state.page,Page::Settings);
    tab(&mut rt,Tab::Section(SettingsArea::Api));
    rt.update(|_,tx|tx.focus("api-select-2",true));settle(&mut rt);
    press(&mut rt,Key::Enter);
    assert_eq!(rt.state.api_ui.selected,Some(PresetId(2)));
    rt.update(|_,tx|{tx.scroll_into_view("api-key-eye");tx.focus("api-key-eye",true);});settle(&mut rt);
    let before=rt.state.api_ui.key.is_revealed();
    press(&mut rt,Key::Enter);
    assert_ne!(rt.state.api_ui.key.is_revealed(),before);
    assert!(rt.accessibility_action("api-key-eye",rune::accesskit::Action::Click,None));settle(&mut rt);
    assert_eq!(rt.state.api_ui.key.is_revealed(),before);
    rt.update(|s,_|s.api_ui.checking=Some(23));settle(&mut rt);
    assert!(!rt.elements().iter().find(|e|e.key.as_deref()==Some("api-key-eye")).unwrap().focusable);
    let before=rt.state.api_ui.key.is_revealed();
    let _=rt.accessibility_action("api-key-eye",rune::accesskit::Action::Click,None);settle(&mut rt);
    assert_eq!(rt.state.api_ui.key.is_revealed(),before);
    rt.update(|s,_|s.api_ui.checking=None);settle(&mut rt);
    rt.update(|_,tx|{tx.scroll_into_view("settings-section-api-reserve-keys");tx.focus("settings-section-api-reserve-keys",true);});settle(&mut rt);
    press(&mut rt,Key::Enter);
    assert_eq!(rt.state.settings_ui.expanded.get("api-reserve-keys"),Some(&true));
    rt.update(|_,tx|tx.scroll_into_view("api-reserve-add"));settle(&mut rt);
    let (x,y)=rt.find("api-reserve-add").unwrap();rt.pointer_down(x,y);rt.pointer_up(x,y);settle(&mut rt);
    let key=rt.elements().iter().find_map(|e|e.key.as_ref().filter(|k|k.starts_with("api-reserve-eye-")).cloned()).unwrap();
    assert!(rt.accessibility_action(&key,rune::accesskit::Action::Click,None));settle(&mut rt);
    let remove=key.replace("-eye-","-remove-");
    assert!(rt.accessibility_action(&remove,rune::accesskit::Action::Click,None));settle(&mut rt);
    assert!(rt.elements().iter().all(|e|e.exiting||e.key.as_deref()!=Some(key.as_str())));
    let epoch=rt.state.navigation_epoch();
    assert!(rt.state.api_connection_scope(epoch,Some(PresetId(2))));
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    assert!(!rt.state.api_connection_scope(epoch,Some(PresetId(2))));
    println!("native sidebar/preset keyboard, secret keyboard and accessibility action, disabled state and retired page scope");
}

#[test]
fn rune_reactivity_meter_thousand_observation_matrix() {
    use neuromita::audio::monitor::MonitorSnapshot;
    for (viewport,scale) in [((1440.0,900.0),1.0),((1120.0,680.0),1.25)] {
        let mut state=State::fixture();
        state.settings=Some(super::super::settings_state::fixture());
        state.preview_asr_streaming(false);
        let mut rt=Runtime::new(state,super::super::view,viewport,Env::new(true,scale));
        rt.add_font(include_bytes!("../../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        let sample=|level,peak|Update::MicrophoneTestStatus(MonitorSnapshot{running:true,device:"Fixture microphone".into(),level,peak,error:None});
        publish(&mut rt,sample(0,100));settle(&mut rt);
        rt.update(|_,tx|tx.scroll_into_view("settings-asr-meter"));settle(&mut rt);
        assert!(rt.find("settings-asr-meter").is_some());
        let initial=rt.stats.rebuilds;
        let revision=rt.state.asr_ui.monitor.meter.revision().get();
        let splices=rt.retained_stats().splices;
        let paint_before=format!("{:?}",rt.instances());
        for n in 1..=500 {
            let level=(n%99+1) as u8;
            publish(&mut rt,sample(level,100));
            publish(&mut rt,sample(level,100));
            assert_eq!(rt.state.asr_ui.monitor.meter.sample(),[level,100]);
        }
        assert_eq!(rt.stats.rebuilds,initial);
        assert_eq!(rt.retained_stats().splices,splices);
        assert_eq!(rt.state.asr_ui.monitor.meter.revision().get(),revision+500);
        assert_ne!(format!("{:?}",rt.instances()),paint_before);
        rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
        let hidden=rt.stats.rebuilds;
        for n in 1..=500 {
            let level=(n%99+1) as u8;
            publish(&mut rt,sample(level,90));
            publish(&mut rt,sample(level,90));
        }
        assert_eq!(rt.stats.rebuilds,hidden);
        assert_eq!(rt.state.asr_ui.monitor.meter.revision().get(),revision+1000);
        assert_eq!(rt.state.asr_ui.monitor.meter.sample(),[6,90]);
        rt.update(|s,_|s.navigate(Page::Settings));settle(&mut rt);
        assert!(rt.state.asr_ui.monitor.region.is_mounted());
        assert_eq!(rt.state.asr_ui.monitor.meter.sample(),[6,90]);
        println!("meter matrix DPI={scale}: visible 1000 and hidden 1000 observations, 1000 distinct revisions, no root rebuilds or visible region splices, latest sample retained");
    }
}

#[test]
fn rune_reactivity_lifecycle_and_language_observations_keep_ack_and_deduplicate() {
    let mut rt = runtime(State::fixture());
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::Connecting);
    assert_eq!(rt.stats.rebuilds, before);
    publish(&mut rt, Update::Connected("fixture".into()));
    assert!(rt.stats.rebuilds > before);
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::Connected("fixture".into()));
    publish(&mut rt, Update::InterfaceLanguage(Language::Russian));
    assert_eq!(rt.stats.rebuilds, before);
    publish(&mut rt, Update::InterfaceLanguage(Language::English));
    assert!(rt.stats.rebuilds > before);
    assert_eq!(rt.state.locale, LocaleId::english());
    rt.state.pending_language = Some(LocaleId::english());
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::InterfaceLanguage(Language::English));
    assert!(rt.stats.rebuilds > before);
    assert!(rt.state.pending_language.is_none());
    publish(&mut rt, Update::InterfaceLanguageError("language failure".into()));
    assert_eq!(rt.state.error.as_deref(), Some("language failure"));
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::InterfaceLanguageError("language failure".into()));
    assert_eq!(rt.stats.rebuilds, before);
    rt.state.pending_language = Some(LocaleId::russian());
    publish(&mut rt, Update::InterfaceLanguageError("language failure".into()));
    assert!(rt.stats.rebuilds > before);
    assert!(rt.state.pending_language.is_none());
}

#[test]
fn rune_reactivity_native_attachment_menu_roves_and_dispatches_current_owner() {
    let (mut s,mut rx)=State::fixture_with_command_channel();
    s.connection=Connection::Connected("fixture".into());
    s.selection=Some(ChatSelection{character:neuromita::character::CharacterId::Crazy,revision:1});
    s.navigate(Page::Sandbox);
    let mut rt=runtime(s);
    rt.update(|s,_| {
        let v = &mut Arc::make_mut(s.settings.as_mut().unwrap()).values.capture;
        v.screen_allowed=false; v.webcam_allowed=true; v.camera.device_id=Some("camera".into());
        s.sandbox_ui.capture=Some(View { available:true,cameras:vec!["fixture camera".into()],camera_ids:vec!["camera".into()],camera_inventory:uuid::Uuid::new_v4(),busy:false,frames:Arc::from([]),preview_id:None,preview_origin:None,status:"ready".into() });
    }); settle(&mut rt);
    let open = |rt:&mut Runtime<State>| {
        let (x,y)=rt.find("sandbox-toggle-capture").unwrap();
        rt.pointer_down(x,y); rt.pointer_up(x,y); settle(rt);
        assert!(rt.state.sandbox_ui.attach_menu_open);
    };
    let key=|rt:&mut Runtime<State>, key| { rt.key(rune::KeyEvent { key, mods:Default::default() }); rt.frame(0.016); };
    let file="sandbox-attachment-menu-item-file";
    let screen="sandbox-attachment-menu-item-screen";
    let camera="sandbox-attachment-menu-item-camera";
    open(&mut rt);
    for (id,focusable) in [(file,true),(screen,false),(camera,true)] {
        let item=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(id) && !e.exiting).unwrap();
        assert_eq!(item.role,"menuitem"); assert_eq!(item.focusable,focusable);
        assert_eq!(rt.presented(id).unwrap().0[3],32.0);
    }
    rt.update(|_,tx|tx.focus(file,true));rt.frame(0.016);
    key(&mut rt,rune::Key::Down);
    assert_eq!(rt.presented_focus_key(),Some(camera));
    key(&mut rt,rune::Key::Up);
    assert_eq!(rt.presented_focus_key(),Some(file));
    key(&mut rt,rune::Key::Escape);settle(&mut rt);
    assert!(!rt.state.sandbox_ui.attach_menu_open);
    assert_eq!(rt.presented_focus_key(),Some("sandbox-toggle-capture"));
    open(&mut rt);
    rt.update(|_,tx|tx.focus(file,true));rt.frame(0.016);
    key(&mut rt,rune::Key::Enter);settle(&mut rt);
    assert!(!rt.state.sandbox_ui.attach_menu_open);
    assert_eq!(rt.file_dialog().unwrap().0,rune::FileDialogKind::Open);
    rt.resolve_file_dialog(None).unwrap();settle(&mut rt);
    assert!(rt.state.sandbox_ui.file.is_none());
    open(&mut rt);
    rt.update(|_,tx|tx.focus(file,true));rt.frame(0.016);
    key(&mut rt,rune::Key::Down);
    key(&mut rt,rune::Key::Enter);settle(&mut rt);
    assert!(!rt.state.sandbox_ui.attach_menu_open);
    assert!(std::iter::from_fn(||rx.try_recv().ok()).any(|c|matches!(c,Command::CaptureAt(_,origin,crate::desktop_common::contracts::capture::Action::SelectedCamera) if Some(origin)==rt.state.origin())));
}

#[test]
fn rune_reactivity_push_to_talk_keeps_hold_release_semantics() {
    let (mut state,mut rx)=State::fixture_with_command_channel();
    state.connection=Connection::Connected("fixture".into());
    state.asr_ui.session.phase=SpeechSessionPhase::Listening;
    let mut rt=runtime(state);
    rt.update(|s,_| {
        let p=&mut Arc::make_mut(s.settings.as_mut().unwrap()).values.speech.asr;
        p.enabled=true; p.input_mode="push_to_talk".into();
    });
    tab(&mut rt,Tab::Section(SettingsArea::Asr));
    let id="settings-asr-ptt";
    rt.update(|_,tx|tx.scroll_into_view(id));settle(&mut rt);
    let physical = |rt:&mut Runtime<State>, pressed, repeat| {
        rt.physical_input(rune::PhysicalInput::Key { key:rune::PhysicalKeyCode::Space, mods:Default::default(), pressed,repeat,text:None,consumed_mods:Default::default() });
        rt.frame(0.016);
    };
    let drain = |rx:&mut tokio::sync::mpsc::Receiver<Command>|std::iter::from_fn(||rx.try_recv().ok()).filter_map(|c| match c { Command::SpeechPushToTalk(on)=>Some(on), _=>None }).collect::<Vec<_>>();
    let item=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(id)).unwrap();
    assert!(item.focusable); assert_eq!(item.role,"button");
    rt.update(|_,tx|tx.focus(id,true));rt.frame(0.016); drain(&mut rx);
    physical(&mut rt,true,false);
    assert_eq!(drain(&mut rx),vec![true]);
    physical(&mut rt,true,true);
    assert!(drain(&mut rx).is_empty());
    physical(&mut rt,false,false);
    assert_eq!(drain(&mut rx),vec![false]);
    rt.key(rune::KeyEvent { key:rune::Key::Enter,mods:Default::default() });rt.frame(0.016);
    assert!(drain(&mut rx).is_empty());
    let (x,y)=rt.find(id).unwrap();
    rt.pointer_down(x,y);rt.frame(0.016);
    assert_eq!(drain(&mut rx),vec![true]);
    rt.pointer_up(x,y);rt.frame(0.016);
    assert_eq!(drain(&mut rx),vec![false]);
    rt.update(|_,tx|tx.focus(id,true));rt.frame(0.016);
    physical(&mut rt,true,false); assert_eq!(drain(&mut rx),vec![true]);
    rt.physical_input(rune::PhysicalInput::FocusLost);rt.frame(0.016);
    let released=drain(&mut rx);assert!(!released.is_empty() && released.iter().all(|on| !on));
}

#[test]
fn rune_reactivity_chat_errors_observe_exact_origin_and_keep_shared_scope() {
    let mut s=State::fixture();
    s.selection=Some(ChatSelection{character:neuromita::character::CharacterId::Crazy,revision:1});
    let mut rt=runtime(s);
    let origin=rt.state.origin().unwrap();
    let foreign=ChatOrigin { selection_revision:origin.selection_revision+1,..origin };
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::ChatError(foreign,"foreign error".into()));
    assert!(rt.state.error.is_none()); assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,Update::ChatError(origin,"hidden shared chat error".into()));
    assert_eq!(rt.state.error.as_deref(),Some("hidden shared chat error")); assert!(rt.stats.rebuilds>before);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::ChatError(origin,"hidden shared chat error".into()));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_|s.navigate(Page::Sandbox));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::ChatError(origin,"visible shared chat error".into()));
    assert!(rt.stats.rebuilds>before); assert!(contains(&rt,"visible shared chat error"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::ChatError(origin,"visible shared chat error".into()));
    assert_eq!(rt.stats.rebuilds,before);
}

#[test]
fn rune_reactivity_profile_receipts_preserve_hidden_feedback_and_reject_retired_dialogs() {
    let (mut s,mut rx)=State::fixture_with_command_channel();
    s.connection=Connection::Connected("fixture".into());
    let mut rt=runtime(s);
    tab(&mut rt,Tab::Section(SettingsArea::Characters));
    rt.update(|s,_| {
        s.characters_ui.load(s.settings.as_ref().unwrap());
        s.characters_ui.draft.prompt_set=Some("fixture-prompt".into());
        s.character_save();
    });settle(&mut rt);
    let (ticket,character)=std::iter::from_fn(||rx.try_recv().ok()).find_map(|command|match command { Command::SaveCharacterProfileAt(ticket,character,..)=>Some((ticket,character)),_=>None }).unwrap();
    assert!(rt.state.characters_ui.pending());
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterProfileReceipt(uuid::Uuid::new_v4(),character,Err("foreign".into())));
    assert_eq!(rt.stats.rebuilds,before); assert!(rt.state.characters_ui.pending());
    publish(&mut rt,Update::CharacterProfileReceipt(ticket,character,Err("hidden profile error".into())));
    assert_eq!(rt.stats.rebuilds,before); assert!(!rt.state.characters_ui.pending());
    assert_eq!(rt.state.characters_ui.error.as_deref(),Some("hidden profile error"));
    assert!(rt.state.error.is_none());
    tab(&mut rt,Tab::Section(SettingsArea::Characters));
    assert!(contains(&rt,"hidden profile error"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterProfileReceipt(ticket,character,Err("duplicate profile error".into())));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_|s.character_save());settle(&mut rt);
    let next=std::iter::from_fn(||rx.try_recv().ok()).find_map(|command|match command { Command::SaveCharacterProfileAt(ticket,..)=>Some(ticket),_=>None }).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterProfileReceipt(next,character,Err("visible profile error".into())));
    assert!(rt.stats.rebuilds>before); assert!(contains(&rt,"visible profile error"));
    rt.update(|s,_|s.memory_open());settle(&mut rt);
    let (memory_ticket,character)=std::iter::from_fn(||rx.try_recv().ok()).find_map(|command|match command { Command::CharacterMemory(ticket,character,..)=>Some((ticket,character)),_=>None }).unwrap();
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    assert!(rt.state.characters_ui.memory.is_none());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterMemory(memory_ticket,character,Err("retired memory error".into())));
    assert_eq!(rt.stats.rebuilds,before); assert!(rt.state.error.is_none());
}

#[test]
fn rune_reactivity_hub_settings_projection_matches_mounted_picker_and_engine() {
    use super::super::hub_state::{CatalogObservation, Pending};
    use neuromita::{ai_runtime::voice_set::{VoiceSetInventory, VoiceSetSummary, VoiceSetReference}, settings::TtsBackend};
    let (mut state, _commands) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    state.hub = super::super::hub_fixture::fixture();
    state.hub.catalog_observation = CatalogObservation::Ready;
    for model in state.hub.packages.iter_mut().filter(|p| p.key.package_id == "semantic").flat_map(|p| &mut p.models) {
        let service = if model.id == "embedding" { AiService::Embedding } else { AiService::Reranker };
        model.receipts.push(super::super::hub_state::Receipt { reference: neuromita::settings::InstalledWorkerReference { model_id:model.id.clone(),package_id:"semantic".into() },service,selectable:true,selected:false,ready:false,rvc_available:false,rvc_required:false,rvc_enabled:false });
    }
    let mut rt = runtime(state);
    tab(&mut rt, Tab::Section(SettingsArea::Asr));
    assert!(!rt.state.hub.speech_choices(AiService::Asr).is_empty());
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::NativeError("Hub-only failure".into()));
    publish(&mut rt, Update::WorkerCatalogError("catalog fault with installed ASR options".into()));
    let selector = SpeechSelector::Model(AiService::Tts, SpeechModelReference::rust("f5_tts_ru", "f5-tts"));
    let ticket = uuid::Uuid::new_v4();
    rt.state.settings_ui.begin_speech_selection(ticket, selector.clone());
    publish(&mut rt, Update::SpeechSelectionAt(ticket, selector.clone(), Ok(())));
    publish(&mut rt, Update::SpeechSelectionAt(ticket, selector, Err("duplicate".into())));
    publish(&mut rt, Update::NativeDownloadStatus { summary: "start".into(), percent: 1, active: true });
    publish(&mut rt, Update::NativeDownloadStatus { summary: "finish".into(), percent: 100, active: false });
    assert_eq!(rt.stats.rebuilds, before, "unrelated Hub fields and TTS receipt rebuilt ASR");
    assert!(rt.state.settings_ui.pending_speech_model(AiService::Tts).is_none());
    assert_eq!(rt.state.hub.error.as_deref(), Some("catalog fault with installed ASR options"));
    let selector = SpeechSelector::Model(AiService::Asr, SpeechModelReference::rust("whisper_large_v3_turbo", "whisper"));
    let ticket = uuid::Uuid::new_v4();
    rt.update(|s,_| s.settings_ui.begin_speech_selection(ticket, selector.clone())); settle(&mut rt);
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechSelectionAt(ticket, selector.clone(), Ok(()))); settle(&mut rt);
    assert!(rt.stats.rebuilds > before, "mounted picker completion must remove loader");
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechSelectionAt(ticket, selector.clone(), Err("duplicate".into())));
    assert_eq!(rt.stats.rebuilds, before);
    tab(&mut rt, Tab::Section(SettingsArea::Voice));
    rt.update(|s,_| Arc::make_mut(s.settings.as_mut().unwrap()).values.speech.tts.backend = TtsBackend::Api); settle(&mut rt);
    let voice = |name: &str, available: &str| Update::VoiceSetInventory(Ok(Box::new(VoiceSetInventory {
        installed: vec![VoiceSetSummary { identity: VoiceSetReference { id:"ru-voice-set".into(), revision:"c".repeat(64) }, name:name.into(), locale:"ru".into(),version:"1.0".into(),catalog_verified:true }],
        available: vec![VoiceSetSummary { identity: VoiceSetReference { id:"available-only".into(),revision:"a".repeat(64) }, name:available.into(),locale:"en".into(),version:"1.0".into(),catalog_verified:true }], issues:vec![],
    })));
    let before = rt.stats.rebuilds;
    publish(&mut rt, voice("latest installed", "available one"));
    let mut status=RuntimeSnapshot::default();
    status.services.insert(AiService::Tts,ServiceRuntimeStatus{phase:RuntimePhase::ModelReady,active_model:Some(LoadedModel{plugin_id:"fixture-tts".into(),asset_revision:None}),..Default::default()});
    publish(&mut rt,Update::RuntimeStatus(status.clone()));
    publish(&mut rt,Update::WorkerCatalogError("hidden local backend error".into()));
    assert_eq!(rt.stats.rebuilds,before,"API backend does not mount native TTS choices or status");
    rt.update(|s,_| Arc::make_mut(s.settings.as_mut().unwrap()).values.speech.tts.backend = TtsBackend::Local); settle(&mut rt);
    assert!(contains(&rt,"latest installed"));
    assert!(contains(&rt,"fixture-tts"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,voice("latest installed","available two"));
    assert_eq!(rt.stats.rebuilds,before,"available catalog is not an installed VoiceSet choice");
    assert_eq!(rt.state.hub.voice_inventory.as_ref().unwrap().as_ref().unwrap().available[0].name,"available two");
    publish(&mut rt,voice("changed installed","available two")); settle(&mut rt);
    assert!(rt.stats.rebuilds>before); assert!(contains(&rt,"changed installed"));
    let ticket=uuid::Uuid::new_v4(); rt.state.settings_ui.begin_speech_selection(ticket,selector.clone());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::SpeechSelectionAt(ticket,selector,Err("global selector error".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert_eq!(rt.state.error.as_deref(),Some("global selector error"));
    tab(&mut rt,Tab::Section(SettingsArea::AiEngine));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeError("visible Engine error".into()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(contains(&rt,"visible Engine error"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeError("visible Engine error".into()));
    publish(&mut rt,voice("changed again","available three"));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,Update::NativeDownloadStatus { summary: "start".into(), percent: -1, active: true });settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.hub.busy());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeDownloadStatus { summary: "known".into(), percent: 1, active: true });
    publish(&mut rt,Update::NativeDownloadStatus { summary: "progress".into(), percent: 5, active: true });
    assert_eq!(rt.stats.rebuilds,before,"Engine observes busy class, not transfer progress or determinacy");
    publish(&mut rt,Update::NativeDownloadStatus { summary: "complete".into(), percent: 100, active: false });settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(!rt.state.hub.busy());
    tab(&mut rt,Tab::Section(SettingsArea::Models));
    assert!(!rt.state.hub.knowledge_choices(AiService::Embedding).is_empty());
    let mut receipt=None;
    rt.update(|s,_| receipt=Some(s.hub.fixture_pending(Pending::VoiceSet)));settle(&mut rt);
    let receipt=receipt.unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeDownloadStatus { summary: "parallel transfer".into(), percent: 1, active: true });
    publish(&mut rt,Update::VoiceSetAt(receipt,Ok(VoiceSetUpdate::Refreshed)));
    assert_eq!(rt.stats.rebuilds,before,"busy stays true across independent command receipt");
    assert!(rt.state.hub.pending_ticket().is_none());
    publish(&mut rt,Update::NativeDownloadStatus { summary: "complete".into(), percent: 100, active: false });settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(!rt.state.hub.busy());
    rt.update(|s,_| {s.settings_ui.expanded.insert("models-rag",false);});settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeDownloadStatus { summary: "hidden busy".into(), percent: 1, active: true });
    publish(&mut rt,Update::IndexedCatalog(Box::default()));
    assert_eq!(rt.stats.rebuilds,before,"collapsed RAG has no mounted Hub consumer");
    assert!(rt.state.hub.knowledge_choices(AiService::Embedding).is_empty());
    rt.update(|s,_| {s.settings_ui.expanded.insert("models-rag",true);});settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::WorkerCatalogError("empty catalog failure".into()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    println!("Hub settings: ASR/TTS receipt separation, API/local backend, installed vs available voice catalog, engine busy, collapsed RAG, global error all exercised");
}

#[test]
fn rune_reactivity_capture_camera_and_selection_use_mounted_dependencies() {
    use neuromita::character::CharacterId;
    let (mut state, _commands)=State::fixture_with_command_channel();
    state.connection=Connection::Connected("fixture".into());
    let current=ChatSelection{character:CharacterId::Crazy,revision:1};
    state.selection=Some(current);
    eprintln!("camera stage: start runtime");
    let mut rt=runtime(state);
    eprintln!("camera stage: runtime started");
    let inventory=uuid::Uuid::new_v4();
    let origin=rt.state.origin().unwrap();
    let view=|inventory,status:&str,busy,preview_id:Option<uuid::Uuid>|View{available:true,cameras:vec!["fixture camera".into()],camera_ids:vec!["id".into()],camera_inventory:inventory,busy,frames:Arc::from([]),preview_origin:preview_id.map(|_|origin),preview_id,status:status.into()};
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(view(inventory,"ready",false,None)));
    assert_eq!(rt.stats.rebuilds,before);
    eprintln!("camera stage: images");
    tab(&mut rt,Tab::Section(SettingsArea::Images));
    eprintln!("camera stage: images settled");
    assert!(rt.state.camera_controls_ready());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(view(inventory,"ready",false,None)));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,Update::VideoCapture(view(inventory,"ready",true,None)));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(!rt.state.camera_controls_ready());
    eprintln!("camera stage: busy");
    let preview=uuid::Uuid::new_v4();let before=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(view(inventory,"ready",true,Some(preview))));
    publish(&mut rt,Update::VideoCapture(view(inventory,"ready",false,Some(preview))));
    assert_eq!(rt.stats.rebuilds,before,"preview transitions do not change disabled camera settings");
    assert_eq!(rt.state.sandbox_ui.capture.as_ref().unwrap().preview_id,Some(preview));
    eprintln!("camera stage: preview");
    let next_inventory=uuid::Uuid::new_v4();
    publish(&mut rt,Update::VideoCapture(view(next_inventory,"ready",false,Some(preview))));settle(&mut rt);
    assert!(rt.stats.rebuilds>before,"same names but new inventory fence must replace callbacks");
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(view(next_inventory,"ready",false,None)));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.camera_controls_ready());
    eprintln!("camera stage: collapse");
    rt.update(|s,_| {s.settings_ui.expanded.insert("images-camera",false);});settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::VideoCapture(view(next_inventory,"hidden camera status",true,None)));
    assert_eq!(rt.stats.rebuilds,before);assert_eq!(rt.state.sandbox_ui.capture.as_ref().unwrap().status,"hidden camera status");
    rt.update(|s,_|{s.settings_ui.expanded.insert("images-camera",true);});settle(&mut rt);
    assert!(contains(&rt,"hidden camera status"));
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    let before=rt.stats.rebuilds;
    let next=ChatSelection{character:CharacterId::Kind,revision:2};
    publish(&mut rt,Update::Selection(next));
    publish(&mut rt,Update::Selection(next));
    assert_eq!(rt.stats.rebuilds,before);assert_eq!(rt.state.selection,Some(next));
    eprintln!("camera stage: games");
    tab(&mut rt,Tab::Section(SettingsArea::Games));
    eprintln!("camera stage: games settled");
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::Selection(ChatSelection{revision:3,..next}));
    assert_eq!(rt.stats.rebuilds,before,"Games only displays the selected character, not the selection revision");
    publish(&mut rt,Update::Selection(ChatSelection{character:CharacterId::Crazy,revision:4}));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    println!("capture/selection: inventory fence, ready class, hidden camera section, hidden selection and character change verified");
}

#[test]
fn rune_reactivity_draft_acknowledgement_projects_only_changed_text_or_error() {
    use neuromita::{character::CharacterId, presentation::SpeechDraftSnapshot};
    let (mut state, mut rx) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    let selection = ChatSelection { character: CharacterId::Crazy, revision: 1 };
    state.selection = Some(selection);
    state.navigate(Page::Sandbox);
    let origin = state.origin().unwrap();
    let mut rt = runtime(state);
    let snapshot = |revision, draft: &str| SpeechDraftSnapshot { selection, revision, draft: draft.into() };
    let command = |rx: &mut tokio::sync::mpsc::Receiver<Command>| std::iter::from_fn(|| rx.try_recv().ok()).find_map(|command| match command {
        Command::EditDraft(o, ticket, _) => { assert_eq!(o, origin); Some(ticket) }, _ => None,
    }).expect("draft command");
    rt.update(|s,_| { s.sandbox_ui.composer.editor.replace_text("draft one"); s.draft_changed(); }); settle(&mut rt);
    let ticket = command(&mut rx);
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::DraftEdited(origin, ticket, Ok(snapshot(1,"draft one"))));
    assert_eq!(rt.stats.rebuilds, before, "identical acknowledged text is not a render change");
    assert!(!rt.state.sandbox_ui.composer.awaiting(ticket));
    publish(&mut rt, Update::DraftEdited(origin, ticket, Err("duplicate".into())));
    assert_eq!(rt.stats.rebuilds, before);
    rt.update(|s,_| s.draft_changed()); settle(&mut rt);
    let ticket=command(&mut rx);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DraftEdited(origin,ticket,Ok(snapshot(2,"normalized visible"))));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert_eq!(rt.state.sandbox_ui.composer.editor.text,"normalized visible");
    rt.update(|s,_| {s.draft_changed();s.navigate(Page::Home);});settle(&mut rt);
    let ticket=command(&mut rx);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DraftEdited(ChatOrigin{selection_revision:0,..origin},ticket,Err("stale".into())));
    assert!(rt.state.sandbox_ui.composer.awaiting(ticket));
    publish(&mut rt,Update::DraftEdited(origin,ticket,Ok(snapshot(3,"latest hidden"))));
    assert_eq!(rt.stats.rebuilds,before);assert_eq!(rt.state.sandbox_ui.composer.editor.text,"latest hidden");
    rt.update(|s,_|s.draft_changed());settle(&mut rt);
    let ticket=command(&mut rx);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DraftEdited(origin,ticket,Err("shared draft fault".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.sandbox_ui.composer.rejected());assert_eq!(rt.state.error.as_deref(),Some("shared draft fault"));
    rt.update(|s,_|s.draft_changed());settle(&mut rt);
    let ticket=command(&mut rx);
    assert!(rt.state.error.is_none(), "new dispatch clears the previous shared error");
    publish(&mut rt,Update::ReleaseError("shared draft fault".into()));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DraftEdited(origin,ticket,Err("shared draft fault".into())));
    assert_eq!(rt.stats.rebuilds,before,"unchanged shared error and hidden retry state");
    assert!(rt.state.sandbox_ui.composer.rejected());
    rt.update(|s,_|s.navigate(Page::Sandbox));settle(&mut rt);
    assert_eq!(rt.state.sandbox_ui.composer.editor.text,"latest hidden");
    assert!(rt.find("sandbox-draft-retry").is_some());
}

#[test]
fn rune_reactivity_capture_roster_and_diagnostic_receipts_preserve_scope() {
    use neuromita::{character::CharacterId, presentation::ChatRoster};
    use crate::desktop_common::contracts::capture::Action;
    let (mut state,mut rx)=State::fixture_with_command_channel();
    state.connection=Connection::Connected("fixture".into());
    let selection=ChatSelection{character:CharacterId::Crazy,revision:1};
    state.selection=Some(selection);
    state.sandbox_ui.capture=Some(View{available:true,cameras:vec![],camera_ids:vec![],camera_inventory:uuid::Uuid::new_v4(),busy:false,frames:Arc::from([]),preview_id:None,preview_origin:None,status:"ready".into()});
    let origin=state.origin().unwrap();
    let mut rt=runtime(state);
    tab(&mut rt,Tab::Section(SettingsArea::Images));
    rt.update(|s,_|s.capture_action(Action::ListCameras));settle(&mut rt);
    let ticket=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CaptureAt(t,o,Action::ListCameras)=>{assert_eq!(o,origin);Some(t)},_=>None}).unwrap();
    assert!(!rt.state.camera_controls_ready());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CaptureReceipt(uuid::Uuid::new_v4(),origin,Ok(())));
    publish(&mut rt,Update::CaptureReceipt(ticket,ChatOrigin{selection_revision:0,..origin},Ok(())));
    assert_eq!(rt.stats.rebuilds,before);assert!(!rt.state.camera_controls_ready());
    publish(&mut rt,Update::CaptureReceipt(ticket,origin,Ok(())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.camera_controls_ready());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CaptureReceipt(ticket,origin,Err("duplicate".into())));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_| {s.capture_action(Action::ListCameras);s.navigate(Page::Home);});settle(&mut rt);
    let ticket=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CaptureAt(t,_,Action::ListCameras)=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CaptureReceipt(ticket,origin,Ok(())));
    assert_eq!(rt.stats.rebuilds,before);assert!(!rt.state.sandbox_ui.capture_busy());
    rt.update(|s,_|s.sandbox_select_roster(ChatRoster::single(CharacterId::Kind)));settle(&mut rt);
    let ticket=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::SelectRoster(t,o,_)=>{assert_eq!(o,origin);Some(t)},_=>None}).unwrap();
    assert!(!rt.state.sandbox_live());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::RosterReceipt(uuid::Uuid::new_v4(),origin,Err("foreign".into())));
    assert_eq!(rt.stats.rebuilds,before);assert!(!rt.state.sandbox_live());
    publish(&mut rt,Update::RosterReceipt(ticket,origin,Ok(selection)));
    assert_eq!(rt.stats.rebuilds,before);assert!(rt.state.sandbox_live());
    rt.update(|s,_| {s.navigate(Page::Sandbox);s.sandbox_select_roster(ChatRoster::single(CharacterId::Kind));});settle(&mut rt);
    let ticket=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::SelectRoster(t,_,_)=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::RosterReceipt(ticket,origin,Err("shared roster fault".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.sandbox_live());assert_eq!(rt.state.error.as_deref(),Some("shared roster fault"));
    rt.update(|s,_|s.sandbox_diagnostics());settle(&mut rt);
    let ticket=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::DiagnosticView(o,t)=>{assert_eq!(o,origin);Some(t)},_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DiagnosticView(origin,uuid::Uuid::new_v4(),None));
    assert_eq!(rt.stats.rebuilds,before);assert!(!rt.state.sandbox_ui.diagnostics.ready());
    publish(&mut rt,Update::DiagnosticView(origin,ticket,None));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.sandbox_ui.diagnostics.ready());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DiagnosticView(origin,ticket,None));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_| {s.sandbox_diagnostics();s.navigate(Page::Home);});settle(&mut rt);
    let ticket=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::DiagnosticView(_,t)=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::DiagnosticView(origin,ticket,None));
    assert_eq!(rt.stats.rebuilds,before);assert!(!rt.state.sandbox_ui.diagnostics.open);
}

#[test]
fn rune_reactivity_runtime_cleanup_receipt_is_local_and_single_use() {
    use super::super::engine_state::Maintenance;
    let (mut state,mut rx)=State::fixture_with_command_channel();
    state.connection=Connection::Connected("fixture".into());
    let mut rt=runtime(state);
    tab(&mut rt,Tab::Section(SettingsArea::AiEngine));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeRuntimeCleaned(Ok(7)));
    assert_eq!(rt.stats.rebuilds,before);assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Idle));
    rt.update(|s,_| {s.engine_review_cleanup();s.engine_cleanup();});settle(&mut rt);
    assert!(std::iter::from_fn(||rx.try_recv().ok()).any(|c|matches!(c,Command::CleanupNativeRuntime)));
    assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Running));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeRuntimeCleaned(Ok(5)));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Finished(Ok(5))));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeRuntimeCleaned(Err("duplicate".into())));
    assert_eq!(rt.stats.rebuilds,before);assert!(matches!(rt.state.engine_ui.maintenance,Maintenance::Finished(Ok(5))));
    rt.update(|s,_| {s.engine_review_cleanup();s.engine_cleanup();s.navigate(Page::Home);});settle(&mut rt);
    assert!(std::iter::from_fn(||rx.try_recv().ok()).any(|c|matches!(c,Command::CleanupNativeRuntime)));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::NativeRuntimeCleaned(Err("hidden maintenance fault".into())));
    assert_eq!(rt.stats.rebuilds,before);assert!(matches!(&rt.state.engine_ui.maintenance,Maintenance::Finished(Err(error)) if error=="hidden maintenance fault"));
    assert!(rt.state.error.is_none());
    tab(&mut rt,Tab::Section(SettingsArea::AiEngine));
    assert!(contains(&rt,"hidden maintenance fault"));
    println!("runtime cleanup: idle/duplicate rejected, visible terminal rebuild, hidden local error retained");
}

#[test]
fn rune_reactivity_speech_review_receipts_are_selection_scoped_and_hidden() {
    use neuromita::{character::CharacterId, presentation::SpeechReview};
    let (mut state,mut rx)=State::fixture_with_command_channel();
    state.connection=Connection::Connected("fixture".into());
    let selection=ChatSelection{character:CharacterId::Crazy,revision:1};
    state.selection=Some(selection);
    let origin=state.origin().unwrap();
    let mut rt=runtime(state);
    let review=|revision, text:&str| Update::SpeechReview(Some(SpeechReview{selection,revision,text:text.into()}));
    let before=rt.stats.rebuilds;
    publish(&mut rt,review(1,"hidden review"));
    publish(&mut rt,review(1,"hidden review"));
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.asr_ui.review.as_ref().unwrap().text.text,"hidden review");
    rt.update(|s,_|s.navigate(Page::Sandbox));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,review(1,"hidden review"));
    publish(&mut rt,Update::SpeechReview(Some(SpeechReview{selection:ChatSelection{revision:0,..selection},revision:2,text:"foreign".into()})));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt,review(2,"visible new review"));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert_eq!(rt.state.asr_ui.review.as_ref().unwrap().text.text,"visible new review");
    rt.update(|s,_|{let scope=s.speech_review_scope();s.resolve_speech_review(scope,false);s.navigate(Page::Home);});settle(&mut rt);
    assert!(std::iter::from_fn(||rx.try_recv().ok()).any(|c|matches!(c,Command::ResolveSpeechReview(o,2,None) if o==origin)));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::SpeechReviewResolved(origin,1,Ok(())));
    assert_eq!(rt.stats.rebuilds,before);assert!(rt.state.asr_ui.review.as_ref().unwrap().pending);
    publish(&mut rt,Update::SpeechReviewResolved(origin,2,Ok(())));
    assert_eq!(rt.stats.rebuilds,before);assert!(rt.state.asr_ui.review.is_none());
    publish(&mut rt,Update::SpeechReviewResolved(origin,2,Err("duplicate".into())));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_|s.navigate(Page::Sandbox));settle(&mut rt);
    publish(&mut rt,review(3,"retry review"));settle(&mut rt);
    rt.update(|s,_|{let scope=s.speech_review_scope();s.resolve_speech_review(scope,false);s.navigate(Page::Home);});settle(&mut rt);
    assert!(std::iter::from_fn(||rx.try_recv().ok()).any(|c|matches!(c,Command::ResolveSpeechReview(o,3,None) if o==origin)));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::SpeechReviewResolved(origin,3,Err("shared review fault".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(!rt.state.asr_ui.review.as_ref().unwrap().pending);assert_eq!(rt.state.error.as_deref(),Some("shared review fault"));
}

#[test]
fn rune_reactivity_audio_inventory_and_session_follow_mounted_consumers() {
    let (mut s, mut rx) = State::fixture_with_command_channel();
    s.connection = Connection::Connected("fixture".into());
    let mut rt = runtime(s);
    rt.update(|s,_| {
        let p = &mut Arc::make_mut(s.settings.as_mut().unwrap()).values.speech.asr;
        p.audio_backend = "Wasapi".into();
        p.device_id = "a".into();
        p.enabled = true;
    }); settle(&mut rt);
    let device = |backend: &str, id: &str, name: &str| AudioInputDevice { backend: backend.into(), id: id.into(), name: name.into() };
    let mut devices = vec![device("Wasapi", "a", "visible microphone"), device("Wasapi", "b", "visible microphone"), device("DirectShow", "c", "foreign microphone")];
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechDevices(devices.clone()));
    publish(&mut rt, Update::SpeechSessionStatus(SpeechSessionSnapshot { phase: SpeechSessionPhase::Listening, last_error: None }));
    assert_eq!(rt.stats.rebuilds, before);
    assert_eq!(rt.state.asr_ui.devices, devices);
    assert_eq!(rt.state.asr_ui.session.phase, SpeechSessionPhase::Listening);
    tab(&mut rt, Tab::Section(SettingsArea::Asr));
    assert!(contains(&rt, "visible microphone"));
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechDevices(devices.clone()));
    devices[2].name = "renamed hidden microphone".into();
    devices.push(device("DirectShow", "d", "another hidden microphone"));
    publish(&mut rt, Update::SpeechDevices(devices.clone()));
    assert_eq!(rt.stats.rebuilds, before);
    assert_eq!(rt.state.asr_ui.devices, devices);
    let (x,y) = rt.find("settings-asr-device-value").unwrap();
    rt.pointer_down(x,y); rt.pointer_up(x,y); settle(&mut rt);
    assert!(rt.state.asr_ui.device_combo.is_open());
    assert!(contains(&rt, "visible microphone #2"));
    assert!(!contains(&rt, "renamed hidden microphone"));
    let before = rt.stats.rebuilds;
    devices[3].name = "hidden while picker open".into();
    publish(&mut rt, Update::SpeechDevices(devices.clone()));
    assert_eq!(rt.stats.rebuilds, before);
    devices[0].name = "selected renamed microphone".into();
    publish(&mut rt, Update::SpeechDevices(devices.clone())); settle(&mut rt);
    assert!(rt.stats.rebuilds > before);
    assert!(contains(&rt,"selected renamed microphone"));
    assert!(rt.state.asr_ui.device_combo.is_open());
    // Remove the keyboard-selected device while the popup is mounted. The old ID must not dispatch.
    let before = rt.stats.rebuilds;
    devices.remove(0);
    publish(&mut rt, Update::SpeechDevices(devices.clone())); settle(&mut rt);
    assert!(rt.stats.rebuilds > before);
    assert!(!contains(&rt,"selected renamed microphone"));
    assert_eq!(rt.state.settings.as_ref().unwrap().values.speech.asr.device_id,"a");
    rt.key(rune::KeyEvent { key:rune::Key::Escape, mods:Default::default() }); settle(&mut rt);
    assert!(!rt.state.asr_ui.device_combo.is_open());
    assert!(rx.try_recv().is_err());
    let before = rt.stats.rebuilds;
    devices.push(device("ALSA", "e", "new backend"));
    publish(&mut rt, Update::SpeechDevices(devices.clone())); settle(&mut rt);
    assert!(rt.stats.rebuilds > before, "new backend is visible even if its devices are filtered");
    let before = rt.stats.rebuilds;
    let failed = |seconds| SpeechSessionSnapshot { phase: SpeechSessionPhase::Failed, last_error: Some(format!("ASR failed: native worker timed out during infer after {seconds}s")) };
    publish(&mut rt, Update::SpeechSessionStatus(failed(17))); settle(&mut rt);
    assert!(rt.stats.rebuilds > before); assert!(contains(&rt,"infer: 17 s."));
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechSessionStatus(failed(17)));
    assert_eq!(rt.stats.rebuilds,before);
    publish(&mut rt, Update::SpeechSessionStatus(failed(23))); settle(&mut rt);
    assert!(rt.stats.rebuilds > before); assert!(contains(&rt,"infer: 23 s."));
    rt.update(|s,_|s.navigate(Page::Home)); settle(&mut rt);
    let before = rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechDevices(vec![]));
    publish(&mut rt, Update::SpeechSessionStatus(failed(31)));
    assert_eq!(rt.stats.rebuilds,before);
    assert!(rt.state.asr_ui.devices.is_empty());
    tab(&mut rt,Tab::Section(SettingsArea::Asr));
    assert!(contains(&rt,"infer: 31 s."));
    assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("settings-asr-device-value") && !e.focusable));
    rt.update(|s,_|s.navigate(Page::Sandbox)); settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt, Update::SpeechSessionStatus(failed(37)));
    assert_eq!(rt.stats.rebuilds,before,"Sandbox does not display raw worker timeout detail");
    assert_eq!(rt.state.asr_ui.session,failed(37));
    publish(&mut rt,Update::SpeechSessionStatus(SpeechSessionSnapshot {phase:SpeechSessionPhase::Listening,last_error:None})); settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::ReleaseError("shared audio failure".into()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert_eq!(rt.state.error.as_deref(),Some("shared audio failure"));
    println!("Audio matrix: hidden inventory/session, duplicate, filtered rename with popup open, selected rename/removal, new backend, ASR timeout detail, Sandbox phase and shared error");
}

#[test]
fn rune_reactivity_character_dialog_receipts_are_scoped_by_ticket_and_operation() {
    use crate::desktop_common::contracts::{CharacterHistoryAction, CharacterHistoryOutcome, CharacterMemoryOutcome, InspectorOutcome};
    use neuromita::{character::CharacterId, export_publication::ExportPublication, presentation::ConversationHistoryPage, timeline::{ContextAnchor, selection::TimelineSelection}};
    use super::super::characters_state::HistoryPending;
    let (mut s, mut rx) = State::fixture_with_command_channel();
    s.connection=Connection::Connected("fixture".into());
    let mut rt=runtime(s);
    tab(&mut rt,Tab::Section(SettingsArea::Characters));
    rt.update(|s,_|s.character_history(0,true));settle(&mut rt);
    let (ticket,character)=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c {Command::ReadCharacterHistory(ticket,character,..)=>Some((ticket,character)),_=>None}).unwrap();
    let foreign=CharacterId::ALL.into_iter().find(|c|*c!=character).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterHistory(ticket.wrapping_add(1),character,Err("foreign read".into())));
    publish(&mut rt,Update::CharacterHistory(ticket,foreign,Err("foreign character".into())));
    publish(&mut rt,Update::CharacterHistoryAction(ticket,character,Ok(CharacterHistoryOutcome::Exported(ExportPublication::Durable))));
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.characters_ui.history.as_ref().unwrap().pending,Some(HistoryPending::Read(ticket)));
    let branch_id=uuid::Uuid::new_v4();
    let page=Box::new(ConversationHistoryPage {character, at:ContextAnchor{branch_id,through:0}, selection:TimelineSelection{branch_id:neuromita::timeline::domain::BranchId(branch_id),generation:1},offset:0,total:0,messages:vec![]});
    publish(&mut rt,Update::CharacterHistory(ticket,character,Ok(page)));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(rt.state.characters_ui.history.as_ref().unwrap().page.is_some());
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterHistory(ticket,character,Err("duplicate read".into())));
    assert_eq!(rt.stats.rebuilds,before);
    let click=|rt:&mut Runtime<State>,key:&str| {
        rt.update(|_,tx|tx.scroll_into_view(key));settle(rt);
        let (x,y)=rt.find(key).unwrap_or_else(||panic!("missing {key}"));
        rt.pointer_down(x,y);rt.pointer_up(x,y);settle(rt);
    };
    click(&mut rt,"history-export");
    rt.resolve_file_dialog(Some(std::env::temp_dir().join("fixture-history.json"))).unwrap();settle(&mut rt);
    let action=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CharacterHistoryAction(ticket,target,CharacterHistoryAction::Export(..)) if target==character=>Some(ticket),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterHistory(action,character,Err("read cannot settle export".into())));
    publish(&mut rt,Update::CharacterHistoryAction(action,foreign,Err("foreign export".into())));
    assert_eq!(rt.stats.rebuilds,before);
    assert_eq!(rt.state.characters_ui.history.as_ref().unwrap().pending,Some(HistoryPending::Export(action)));
    publish(&mut rt,Update::CharacterHistoryAction(action,character,Ok(CharacterHistoryOutcome::Applied(Err("wrong action must not discard page".into())))));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);
    assert!(rt.state.characters_ui.history.as_ref().unwrap().page.is_some());
    assert!(contains(&rt,"History result identity mismatch"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterHistoryAction(action,character,Err("duplicate action".into())));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_|s.character_history(0,true));settle(&mut rt);
    let next=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::ReadCharacterHistory(t,..)=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterHistory(next,character,Err("visible history read error".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(contains(&rt,"visible history read error"));
    rt.update(|s,_|s.character_history(0,true));settle(&mut rt);
    let next=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::ReadCharacterHistory(t,..)=>Some(t),_=>None}).unwrap();
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterHistory(next,character,Err("retired read".into())));
    assert_eq!(rt.stats.rebuilds,before);assert!(rt.state.characters_ui.history.is_none());
    tab(&mut rt,Tab::Section(SettingsArea::Characters));
    rt.update(|s,_|s.memory_open());settle(&mut rt);
    let memory=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CharacterMemory(t,c,..) if c==character=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterMemory(uuid::Uuid::new_v4(),character,Err("foreign memory".into())));
    publish(&mut rt,Update::CharacterMemory(memory,foreign,Err("foreign character".into())));
    assert_eq!(rt.stats.rebuilds,before);assert!(rt.state.characters_ui.memory.as_ref().unwrap().pending.is_some());
    publish(&mut rt,Update::CharacterMemory(memory,character,Ok(CharacterMemoryOutcome::Exported(ExportPublication::Durable))));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(contains(&rt,"Memory result identity mismatch"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterMemory(memory,character,Err("duplicate memory".into())));
    publish(&mut rt,Update::MemoryRecallResult(uuid::Uuid::new_v4(),Err("unrequested recall".into())));
    assert_eq!(rt.stats.rebuilds,before);
    rt.update(|s,_|s.memory_open());settle(&mut rt);
    let next=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CharacterMemory(t,..)=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterMemory(next,character,Err("visible memory error".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(contains(&rt,"visible memory error"));
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    tab(&mut rt,Tab::Section(SettingsArea::Characters));
    rt.update(|s,_|{s.settings_ui.expanded.insert("characters-history",true);});settle(&mut rt);
    click(&mut rt,"characters-data-open");
    let inspector=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CharacterInspector(t,c,..) if c==character=>Some(t),_=>None}).unwrap();
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterInspector(uuid::Uuid::new_v4(),character,Err("foreign inspector".into())));
    publish(&mut rt,Update::CharacterInspector(inspector,foreign,Err("foreign character".into())));
    assert_eq!(rt.stats.rebuilds,before);assert!(!rt.state.characters_ui.inspector.as_ref().unwrap().ready());
    publish(&mut rt,Update::CharacterInspector(inspector,character,Err("visible inspector error".into())));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert!(contains(&rt,"visible inspector error"));
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterInspector(inspector,character,Ok(InspectorOutcome::Exported(ExportPublication::Durable))));
    assert_eq!(rt.stats.rebuilds,before);
    click(&mut rt,"inspector-refresh");
    let next=std::iter::from_fn(||rx.try_recv().ok()).find_map(|c|match c{Command::CharacterInspector(t,..)=>Some(t),_=>None}).unwrap();
    rt.update(|s,_|s.navigate(Page::Home));settle(&mut rt);
    let before=rt.stats.rebuilds;
    publish(&mut rt,Update::CharacterInspector(next,character,Err("retired inspector".into())));
    publish(&mut rt,Update::MemoryRecallResult(uuid::Uuid::new_v4(),Ok(Some("retired recall".into()))));
    assert_eq!(rt.stats.rebuilds,before);assert!(rt.state.characters_ui.inspector.is_none());assert!(rt.state.error.is_none());
    publish(&mut rt,Update::ReleaseError("shared character failure".into()));settle(&mut rt);
    assert!(rt.stats.rebuilds>before);assert_eq!(rt.state.error.as_deref(),Some("shared character failure"));
    println!("Character receipt matrix: read/action kind separation, mismatched outcome rejection, duplicate, foreign character, retired dialogs, scoped error and shared failure");
}
