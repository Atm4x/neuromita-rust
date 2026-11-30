//! Telegram and cloud voice forms, following the original Settings/Voice layout.
use super::super::{
    settings_kit as sk, settings_state::Edit, state::State, strings as tr, theme::*,
    voice_state::Field,
};
use crate::desktop_common::runtime::{Command, RemoteVoiceAction};
use neuromita::{
    character::{CharacterId, character_catalog, character_definition},
    settings::AppSettings,
};
use rune::{El, TextStyle, col, el, row};
use rune_kit::{Combobox, ComboboxOption, TextArea, TextInput};

fn field(
    s: &State,
    key: &str,
    title: String,
    hint: String,
    f: Field,
    commit: bool,
    enabled: bool,
) -> El {
    let mut input = TextInput::new(s.voice_ui.field(f))
        .label(&title)
        .placeholder(hint)
        .width(None)
        .height(38.0)
        .text_style(TextStyle::new(12.0, 400.0))
        .disabled(!enabled)
        .on_edit(move |s: &mut State| s.voice_ui.field_mut(f));
    if f.secret() {
        input = input.secure().revealed(s.voice_ui.revealed.contains(&f));
    }
    if commit {
        input = input.on_submit(move |s: &mut State, _| s.commit_telegram(f));
    }
    let mut controls = row().w_full().gap(8.0).items_center().child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .child(input.build(&sk::form_kit()).key(key)),
    );
    if f.secret() {
        let revealed = s.voice_ui.revealed.contains(&f);
        controls = controls.child(
            sk::button_enabled(
                &format!("{key}-eye"),
                String::new(),
                Some(if revealed { '\u{f070}' } else { '\u{f06e}' }),
                false,
                enabled,
            )
            .label(s.t(if revealed {
                tr::ref_voice_hide_secret()
            } else {
                tr::ref_voice_show_secret()
            }))
            .w(38.0)
            .on_press(move |s: &mut State| {
                if !s.voice_ui.revealed.remove(&f) {
                    s.voice_ui.revealed.insert(f);
                }
            }),
        );
    }
    sk::field_row(title, controls)
}
pub fn telegram(s: &State, v: &AppSettings) -> (El, El) {
    let p = &v.speech.tts;
    let editable = !s.settings_locked();
    let live = editable && !s.preview;
    let status = if s.voice_ui.telegram_status.is_empty() {
        s.t(tr::ref_voice_telegram_disconnected())
    } else {
        s.voice_ui.telegram_status.clone()
    };
    let mut left = sk::card("settings-telegram", 17.0, 11.0)
        .child(sk::heading(
            s.t(tr::ref_voice_telegram_title()),
            s.t(tr::ref_voice_telegram_description()),
            '\u{f1d8}',
            false,
        ))
        .child(sk::toggle_row(
            s,
            "settings-telegram-auto",
            s.t(tr::ref_voice_telegram_auto()),
            None,
            p.telegram_auto_connect,
            Edit::TelegramAuto(!p.telegram_auto_connect),
            true,
        ))
        .child(
            sk::button_enabled(
                "settings-telegram-connect",
                s.t(tr::ref_voice_telegram_connect()),
                Some('\u{f1d8}'),
                false,
                live,
            )
            .w_full()
            .on_press(|s: &mut State| s.telegram_connect()),
        )
        .child(sk::status_pill(
            "settings-telegram-status",
            status.clone(),
            MUTED,
        ));
    match s.voice_ui.telegram_phase {
        1 => {
            left = left
                .child(field(
                    s,
                    "settings-telegram-code",
                    s.t(tr::ref_voice_telegram_code()),
                    s.t(tr::ref_voice_telegram_code_hint()),
                    Field::Code,
                    false,
                    live,
                ))
                .child(
                    sk::button_enabled(
                        "settings-telegram-confirm",
                        s.t(tr::ref_voice_telegram_confirm_code()),
                        None,
                        false,
                        live,
                    )
                    .w_full()
                    .on_press(|s: &mut State| s.telegram_auth(Field::Code)),
                );
        }
        2 => {
            left = left
                .child(field(
                    s,
                    "settings-telegram-password",
                    s.t(tr::ref_voice_telegram_password()),
                    s.t(tr::ref_voice_telegram_password_hint()),
                    Field::Password,
                    false,
                    live,
                ))
                .child(
                    sk::button_enabled(
                        "settings-telegram-confirm",
                        s.t(tr::ref_voice_telegram_confirm_password()),
                        None,
                        false,
                        live,
                    )
                    .w_full()
                    .on_press(|s: &mut State| s.telegram_auth(Field::Password)),
                );
        }
        _ => {}
    }
    if s.voice_ui.telegram_phase != 0 {
        left = left.child(
            sk::button_enabled(
                "settings-telegram-disconnect",
                s.t(tr::ref_voice_telegram_disconnect()),
                None,
                false,
                live,
            )
            .w_full()
            .on_press(|s: &mut State| {
                s.dispatch(Command::TelegramDisconnect);
            }),
        );
    }
    left = left
        .child(field(
            s,
            "settings-telegram-service",
            s.t(tr::ref_voice_telegram_service()),
            "@...".into(),
            Field::Service,
            true,
            editable,
        ))
        .child(field(
            s,
            "settings-telegram-wait",
            s.t(tr::ref_voice_telegram_wait()),
            String::new(),
            Field::Wait,
            true,
            editable,
        ))
        .child(field(
            s,
            "settings-telegram-interval",
            s.t(tr::ref_voice_telegram_interval()),
            String::new(),
            Field::Interval,
            true,
            editable,
        ))
        .child(row().h(32.0).items_center().child(label(
            s.t(tr::ref_voice_telegram_api()),
            12.0,
            700.0,
            TEXT,
        )))
        .child(field(
            s,
            "settings-telegram-api-id",
            "API ID".into(),
            s.t(tr::ref_voice_telegram_api_id()),
            Field::ApiId,
            false,
            editable,
        ))
        .child(field(
            s,
            "settings-telegram-hash",
            "API Hash".into(),
            s.t(tr::ref_voice_telegram_hash()),
            Field::Hash,
            false,
            editable,
        ))
        .child(field(
            s,
            "settings-telegram-phone",
            s.t(tr::ref_voice_telegram_phone()),
            "+7...".into(),
            Field::Phone,
            false,
            editable,
        ));
    let right = sk::card("settings-telegram-connection", 17.0, 10.0)
        .min_h(158.0)
        .child(sk::heading(
            s.t(tr::ref_voice_telegram_status_title()),
            String::new(),
            '\u{f1d8}',
            false,
        ))
        .child(sk::status_pill(
            "settings-telegram-connection-status",
            status,
            if s.voice_ui.telegram_phase == 3 {
                SUCCESS
            } else {
                DANGER
            },
        ))
        .child(sk::hint(s.t(tr::ref_voice_telegram_hint())));
    (left, right)
}
fn char_name(s: &State, id: Option<CharacterId>) -> String {
    id.map(|id| s.t(character_definition(id).name))
        .unwrap_or_else(|| s.t(tr::ref_voice_api_default_voice()))
}
fn character_tabs(s: &State, enabled: bool) -> El {
    let strip = row().gap(8.0).px(16.0).h(82.0).items_center().children(
        std::iter::once(None)
            .chain(character_catalog().map(|d| Some(d.id)))
            .map(|id| {
                let title = char_name(s, id);
                let selected = s.voice_ui.character == id;
                let size = if selected { 56.0 } else { 50.0 };
                let portrait = id
                    .and_then(|id| s.assets.portrait(id, size))
                    .unwrap_or_else(|| {
                        sk::glyph(
                            if id.is_none() { '\u{f0c0}' } else { '\u{f007}' },
                            30.0,
                            MUTED,
                        )
                    });
                el().key(format!(
                    "settings-cloud-character-{}",
                    id.map(|id| id.as_str()).unwrap_or("all")
                ))
                .role("tab")
                .label(title)
                .checked(selected)
                .size(88.0, 76.0)
                .radius(16.0)
                .fill(c(if selected {
                    SETTINGS_BUTTON
                } else {
                    SETTINGS_FIELD
                }))
                .hover_fill(c(SETTINGS_BUTTON_HOVER))
                .focusable(enabled)
                .disabled(!enabled)
                .center()
                .child(
                    el().size(size + 6.0, size + 6.0)
                        .radius((size + 6.0) / 2.0)
                        .border(if selected { 1.5 } else { 0.0 }, c(ACCENT))
                        .center()
                        .child(portrait),
                )
                .on_press(move |s: &mut State| s.voice_ui.select_character(id))
            }),
    );
    let name = char_name(s, s.voice_ui.character);
    col()
        .gap(5.0)
        .child(label(
            s.t(tr::ref_voice_api_characters()),
            13.0,
            700.0,
            TEXT,
        ))
        .child(
            sk::card("settings-cloud-characters", 0.0, 0.0)
                .min_h(207.0)
                .child(
                    el().key("settings-cloud-avatar-strip")
                        .h(82.0)
                        .w_full()
                        .min_w(0.0)
                        .scroll_x()
                        .child(strip),
                )
                .child(
                    col()
                        .padding(18.0)
                        .gap(8.0)
                        .child(label(name, 13.0, 700.0, TEXT))
                        .child(label(
                            s.t(tr::ref_voice_api_voice_catalog()),
                            11.0,
                            400.0,
                            ACCENT,
                        ))
                        .child(
                            row()
                                .gap(8.0)
                                .child(
                                    col().grow(1.0).min_w(0.0).child(
                                        TextInput::new(s.voice_ui.field(Field::VoiceId))
                                            .label(s.t(tr::ref_voice_api_voice_id()))
                                            .placeholder(s.t(tr::ref_voice_api_voice_id()))
                                            .width(None)
                                            .height(38.0)
                                            .disabled(!enabled)
                                            .on_edit(|s: &mut State| {
                                                s.voice_ui.field_mut(Field::VoiceId)
                                            })
                                            .on_submit(|s: &mut State, _| s.save_remote())
                                            .build(&sk::form_kit())
                                            .key("settings-cloud-voice-id"),
                                    ),
                                )
                                .child(
                                    sk::button_enabled(
                                        "settings-cloud-voice-catalog",
                                        String::new(),
                                        Some('\u{f002}'),
                                        false,
                                        false,
                                    )
                                    .label(s.t(tr::ref_voice_api_voice_catalog()))
                                    .w(40.0),
                                ),
                        ),
                ),
        )
}
pub fn cloud(s: &State, layer: &mut Vec<El>) -> (El, El) {
    let enabled = !s.voice_ui.remote_busy
        && !s.voice_ui.remote_pending
        && s.voice_ui.preset.is_some()
        && !s.settings_locked();
    let live = enabled && !s.preview;
    let busy = s.voice_ui.remote_busy || s.voice_ui.remote_pending;
    let profiles = s
        .voice_ui
        .remote
        .as_ref()
        .map(|c| {
            c.presets
                .iter()
                .map(|p| ComboboxOption::new(&p.id, &p.name))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let selected = s.voice_ui.preset.as_ref();
    let model = selected.map(|p| p.model.as_str()).unwrap_or("");
    let speed = selected.map(|p| p.speed_percent).unwrap_or(100);
    let profile_title = s.t(tr::ref_voice_api_profile());
    let profile = Combobox::new(
        "settings-cloud-profile",
        &s.voice_ui.profile_combo,
        &profiles,
        |s: &mut State| &mut s.voice_ui.profile_combo,
    )
    .label(&profile_title)
    .current(selected.map(|p| p.id.as_str()))
    .trigger(sk::field_trigger(
        s,
        "settings-cloud-profile-value",
        selected
            .map(|p| p.name.clone())
            .unwrap_or_else(|| s.t(tr::ref_voice_api_choose())),
        None,
    ))
    .width(360.0)
    .disabled(!live)
    .on_choose(|s: &mut State, id, _| {
        if let Some(p) = s.voice_ui.current_preset() {
            s.remote_action(RemoteVoiceAction::SelectWithSave(id.to_string(), p));
        }
    })
    .build(&sk::form_kit(), layer);
    let models = neuromita::remote_voice::MODEL_IDS
        .iter()
        .map(|m| ComboboxOption::new(*m, *m))
        .collect::<Vec<_>>();
    let model_title = s.t(tr::ref_voice_api_model());
    let selector = Combobox::new(
        "settings-cloud-model",
        &s.voice_ui.model_combo,
        &models,
        |s: &mut State| &mut s.voice_ui.model_combo,
    )
    .label(&model_title)
    .current(Some(model))
    .trigger(sk::field_trigger(
        s,
        "settings-cloud-model-value",
        if model.is_empty() {
            s.t(tr::ref_voice_api_model_choose())
        } else {
            model.into()
        },
        None,
    ))
    .width(360.0)
    .disabled(!enabled)
    .on_choose(|s: &mut State, id, _| {
        if let Some(p) = &mut s.voice_ui.preset {
            p.model = id.into();
        }
        s.save_remote();
    })
    .build(&sk::form_kit(), layer);
    let stepper = row()
        .w_full()
        .h(38.0)
        .items_center()
        .gap(10.0)
        .child(sk::ink(s.t(tr::ref_voice_api_speed())).w(145.0))
        .child(
            row()
                .grow(1.0)
                .h(38.0)
                .radius(10.0)
                .border(1.0, c(SETTINGS_FIELD_BORDER))
                .fill(c(SETTINGS_FIELD))
                .px(10.0)
                .items_center()
                .child(sk::ink(format!("{},{:02} ×", speed / 100, speed % 100))),
        )
        .children([(-5, "−"), (5, "+")].into_iter().map(|(delta, title)| {
            sk::button_enabled(
                &format!("settings-cloud-speed-{delta}"),
                title.into(),
                None,
                false,
                enabled,
            )
            .w(35.0)
            .on_press(move |s: &mut State| {
                if let Some(p) = &mut s.voice_ui.preset {
                    p.speed_percent = (i32::from(p.speed_percent) + delta).clamp(50, 200) as u16;
                }
                s.save_remote();
            })
        }));
    let left = sk::card("settings-cloud", 17.0, 11.0)
        .child(sk::heading(
            s.t(tr::ref_voice_api_title()),
            s.t(tr::ref_voice_api_description()),
            '\u{f0c2}',
            false,
        ))
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(sk::field_row(profile_title, profile)),
                )
                .child(
                    sk::button_enabled(
                        "settings-cloud-add",
                        String::new(),
                        Some('\u{f067}'),
                        false,
                        live,
                    )
                    .label(s.t(tr::ref_voice_profile_add()))
                    .w(38.0)
                    .on_press(|s: &mut State| s.remote_action(RemoteVoiceAction::Add)),
                )
                .child(
                    sk::button_enabled(
                        "settings-cloud-delete",
                        String::new(),
                        Some('\u{f1f8}'),
                        false,
                        live && profiles.len() > 1,
                    )
                    .label(s.t(tr::ref_voice_profile_delete()))
                    .w(38.0)
                    .on_press(|s: &mut State| s.remote_action(RemoteVoiceAction::Delete)),
                ),
        )
        .child(field(
            s,
            "settings-cloud-name",
            s.t(tr::ref_voice_api_profile_name()),
            "Fish Audio".into(),
            Field::Name,
            false,
            enabled,
        ))
        .child(field(
            s,
            "settings-cloud-key",
            s.t(tr::ref_voice_api_key()),
            s.t(tr::ref_voice_api_key_hint()),
            Field::ApiKey,
            false,
            enabled,
        ))
        .child(sk::field_row(model_title, selector))
        .child(sk::hint(s.t(tr::ref_voice_api_usage())))
        .child(stepper)
        .child(
            sk::button_enabled(
                "settings-cloud-save",
                s.t(tr::ref_voice_api_save()),
                Some('\u{f0c7}'),
                false,
                live,
            )
            .w_full()
            .on_press(|s: &mut State| s.save_remote()),
        )
        .child(character_tabs(s, enabled));
    let sample = TextArea::new(&s.voice_ui.sample)
        .label(s.t(tr::ref_voice_api_sample()))
        .placeholder(s.t(tr::ref_voice_api_sample()))
        .width(None)
        .rows(3)
        .read_only(busy)
        .on_edit(|s: &mut State| &mut s.voice_ui.sample)
        .build(&sk::form_kit())
        .key("settings-cloud-sample")
        .h(82.0);
    let right = sk::card("settings-cloud-test", 17.0, 10.0)
        .min_h(340.0)
        .child(sk::heading(
            s.t(tr::ref_voice_api_test_title()),
            s.t(tr::ref_voice_api_test_hint()),
            '\u{f04b}',
            false,
        ))
        .child(sk::hint(char_name(s, s.voice_ui.character)))
        .child(sample)
        .child(
            sk::button_enabled(
                "settings-cloud-test-start",
                s.t(tr::ref_voice_api_test_button()),
                Some('\u{f04b}'),
                true,
                live,
            )
            .w_full()
            .on_press(|s: &mut State| {
                if let Some(p) = s.voice_ui.current_preset() {
                    let value = if s.voice_ui.sample.text.is_empty() {
                        s.t(tr::ref_voice_api_sample())
                    } else {
                        s.voice_ui.sample.text.clone()
                    };
                    s.remote_action(RemoteVoiceAction::Preview(value, s.voice_ui.character, p));
                }
            }),
        )
        .child(
            sk::button_enabled(
                "settings-cloud-test-cancel",
                s.t(tr::ref_voice_api_cancel()),
                None,
                false,
                !s.preview && s.voice_ui.remote_busy && !s.voice_ui.remote_pending,
            )
            .w_full()
            .on_press(|s: &mut State| s.remote_action(RemoteVoiceAction::Cancel)),
        )
        .child(sk::hint(s.voice_ui.remote_status.clone()))
        .child(sk::hint(s.t(tr::ref_voice_api_paid())));
    (left, right)
}
