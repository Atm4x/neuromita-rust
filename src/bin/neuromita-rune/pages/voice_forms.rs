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
const TAB_PITCH: f32 = 96.0;
const TAB_WIDTH: f32 = 88.0;
const STRIP_HEIGHT: f32 = 82.0;
const CHROME_HEIGHT: f32 = 207.0;
const INITIAL_VOICE_WIDTH: f32 = 620.0;

fn portrait_slots(width: f32, count: usize) -> usize {
    if width >= count as f32 * TAB_PITCH + 44.0 {
        count
    } else {
        (((width - 72.0 - 32.0) / TAB_PITCH).floor().max(1.0) as usize).min(count)
    }
}

/// The selected tab and the voice editor share one continuous quadratic contour.
fn voice_contour(w: f32, h: f32, active_x: Option<f32>) -> rune_core::shape::Path {
    use rune_core::shape::Path;
    let x = active_x.filter(|x| *x >= 16.0 && *x + 104.0 <= w - 19.0);
    let mut path = Path::new().move_to([1.0, 100.0]);
    if let Some(x) = x {
        path = if x <= 19.0 {
            path.line_to([1.0, 82.0]).quad_to([x, 82.0], [x, 66.0])
        } else {
            path.quad_to([1.0, 82.0], [19.0, 82.0])
                .line_to([x - 16.0, 82.0])
                .quad_to([x, 82.0], [x, 66.0])
        };
        path = path
            .line_to([x, 18.0])
            .quad_to([x, 2.0], [x + 16.0, 2.0])
            .line_to([x + 72.0, 2.0])
            .quad_to([x + 88.0, 2.0], [x + 88.0, 18.0])
            .line_to([x + 88.0, 66.0])
            .quad_to([x + 88.0, 82.0], [x + 104.0, 82.0]);
    } else {
        path = path.quad_to([1.0, 82.0], [19.0, 82.0]);
    }
    path.line_to([w - 19.0, 82.0])
        .quad_to([w - 1.0, 82.0], [w - 1.0, 100.0])
        .line_to([w - 1.0, h - 19.0])
        .quad_to([w - 1.0, h - 1.0], [w - 19.0, h - 1.0])
        .line_to([19.0, h - 1.0])
        .quad_to([1.0, h - 1.0], [1.0, h - 19.0])
        .close()
}

fn character_tabs(s: &State, enabled: bool) -> El {
    let characters: Vec<_> = std::iter::once(None)
        .chain(character_catalog().map(|d| Some(d.id)))
        .collect();
    let count = characters.len();
    let slots = s.voice_ui.character_slots.unwrap_or_else(|| portrait_slots(INITIAL_VOICE_WIDTH, count));
    let offset = s.voice_ui.character_offset.min(count.saturating_sub(slots));
    let selected_index = characters
        .iter()
        .position(|id| *id == s.voice_ui.character)
        .unwrap_or(0);
    let active_x = (selected_index >= offset && selected_index < offset + slots)
        .then(|| 16.0 + (selected_index - offset) as f32 * TAB_PITCH);
    let mut strip = row()
        .gap(8.0)
        .pl(16.0)
        .h(STRIP_HEIGHT)
        .items_start()
        .pt(6.0)
        .children(
            characters
                .iter()
                .copied()
                .enumerate()
                .skip(offset)
                .take(slots)
                .map(|(index, id)| {
                    let title = char_name(s, id);
                    let selected = s.voice_ui.character == id;
                    let hovered = s.voice_ui.character_hover == Some(index);
                    let size = if selected {
                        56.0
                    } else if hovered {
                        52.0
                    } else {
                        50.0
                    };
                    let portrait = id
                        .and_then(|id| s.assets.portrait(id, size))
                        .unwrap_or_else(|| {
                            sk::glyph(
                                if id.is_none() { '\u{f0c0}' } else { '\u{f007}' },
                                if selected { 34.0 } else { 30.0 },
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
                    .size(TAB_WIDTH, 76.0)
                    .focusable(enabled)
                    .disabled(!enabled)
                    .focus_ring(2.0, 1.0, c(ACCENT))
                    .child(
                        el().absolute(3.0, 4.0)
                            .size(82.0, 68.0)
                            .radius(16.0)
                            .fill(c(if selected {
                                TRANSPARENT
                            } else if hovered {
                                SETTINGS_BUTTON_HOVER
                            } else {
                                SETTINGS_FIELD
                            })),
                    )
                    .child(
                        el().key("portrait")
                            .size(size + 6.0, size + 6.0)
                            .absolute(
                                (TAB_WIDTH - size - 6.0) / 2.0,
                                if selected {
                                    3.0
                                } else if hovered {
                                    5.0
                                } else {
                                    6.0
                                },
                            )
                            .opacity(if selected || hovered { 1.0 } else { 0.82 })
                            .radius((size + 6.0) / 2.0)
                            .border(if selected { 1.5 } else { 0.0 }, c(ACCENT))
                            .center()
                            .motion(rune::Spring::new(0.23, 0.0))
                            .child(portrait),
                    )
                    .on_hover_change(move |s: &mut State, over, _| {
                        if over {
                            s.voice_ui.character_hover = Some(index);
                        } else if s.voice_ui.character_hover == Some(index) {
                            s.voice_ui.character_hover = None;
                        }
                    })
                    .on_press(move |s: &mut State| s.voice_ui.select_character(id))
                }),
        );
    if slots < count {
        strip = strip.child(spacer()).child(
            row().w(72.0).h(68.0).gap(4.0).center().children(
                [(false, "prev", '\u{f053}'), (true, "next", '\u{f054}')]
                    .into_iter()
                    .map(|(next, key, icon)| {
                        let can_move = if next {
                            offset + slots < count
                        } else {
                            offset > 0
                        };
                        sk::button_enabled(
                            &format!("settings-cloud-characters-{key}"),
                            String::new(),
                            Some(icon),
                            false,
                            can_move,
                        )
                        .label(if next {
                            s.t(tr::ref_voice_tabs_next())
                        } else {
                            s.t(tr::ref_voice_tabs_prev())
                        })
                        .size(28.0, 32.0)
                        .px(0.0)
                        .on_press(move |s: &mut State| {
                            s.voice_ui.character_offset = if next {
                                (offset + 2).min(count.saturating_sub(slots))
                            } else {
                                offset.saturating_sub(2)
                            };
                            s.voice_ui.character_hover = None;
                        })
                    }),
            ),
        );
    }
    let name = char_name(s, s.voice_ui.character);
    col()
        .gap(0.0)
        .child(row().h(27.0).items_center().child(label(
            s.t(tr::ref_voice_api_characters()),
            13.0,
            700.0,
            TEXT,
        )))
        .child(
            col()
                .key("settings-cloud-characters")
                .w_full()
                .h(CHROME_HEIGHT)
                .min_w(0.0)
                .on_layout_tx(move |s: &mut State, [_, _, width, _], tx| {
                    let new_slots = portrait_slots(width, count);
                    if new_slots == slots {
                        tx.live_only();
                        return;
                    }
                    s.voice_ui.character_slots = Some(new_slots);
                    let offset = s.voice_ui.character_offset.min(count.saturating_sub(new_slots));
                    s.voice_ui.character_offset = if selected_index < offset {
                        selected_index
                    } else if selected_index >= offset + new_slots {
                        (selected_index + 1 - new_slots).min(count.saturating_sub(new_slots))
                    } else {
                        offset
                    };
                })
                .child(
                    rune::canvas_with(move |[w, h], _| {
                        use rune_core::shape::{LineCap, Shape};
                        if w < 40.0 || h < 120.0 {
                            return Shape::new();
                        }
                        let path = voice_contour(w, h, active_x);
                        Shape::new()
                            .fill_path(&path, c(SETTINGS_VOICE_TAB_SURFACE))
                            .stroke_path(&path, 1.0, LineCap::Round, c(SETTINGS_VOICE_TAB_OUTLINE))
                    })
                    .key("settings-cloud-voice-contour")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .a11y_hidden(),
                )
                .child(
                    el().key("settings-cloud-avatar-strip")
                        .h(STRIP_HEIGHT)
                        .w_full()
                        .min_w(0.0)
                        .clip_rounded(0.0)
                        .child(strip),
                )
                .child(
                    col()
                        .px(18.0)
                        .pt(15.0)
                        .pb(14.0)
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portrait_slots_reserve_arrows_and_keep_tabs_within_contour() {
        for width in [340.0, 500.0, 690.0, 1000.0] {
            let count = 15;
            let slots = portrait_slots(width, count);
            assert!(slots > 0 && slots <= count);
            assert!(16.0 + (slots - 1) as f32 * TAB_PITCH + 104.0 <= width - 19.0);
        }
        assert_eq!(portrait_slots(1600.0, 15), 15);
    }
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
