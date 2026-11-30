use super::super::{
    components::{action, button, error_panel, language_options, primary},
    settings_state::{Edit, Tab},
    state::{Page, State},
    strings as tr,
    theme::*,
};
use crate::desktop_common::runtime::Command;
use neuromita::{
    ai_runtime::{AiService, runtime_status::RuntimePhase},
    settings::{
        AppSettings, PersistenceState, SettingsArea, SpeechModelReference, StructuredDisplayMode,
        TtsBackend,
    },
};
use rune::{Current, El, ScrollSpec, col, el, row};
use rune_kit::{Combobox, ComboboxOption, Slider};

fn locked(s: &State) -> bool {
    s.settings_ui.pending.is_some()
        || s.pending_language.is_some()
        || s.settings.is_none()
        || s.hub.busy()
}
fn section(key: &str, title: String) -> El {
    panel()
        .key(key)
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .child(heading(title))
}
fn toggle(s: &State, key: &str, title: String, on: bool, edit: Edit, enabled: bool) -> El {
    row()
        .key(key)
        .role("switch")
        .label(&title)
        .checked(on)
        .focusable(true)
        .focus_ring(2.0, 1.0, c(ACCENT_HOVER))
        .w_full()
        .h(39.0)
        .items_center()
        .gap(10.0)
        .radius(8.0)
        .px(3.0)
        .hover_fill(c(CONTROL))
        .disabled(locked(s) || !enabled)
        .child(label(title, 14.0, 500.0, TEXT).grow(1.0).wrap())
        .child(
            el().size(38.0, 22.0)
                .radius(11.0)
                .fill(c(if on { SUCCESS } else { BORDER }))
                .child(
                    el().size(16.0, 16.0)
                        .radius(8.0)
                        .fill(c(TEXT))
                        .absolute(if on { 19.0 } else { 3.0 }, 3.0),
                ),
        )
        .on_press(move |s: &mut State| s.edit_settings(edit.clone()))
}
fn choice(s: &State, key: &str, title: String, selected: bool, edit: Edit) -> El {
    action(key, &title)
        .h(36.0)
        .disabled(locked(s))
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
fn tabs(s: &State, active: Tab, values: Option<&AppSettings>) -> El {
    row()
        .key("settings-tabs")
        .w_full()
        .gap(5.0)
        .flex_wrap()
        .children(Tab::all().filter(|t| t.visible(values)).map(|tab| {
            let title = s.t(tab.title());
            let selected = active == tab;
            let item = action(&format!("settings-tab-{}", tab.key()), &title)
                .role("tab")
                .h(34.0)
                .px(10.0)
                .fill(c(if selected { ACCENT_SOFT } else { TRANSPARENT }))
                .border(1.0, c(if selected { ACCENT_BORDER } else { TRANSPARENT }))
                .child(
                    s.assets
                        .icon(tab.icon(), 14.0, if selected { ICON } else { SUBTLE }),
                )
                .child(label(
                    title,
                    13.0,
                    600.0,
                    if selected { TEXT } else { MUTED },
                ))
                .on_press(move |s: &mut State| s.settings_ui.navigate(tab));
            if selected {
                item.current(Current::Page)
            } else {
                item
            }
        }))
}
fn general(s: &State, v: &AppSettings) -> El {
    let privacy = section("settings-privacy", s.t(tr::settings_privacy()))
        .child(toggle(
            s,
            "settings-hide-private",
            s.t(tr::settings_hide_private()),
            v.interface.hide_private,
            Edit::HidePrivate(!v.interface.hide_private),
            true,
        ))
        .child(divider())
        .child(body(s.t(tr::settings_structured())))
        .child(
            row().gap(7.0).flex_wrap().children(
                [
                    ("off", tr::settings_off(), StructuredDisplayMode::Off),
                    ("brief", tr::settings_brief(), StructuredDisplayMode::Brief),
                    ("json", tr::settings_json(), StructuredDisplayMode::Json),
                ]
                .into_iter()
                .map(|(key, title, mode)| {
                    choice(
                        s,
                        &format!("settings-structured-{key}"),
                        s.t(title),
                        v.interface.structured_display == mode,
                        Edit::Structured(mode),
                    )
                }),
            ),
        );
    let mut visibility = section("settings-visibility", s.t(tr::settings_visibility()))
        .child(body(s.t(tr::settings_visibility_hint())).wrap());
    let items = Tab::all()
        .filter_map(|tab| match tab {
            Tab::Section(area) => Some((tab, area)),
            _ => None,
        })
        .collect::<Vec<_>>();
    for pair in items.chunks(2) {
        let mut line = row().w_full().gap(12.0);
        for (tab, area) in pair {
            let on = tab.visible(Some(v));
            line = line.child(el().grow(1.0).min_w(0.0).child(toggle(
                s,
                &format!("settings-visible-{}", tab.key()),
                s.t(tab.title()),
                on,
                Edit::Visibility(*area, !on),
                true,
            )));
        }
        if pair.len() == 1 {
            line = line.child(spacer());
        }
        visibility = visibility.child(line);
    }
    col().w_full().gap(14.0).child(privacy).child(visibility)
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
                    if !models.iter().any(|(id, _, _)| id == &key) {
                        models.push((key, m.title.clone(), reference));
                    }
                }
            }
        }
    }
    let title = s.t(tr::settings_local_model());
    let mut out = col().gap(6.0).w_full().child(body(title.clone()));
    if models.is_empty() {
        return out.child(body(s.t(tr::settings_no_model())).wrap());
    }
    let choices = models
        .iter()
        .map(|(id, title, _)| ComboboxOption::new(id, title))
        .collect::<Vec<_>>();
    let combo = if service == AiService::Tts {
        Combobox::new(
            "settings-tts-model",
            &s.settings_ui.tts_combo,
            &choices,
            |s: &mut State| &mut s.settings_ui.tts_combo,
        )
    } else {
        Combobox::new(
            "settings-asr-model",
            &s.settings_ui.asr_combo,
            &choices,
            |s: &mut State| &mut s.settings_ui.asr_combo,
        )
    };
    out = out.child(
        combo
            .label(title)
            .current(current.as_deref())
            .width(300.0)
            .max_height(280.0)
            .search_label(s.t(tr::hub_search()))
            .search_placeholder(s.t(tr::hub_search()))
            .empty_message(s.t(tr::hub_empty_filter()))
            .disabled(locked(s))
            .on_choose(move |s: &mut State, id, _| {
                if let Some((_, _, m)) = models.iter().find(|(k, _, _)| k == id) {
                    s.edit_settings(Edit::Model(service, m.clone()));
                }
            })
            .build(&kit(), layer),
    );
    out
}
fn voice_sets(s: &State, v: &AppSettings, layer: &mut Vec<El>) -> El {
    let id = |r: &neuromita::ai_runtime::voice_set::VoiceSetReference| {
        format!("{}@{}", r.id, r.revision)
    };
    let current = v.speech.voice_set.as_ref().map(id);
    let sets = s
        .inventory
        .as_ref()
        .map(|c| {
            c.voice_sets
                .iter()
                .map(|r| {
                    (
                        id(&r.identity),
                        format!("{} · {}", r.name, r.locale),
                        r.identity.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let title = s.t(tr::settings_voice_set());
    let mut out = col().gap(6.0).child(body(title.clone()));
    if sets.is_empty() {
        return out.child(
            body(if s.preview {
                v.speech
                    .voice_set
                    .as_ref()
                    .map(|r| r.id.clone())
                    .unwrap_or_else(|| s.t(tr::settings_no_voice_set()))
            } else {
                s.t(tr::settings_no_voice_set())
            })
            .wrap(),
        );
    }
    let opts = sets
        .iter()
        .map(|(id, name, _)| ComboboxOption::new(id, name))
        .collect::<Vec<_>>();
    out = out.child(
        Combobox::new(
            "settings-voice-set",
            &s.settings_ui.voice_set_combo,
            &opts,
            |s: &mut State| &mut s.settings_ui.voice_set_combo,
        )
        .label(title)
        .current(current.as_deref())
        .width(300.0)
        .max_height(280.0)
        .disabled(locked(s))
        .search_label(s.t(tr::hub_search()))
        .search_placeholder(s.t(tr::hub_search()))
        .empty_message(s.t(tr::hub_empty_filter()))
        .on_choose(move |s: &mut State, id, _| {
            if let Some((_, _, r)) = sets.iter().find(|(k, _, _)| k == id) {
                s.edit_settings(Edit::VoiceSet(r.clone()));
            }
        })
        .build(&kit(), layer),
    );
    out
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
                || locked(s)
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
    let top = panel()
        .w_full()
        .padding(14.0)
        .gap(8.0)
        .child(toggle(
            s,
            "settings-tts-enabled",
            s.t(tr::settings_tts()),
            p.enabled,
            Edit::TtsEnabled(!p.enabled),
            true,
        ))
        .child(
            row().gap(7.0).children(
                [
                    ("telegram", "Telegram".into(), TtsBackend::Telegram),
                    ("local", s.t(tr::settings_local()), TtsBackend::Local),
                    ("api", "API".into(), TtsBackend::Api),
                ]
                .into_iter()
                .map(|(key, title, backend)| {
                    choice(
                        s,
                        &format!("settings-backend-{key}"),
                        title,
                        p.backend == backend,
                        Edit::Backend(backend),
                    )
                }),
            ),
        );
    let left = if p.backend == TtsBackend::Local {
        section("settings-local-voice", s.t(tr::settings_local_engine()))
            .child(model_selector(s, v, AiService::Tts, layer))
            .child(voice_sets(s, v, layer))
            .child(divider())
            .child(toggle(
                s,
                "settings-preload",
                s.t(tr::settings_preload()),
                p.local_auto_load,
                Edit::Preload(!p.local_auto_load),
                true,
            ))
            .child(toggle(
                s,
                "settings-lazy",
                s.t(tr::settings_lazy()),
                p.local_lazy_init,
                Edit::LazyInit(!p.local_lazy_init),
                true,
            ))
            .child(hub_link(s, AiService::Tts))
    } else {
        section("settings-other-voice", s.t(tr::settings_tab_voice()))
            .child(body(s.t(tr::settings_backend_partial())).wrap())
    };
    let value = s.settings_ui.volume_draft.unwrap_or(v.voice.volume.get());
    let output = section("settings-output", s.t(tr::settings_output()))
        .child(
            row()
                .items_center()
                .child(body(s.t(tr::settings_volume())))
                .child(spacer())
                .child(label(format!("{value}%"), 13.0, 600.0, TEXT)),
        )
        .child(
            Slider::new("settings-volume", value as f32)
                .range(0.0..=100.0)
                .step(1.0)
                .label(s.t(tr::settings_volume()))
                .hide_label()
                .width(245.0)
                .value_text(format!("{value}%"))
                .on_change(|s: &mut State, val, done| {
                    if !locked(s) {
                        if done {
                            s.edit_settings(Edit::Volume(val.round() as u8));
                        } else {
                            s.settings_ui.volume_draft = Some(val.round() as u8);
                        }
                    }
                })
                .build(&kit())
                .disabled(locked(s)),
        )
        .child(toggle(
            s,
            "settings-chat-voice",
            s.t(tr::settings_chat_voice()),
            v.voice.in_launcher,
            Edit::VoiceInChat(!v.voice.in_launcher),
            true,
        ))
        .child(toggle(
            s,
            "settings-game-voice",
            s.t(tr::settings_game_voice()),
            v.voice.in_game,
            Edit::VoiceInGame(!v.voice.in_game),
            true,
        ));
    col().w_full().gap(14.0).child(top).child(
        row()
            .w_full()
            .items_start()
            .gap(14.0)
            .child(col().grow(1.2).min_w(0.0).child(left))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(12.0)
                    .child(status(s, v, AiService::Tts))
                    .child(output),
            ),
    )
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
pub fn view(s: &State) -> El {
    let values = s.settings.as_ref().map(|s| &s.values);
    let active = if s.settings_ui.tab.visible(values) {
        s.settings_ui.tab
    } else {
        Tab::General
    };
    let mut layer = Vec::new();
    let content = match (active, values) {
        (Tab::Section(SettingsArea::Language), _) => {
            section("language-card", s.t(tr::settings_language()))
                .child(body(s.t(tr::settings_language_hint())).wrap())
                .child(language_options(s))
        }
        (_, None) => body(s.t(tr::settings_waiting())),
        (Tab::General, Some(v)) => general(s, v),
        (Tab::Section(SettingsArea::Voice), Some(v)) => voice(s, v, &mut layer),
        (Tab::Section(SettingsArea::Asr), Some(v)) => asr(s, v, &mut layer),
        _ => section("settings-unmigrated", s.t(active.title()))
            .child(body(s.t(tr::settings_not_migrated())).wrap()),
    };
    let footer = if s.settings_ui.pending.is_some() || s.pending_language.is_some() {
        (s.t(tr::settings_saving()), MUTED)
    } else {
        match s.settings.as_ref().map(|v| &v.persistence) {
            Some(PersistenceState::Saved(_)) => (s.t(tr::settings_saved()), SUCCESS),
            Some(PersistenceState::Failed { error, .. }) => {
                (format!("{}: {error}", s.t(tr::settings_failed())), DANGER)
            }
            Some(PersistenceState::Pending) => (s.t(tr::settings_saving()), MUTED),
            None => (s.t(tr::settings_waiting()), MUTED),
        }
    };
    let mut page = col()
        .key("page-settings")
        .w_full()
        .h_full()
        .padding(24.0)
        .gap(12.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(
                    el().size(44.0, 44.0)
                        .radius(11.0)
                        .fill(c(ACCENT_SOFT))
                        .center()
                        .child(s.assets.icon("settings", 24.0, ICON)),
                )
                .child(
                    col()
                        .gap(4.0)
                        .child(label(s.t(Page::Settings.title()), 24.0, 750.0, TEXT))
                        .child(body(s.t(tr::settings_subtitle())).wrap()),
                ),
        )
        .child(tabs(s, active, values))
        .child(divider());
    if let Some(e) = error_panel(s) {
        page = page.child(e);
    }
    let page = page
        .child(
            col()
                .key(format!("settings-scroll-{}", active.key()))
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(content),
        )
        .child(divider())
        .child(
            row()
                .key("settings-footer")
                .h(30.0)
                .items_center()
                .gap(8.0)
                .child(el().size(7.0, 7.0).radius(4.0).fill(c(footer.1)))
                .child(label(footer.0, 12.0, 500.0, footer.1).wrap())
                .child(spacer())
                .child(body(s.t(tr::settings_auto_save()))),
        );
    rune_kit::root(page, layer)
}
