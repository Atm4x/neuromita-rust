use super::super::{
    components::{action, button, error_panel, primary},
    settings_kit as sk,
    settings_state::{Edit, Tab},
    state::{Page, State},
    strings as tr,
    theme::*,
};
use crate::desktop_common::runtime::Command;
use neuromita::{
    ai_runtime::{AiService, runtime_status::RuntimePhase},
    settings::{AppSettings, PersistenceState, SettingsArea, SpeechModelReference, TtsBackend},
};
use rune::{Current, El, ScrollSpec, col, el, row};
use rune_kit::{Combobox, ComboboxOption, Slider};

fn section(key: &str, title: String) -> El {
    panel()
        .key(key)
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .child(heading(title))
}
fn toggle(s: &State, key: &str, title: String, on: bool, edit: Edit, enabled: bool) -> El {
    sk::toggle_row(s, key, title, None, on, edit, enabled)
}
fn choice(s: &State, key: &str, title: String, selected: bool, edit: Edit) -> El {
    action(key, &title)
        .h(36.0)
        .disabled(s.settings_locked())
        .fill(c(if selected { ACCENT_SOFT } else { CONTROL }))
        .border(1.0, c(if selected { ACCENT_BORDER } else { BORDER }))
        .child(label(
            title,
            13.0,
            600.0,
            if selected { TEXT } else { MUTED },
        ))
        .on_press(move |s: &mut State| s.edit_settings(edit.clone()))
}
fn tab_icon(tab: Tab) -> char {
    match tab {
        Tab::General => '\u{f013}',
        Tab::Section(area) => match area {
            SettingsArea::Language => '\u{f0ac}',
            SettingsArea::Api => '\u{f1e6}',
            SettingsArea::Characters => '\u{f007}',
            SettingsArea::Voice => '\u{f028}',
            SettingsArea::Asr => '\u{f130}',
            SettingsArea::AiEngine => '\u{f2db}',
            SettingsArea::Games => '\u{f11b}',
            SettingsArea::Models => '\u{f544}',
            SettingsArea::Images => '\u{f03e}',
            SettingsArea::Updates => '\u{f2f1}',
            SettingsArea::Datasets => '\u{f1c0}',
        },
    }
}
fn tabs(s: &State, active: Tab, values: Option<&AppSettings>) -> El {
    let strip = row()
        .key("settings-tabs")
        .h(42.0)
        .gap(3.0)
        .px(10.0)
        .children(Tab::all().filter(|t| t.visible(values)).map(|tab| {
            let title = s.t(tab.title());
            let selected = active == tab;
            let item = row()
                .key(format!("settings-tab-{}", tab.key()))
                .role("tab")
                .label(&title)
                .focusable(true)
                .focus_ring(2.0, 1.0, c(ACCENT))
                .h(42.0)
                .px(14.0)
                .items_center()
                .gap(6.0)
                .hover_fill(c(SETTINGS_BUTTON_HOVER))
                .child(el().w(20.0).center().child(sk::glyph(
                    tab_icon(tab),
                    14.0,
                    if selected { TEXT } else { MUTED },
                )))
                .child(label(
                    title,
                    12.0,
                    if selected { 700.0 } else { 600.0 },
                    if selected { TEXT } else { MUTED },
                ))
                .child(
                    el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                        .h(2.0)
                        .fill(c(if selected { ACCENT } else { TRANSPARENT })),
                )
                .on_press(move |s: &mut State| s.settings_ui.navigate(tab));
            if selected {
                item.current(Current::Page)
            } else {
                item
            }
        }));
    col()
        .w_full()
        .gap(0.0)
        .child(
            el().key("settings-tab-viewport")
                .w_full()
                .h(42.0)
                .min_w(0.0)
                .scroll_x()
                .scroll_edge_fade(22.0)
                .child(strip),
        )
        .child(el().w_full().h(1.0).fill(c(SETTINGS_BUTTON_BORDER)))
}
fn general(s: &State, v: &AppSettings) -> El {
    let mut visibility = col().w_full().gap(6.0);
    for tab in Tab::all() {
        let Tab::Section(area) = tab else { continue };
        if area == SettingsArea::Language {
            continue;
        }
        let on = tab.visible(Some(v));
        visibility = visibility.child(toggle(
            s,
            &format!("settings-visible-{}", tab.key()),
            s.t(tab.title()),
            on,
            Edit::Visibility(area, !on),
            true,
        ));
    }
    let saved = match s.settings.as_ref().map(|v| &v.persistence) {
        Some(PersistenceState::Saved(_)) => s.t(tr::ref_settings_saved()),
        Some(PersistenceState::Failed { .. }) => s.t(tr::ref_settings_save_failed()),
        _ => s.t(tr::ref_settings_saving()),
    };
    let core = match &s.connection {
        super::super::state::Connection::Connected(_) => tr::ref_settings_core_ready(),
        super::super::state::Connection::Connecting => tr::ref_settings_core_starting(),
        _ => tr::ref_settings_core_unavailable(),
    };
    col()
        .w_full()
        .gap(12.0)
        .child(sk::collapsible(
            s,
            "visibility",
            s.t(tr::ref_settings_general_visible_sections()),
            Some(s.t(tr::ref_settings_general_visible_sections_note())),
            '\u{f1de}',
            true,
            visibility,
        ))
        .child(sk::collapsible(
            s,
            "sandbox-panels",
            s.t(tr::ref_settings_general_sandbox_panels()),
            Some(s.t(tr::ref_settings_general_sandbox_panels_note())),
            '\u{f0c3}',
            false,
            sk::hint(s.t(tr::ref_settings_general_panel_controls_pending())),
        ))
        .child(sk::collapsible(
            s,
            "privacy",
            s.t(tr::ref_settings_general_privacy()),
            None,
            '\u{f505}',
            false,
            sk::toggle_row(
                s,
                "settings-hide-private",
                s.t(tr::ref_settings_general_hide_private()),
                Some(s.t(tr::ref_settings_general_hide_private_note())),
                v.interface.hide_private,
                Edit::HidePrivate(!v.interface.hide_private),
                true,
            ),
        ))
        .child(sk::collapsible(
            s,
            "ipc",
            s.t(tr::ref_settings_general_ipc()),
            Some(s.t(tr::ref_settings_general_ipc_note())),
            '\u{e55d}',
            false,
            sk::hint(s.t(tr::ref_settings_general_ipc_pending())),
        ))
        .child(sk::collapsible(
            s,
            "chat",
            s.t(tr::ref_settings_general_chat()),
            None,
            '\u{f086}',
            false,
            col()
                .gap(10.0)
                .child(toggle(
                    s,
                    "settings-general-launcher-voice",
                    s.t(tr::ref_settings_voice_launcher()),
                    v.voice.in_launcher,
                    Edit::VoiceInChat(!v.voice.in_launcher),
                    true,
                ))
                .child(toggle(
                    s,
                    "settings-general-game-voice",
                    s.t(tr::ref_settings_voice_game()),
                    v.voice.in_game,
                    Edit::VoiceInGame(!v.voice.in_game),
                    true,
                )),
        ))
        .child(sk::collapsible(
            s,
            "state",
            s.t(tr::ref_settings_general_state()),
            None,
            '\u{f013}',
            false,
            col()
                .gap(10.0)
                .child(sk::hint(s.t(tr::ref_settings_general_description())))
                .child(sk::value_row(
                    s.t(tr::ref_settings_core_status()),
                    s.t(core),
                ))
                .child(sk::value_row(
                    s.t(tr::ref_settings_revision()),
                    s.settings
                        .as_ref()
                        .map(|s| s.revision.to_string())
                        .unwrap_or_default(),
                ))
                .child(sk::value_row(
                    s.t(tr::ref_settings_preset_active()),
                    format!("#{}", v.presets.active.0),
                ))
                .child(sk::value_row(s.t(tr::ref_settings_saved_state()), saved)),
        ))
}
fn language(s: &State, layer: &mut Vec<El>) -> El {
    let options = s
        .catalog
        .languages()
        .into_iter()
        .map(|l| (l.locale, l.name))
        .collect::<Vec<_>>();
    let choices = options
        .iter()
        .map(|(id, name)| {
            ComboboxOption::new(
                id.as_str(),
                format!("{} — {name}", id.as_str().to_uppercase()),
            )
        })
        .collect::<Vec<_>>();
    let current = options
        .iter()
        .find(|(id, _)| id == &s.locale)
        .map(|(id, name)| format!("{} — {name}", id.as_str().to_uppercase()))
        .unwrap_or_else(|| s.locale.as_str().into());
    let trigger = sk::field_trigger(s, "language-value-trigger", current, None).w_full();
    let selector = Combobox::new(
        "settings-language",
        &s.settings_ui.language_combo,
        &choices,
        |s: &mut State| &mut s.settings_ui.language_combo,
    )
    .label("Язык / Language")
    .current(Some(s.locale.as_str()))
    .width(360.0)
    .trigger(trigger)
    .max_height(280.0)
    .disabled(s.settings_locked())
    .on_choose(move |s: &mut State, id, _| {
        if let Some((locale, _)) = options.iter().find(|(l, _)| l.as_str() == id) {
            s.change_language(locale.clone());
        }
    })
    .build(&kit(), layer);
    col()
        .w_full()
        .gap(12.0)
        .child(sk::collapsible(
            s,
            "language",
            "Язык / Language".into(),
            Some(s.t(tr::ref_settings_language_select_description())),
            '\u{f0ac}',
            true,
            row()
                .w_full()
                .items_center()
                .gap(10.0)
                .child(sk::ink("Язык / Language").w(145.0))
                .child(col().grow(1.0).min_w(0.0).child(selector)),
        ))
        .child(sk::collapsible(
            s,
            "translations",
            s.t(tr::ref_settings_language_custom()),
            Some(s.t(tr::ref_settings_language_custom_desc())),
            '\u{f07c}',
            false,
            col()
                .gap(10.0)
                .child(sk::hint(s.t(tr::ref_settings_language_custom_help())))
                .child(
                    sk::button(
                        "settings-language-folder",
                        s.t(tr::ref_settings_language_folder()),
                        None,
                        false,
                    )
                    .disabled(true),
                )
                .child(sk::hint(
                    s.t(tr::ref_settings_language_folder_unavailable()),
                )),
        ))
}
fn hub_link(s: &State, service: AiService) -> El {
    button("settings-open-hub", s.t(tr::settings_open_hub())).on_press(move |s: &mut State| {
        s.navigate(Page::AiHub);
        if s.hub.selected.is_none() {
            s.hub.category = if service == AiService::Tts {
                super::super::hub_state::Category::Tts
            } else {
                super::super::hub_state::Category::Asr
            };
        }
    })
}
fn model_selector(s: &State, v: &AppSettings, service: AiService, layer: &mut Vec<El>) -> El {
    let selected = v.speech.model_for(service);
    let current = selected.as_ref().map(|m| m.variant_key());
    let mut models = Vec::new();
    for p in &s.hub.packages {
        for m in &p.models {
            for r in &m.receipts {
                if r.service == service && r.selectable {
                    let reference =
                        SpeechModelReference::rust(&r.reference.model_id, &r.reference.revision);
                    let key = reference.variant_key();
                    if !models.iter().any(|(id, _, _, _)| id == &key) {
                        let badge = m
                            .execution
                            .as_ref()
                            .map(|(backend, _, _)| backend.as_str().to_uppercase());
                        models.push((key, m.title.clone(), reference, badge));
                    }
                }
            }
        }
    }
    let title = s.t(tr::ref_voice_local_model());
    if models.is_empty() {
        return sk::hint(s.t(tr::settings_no_model()));
    }
    let choices = models
        .iter()
        .map(|(id, title, _, badge)| {
            ComboboxOption::new(
                id,
                match badge {
                    Some(b) => format!("{title} · {b}"),
                    None => title.clone(),
                },
            )
        })
        .collect::<Vec<_>>();
    let shown = models
        .iter()
        .find(|(id, _, _, _)| Some(id) == current.as_ref());
    let (shown, badge) = shown
        .map(|(_, title, _, badge)| (title.clone(), badge.clone()))
        .unwrap_or((s.t(tr::ref_voice_local_choose()), None));
    let key = if service == AiService::Tts {
        "settings-tts-model"
    } else {
        "settings-asr-model"
    };
    let combo = if service == AiService::Tts {
        Combobox::new(key, &s.settings_ui.tts_combo, &choices, |s: &mut State| {
            &mut s.settings_ui.tts_combo
        })
    } else {
        Combobox::new(key, &s.settings_ui.asr_combo, &choices, |s: &mut State| {
            &mut s.settings_ui.asr_combo
        })
    };
    col()
        .gap(6.0)
        .w_full()
        .child(sk::hint(title.clone()))
        .child(
            combo
                .label(title)
                .current(current.as_deref())
                .trigger(sk::field_trigger(
                    s,
                    &format!("{key}-value-trigger"),
                    shown,
                    badge,
                ))
                .width(360.0)
                .max_height(280.0)
                .search_label(s.t(tr::hub_search()))
                .search_placeholder(s.t(tr::hub_search()))
                .empty_message(s.t(tr::hub_empty_filter()))
                .disabled(s.settings_locked())
                .on_choose(move |s: &mut State, id, _| {
                    if let Some((_, _, m, _)) = models.iter().find(|(k, _, _, _)| k == id) {
                        s.edit_settings(Edit::Model(service, m.clone()));
                    }
                })
                .build(&kit(), layer),
        )
}
fn voice_sets(s: &State, v: &AppSettings, layer: &mut Vec<El>) -> El {
    let id = |r: &neuromita::ai_runtime::voice_set::VoiceSetReference| {
        format!("{}@{}", r.id, r.revision)
    };
    let current = v.speech.voice_set.as_ref().map(id);
    let mut sets = s
        .inventory
        .as_ref()
        .map(|c| {
            c.voice_sets
                .iter()
                .map(|r| {
                    (
                        id(&r.identity),
                        format!("{}, {}, {}", r.name, r.locale, r.version),
                        r.identity.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if s.preview && sets.is_empty() {
        if let Some(reference) = v.speech.voice_set.as_ref() {
            sets.push((
                id(reference),
                "Ru VoiceSet, ru, 1.0.0".into(),
                reference.clone(),
            ));
        }
    }
    let title = s.t(tr::settings_voice_set());
    let shown = sets
        .iter()
        .find(|(id, _, _)| Some(id) == current.as_ref())
        .map(|(_, name, _)| name.clone())
        .unwrap_or_else(|| s.t(tr::settings_no_voice_set()));
    let opts = sets
        .iter()
        .map(|(id, name, _)| ComboboxOption::new(id, name))
        .collect::<Vec<_>>();
    col()
        .gap(6.0)
        .w_full()
        .child(sk::hint(title.clone()))
        .child(
            Combobox::new(
                "settings-voice-set",
                &s.settings_ui.voice_set_combo,
                &opts,
                |s: &mut State| &mut s.settings_ui.voice_set_combo,
            )
            .label(title)
            .current(current.as_deref())
            .trigger(sk::field_trigger(
                s,
                "settings-voice-set-value-trigger",
                shown,
                None,
            ))
            .width(360.0)
            .max_height(280.0)
            .disabled(s.settings_locked() || sets.is_empty())
            .search_label(s.t(tr::hub_search()))
            .search_placeholder(s.t(tr::hub_search()))
            .empty_message(s.t(tr::hub_empty_filter()))
            .on_choose(move |s: &mut State, id, _| {
                if let Some((_, _, r)) = sets.iter().find(|(k, _, _)| k == id) {
                    s.edit_settings(Edit::VoiceSet(r.clone()));
                }
            })
            .build(&kit(), layer),
        )
}
fn status(s: &State, v: &AppSettings, service: AiService) -> El {
    let state = s.runtime_status.service(service);
    let (title, color) = match state.phase {
        RuntimePhase::Stopped => (tr::settings_stopped(), MUTED),
        RuntimePhase::Starting => (tr::settings_starting(), ACCENT_HOVER),
        RuntimePhase::WorkerRunning => (tr::settings_worker_running(), MUTED),
        RuntimePhase::ModelReady => (tr::settings_ready(), SUCCESS),
        RuntimePhase::Failed => (tr::hub_not_ready(), DANGER),
    };
    let enabled = if service == AiService::Tts {
        v.speech.tts.enabled && v.speech.tts.backend == TtsBackend::Local
    } else {
        v.speech.asr.enabled
    };
    let mut card = section("settings-runtime", s.t(tr::settings_runtime())).child(
        row()
            .items_center()
            .gap(8.0)
            .child(el().size(8.0, 8.0).radius(4.0).fill(c(color)))
            .child(label(s.t(title), 14.0, 500.0, color).wrap()),
    );
    if let Some(m) = state.active_model {
        card = card.child(body(m.plugin_id).wrap());
    }
    if let Some(e) = state.last_error {
        card = card.child(label(e, 12.0, 400.0, DANGER).wrap());
    }
    card.child(
        primary(
            "settings-start-worker",
            s.t(if service == AiService::Tts {
                tr::settings_initialize()
            } else {
                tr::settings_restart()
            }),
        )
        .disabled(
            s.preview
                || s.settings_locked()
                || !enabled
                || v.speech.model_for(service).is_none()
                || state.phase == RuntimePhase::Starting
                || (service == AiService::Tts
                    && matches!(
                        state.phase,
                        RuntimePhase::ModelReady | RuntimePhase::WorkerRunning
                    )),
        )
        .on_press(move |s: &mut State| {
            s.dispatch(if service == AiService::Tts {
                Command::StartLocalTts
            } else {
                Command::RestartAsrWorker
            });
        }),
    )
}
fn voice(s: &State, v: &AppSettings, layer: &mut Vec<El>) -> El {
    let p = &v.speech.tts;
    let width = if s.settings_ui.viewport_width > 0.0 {
        s.settings_ui.viewport_width - 12.0
    } else {
        1120.0
    };
    let enabled_hint = s.t(if p.enabled {
        tr::ref_voice_on()
    } else {
        tr::ref_voice_off()
    });
    let use_title = s.t(tr::ref_voice_enabled());
    let methods = row()
        .key("settings-voice-methods")
        .size(300.0, 46.0)
        .padding(4.0)
        .gap(4.0)
        .radius(11.0)
        .fill(c(SETTINGS_FIELD))
        .border(1.0, c(SETTINGS_BORDER))
        .children(
            [
                (
                    TtsBackend::Telegram,
                    "telegram",
                    "Telegram".into(),
                    '\u{f1d8}',
                ),
                (
                    TtsBackend::Local,
                    "local",
                    s.t(tr::ref_voice_local()),
                    '\u{f108}',
                ),
                (TtsBackend::Api, "api", "API".into(), '\u{f0c2}'),
            ]
            .into_iter()
            .map(|(backend, key, title, icon)| {
                let selected = p.backend == backend;
                row()
                    .key(format!("settings-backend-{key}"))
                    .role("button")
                    .label(&title)
                    .checked(selected)
                    .focusable(true)
                    .disabled(s.settings_locked())
                    .grow(1.0)
                    .min_w(0.0)
                    .h(36.0)
                    .radius(8.0)
                    .items_center()
                    .justify_center()
                    .gap(7.0)
                    .fill(c(if selected { ACCENT } else { TRANSPARENT }))
                    .hover_fill(c(SETTINGS_BUTTON_HOVER))
                    .child(sk::glyph(icon, 13.0, if selected { TEXT } else { MUTED }))
                    .child(label(
                        title,
                        12.0,
                        if selected { 700.0 } else { 500.0 },
                        if selected { TEXT } else { MUTED },
                    ))
                    .on_press(move |s: &mut State| s.edit_settings(Edit::Backend(backend)))
            }),
        );
    let status =
        sk::status_pill("settings-voice-enabled-status", enabled_hint.clone(), MUTED).w(240.0);
    let toolbar = row()
        .w_full()
        .items_center()
        .gap(12.0)
        .child(sk::switch(
            s,
            "settings-tts-enabled",
            use_title.clone(),
            p.enabled,
            Edit::TtsEnabled(!p.enabled),
            true,
        ))
        .child(
            col()
                .w(152.0)
                .gap(2.0)
                .child(label(use_title, 12.0, 700.0, TEXT))
                .child(label(enabled_hint, 10.0, 400.0, MUTED)),
        )
        .child(methods);
    let toolbar = if width >= 804.0 {
        sk::card("settings-voice-toolbar", 0.0, 0.0)
            .h(70.0)
            .px(14.0)
            .justify_center()
            .child(toolbar.child(spacer()).child(status))
    } else {
        sk::card("settings-voice-toolbar", 14.0, 10.0)
            .child(toolbar)
            .child(status)
    };
    let phase = s.runtime_status.service(AiService::Tts);
    let selected = v.speech.model_for(AiService::Tts);
    let available = selected.as_ref().is_some_and(|selected| {
        s.hub
            .packages
            .iter()
            .flat_map(|p| &p.models)
            .flat_map(|m| &m.receipts)
            .any(|r| {
                r.service == AiService::Tts
                    && r.selectable
                    && r.reference.model_id == selected.model_id
                    && Some(r.reference.revision.as_str()) == selected.revision.as_deref()
            })
    });
    let ready = phase.phase == RuntimePhase::ModelReady
        && phase
            .active_model
            .as_ref()
            .zip(selected.as_ref())
            .is_some_and(|(active, selected)| {
                active.plugin_id == selected.model_id && active.asset_revision == selected.revision
            });
    let starting = phase.phase == RuntimePhase::Starting;
    let (left, runtime_card) = if p.backend == TtsBackend::Local {
        let left = sk::card("settings-local-voice", 17.0, 12.0)
            .child(sk::heading(
                s.t(tr::ref_voice_local_title()),
                s.t(tr::ref_voice_local_description()),
                '\u{f2db}',
                false,
            ))
            .child(model_selector(s, v, AiService::Tts, layer))
            .child(voice_sets(s, v, layer))
            .child(toggle(
                s,
                "settings-preload",
                s.t(tr::ref_voice_local_auto()),
                p.local_auto_load,
                Edit::Preload(!p.local_auto_load),
                true,
            ))
            .child(toggle(
                s,
                "settings-lazy",
                s.t(tr::ref_voice_local_lazy()),
                p.local_lazy_init,
                Edit::LazyInit(!p.local_lazy_init),
                true,
            ))
            .child(
                sk::button_enabled(
                    "settings-restart-tts",
                    s.t(tr::ref_voice_local_restart()),
                    Some('\u{f021}'),
                    false,
                    !s.preview
                        && !s.settings_locked()
                        && available
                        && ready
                        && !starting
                        && p.enabled,
                )
                .w_full()
                .on_press(|s: &mut State| {
                    s.dispatch(Command::StartLocalTts);
                }),
            )
            .child(
                sk::button(
                    "settings-open-engine",
                    s.t(tr::ref_voice_local_engine()),
                    Some('\u{f2db}'),
                    false,
                )
                .w_full()
                .on_press(|s: &mut State| {
                    s.settings_ui.navigate(Tab::Section(SettingsArea::AiEngine))
                }),
            );
        let (message, color) = if ready {
            (s.t(tr::ref_voice_local_ready()), SUCCESS)
        } else if starting {
            (s.t(tr::settings_starting()), SETTINGS_WARNING)
        } else if let Some(e) = &phase.last_error {
            (e.clone(), DANGER)
        } else {
            (s.t(tr::ref_voice_local_not_ready()), SETTINGS_WARNING)
        };
        let detail = phase
            .active_model
            .as_ref()
            .map(|m| s.t(tr::ref_voice_active_model().arg("model", m.plugin_id.clone())))
            .unwrap_or_else(|| s.t(tr::settings_stopped()));
        let right = sk::card("settings-runtime", 17.0, 9.0)
            .min_h(214.0)
            .child(sk::heading(
                s.t(tr::ref_voice_local_status_title()),
                s.t(tr::ref_voice_local_status_hint()),
                '\u{f058}',
                false,
            ))
            .child(sk::status_pill("settings-tts-status", message, color))
            .child(sk::hint(detail))
            .child(
                sk::button_enabled(
                    "settings-start-worker",
                    s.t(tr::ref_voice_local_initialize()),
                    Some('\u{f04b}'),
                    true,
                    !s.preview
                        && !s.settings_locked()
                        && p.enabled
                        && available
                        && !ready
                        && !starting,
                )
                .w_full()
                .on_press(|s: &mut State| {
                    s.dispatch(Command::StartLocalTts);
                }),
            )
            .child(sk::hint(s.t(tr::ref_voice_local_model_hint())));
        (left, right)
    } else if p.backend == TtsBackend::Telegram {
        super::voice_forms::telegram(s, v)
    } else {
        super::voice_forms::cloud(s, layer)
    };
    let value = s.settings_ui.volume_draft.unwrap_or(v.voice.volume.get());
    let two_columns = width >= 1050.0;
    let right_width = if two_columns {
        (width - 16.0) * 0.4
    } else {
        width
    };
    let mut k = kit();
    k.c.bg_accent = c(ACCENT);
    k.c.knob = c(TEXT);
    k.c.border_base = c(ACCENT);
    k.c.layer_03 = c(SETTINGS_FIELD_BORDER);
    let output = sk::card("settings-output", 16.0, 11.0)
        .min_h(155.0)
        .child(sk::heading(
            s.t(tr::ref_voice_output_title()),
            String::new(),
            '\u{f028}',
            false,
        ))
        .child(
            row()
                .w_full()
                .h(28.0)
                .items_center()
                .gap(10.0)
                .child(sk::ink(s.t(tr::ref_voice_output_volume())).w(140.0))
                .child(
                    Slider::new("settings-volume", value as f32)
                        .range(0.0..=100.0)
                        .step(1.0)
                        .label(s.t(tr::ref_voice_output_volume()))
                        .hide_label()
                        .width((right_width - 32.0 - 140.0 - 44.0 - 20.0 - 2.0).max(40.0))
                        .value_text(format!("{value}%"))
                        .on_change(|s: &mut State, val, done| {
                            if !s.settings_locked() {
                                if done {
                                    s.edit_settings(Edit::Volume(val.round() as u8));
                                } else {
                                    s.settings_ui.volume_draft = Some(val.round() as u8);
                                }
                            }
                        })
                        .build(&k)
                        .disabled(s.settings_locked()),
                )
                .child(
                    row()
                        .w(44.0)
                        .justify_end()
                        .child(sk::ink(format!("{value}%"))),
                ),
        )
        .child(toggle(
            s,
            "settings-chat-voice",
            s.t(tr::ref_voice_output_chat()),
            v.voice.in_launcher,
            Edit::VoiceInChat(!v.voice.in_launcher),
            true,
        ));
    let mut right = col().gap(16.0).child(runtime_card);
    if p.backend != TtsBackend::Telegram {
        right = right.child(output);
    }
    let columns = if two_columns {
        row()
            .w_full()
            .items_start()
            .gap(16.0)
            .child(col().grow(0.6).min_w(0.0).child(left))
            .child(right.grow(0.4).min_w(0.0))
    } else {
        col().w_full().gap(16.0).child(left).child(right.w_full())
    };
    col()
        .w_full()
        .gap(14.0)
        .pr(10.0)
        .pl(2.0)
        .child(toolbar)
        .child(columns)
}
fn asr(s: &State, v: &AppSettings, layer: &mut Vec<El>) -> El {
    let p = &v.speech.asr;
    let left = section("settings-asr", s.t(tr::settings_asr_title()))
        .child(model_selector(s, v, AiService::Asr, layer))
        .child(toggle(
            s,
            "settings-asr-enabled",
            s.t(tr::settings_asr_enabled()),
            p.enabled,
            Edit::AsrEnabled(!p.enabled),
            p.enabled || v.speech.asr_model.is_some(),
        ))
        .child(divider())
        .child(body(s.t(tr::settings_input_mode())))
        .child(
            row().gap(6.0).flex_wrap().children(
                [
                    ("radio", tr::settings_radio()),
                    ("continuous", tr::settings_continuous()),
                    ("push_to_talk", tr::settings_push_to_talk()),
                ]
                .into_iter()
                .map(|(id, title)| {
                    choice(
                        s,
                        &format!("settings-input-{id}"),
                        s.t(title),
                        p.input_mode == id,
                        Edit::InputMode(id.into()),
                    )
                }),
            ),
        )
        .child(hub_link(s, AiService::Asr));
    let right = section("settings-asr-behavior", s.t(tr::settings_input_mode()))
        .child(toggle(
            s,
            "settings-instant",
            s.t(tr::settings_instant()),
            p.instant_send,
            Edit::InstantSend(!p.instant_send),
            true,
        ))
        .child(toggle(
            s,
            "settings-delayed",
            s.t(tr::settings_delayed()),
            p.delayed_send,
            Edit::DelayedSend(!p.delayed_send),
            true,
        ))
        .child(toggle(
            s,
            "settings-merge",
            s.t(tr::settings_merge()),
            p.merge_chat,
            Edit::MergeChat(!p.merge_chat),
            true,
        ))
        .child(toggle(
            s,
            "settings-pause",
            s.t(tr::settings_pause()),
            p.pause_while_speaking,
            Edit::PauseSpeaking(!p.pause_while_speaking),
            true,
        ));
    row()
        .w_full()
        .items_start()
        .gap(14.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(14.0)
                .child(left)
                .child(status(s, v, AiService::Asr)),
        )
        .child(col().grow(1.0).min_w(0.0).child(right))
}
fn section_header(s: &State, active: Tab) -> El {
    let (title, description) = match active {
        Tab::General => (
            tr::ref_settings_general_title(),
            tr::ref_settings_general_pyqt_description(),
        ),
        Tab::Section(area) => match area {
            SettingsArea::Language => (
                tr::ref_settings_language_title(),
                tr::ref_settings_language_subtitle(),
            ),
            SettingsArea::Api => (
                tr::ref_settings_api_heading(),
                tr::ref_settings_api_subtitle(),
            ),
            SettingsArea::Characters => (
                tr::ref_settings_characters_title(),
                tr::ref_settings_characters_description(),
            ),
            SettingsArea::Voice => (tr::ref_voice_title(), tr::ref_voice_subtitle()),
            SettingsArea::Asr => (tr::ref_asr_title(), tr::ref_asr_description()),
            SettingsArea::AiEngine => (
                tr::ref_settings_ai_engine_title(),
                tr::ref_settings_ai_engine_description(),
            ),
            SettingsArea::Games => (
                tr::ref_settings_game_title(),
                tr::ref_settings_game_subtitle(),
            ),
            SettingsArea::Models => (
                tr::ref_settings_models_title(),
                tr::ref_settings_models_subtitle(),
            ),
            SettingsArea::Images => (
                tr::ref_settings_images_title(),
                tr::ref_settings_images_subtitle(),
            ),
            _ => (active.title(), tr::ref_settings_section_unavailable()),
        },
    };
    sk::heading(s.t(title), s.t(description), tab_icon(active), true)
        .key("settings-section-heading")
}
pub fn view(s: &State) -> El {
    let values = s.settings.as_ref().map(|s| &s.values);
    let active = if s.settings_ui.tab.visible(values) {
        s.settings_ui.tab
    } else {
        Tab::General
    };
    let mut layer = Vec::new();
    let content = match (active, values) {
        (Tab::Section(SettingsArea::Language), _) => language(s, &mut layer),
        (_, None) => sk::hint(s.t(tr::settings_waiting())),
        (Tab::General, Some(v)) => general(s, v),
        (Tab::Section(SettingsArea::Voice), Some(v)) => voice(s, v, &mut layer),
        (Tab::Section(SettingsArea::Asr), Some(v)) => asr(s, v, &mut layer),
        _ => sk::card("settings-unmigrated", 16.0, 12.0)
            .child(sk::hint(s.t(tr::settings_not_migrated()))),
    };
    let header = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(5.0)
        .child(
            row()
                .items_center()
                .gap(10.0)
                .h(32.0)
                .child(sk::glyph('\u{f013}', 22.0, SETTINGS_HERO_ICON))
                .child(label(s.t(Page::Settings.title()), 24.0, 800.0, TEXT)),
        )
        .child(label(s.t(tr::ref_settings_subtitle()), 12.0, 400.0, MUTED).wrap());
    let buttons = row()
        .items_center()
        .gap(10.0)
        .child(
            sk::button(
                "settings-guide",
                s.t(tr::ref_sandbox_header_guide()),
                None,
                false,
            )
            .on_press(|s: &mut State| {
                s.guide_change(neuromita::onboarding::GuideChange::MarkIncomplete)
            }),
        )
        .child(
            sk::button(
                "settings-wiki",
                s.t(tr::ref_sandbox_header_wiki()),
                None,
                false,
            )
            .on_press(|s: &mut State| s.navigate(Page::Wiki)),
        )
        .child(
            sk::button(
                "settings-home",
                s.t(tr::ref_sandbox_header_home()),
                None,
                false,
            )
            .on_press(|s: &mut State| s.navigate(Page::Home)),
        )
        .child(
            sk::button(
                "settings-updates",
                s.t(tr::ref_settings_open_updates()),
                None,
                true,
            )
            .on_press(|s: &mut State| s.settings_ui.navigate(Tab::Section(SettingsArea::Updates))),
        );
    let mut workspace = col()
        .key("settings-workspace")
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .w_full()
        .radius(16.0)
        .fill(c(SETTINGS_WORKSPACE))
        .border(1.0, c(SETTINGS_BORDER))
        .padding(14.0)
        .gap(14.0)
        .child(tabs(s, active, values))
        .child(section_header(s, active));
    if let Some(e) = error_panel(s) {
        workspace = workspace.child(e);
    }
    if s.settings_ui.pending.is_some() || s.pending_language.is_some() {
        workspace = workspace.child(sk::hint(s.t(tr::ref_settings_saving())));
    }
    workspace = workspace.child(
        col()
            .key(format!("settings-scroll-{}", active.key()))
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::default())
            .on_layout_tx(|s: &mut State, r, tx| {
                if (s.settings_ui.viewport_width - r[2]).abs() > 0.5 {
                    s.settings_ui.viewport_width = r[2];
                } else {
                    tx.live_only();
                }
            })
            .child(content),
    );
    let page = col()
        .key("page-settings")
        .w_full()
        .h_full()
        .px(28.0)
        .py(24.0)
        .gap(20.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .key("settings-page-header")
                .min_h(57.0)
                .px(4.0)
                .items_center()
                .gap(18.0)
                .child(header)
                .child(buttons),
        )
        .child(workspace);
    rune_kit::root(page, layer)
}
