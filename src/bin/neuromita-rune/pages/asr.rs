//! ASR settings, preserving the Slint AsrSettingsPage structure and Core ownership.
use super::super::{
    asr_state::{AsrUi, Number},
    settings_kit as sk,
    settings_state::Edit,
    state::{Page, State},
    strings as tr,
    theme::*,
};
use crate::desktop_common::runtime::Command;
use neuromita::{
    ai_runtime::{
        AiService, runtime_status::RuntimePhase, speech_languages::asr_language_capability,
    },
    audio::controller::SpeechSessionPhase,
    localization::LocalizedText,
    settings::{AppSettings, AsrPreferences, AsrRecognitionMode},
};
use rune::{El, Phase, col, el, row};
use rune_kit::{Combobox, ComboboxOption, ComboboxState};

#[derive(Clone, Copy)]
enum Select {
    Device,
    Backend,
    Mode,
    Recognition,
    Language,
}
impl Select {
    fn key(self) -> &'static str {
        match self {
            Self::Device => "settings-asr-device",
            Self::Backend => "settings-asr-backend",
            Self::Mode => "settings-asr-mode",
            Self::Recognition => "settings-asr-recognition-mode",
            Self::Language => "settings-asr-language",
        }
    }
    fn state(self, s: &AsrUi) -> &ComboboxState {
        match self {
            Self::Device => &s.device_combo,
            Self::Backend => &s.backend_combo,
            Self::Mode => &s.mode_combo,
            Self::Recognition => &s.recognition_combo,
            Self::Language => &s.language_combo,
        }
    }
    fn state_mut(self, s: &mut AsrUi) -> &mut ComboboxState {
        match self {
            Self::Device => &mut s.device_combo,
            Self::Backend => &mut s.backend_combo,
            Self::Mode => &mut s.mode_combo,
            Self::Recognition => &mut s.recognition_combo,
            Self::Language => &mut s.language_combo,
        }
    }
    fn choose(self, s: &mut State, id: &str) {
        let edit = match self {
            Self::Device => {
                let Some(d) = s
                    .asr_ui
                    .devices
                    .iter()
                    .find(|d| device_key(&d.backend, &d.id) == id)
                else {
                    return;
                };
                Edit::AsrDevice(d.backend.clone(), d.id.clone())
            }
            Self::Backend => Edit::AsrBackend(id.into()),
            Self::Mode => Edit::InputMode(id.into()),
            Self::Recognition => match id {
                "batch" => Edit::RecognitionMode(AsrRecognitionMode::Batch),
                "streaming" if streaming_support(s) == Some(true) => Edit::RecognitionMode(AsrRecognitionMode::Streaming),
                _ => return,
            },
            Self::Language => Edit::AsrLanguage(id.into()),
        };
        s.edit_settings(edit);
    }
}
fn device_key(backend: &str, id: &str) -> String {
    format!("{}:{backend}{id}", backend.len())
}
fn select(
    s: &State,
    kind: Select,
    title: String,
    options: Vec<ComboboxOption>,
    current: Option<String>,
    shown: String,
    enabled: bool,
    layer: &mut Vec<El>,
) -> El {
    let search = s.t(match kind {
        Select::Device => tr::asr_search_devices(),
        Select::Language => tr::asr_search_languages(),
        _ => tr::asr_search_generic(),
    });
    let key = format!("{}-value", kind.key());
    let is_device = matches!(kind, Select::Device);
    let trigger = if is_device && current.as_ref().is_some_and(|id| options.iter().any(|o| &o.id == id)) {
        sk::field_trigger_with_overflow_help(s, &key, shown)
    } else {
        sk::field_trigger(s, &key, shown, None)
    };
    let kit = sk::form_kit();
    let layer_start = layer.len();
    let combo = Combobox::new(
        kind.key(),
        kind.state(&s.asr_ui),
        &options,
        move |s: &mut State| kind.state_mut(&mut s.asr_ui),
    )
    .label(title)
    .current(current.as_deref())
    .trigger(trigger)
    .width(320.0)
    .max_height(280.0)
    .search_label(search.clone())
    .search_placeholder(search)
    .empty_message(s.t(tr::hub_empty_filter()))
    .disabled(!enabled || options.is_empty() || s.settings_locked())
    .on_choose(move |s: &mut State, id, _| kind.choose(s, id))
    .build(&kit, layer);
    if is_device && layer.len() > layer_start
        && let Some(id) = kind.state(&s.asr_ui).active()
        && let Some(option) = options.iter().find(|o| o.id == id)
        && let Some(help) = device_option_help(&kit, &option.id, &option.label)
    {
        let popup = layer.pop().expect("combobox contributed a popup");
        layer.push(popup.child(help));
    }
    combo
}

// The pinned Combobox owns its virtual option rows and their focus. Mirror just the
// active row's label, with the same insets and font, to let Rune detect real clipping
// and show its passive help over that row without changing the combobox's input handlers.
fn device_option_help(kit: &rune_kit::Kit, id: &str, name: &str) -> Option<El> {
    let key = format!("settings-asr-device-option-{id}");
    let [width, height] = rune::memo::layout_size(&key)?;
    let [_, row_y, _, row_height] = rune::memo::window_layout(&key)?;
    let [_, list_y, _, list_height] =
        rune::memo::window_layout("settings-asr-device-content/body/results")?;
    if row_y < list_y || row_y + row_height > list_y + list_height {
        return None;
    }
    Some(
        row()
            .key("settings-asr-device-option-help")
            .w(width)
            .h(height)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .a11y_hidden()
            .child(
                rune::text(name)
                    .key("settings-asr-device-option-help-text")
                    .font(kit.ty.ui_compact)
                    .color(rune::Color::TRANSPARENT)
                    .grow(1.0)
                    .shrink()
                    .truncate()
                    .help_when_truncated(name)
                    .help_anchor(&key)
                    .help_above(),
            )
            .child(el().w(14.0))
            .anchored(key, rune::Side::Right, rune::Align::Start, -width),
    )
}
fn top(title: String, control: El) -> El {
    col()
        .gap(7.0)
        .min_w(0.0)
        .child(label(title, 12.0, 400.0, MUTED).h(18.0))
        .child(control)
}
fn refresh(s: &State, key: &str, title: LocalizedText) -> El {
    sk::button_enabled(
        key,
        String::new(),
        Some('\u{f021}'),
        false,
        !s.preview && !s.settings_locked(),
    )
    .label(s.t(title))
    .w(38.0)
    .on_press(|s: &mut State| {
        s.dispatch(Command::RefreshSpeechInventory);
    })
}
fn ready(s: &State, v: &AppSettings) -> bool {
    let Some(reference) = v.speech.model_for(AiService::Asr) else {
        return false;
    };
    s.hub
        .packages
        .iter()
        .flat_map(|p| &p.models)
        .flat_map(|m| &m.receipts)
        .any(|r| {
            r.service == AiService::Asr
                && r.selectable
                && r.reference.model_id == reference.model_id
                && reference.source_key() == Some(r.reference.package_id.as_str())
        })
}
fn toolbar(s: &State, v: &AppSettings, available: bool, wide: bool, layer: &mut Vec<El>) -> El {
    let p = &v.speech.asr;
    let phase = s.runtime_status.service(AiService::Asr);
    let session = &s.asr_ui.session;
    let worker = match phase.phase {
        RuntimePhase::Stopped => s.t(tr::settings_stopped()),
        RuntimePhase::Starting => s.t(tr::settings_starting()),
        RuntimePhase::WorkerRunning => s.t(tr::settings_worker_running()),
        RuntimePhase::ModelReady => s.t(tr::settings_ready()),
        RuntimePhase::Failed => s.t(tr::hub_not_ready()),
    };
    let worker = if let Some(model) = phase.active_model.as_ref() {
        format!("{worker}: {}", model.plugin_id)
    } else {
        worker
    };
    let capture = s.t(match session.phase {
        SpeechSessionPhase::Stopped => tr::ref_asr_session_stopped(),
        SpeechSessionPhase::Starting => tr::ref_asr_session_starting(),
        SpeechSessionPhase::Listening => tr::ref_asr_session_listening(),
        SpeechSessionPhase::Stopping => tr::ref_asr_session_stopping(),
        SpeechSessionPhase::Failed => tr::ref_asr_session_failed(),
    });
    let failed = session.phase == SpeechSessionPhase::Failed
        || phase.phase == RuntimePhase::Failed
        || session.last_error.is_some()
        || phase.last_error.is_some();
    let idle = session.phase == SpeechSessionPhase::Stopped && phase.phase == RuntimePhase::Stopped;
    let color = if failed {
        SETTINGS_ASR_DANGER
    } else if phase.phase == RuntimePhase::ModelReady {
        SUCCESS
    } else if idle {
        MUTED
    } else {
        ACCENT
    };
    let session_error = session.last_error.as_deref().unwrap_or_default();
    let timeout = neuromita::audio::controller::asr_timeout_details(session_error);
    let asr_failed = session_error.starts_with("ASR failed:");
    let message = if session_error == "ASR recovering; recording remains open" {
        s.t(tr::ref_asr_capture_recovering())
    } else if session_error == "ASR unavailable; reinitialize before another recording" {
        s.t(tr::ref_asr_capture_rearm())
    } else if timeout.is_some() {
        s.t(tr::ref_asr_worker_timeout())
    } else if asr_failed || phase.phase == RuntimePhase::Failed {
        s.t(tr::ref_asr_worker_failed())
    } else if idle && !failed {
        s.t(tr::ref_asr_status_unavailable())
    } else {
        format!("{capture}, {worker}")
    };
    let title = s.t(tr::ref_asr_active());
    let enabled = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(12.0)
        .items_center()
        .child(sk::switch(
            s,
            "settings-asr-enabled",
            title.clone(),
            p.enabled,
            Edit::AsrEnabled(!p.enabled),
            available || p.enabled,
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label(title, 13.0, 650.0, TEXT))
                .child(
                    label(
                        s.t(if p.enabled {
                            tr::ref_asr_recognition_enabled()
                        } else {
                            tr::ref_asr_recognition_disabled()
                        }),
                        12.0,
                        400.0,
                        MUTED,
                    )
                    .wrap(),
                ),
        );
    let status = row()
        .grow(2.0)
        .min_w(0.0)
        .items_center()
        .gap(10.0)
        .child(sk::hint(s.t(tr::ref_asr_status())))
        .child(
            row()
                .key("settings-asr-status")
                .grow(1.0)
                .min_w(0.0)
                .h(38.0)
                .radius(9.0)
                .px(12.0)
                .gap(8.0)
                .items_center()
                .fill(c(color).alpha(0.10))
                .border(1.0, c(color).alpha(0.35))
                .child(el().size(9.0, 9.0).radius(5.0).fill(c(color)))
                .child(label(message, 12.0, 400.0, color).truncate().grow(1.0)),
        )
        .child(
            sk::button_enabled(
                "settings-asr-restart",
                s.t(tr::ref_asr_restart()),
                Some('\u{f2f9}'),
                false,
                !s.preview
                    && available
                    && p.enabled
                    && phase.phase != RuntimePhase::Starting
                    && !s.settings_locked(),
            )
            .on_press(|s: &mut State| {
                s.dispatch(Command::RestartAsrWorker);
            }),
        );
    let mut card = sk::card("settings-asr-toolbar", 16.0, 9.0).child(if wide {
        row()
            .h(44.0)
            .items_center()
            .gap(15.0)
            .child(enabled)
            .child(status)
    } else {
        col().gap(10.0).child(enabled).child(status)
    });
    if failed {
        let detail = timeout.map_or_else(
            || s.t(tr::ref_asr_diagnostic_log()),
            |(operation, seconds)| format!("{operation}: {seconds} s. {}", s.t(tr::ref_asr_diagnostic_log())),
        );
        card = card.child(label(detail, 12.0, 400.0, SETTINGS_ASR_DANGER).wrap());
    }
    if p.input_mode == "push_to_talk" {
        let ptt_available = !s.preview && p.enabled
            && (session.phase == SpeechSessionPhase::Listening
                || (phase.phase == RuntimePhase::ModelReady
                    && matches!(session.phase, SpeechSessionPhase::Stopped | SpeechSessionPhase::Failed)));
        card = card.child(
            sk::button_enabled(
                "settings-asr-ptt",
                s.t(tr::ref_asr_ptt()),
                None,
                false,
                ptt_available,
            )
            .w_full()
            .focusable(ptt_available)
            .on_physical_input(|s: &mut State, event, _| match event {
                rune::PhysicalInput::Key { key: rune::PhysicalKeyCode::Space, pressed, repeat, .. } => {
                    if !*repeat { dispatch_ptt(s, *pressed); }
                    true
                }
                rune::PhysicalInput::FocusLost => {
                    s.dispatch(Command::SpeechPushToTalk(false));
                    false
                }
                _ => false,
            })
            .on_focus_change(|s: &mut State, focused, _| {
                if !focused { s.dispatch(Command::SpeechPushToTalk(false)); }
            })
            .drag_threshold(0.0)
            .on_drag(|s: &mut State, d, _| match d.phase {
                Phase::Down => dispatch_ptt(s, true),
                Phase::Up => dispatch_ptt(s, false),
                _ => {}
            }),
        );
    }
    let model = row()
        .w_full()
        .min_w(0.0)
        .items_end()
        .gap(7.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(super::settings::model_selector(s, v, AiService::Asr, layer)),
        )
        .child(refresh(
            s,
            "settings-asr-refresh-models",
            tr::ref_asr_refresh_models(),
        ))
        .child(
            sk::button(
                "settings-asr-catalog",
                s.t(tr::ref_asr_catalog()),
                Some('\u{f1b3}'),
                false,
            )
            .on_press(|s: &mut State| {
                s.navigate(Page::AiHub);
                s.hub.category = super::super::hub_state::Category::Asr;
                s.hub.selected = None;
            }),
        );
    let mut labels = std::collections::BTreeMap::<String, usize>::new();
    let mut devices = vec![];
    let mut selected_name = None;
    for d in &s.asr_ui.devices {
        if !p.audio_backend.is_empty() && d.backend != p.audio_backend {
            continue;
        }
        let base = if p.audio_backend.is_empty() {
            format!("{} ({})", d.name, d.backend)
        } else {
            d.name.clone()
        };
        let count = labels.entry(base.clone()).or_default();
        *count += 1;
        let name = if *count > 1 {
            format!("{base} #{}", *count)
        } else {
            base
        };
        let id = device_key(&d.backend, &d.id);
        if p.device_id == d.id && p.audio_backend == d.backend {
            selected_name = Some(name.clone());
        }
        devices.push(ComboboxOption::new(id, name));
    }
    let device_title = s.t(tr::ref_asr_input_device());
    let device = row()
        .w_full()
        .min_w(0.0)
        .items_end()
        .gap(7.0)
        .child(
            top(
                device_title.clone(),
                select(
                    s,
                    Select::Device,
                    device_title,
                    devices,
                    Some(device_key(&p.audio_backend, &p.device_id)),
                    selected_name.unwrap_or_else(|| {
                        s.t(if s.asr_ui.devices.is_empty() {
                            tr::ref_asr_device_empty()
                        } else {
                            tr::ref_asr_device_choose()
                        })
                    }),
                    true,
                    layer,
                ),
            )
            .grow(1.0),
        )
        .child(refresh(
            s,
            "settings-asr-refresh-devices",
            tr::ref_asr_refresh_devices(),
        ));
    let mut backends = s
        .asr_ui
        .devices
        .iter()
        .map(|d| d.backend.as_str())
        .collect::<Vec<_>>();
    backends.sort_unstable();
    backends.dedup();
    let backend_title = s.t(tr::ref_asr_audio_backend());
    let backend = top(
        backend_title.clone(),
        select(
            s,
            Select::Backend,
            backend_title,
            backends
                .into_iter()
                .map(|b| ComboboxOption::new(b, b))
                .collect(),
            Some(p.audio_backend.clone()),
            if p.audio_backend.is_empty() {
                "—".into()
            } else {
                p.audio_backend.clone()
            },
            true,
            layer,
        ),
    );
    let fields = if wide {
        col()
            .grid_columns(&[
                rune::GridTrack::new(0.0, 3.4),
                rune::GridTrack::new(0.0, 2.5),
                rune::GridTrack::new(0.0, 1.0),
            ])
            .gap(14.0)
            .items_end()
    } else {
        col().gap(12.0)
    };
    card.child(divider()).child(
        fields
            .key("settings-asr-pickers")
            .w_full()
            .child(model)
            .child(device)
            .child(backend.w_full()),
    )
}
fn check(
    s: &State,
    key: &str,
    title: LocalizedText,
    hint: LocalizedText,
    icon: char,
    on: bool,
    edit: Edit,
) -> El {
    let title = s.t(title);
    sk::icon_setting_row(
        &format!("{key}-row"),
        title.clone(),
        s.t(hint),
        icon,
        sk::checkbox(s, key, title, on, edit, true),
    )
}
fn numeric(
    s: &State,
    n: Number,
    title: LocalizedText,
    hint: LocalizedText,
    icon: char,
    enabled: bool,
) -> El {
    let key = format!("settings-asr-{}", n.key());
    let title = s.t(title);
    let enabled = enabled && !s.settings_locked();
    let control = sk::spinbox(&s.asr_ui.numbers[&n], &key, &title, enabled,
        move |s: &mut State| s.asr_ui.numbers.get_mut(&n).expect("fixed numeric registry"),
        move |s: &mut State, step| s.commit_asr_number(n,step));
    sk::icon_setting_row(&key, title, s.t(hint), icon, control)
}
fn behavior(s: &State, p: &AsrPreferences, layer: &mut Vec<El>) -> El {
    let mut card = sk::card("settings-asr-behavior", 16.0, 9.0)
        .child(sk::heading(
            s.t(tr::ref_asr_behavior()),
            String::new(),
            '\u{f1de}',
            false,
        ))
        .child(check(
            s,
            "settings-instant",
            tr::ref_asr_instant(),
            tr::ref_asr_instant_note(),
            '\u{f0e7}',
            p.instant_send,
            Edit::InstantSend(!p.instant_send),
        ))
        .child(check(
            s,
            "settings-delayed",
            tr::ref_asr_delay(),
            tr::ref_asr_delay_note(),
            '\u{f017}',
            p.delayed_send,
            Edit::DelayedSend(!p.delayed_send),
        ));
    if p.delayed_send {
        card = card.child(numeric(
            s,
            Number::Delay,
            tr::ref_asr_pause(),
            tr::ref_asr_pause_note(),
            '\u{f252}',
            true,
        ));
    }
    let modes = [
        ("radio", tr::ref_asr_radio()),
        ("continuous", tr::ref_asr_continuous()),
        ("push_to_talk", tr::ref_asr_push_to_talk()),
    ];
    let shown = modes
        .iter()
        .find(|(id, _)| *id == p.input_mode)
        .map(|(_, t)| s.t(t.clone()))
        .unwrap_or_else(|| p.input_mode.clone());
    let mode_title = s.t(tr::ref_asr_input_mode());
    card.child(check(
        s,
        "settings-merge",
        tr::ref_asr_merge_chat(),
        tr::ref_asr_merge_chat_note(),
        '\u{f4ad}',
        p.merge_chat,
        Edit::MergeChat(!p.merge_chat),
    ))
    .child(check(
        s,
        "settings-pause",
        tr::ref_asr_pause_speaking(),
        tr::ref_asr_pause_speaking_note(),
        '\u{f04c}',
        p.pause_while_speaking,
        Edit::PauseSpeaking(!p.pause_while_speaking),
    ))
    .child(sk::icon_setting_row(
        "settings-asr-input-mode-row",
        mode_title.clone(),
        s.t(tr::ref_asr_input_mode_note()),
        '\u{f11c}',
        col().w(215.0).child(select(
            s,
            Select::Mode,
            mode_title,
            modes
                .into_iter()
                .map(|(id, t)| ComboboxOption::new(id, s.t(t)))
                .collect(),
            Some(p.input_mode.clone()),
            shown,
            true,
            layer,
        )),
    ))
}
pub(super) fn streaming_support(s: &State) -> Option<bool> {
    let selected = s.settings.as_ref()?.values.speech.model_for(AiService::Asr)?;
    let phase = s.runtime_status.service(AiService::Asr);
    let active = phase.active_model.as_ref()?;
    if phase.phase != RuntimePhase::ModelReady || active.plugin_id != selected.model_id || active.asset_revision.as_deref() != selected.source_key() { return None; }
    phase.asr_capabilities.map(|c| c.streaming.is_some())
}

fn recognition(s: &State, p: &AsrPreferences, available: bool, layer: &mut Vec<El>) -> El {
    let capability = asr_language_capability(&p.recognizer_id);
    let current = capability.map(|c| {
        p.model_languages
            .get(&p.recognizer_id)
            .cloned()
            .unwrap_or_else(|| c.default.clone())
    });
    let current_label = capability
        .and_then(|c| c.choices.iter().find(|o| Some(&o.id) == current.as_ref()))
        .map(|o| o.label.clone())
        .unwrap_or_else(|| s.t(tr::ref_asr_language_choose()));
    let options = capability
        .map(|c| {
            c.choices
                .iter()
                .map(|o| ComboboxOption::new(&o.id, &o.label))
                .collect()
        })
        .unwrap_or_default();
    let title = s.t(tr::ref_asr_language());
    let support = streaming_support(s);
    let mode_title = s.t(tr::asr_recognition_mode());
    let batch = s.t(tr::asr_recognition_batch());
    let streaming = s.t(tr::asr_recognition_streaming());
    let (selected, shown) = match p.recognition_mode {
        AsrRecognitionMode::Batch => ("batch", batch.clone()),
        AsrRecognitionMode::Streaming => ("streaming", streaming.clone()),
    };
    let mut stream_option = ComboboxOption::new("streaming", streaming);
    stream_option.disabled = support != Some(true);
    let note = s.t(match support {
        Some(true) => tr::asr_recognition_streaming_note(),
        Some(false) => tr::asr_recognition_unsupported(),
        None => tr::asr_recognition_unknown(),
    });
    let mut card = sk::card("settings-asr-recognition", 16.0, 9.0)
        .child(sk::heading(
            s.t(tr::ref_asr_parameters()),
            String::new(),
            '\u{f83e}',
            false,
        ))
        .child(sk::icon_setting_row(
            "settings-asr-recognition-mode-row", mode_title.clone(), note, '\u{f130}',
            col().w(180.0).child(select(s, Select::Recognition, mode_title, vec![ComboboxOption::new("batch", batch), stream_option], Some(selected.into()), shown, true, layer)),
        ))
        .child(check(
            s, "settings-asr-confirm-streamed", tr::asr_confirm_streamed_text(),
            tr::asr_confirm_streamed_text_note(), '\u{f00c}', p.confirm_streamed_text,
            Edit::ConfirmStreamedText(!p.confirm_streamed_text),
        ))
        .child(top(
            title.clone(),
            select(
                s,
                Select::Language,
                title,
                options,
                current,
                current_label,
                available,
                layer,
            ),
        ))
        .child(sk::hint(s.t(tr::ref_asr_language_note())))
        .child(sk::hint(
            capability
                .filter(|_| available)
                .map(|c| c.hint.clone())
                .unwrap_or_else(|| s.t(tr::ref_asr_language_choose())),
        ))
        .child(sk::icon_setting_row(
            "settings-asr-sample-rate",
            s.t(tr::ref_asr_sample_rate()),
            s.t(tr::ref_asr_sample_rate_note()),
            '\u{f83e}',
            row()
                .w(110.0)
                .h(36.0)
                .radius(8.0)
                .fill(c(SETTINGS_FIELD))
                .border(1.0, c(SETTINGS_BORDER))
                .px(8.0)
                .items_center()
                .child(sk::ink("16000")),
        ));
    for (n, title, hint, icon) in [
        (
            Number::Chunk,
            tr::ref_asr_chunk(),
            tr::ref_asr_chunk_note(),
            '\u{f1c0}',
        ),
        (
            Number::Threshold,
            tr::ref_asr_threshold(),
            tr::ref_asr_threshold_note(),
            '\u{f83e}',
        ),
        (
            Number::Silence,
            tr::ref_asr_silence(),
            tr::ref_asr_silence_note(),
            '\u{f017}',
        ),
        (
            Number::PreBuffer,
            tr::ref_asr_pre_buffer(),
            tr::ref_asr_pre_buffer_note(),
            '\u{f04a}',
        ),
        (
            Number::MaxSpeech,
            tr::ref_asr_max_speech(),
            tr::ref_asr_max_speech_note(),
            '\u{f253}',
        ),
        (
            Number::MinSpeech,
            tr::ref_asr_min_speech(),
            tr::ref_asr_min_speech_note(),
            '\u{f0b0}',
        ),
    ] {
        card = card.child(numeric(s, n, title, hint, icon, available));
    }
    card.child(
        row()
            .gap(8.0)
            .child(
                sk::button_enabled(
                    "settings-asr-apply",
                    s.t(tr::ref_asr_apply()),
                    Some('\u{f00c}'),
                    false,
                    available && !s.settings_locked(),
                )
                .grow(1.0)
                .on_press(|s: &mut State| s.apply_asr_numbers()),
            )
            .child(
                sk::button_enabled(
                    "settings-asr-reset",
                    s.t(tr::ref_asr_reset()),
                    Some('\u{f0e2}'),
                    false,
                    false,
                )
                .grow(1.0),
            ),
    )
}
fn monitor(s: &State, p: &AsrPreferences) -> El {
    let m = &s.asr_ui.monitor;
    let running = m.running;
    let level = m.level;
    let peak = m.peak;
    let selected = s
        .asr_ui
        .devices
        .iter()
        .any(|d| d.id == p.device_id && d.backend == p.audio_backend);
    let can_test = !s.preview && (running || (selected && !s.settings_locked()));
    let backend = p.audio_backend.clone();
    let device = p.device_id.clone();
    sk::card("settings-asr-monitor", 16.0, 9.0)
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(
                    sk::heading(
                        s.t(tr::ref_asr_microphone_level()),
                        s.t(tr::ref_asr_monitor_note()),
                        '\u{f130}',
                        false,
                    )
                    .grow(1.0),
                )
                .child(
                    sk::button_enabled(
                        "settings-asr-test-mic",
                        s.t(if running {
                            tr::ref_asr_monitor_stop()
                        } else {
                            tr::ref_asr_monitor_start()
                        }),
                        Some('\u{f025}'),
                        false,
                        can_test,
                    )
                    .on_press(move |s: &mut State| {
                        s.dispatch(Command::MicrophoneTest(
                            !running,
                            backend.clone(),
                            device.clone(),
                        ));
                    }),
                ),
        )
        .child(
            rune::canvas_with(move |[w, h], _| {
                use rune_core::shape::Shape;
                let segments = ((w / 9.0).floor() as usize).clamp(12, 120);
                let step = w / segments as f32;
                let mut shape = Shape::new();
                for i in 0..segments {
                    let lit = (i + 1) * 100 <= level as usize * segments;
                    let marker = peak > 0
                        && i * 100 < peak as usize * segments
                        && (i + 1) * 100 >= peak as usize * segments;
                    let color = if marker {
                        c(TEXT)
                    } else if lit {
                        c(ACCENT)
                    } else {
                        c(MUTED).alpha(0.16)
                    };
                    shape = shape.rounded_rect(
                        [
                            i as f32 * step + 1.0,
                            6.0,
                            (step - 3.0).max(0.0),
                            (h - 12.0).max(0.0),
                        ],
                        3.0,
                        color,
                    );
                }
                shape
            })
            .key("settings-asr-meter")
            .w_full()
            .h(30.0)
            .a11y_hidden(),
        )
        .child(sk::hint(m.error.clone().unwrap_or_else(|| {
            if m.device.is_empty() {
                s.t(tr::ref_asr_monitor_no_device())
            } else {
                m.device.clone()
            }
        })))
}
pub fn view(s: &State, v: &AppSettings, layer: &mut Vec<El>) -> El {
    let width = if s.settings_ui.viewport_width > 0.0 {
        s.settings_ui.viewport_width
    } else {
        1120.0
    };
    let wide = width >= 850.0;
    let available = ready(s, v);
    let p = &v.speech.asr;
    let toolbar = toolbar(s, v, available, width >= 1000.0, layer);
    let behavior = behavior(s, p, layer);
    let recognition = recognition(s, p, available, layer);
    col()
        .w_full()
        .gap(14.0)
        .child(toolbar)
        .child(if wide {
            row()
                .w_full()
                .items_start()
                .gap(14.0)
                .child(col().grow(1.0).min_w(0.0).child(behavior))
                .child(col().grow(1.0).min_w(0.0).child(recognition))
        } else {
            col().gap(14.0).child(behavior).child(recognition)
        })
        .child(monitor(s, p))
}


// The desktop command queue preserves start -> arm -> release ordering,
// even when opening the physical device takes longer than the first key press.
fn dispatch_ptt(s: &mut State, pressed: bool) {
    if pressed && matches!(s.asr_ui.session.phase, SpeechSessionPhase::Stopped | SpeechSessionPhase::Failed) {
        s.dispatch(Command::SpeechSessionEnabled(true));
    }
    s.dispatch(Command::SpeechPushToTalk(pressed));
}
