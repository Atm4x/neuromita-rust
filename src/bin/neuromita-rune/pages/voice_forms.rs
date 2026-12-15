//! Telegram and cloud voice forms, following the original Settings/Voice layout.
use super::super::{
    settings_kit as sk, settings_state::Edit, state::State, strings as tr, theme::*,
    voice_state::Field,
};
use crate::desktop_common::contracts::{Command, RemoteVoiceAction};
use neuromita::{
    character::{CharacterId, character_catalog, character_definition},
    settings::AppSettings,
};
use rune::{El, TextStyle, col, el, row};
use rune_kit::{Combobox, ComboboxOption, TextArea, TextInput};

fn text_field(
    edit: &rune::TextEdit, key: &str, title: String, hint: String, enabled: bool,
    access: impl for<'a> Fn(&'a mut State) -> Option<&'a mut rune::TextEdit> + 'static,
    commit: Option<Field>,
) -> El {
    let mut input = TextInput::new(edit).label(&title).placeholder(hint).width(None).height(38.0)
        .text_style(TextStyle::new(12.0, 400.0)).disabled(!enabled).on_edit_opt(access);
    if let Some(f) = commit { input = input.on_submit(move |s: &mut State, _| s.commit_telegram(f)); }
    let input = input.build(&sk::form_kit()).key(key);
    sk::field_row(title, row().w_full().gap(8.0).items_center().child(col().grow(1.0).min_w(0.0).child(input)))
}
fn secret_field(
    s: &State, input: &rune::SecretInput, key: &str, title: String, hint: String, enabled: bool, toggle: bool,
    access: impl for<'a> Fn(&'a mut State) -> Option<&'a mut rune::SecretInput> + Clone + 'static,
) -> El {
    let secret = sk::secret_line(input, key, &title, hint, enabled, sk::SecretFieldGeometry::Voice, access.clone());
    let mut controls = row().w_full().gap(8.0).items_center().child(col().grow(1.0).min_w(0.0).child(secret));
    if toggle {
        let revealed = input.is_revealed();
        controls = controls.child(sk::button_enabled(
            &format!("{key}-eye"), String::new(), Some(if revealed { '\u{f070}' } else { '\u{f06e}' }), false, enabled, |visual| visual.label(s.t(if revealed { tr::ref_voice_hide_secret() } else { tr::ref_voice_show_secret() }))
            .w(38.0)).on_press(move |s: &mut State, tx: &mut rune::Tx| {
                if let Some(secret) = access(s) { secret.toggle_visibility(); } else { tx.live_only(); }
            }).build());
    }
    sk::field_row(title, controls)
}
fn field(s: &State, key: &str, title: String, hint: String, f: Field, commit: bool, enabled: bool) -> El {
    if f.secret() {
        secret_field(s, s.telegram_ui.secret(f), key, title, hint, enabled, f != Field::Code,
            move |s| Some(s.telegram_ui.secret_mut(f)))
    } else {
        text_field(s.telegram_ui.field(f), key, title, hint, enabled,
            move |s| Some(s.telegram_ui.field_mut(f)), commit.then_some(f))
    }
}
pub fn telegram(s: &State, v: &AppSettings) -> (El, El) {
    let p = &v.speech.tts;
    let editable = !s.settings_locked();
    let live = editable && !s.preview;
    let status = if s.telegram_ui.telegram_status.is_empty() {
        s.t(tr::ref_voice_telegram_disconnected())
    } else {
        s.telegram_ui.telegram_status.clone()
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
                live, |visual| visual
            .w_full())
            .on_press(|s: &mut State| s.telegram_connect()).build(),
        )
        .child(sk::status_pill(
            "settings-telegram-status",
            status.clone(),
            MUTED,
        ));
    match s.telegram_ui.telegram_phase {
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
                        live, |visual| visual
                    .w_full())
                    .on_press(|s: &mut State| s.telegram_auth(Field::Code)).build(),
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
                        live, |visual| visual
                    .w_full())
                    .on_press(|s: &mut State| s.telegram_auth(Field::Password)).build(),
                );
        }
        _ => {}
    }
    if s.telegram_ui.telegram_phase != 0 {
        left = left.child(
            sk::button_enabled(
                "settings-telegram-disconnect",
                s.t(tr::ref_voice_telegram_disconnect()),
                None,
                false,
                live, |visual| visual
            .w_full())
            .on_press(|s: &mut State| {
                s.dispatch(Command::TelegramDisconnect);
            }).build(),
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
            if s.telegram_ui.telegram_phase == 3 {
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

fn portrait_key(id: Option<CharacterId>) -> String {
    format!("settings-cloud-character-{}", id.map(|id| id.as_str()).unwrap_or("all"))
}

fn portrait_reveal(offset: usize, index: usize, slots: usize, count: usize) -> usize {
    let offset = offset.min(count.saturating_sub(slots));
    if index < offset { index } else if index >= offset + slots {
        (index + 1 - slots).min(count.saturating_sub(slots))
    } else { offset }
}

fn portrait_scope_active(s: &State, scope: Option<(u64,u64)>) -> bool {
    s.cloud_editable(scope)
}

fn character_tabs(s: &State, enabled: bool, animate: bool) -> El {
    use rune_kit::headless::{aria_tab, aria_tab_list, RovingFocus, RovingOutcome};
    let characters: Vec<_> = std::iter::once(None)
        .chain(character_catalog().map(|d| Some(d.id)))
        .collect();
    let count = characters.len();
    let slots = s.cloud_voice_ui.character_slots.unwrap_or_else(|| portrait_slots(INITIAL_VOICE_WIDTH, count));
    let offset = s.cloud_voice_ui.character_offset.min(count.saturating_sub(slots));
    let selected_index = characters
        .iter()
        .position(|id| *id == s.cloud_voice_ui.character)
        .unwrap_or(0);
    let position = s.cloud_voice_ui.portrait_position().min(count.saturating_sub(slots) as f32);
    let first = position.floor() as usize;
    let end = (position.ceil() as usize + slots).min(count);
    let shift = (first as f32 - position) * TAB_PITCH;
    let active_x = (first..end).contains(&selected_index)
        .then(|| 16.0 + (selected_index as f32 - position) * TAB_PITCH);
    let scope = s.cloud_scope();
    let edited_character = s.cloud_voice_ui.character;
    let nav_scope = scope;
    let nav_characters = characters.clone();
    let layout_characters = characters.clone();
    let tabs = aria_tab_list(row().gap(8.0).items_start(),
        s.t(tr::ref_voice_api_characters()), Some(rune::Orientation::Horizontal))
        .key("settings-cloud-portrait-tablist")
        .on_key(move |s: &mut State, e, tx| {
            if !portrait_scope_active(s, nav_scope) { return false; }
            let focused = tx.focused().and_then(|k| nav_characters.iter().position(|&id| portrait_key(id) == k));
            let Some(focused) = focused else { return false; };
            let slots = s.cloud_voice_ui.character_slots.unwrap_or(slots);
            let outcome = RovingFocus::horizontal().active(Some(focused)).page_size(slots)
                .space_activates(true).type_ahead_enabled(false)
                .handle_key(e, tx.key_direction(), tx.clock(), count, |_| "", |_| false);
            match outcome {
                RovingOutcome::Moved(index) => {
                    let target = portrait_reveal(s.cloud_voice_ui.character_offset, index, slots, count);
                    s.cloud_voice_ui.move_portraits(target, false, tx);
                    tx.focus(portrait_key(nav_characters[index]), true);
                    true
                }
                RovingOutcome::Activate(index) => {
                    s.cloud_voice_ui.select_character(nav_characters[index]);
                    true
                }
                _ => false,
            }
        })
        .children(
            characters
                .iter()
                .copied()
                .enumerate()
                .skip(first)
                .take(end - first)
                .map(|(index, id)| {
                    let title = char_name(s, id);
                    let selected = s.cloud_voice_ui.character == id;
                    let hovered = s.cloud_voice_ui.character_hover == Some(index);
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
                    let item_scope = scope;
                    let visual = el().key(portrait_key(id))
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
                            s.cloud_voice_ui.character_hover = Some(index);
                        } else if s.cloud_voice_ui.character_hover == Some(index) {
                            s.cloud_voice_ui.character_hover = None;
                        }
                    })
                    .on_press(move |s: &mut State| {
                        if portrait_scope_active(s, item_scope) { s.cloud_voice_ui.select_character(id); }
                    });
                    aria_tab(visual, index, count, selected, enabled)
                }),
        );
    let viewport = el()
        .key("settings-cloud-portrait-viewport")
        .size(slots as f32 * TAB_PITCH, 76.0)
        .clip_rounded(0.0)
        .child(tabs.absolute(shift, 0.0).size((end - first) as f32 * TAB_PITCH, 76.0));
    let viewport = if s.cloud_voice_ui.portraits_moving() {
        viewport.instant_changes()
    } else {
        viewport
    };
    let mut strip = row().gap(8.0).pl(16.0).h(STRIP_HEIGHT).items_start().pt(6.0).child(viewport);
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
                            can_move, |visual| visual
                        .label(if next {
                            s.t(tr::ref_voice_tabs_next())
                        } else {
                            s.t(tr::ref_voice_tabs_prev())
                        })
                        .size(28.0, 32.0)
                        .px(0.0))
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            let offset = s.cloud_voice_ui.character_offset;
                            let target = if next {
                                (offset + 2).min(count.saturating_sub(slots))
                            } else {
                                offset.saturating_sub(2)
                            };
                            s.cloud_voice_ui.move_portraits(target, animate, tx);
                        }).build()
                    }),
            ),
        );
    }
    let name = char_name(s, s.cloud_voice_ui.character);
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
                    s.cloud_voice_ui.character_slots = Some(new_slots);
                    let preferred = tx.focused().and_then(|k| layout_characters.iter().position(|&id| portrait_key(id) == k)).unwrap_or(selected_index);
                    let target = portrait_reveal(s.cloud_voice_ui.character_offset, preferred, new_slots, count);
                    s.cloud_voice_ui.move_portraits(target, false, tx);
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
                                        TextInput::new(&s.cloud_voice_ui.voice_id)
                                            .label(s.t(tr::ref_voice_api_voice_id()))
                                            .placeholder(s.t(tr::ref_voice_api_voice_id()))
                                            .width(None)
                                            .height(38.0)
                                            .disabled(!enabled)
                                            .on_edit_opt(move |s: &mut State| {
                                                (s.cloud_editable(scope) && s.cloud_voice_ui.character == edited_character).then_some(&mut s.cloud_voice_ui.voice_id)
                                            })
                                            .on_submit(move |s: &mut State, _| { if s.cloud_voice_ui.character == edited_character {s.save_remote(scope);} })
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
                                        false, |visual| visual
                                    .label(s.t(tr::ref_voice_api_voice_catalog()))
                                    .w(40.0)).build(),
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

pub fn cloud(s: &State, layer: &mut Vec<El>, animate: bool) -> (El, El) {
    let scope = s.cloud_scope();
    let enabled = s.cloud_editable(scope);
    let live = enabled && s.engine_live();
    let busy = s.cloud_voice_ui.busy() || s.cloud_voice_ui.pending();
    let profiles = s
        .cloud_voice_ui
        .remote
        .as_ref()
        .map(|c| {
            c.presets
                .iter()
                .map(|p| ComboboxOption::new(&p.id, &p.name))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let selected = s.cloud_voice_ui.preset.as_ref();
    let model = selected.map(|p| p.model.as_str()).unwrap_or("");
    let speed = selected.map(|p| p.speed_percent).unwrap_or(100);
    let profile_title = s.t(tr::ref_voice_api_profile());
    let profile = Combobox::new(
        "settings-cloud-profile",
        &s.cloud_voice_ui.profile_combo,
        &profiles,
        |s: &mut State| &mut s.cloud_voice_ui.profile_combo,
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
    .on_choose(move |s: &mut State, id, _| {
        if s.cloud_editable(scope) && let Some(p) = s.cloud_voice_ui.current_preset() {
            s.remote_action(scope, RemoteVoiceAction::SelectWithSave(id.to_string(), p));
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
        &s.cloud_voice_ui.model_combo,
        &models,
        |s: &mut State| &mut s.cloud_voice_ui.model_combo,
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
    .on_choose(move |s: &mut State, id, _| {
        if !s.cloud_editable(scope) || !neuromita::remote_voice::MODEL_IDS.contains(&id) { return; }
        if let Some(p) = &mut s.cloud_voice_ui.preset {
            p.model = id.into();
        }
        s.save_remote(scope);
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
                enabled, |visual| visual
            .w(35.0))
            .on_press(move |s: &mut State| {
                if !s.cloud_editable(scope) { return; }
                if let Some(p) = &mut s.cloud_voice_ui.preset {
                    p.speed_percent = (i32::from(p.speed_percent) + delta).clamp(50, 200) as u16;
                }
                s.save_remote(scope);
            }).build()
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
                        live, |visual| visual
                    .label(s.t(tr::ref_voice_profile_add()))
                    .w(38.0))
                    .on_press(move |s: &mut State| s.remote_action(scope, RemoteVoiceAction::Add)).build(),
                )
                .child(
                    sk::button_enabled(
                        "settings-cloud-delete",
                        String::new(),
                        Some('\u{f1f8}'),
                        false,
                        live && profiles.len() > 1, |visual| visual
                    .label(s.t(tr::ref_voice_profile_delete()))
                    .w(38.0))
                    .on_press(move |s: &mut State| s.remote_action(scope, RemoteVoiceAction::Delete)).build(),
                ),
        )
        .child(text_field(&s.cloud_voice_ui.name, "settings-cloud-name", s.t(tr::ref_voice_api_profile_name()),
            "Fish Audio".into(), enabled, move |s| s.cloud_editable(scope).then_some(&mut s.cloud_voice_ui.name), None))
        .child(secret_field(s, &s.cloud_voice_ui.api_key, "settings-cloud-key", s.t(tr::ref_voice_api_key()),
            s.t(tr::ref_voice_api_key_hint()), enabled, true,
            move |s| s.cloud_editable(scope).then_some(&mut s.cloud_voice_ui.api_key)))
        .child(sk::field_row(model_title, selector))
        .child(sk::hint(s.t(tr::ref_voice_api_usage())))
        .child(stepper)
        .child(
            sk::button_enabled(
                "settings-cloud-save",
                s.t(tr::ref_voice_api_save()),
                Some('\u{f0c7}'),
                false,
                live, |visual| visual
            .w_full())
            .on_press(move |s: &mut State| s.save_remote(scope)).build(),
        )
        .child(character_tabs(s, enabled, animate));
    let sample = TextArea::new(&s.cloud_voice_ui.sample)
        .label(s.t(tr::ref_voice_api_sample()))
        .placeholder(s.t(tr::ref_voice_api_sample()))
        .width(None)
        .rows(3)
        .read_only(busy)
        .on_edit_opt(move |s: &mut State| s.cloud_editable(scope).then_some(&mut s.cloud_voice_ui.sample))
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
        .child(sk::hint(char_name(s, s.cloud_voice_ui.character)))
        .child(sample)
        .child(
            sk::button_enabled(
                "settings-cloud-test-start",
                s.t(tr::ref_voice_api_test_button()),
                Some('\u{f04b}'),
                true,
                live, |visual| visual
            .w_full())
            .on_press(move |s: &mut State| {
                if !s.cloud_editable(scope) { return; }
                if let Some(p) = s.cloud_voice_ui.current_preset() {
                    let value = if s.cloud_voice_ui.sample.text.is_empty() {
                        s.t(tr::ref_voice_api_sample())
                    } else {
                        s.cloud_voice_ui.sample.text.clone()
                    };
                    s.remote_action(scope, RemoteVoiceAction::Preview(value, s.cloud_voice_ui.character, p));
                }
            }).build(),
        )
        .child(
            sk::button_enabled(
                "settings-cloud-test-cancel",
                s.t(tr::ref_voice_api_cancel()),
                None,
                false,
                s.engine_live() && s.cloud_scope_active(scope) && s.cloud_voice_ui.busy(), |visual| visual
            .w_full())
            .on_press(move |s: &mut State| s.remote_action(scope, RemoteVoiceAction::Cancel)).build(),
        )
        .child(sk::hint(s.cloud_voice_ui.status().to_owned()))
        .child(sk::hint(s.t(tr::ref_voice_api_paid())));
    (left, right)
}
