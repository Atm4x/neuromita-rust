use super::super::{
    components::error_message,
    settings_kit as sk,
    settings_state::{Edit, Tab},
    state::{Page, State},
    strings as tr,
    theme::*,
};
use crate::desktop_common::contracts::Command;
use neuromita::{
    ai_runtime::{AiService, runtime_status::RuntimePhase},
    settings::{AppSettings, PersistenceState, SettingsArea, TtsBackend},
};
use rune::{El, ScrollSpec, col, el, row};
use rune_kit::{Combobox, ComboboxOption, Slider};

fn toggle(s: &State, key: &str, title: String, on: bool, edit: Edit, enabled: bool) -> El {
    sk::toggle_row(s, key, title, None, on, edit, enabled)
}
fn tab_icon(tab: Tab) -> char {
    match tab {
        Tab::General => '\u{f013}',
        Tab::Mcp => '\u{f1e6}',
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
    let visible_mask = Tab::all().enumerate().fold(0u16, |mask, (i, tab)| mask | (u16::from(tab.visible(values)) << i));
    rune::memo("settings-tab-chrome", (active.key(), visible_mask, s.locale.as_str(), std::rc::Rc::as_ptr(&s.settings_ui.tab_scroll)), || {
        let offset = s.settings_ui.tab_scroll.clone();
        let wheel = offset.clone();
        use rune_kit::headless::{TabActivation, TabItem, Tabs};
        let selected_index = Tab::all().filter(|t| t.visible(values)).position(|t| t == active);
        let strip = Tabs::new("settings-navigation")
            .label(s.t(tr::page_settings_title()))
            .activation(TabActivation::Manual)
            .selected_opt(selected_index)
            .tablist(row().key("settings-tabs").w_full().h(42.0).gap(3.0).px(10.0).justify_center())
            .tabs(Tab::all().filter(|t| t.visible(values)).map(|tab| {
                let title = s.t(tab.title());
                let selected = active == tab;
                let item = row()
                    .key(format!("settings-tab-{}", tab.key()))
                    .focus_ring(2.0, 1.0, c(ACCENT))
                    .h(42.0)
                    .px(14.0)
                    .items_center()
                    .gap(6.0)
                    .hover_fill(c(SETTINGS_BUTTON_HOVER))
                    .child(el().w(20.0).center().child(sk::static_glyph(
                        tab_icon(tab),
                        14.0,
                        if selected { TEXT } else { MUTED },
                    )))
                    .child(label(
                        title.clone(),
                        12.0,
                        if selected { 700.0 } else { 600.0 },
                        if selected { TEXT } else { MUTED },
                    ))
                    .child(
                        el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                            .h(2.0)
                            .fill(c(if selected { ACCENT } else { TRANSPARENT })),
                    );
                let mut native = TabItem::new(tab.key(), title).trigger(item);
                if selected { native = native.controls("settings-section-content"); }
                native
            }))
            .on_select(|s: &mut State, _, key| {
                if let Some(tab) = Tab::all().find(|t| t.key() == key && t.visible(s.settings.as_ref().map(|s| &s.values))) {
                    if s.settings_ui.tab != tab { s.select_settings_tab(tab); }
                }
            }).build_tablist();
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
                    .on_scroll_offset(move |position| offset.set(position))
                    .on_wheel_any(move |event, tx| {
                        if event.precise || event.dx != 0.0 || event.dy == 0.0 || event.mods.ctrl {
                            return false;
                        }
                        let position = wheel.get();
                        if position.max[0] <= 0.0 {
                            return false;
                        }
                        tx.scroll_to_x("settings-tab-viewport", position.offset[0] + event.dy);
                        tx.live_only();
                        true
                    })
                    .child(strip),
            )
            .child(el().w_full().h(1.0).fill(c(SETTINGS_BUTTON_BORDER)))
    })
}
fn structured_display(s: &State, v: &AppSettings) -> El {
    use neuromita::settings::StructuredDisplayMode as Mode;
    let enabled=!s.settings_locked();
    let ru=s.locale.as_str()=="ru";
    col().w_full().gap(6.0)
        .child(sk::ink(if ru {"Структурированный вывод"} else {"Structured output"}))
        .child(row().w_full().gap(6.0).children([(Mode::Off,"off","Выключен","Off"),(Mode::Brief,"brief","Кратко","Brief"),(Mode::Json,"json","JSON","JSON")].into_iter().map(|(mode,key,rus,eng)|
            sk::button_enabled(&format!("settings-structured-{key}"),if ru {rus.into()}else{eng.into()},None,v.interface.structured_display==mode,enabled, |visual| visual
                .grow(1.0).min_w(0.0)).on_press(move |s:&mut State|s.edit_settings(Edit::Structured(mode))).build())))
}

pub(super) fn chat_visibility(s: &State, v: &AppSettings, key: &str, timestamps: bool) -> El {
    let mut next = v.interface.chat_presentation;
    let ru = s.locale.as_str()=="ru";
    let (title,on) = if timestamps {
        let on=next.show_timestamps;next.show_timestamps=!on;
        (if ru{"Показывать метки времени"}else{"Show timestamps"},on)
    } else {
        let on=next.show_system_messages;next.show_system_messages=!on;
        (if ru{"Показывать системные сообщения"}else{"Show system messages"},on)
    };
    toggle(s,key,title.into(),on,Edit::Standard(neuromita::presentation::StandardSettingsEdit::ChatPresentation(next)),s.standard_editable())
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
                ))
                .child(super::standard::number(s,super::super::standard_state::Number::ChatFont,if s.locale.as_str()=="ru" {"Размер шрифта чата".into()} else {"Chat font size".into()}))
                .child(super::standard::number(s,super::super::standard_state::Number::BubbleWidth,if s.locale.as_str()=="ru" {"Макс. ширина пузыря (0 = без ограничения)".into()} else {"Max bubble width (0 = unlimited)".into()}))
                .child(chat_visibility(s,v,"settings-chat-timestamps",true))
                .child(chat_visibility(s,v,"settings-chat-system",false))
                .child(structured_display(s,v)),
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
                        std::convert::identity,
                    )
                    .disabled(!s.translations.can_open())
                    .on_press(|s: &mut State| s.open_translations_folder())
                    .build(),
                )
                .children(s.translations.startup_error.as_ref().map(|error| {
                    let caption = s.t(tr::ref_settings_language_load_error());
                    label(format!("{caption}: {error}"), 12.0, 500.0, DANGER)
                        .key("settings-language-load-error")
                        .wrap()
                }))
                .children(s.translations.error.as_ref().map(|error| {
                    let caption = s.t(tr::ref_settings_language_folder_error());
                    label(format!("{caption}: {error}"), 12.0, 500.0, DANGER)
                        .key("settings-language-folder-error")
                        .wrap()
                })),
        ))
}
pub(super) fn model_selector(
    s: &State,
    v: &AppSettings,
    service: AiService,
    layer: &mut Vec<El>,
) -> El {
    let pending = s.settings_ui.pending_speech_model(service);
    let selected = pending.cloned().or_else(|| v.speech.model_for(service));
    let current = selected.as_ref().map(|m| m.variant_key());
    let models = s.hub.speech_choices(service);
    let title = s.t(if service == AiService::Asr {
        tr::ref_asr_recognizer()
    } else {
        tr::ref_voice_local_model()
    });
    let empty = models.is_empty();
    let loading = sk::worker_choices_loading(s);
    let choices = models
        .iter()
        .map(|choice| {
            ComboboxOption::new(
                &choice.model.key,
                match &choice.badge {
                    Some(b) => format!("{} · {b}", choice.model.title),
                    None => choice.model.title.clone(),
                },
            )
        })
        .collect::<Vec<_>>();
    let shown = models
        .iter()
        .find(|choice| Some(&choice.model.key) == current.as_ref());
    let (shown, badge) = shown
        .map(|choice| (choice.model.title.clone(), choice.badge.clone()))
        .unwrap_or((
            s.t(if service == AiService::Asr {
                if selected.is_some() {
                    tr::ref_asr_unavailable_model()
                } else if empty {
                    tr::ref_asr_models_empty()
                } else {
                    tr::ref_asr_models_choose()
                }
            } else {
                tr::ref_voice_local_choose()
            }),
            None,
        ));
    let key = if service == AiService::Tts {
        "settings-tts-model"
    } else {
        "settings-asr-model"
    };
    let trigger_key = format!("{key}-value-trigger");
    let trigger = if loading {
        sk::loading_field_trigger(s, &trigger_key)
    } else if pending.is_some() {
        sk::busy_field_trigger(&trigger_key, shown, badge)
    } else {
        let value = if empty && s.hub.catalog_observation.error().is_some() {
            s.t(tr::settings_choices_unavailable())
        } else {
            shown
        };
        sk::field_trigger(s, &trigger_key, value, badge)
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
                .trigger(trigger)
                .width(360.0)
                .max_height(280.0)
                .search_label(s.t(tr::hub_search()))
                .search_placeholder(s.t(tr::hub_search()))
                .empty_message(s.t(tr::hub_empty_filter()))
                .disabled(s.settings_locked() || empty || loading || pending.is_some())
                .on_choose(move |s: &mut State, id, _| {
                    if let Some(choice) = models.iter().find(|choice| choice.model.key == id) {
                        s.edit_settings(Edit::Model(service, choice.model.reference.clone()));
                    }
                })
                .build(&kit(), layer),
        )
}
fn voice_sets(s: &State, v: &AppSettings, layer: &mut Vec<El>) -> El {
    let id = |r: &neuromita::ai_runtime::voice_set::VoiceSetReference| {
        format!("{}@{}", r.id, r.revision)
    };
    let pending = s.settings_ui.pending_voice_set();
    let current = pending.or(v.speech.voice_set.as_ref()).map(id);
    let mut sets = s.hub.voice_choices();
    if s.preview && sets.is_empty() {
        if let Some(reference) = v.speech.voice_set.as_ref() {
            sets.push(super::super::hub_state::choices::Choice {
                key: id(reference), title: "Ru VoiceSet, ru, 1.0.0".into(), reference: reference.clone(),
            });
        }
    }
    let title = s.t(tr::settings_voice_set());
    let shown = sets
        .iter()
        .find(|choice| Some(&choice.key) == current.as_ref())
        .map(|choice| choice.title.clone())
        .unwrap_or_else(|| s.t(tr::settings_no_voice_set()));
    let loading = sk::voice_choices_loading(s);
    let trigger = if loading {
        sk::loading_field_trigger(s, "settings-voice-set-value-trigger")
    } else if pending.is_some() {
        sk::busy_field_trigger("settings-voice-set-value-trigger", shown, None)
    } else {
        let value = if s.hub.voice_inventory.as_ref().is_some_and(Result::is_err) {
            s.t(tr::settings_choices_unavailable())
        } else {
            shown
        };
        sk::field_trigger(s, "settings-voice-set-value-trigger", value, None)
    };
    let opts = sets
        .iter()
        .map(|choice| ComboboxOption::new(&choice.key, &choice.title))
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
            .trigger(trigger)
            .width(360.0)
            .max_height(280.0)
            .disabled(s.settings_locked() || sets.is_empty() || loading || pending.is_some())
            .search_label(s.t(tr::asr_search_generic()))
            .search_placeholder(s.t(tr::asr_search_generic()))
            .empty_message(s.t(tr::hub_empty_filter()))
            .on_choose(move |s: &mut State, id, _| {
                if let Some(choice) = sets.iter().find(|choice| choice.key == id) {
                    s.edit_settings(Edit::VoiceSet(choice.reference.clone()));
                }
            })
            .build(&kit(), layer),
        )
}
fn voice(s: &State, v: &AppSettings, layer: &mut Vec<El>, animate: bool) -> El {
    let p = &v.speech.tts;
    let (wide_toolbar, two_columns) = rune::memo::layout_with("settings-scroll-voice", |r| {
        let width = r[2] - 12.0;
        (width >= 850.0, width >= 1050.0)
    }).unwrap_or((true, true));
    let enabled_hint = s.t(if p.enabled {
        tr::ref_voice_on()
    } else {
        tr::ref_voice_off()
    });
    let use_title = s.t(tr::ref_voice_enabled());
    use rune_kit::headless::{RadioGroup,RadioItem};
    let backend_epoch=s.navigation_epoch();
    let methods = RadioGroup::new("settings-voice-methods")
        .label(if s.locale.as_str()=="ru" {"Способ озвучки"} else {"Voice backend"})
        .orientation(rune::Orientation::Horizontal)
        .disabled(s.settings_locked())
        .container(row().key("settings-voice-methods")
        .size(332.0, 46.0)
        .padding(4.0)
        .gap(4.0)
        .radius(11.0)
        .fill(c(SETTINGS_FIELD))
        .border(1.0, c(SETTINGS_BORDER)))
        .items(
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
                RadioItem::new(key,title.clone()).checked(selected).visual(row()
                    .key(format!("settings-backend-{key}"))
                    .grow(1.0)
                    .min_w(match backend {
                        TtsBackend::Telegram => 104.0,
                        TtsBackend::Local => 120.0,
                        TtsBackend::Api => 76.0,
                    })
                    .px(12.0)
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
                )
            }),
        )
        .on_select(move |s:&mut State,_,id| {
            if s.navigation_epoch()!=backend_epoch || s.page!=Page::Settings || s.settings_ui.tab!=Tab::Section(SettingsArea::Voice) || s.settings_locked(){return;}
            let backend=match id {"telegram"=>TtsBackend::Telegram,"local"=>TtsBackend::Local,"api"=>TtsBackend::Api,_=>return};
            if s.settings.as_ref().is_some_and(|v|v.values.speech.tts.backend!=backend){s.edit_settings(Edit::Backend(backend));}
        }).build();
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
    let toolbar = if wide_toolbar {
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
    let phase = s.engine_ui.service(AiService::Tts);
    let selected = v.speech.model_for(AiService::Tts);
    let available = selected.as_ref().is_some_and(|selected| s.hub.speech_available(AiService::Tts, selected));
    let ready = phase.phase == RuntimePhase::ModelReady
        && phase
            .active_model
            .as_ref()
            .zip(selected.as_ref())
            .is_some_and(|(active, selected)| {
                active.plugin_id == selected.model_id && active.asset_revision.as_deref() == selected.source_key()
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
                        && p.enabled, |visual| visual
                .w_full())
                .on_press(|s: &mut State| {
                    s.dispatch(Command::StartLocalTts);
                }).build(),
            )
            .child(
                sk::button(
                    "settings-open-engine",
                    s.t(tr::ref_voice_local_engine()),
                    Some('\u{f2db}'),
                    false, |visual| visual
                .w_full())
                .on_press(|s: &mut State| {
                    s.select_settings_tab(Tab::Section(SettingsArea::AiEngine))
                }).build(),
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
                        && !starting, |visual| visual
                .w_full())
                .on_press(|s: &mut State| {
                    s.dispatch(Command::StartLocalTts);
                }).build(),
            )
            .child(sk::hint(s.t(tr::ref_voice_local_model_hint())));
        (left, right)
    } else if p.backend == TtsBackend::Telegram {
        super::voice_forms::telegram(s, v)
    } else {
        super::voice_forms::cloud(s, layer, animate)
    };
    let value = s.settings_ui.volume_draft.unwrap_or(v.voice.volume.get());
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
                        .fill()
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
    let mut right = col().key("settings-voice-runtime-column").gap(16.0).child(runtime_card);
    if p.backend != TtsBackend::Telegram {
        right = right.child(output);
    }
    let columns = if two_columns {
        row()
            .w_full()
            .items_start()
            .gap(16.0)
            .child(col().key("settings-voice-editor-column").grow(0.6).min_w(0.0).child(left))
            .child(right.grow(0.4).min_w(0.0))
    } else {
        col().w_full().gap(16.0).child(col().key("settings-voice-editor-column").w_full().child(left)).child(right.w_full())
    };
    col()
        .w_full()
        .gap(14.0)
        .pr(10.0)
        .pl(2.0)
        .child(toolbar)
        .child(columns)
}
fn section_header(s: &State, active: Tab) -> El {
    let (title, description) = match active {
        Tab::Mcp => (active.title(), tr::standard_mcp_desc()),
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
            SettingsArea::Updates => (active.title(), tr::standard_updates_desc()),
            SettingsArea::Datasets => (active.title(), tr::standard_data_desc()),
        },
    };
    el()
        .key("settings-section-header")
        .w_full()
        .min_w(0.0)
        .grid_columns(&[rune::GridTrack::new(0.0, 3.0), rune::GridTrack::new(0.0, 1.0)])
        .gap(16.0)
        .items_center()
        .child(rune::memo("settings-section-heading", (active.key(), s.locale.as_str()), || {
            sk::heading(s.t(title), s.t(description), tab_icon(active), true)
        }))
        .child(sk::trailing_operation_feedback("settings-operation-feedback", operation_status(s, active)))
}
fn operation_status(s: &State, active: Tab) -> Option<sk::HeaderFeedback> {
    let api = matches!(active, Tab::Section(SettingsArea::Api));
    let api_error = api.then(|| s.api_ui.error.clone()).flatten()
        .or_else(|| (api && s.api_ui.conflict()).then(|| s.t(tr::api_conflict())));
    let persistence_error = s.settings.as_ref().and_then(|snapshot| {
        match &snapshot.persistence {
            PersistenceState::Failed { error, .. } => Some(error.to_string()),
            _ => None,
        }
    });
    let errors = [error_message(s).map(str::to_owned), api_error, persistence_error]
        .into_iter().flatten().fold(Vec::new(), |mut errors, error| {
            if !errors.contains(&error) { errors.push(error); }
            errors
        });
    if !errors.is_empty() {
        return Some(sk::HeaderFeedback::Message(errors.join(" • "), DANGER));
    }
    if api && s.api_ui.busy() {
        return Some(sk::HeaderFeedback::Message(
            s.t(if s.api_ui.checking.is_some() { tr::api_checking() } else { tr::api_saving() }), MUTED));
    }
    if s.settings_ui.pending.is_some() || s.pending_language.is_some()
        || s.settings.as_ref().is_some_and(|snapshot| snapshot.persistence == PersistenceState::Pending)
    {
        return Some(sk::HeaderFeedback::Saving(s.t(tr::ref_settings_saving())));
    }
    None
}

fn page_header(s: &State) -> El {
    rune::memo("settings-page-header", s.locale.as_str(), || {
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
                    false, std::convert::identity)
                .on_press(|s: &mut State| {
                    s.open_guide()
                }).build(),
            )
            .child(
                sk::button(
                    "settings-wiki",
                    s.t(tr::ref_sandbox_header_wiki()),
                    None,
                    false, std::convert::identity)
                .on_press(|s: &mut State| s.navigate(Page::Wiki)).build(),
            )
            .child(
                sk::button(
                    "settings-home",
                    s.t(tr::ref_sandbox_header_home()),
                    None,
                    false, std::convert::identity)
                .on_press(|s: &mut State| s.navigate(Page::Home)).build(),
            )
            .child(
                sk::button(
                    "settings-updates",
                    s.t(tr::ref_settings_open_updates()),
                    None,
                    true, std::convert::identity)
                .on_press(|s: &mut State| s.select_settings_tab(Tab::Section(SettingsArea::Updates))).build(),
            );
        row().min_h(57.0).px(4.0).items_center().gap(18.0).child(header).child(buttons)
    })
}

pub fn view(s: &State, animate: bool) -> El {
    let values = s.settings.as_ref().map(|s| &s.values);
    let active = if s.settings_ui.tab.visible(values) {
        s.settings_ui.tab
    } else {
        Tab::General
    };
    let mut layer = Vec::new();
    let content = match (active, values) {
        (Tab::Section(SettingsArea::Language), _) => language(s, &mut layer),
        (Tab::Section(SettingsArea::AiEngine), _) => super::engine::view(s),
        (_, None) => sk::hint(s.t(tr::settings_waiting())),
        (Tab::General, Some(v)) => general(s, v),
        (Tab::Mcp, Some(_)) => super::standard::mcp(s),
        (Tab::Section(SettingsArea::Voice), Some(v)) => voice(s, v, &mut layer, animate),
        (Tab::Section(SettingsArea::Asr), Some(v)) => super::asr::view(s, v, &mut layer),
        (Tab::Section(SettingsArea::Api), Some(_)) => super::api::view(s, &mut layer),
        (Tab::Section(SettingsArea::Characters), Some(_)) => super::characters::view(s, &mut layer),
        (Tab::Section(SettingsArea::Games), Some(v)) => super::standard::game(s,v),
        (Tab::Section(SettingsArea::Models), Some(v)) => super::standard::models(s, v, &mut layer),
        (Tab::Section(SettingsArea::Images), Some(v)) => super::standard::images(s,v,&mut layer),
        (Tab::Section(SettingsArea::Updates), Some(_)) => super::standard::updates(s),
        (Tab::Section(SettingsArea::Datasets), Some(_)) => {super::standard::dataset::overlay(s,&mut layer);super::standard::data(s)},
    };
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
    let section = if matches!(active, Tab::Section(SettingsArea::Api | SettingsArea::Characters)) {
        content
    } else {
        col()
            .key(format!("settings-scroll-{}", active.key()))
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::default())
            .child(content)
    };
    workspace = workspace.child(
        col().key("settings-section-content").role("tabpanel").labelled_by(format!("settings-tab-{}",active.key())).w_full().grow(1.0).min_h(0.0).dissolve()
            .child(super::super::navigation_content(format!("settings-section-{}", active.key()), section).grow(1.0)),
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
            page_header(s),
        )
        .child(workspace);
    rune_kit::root(page, layer)
}
