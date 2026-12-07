//! Shared settings controls; geometry and semantic colors follow Slint SettingsTheme/gui_templates.py.
use super::{settings_state::Edit, state::State, theme::*};
use rune::{El, Family, TextStyle, col, el, row, text};

pub fn glyph(code: char, size: f32, color: &str) -> El {
    text(code.to_string())
        .font(TextStyle::new(size, 900.0).family(Family::Named("Font Awesome 6 Free Solid")))
        .color(c(color))
        .a11y_hidden()
}
pub fn static_glyph(code: char, size: f32, color: &str) -> El {
    glyph(code, size, color)
        .key(format!("glyph-{code}-{color}"))
        .instant_changes()
        .transition(rune::Transition::none())
}
pub fn ink(value: impl Into<String>) -> El {
    label(value, 12.0, 400.0, TEXT)
}
pub fn hint(value: impl Into<String>) -> El {
    label(value, 11.0, 400.0, MUTED).wrap()
}
/// A single reserved status line. Busy, success and error text use the same geometry;
/// wrapping details remain available through native help and the live announcement.
pub fn operation_feedback(key: &str, message: Option<(String, &'static str)>) -> El {
    feedback(key, message, rune::Align::Start)
}
pub enum HeaderFeedback {
    Message(String, &'static str),
    Saving(String),
}
pub fn trailing_operation_feedback(key: &str, status: Option<HeaderFeedback>) -> El {
    match status {
        Some(HeaderFeedback::Saving(text)) => feedback_slot(key)
            .justify_end()
            .child(rune_kit::Loader::new().size(16.0).color(c(MUTED)).build(&kit())
                .key("settings-save-spinner")
                .label(&text)
                .help(text)
                .transition(rune::Transition::none())),
        Some(HeaderFeedback::Message(text, color)) => feedback(key, Some((text, color)), rune::Align::End),
        None => feedback_slot(key),
    }
}
fn feedback_slot(key: &str) -> El {
    row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .h(20.0)
        .items_center()
        .role("status")
        .live_region(rune::LiveRegion::Polite)
}
fn feedback(key: &str, message: Option<(String, &'static str)>, align: rune::Align) -> El {
    feedback_slot(key)
        .children(message.map(|(message, color)| {
            label(message.clone(), 12.0, 500.0, color)
                .align(align)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .help_when_truncated(message)
        }))
}
pub fn heading(title: String, description: String, icon: char, large: bool) -> El {
    let (size, font, glyph_size, height) = if large {
        (48.0, 23.0, 27.0, 48.0)
    } else {
        (
            45.0,
            17.0,
            24.0,
            if description.is_empty() { 44.0 } else { 48.0 },
        )
    };
    row()
        .w_full()
        .min_h(height)
        .items_center()
        .gap(if large { 14.0 } else { 13.0 })
        .child(
            el().size(size, size)
                .radius(12.0)
                .fill(c(SETTINGS_HEADING_BG))
                .center()
                .child(static_glyph(icon, glyph_size, ACCENT)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label(title, font, 700.0, TEXT).wrap())
                .child(label(description, if large { 12.0 } else { 11.0 }, 400.0, MUTED).wrap()),
        )
}
pub fn card(key: &str, padding: f32, gap: f32) -> El {
    col()
        .key(key)
        .w_full()
        .radius(14.0)
        .border(1.0, c(SETTINGS_BORDER))
        .fill(c(SETTINGS_PANEL))
        .padding(padding)
        .gap(gap)
}
pub fn button(key: &str, title: String, icon: Option<char>, accent: bool) -> El {
    button_enabled(key, title, icon, accent, true)
}
pub fn button_enabled(
    key: &str,
    title: String,
    icon: Option<char>,
    accent: bool,
    enabled: bool,
) -> El {
    let ink = if enabled { TEXT } else { MUTED };
    let mut b = row()
        .key(key)
        .role("button")
        .label(&title)
        .focusable(enabled)
        .disabled(!enabled)
        .focus_ring(2.0, 1.0, c(ACCENT))
        .h(38.0)
        .px(if title.is_empty() { 0.0 } else { 12.0 })
        .gap(if title.is_empty() { 0.0 } else { 7.0 })
        .center()
        .radius(9.0)
        .fill(c(if accent { ACCENT } else { SETTINGS_BUTTON }))
        .border(
            1.0,
            c(if accent {
                ACCENT
            } else {
                SETTINGS_BUTTON_BORDER
            }),
        )
        .hover_fill(c(if accent {
            ACCENT_HOVER
        } else {
            SETTINGS_BUTTON_HOVER
        }));
    if let Some(icon) = icon {
        b = b.child(glyph(icon, 13.0, ink).key(format!("{key}-glyph")));
    }
    if title.is_empty() { b } else { b.child(label(title, 12.0, 650.0, ink).truncate()) }
}
pub fn switch(s: &State, key: &str, title: String, on: bool, edit: Edit, enabled: bool) -> El {
    switch_control(key,title,on,enabled && !s.settings_locked(),move |s: &mut State| s.edit_settings(edit.clone()))
}
pub fn switch_control(key: &str,title: String,on: bool,enabled: bool,action: impl Fn(&mut State)+'static) -> El { switch_for(key,title,on,enabled,action) }
pub fn switch_for<S: 'static>(key: &str,title: String,on: bool,enabled: bool,action: impl Fn(&mut S)+'static) -> El {
    el().key(key)
        .role("switch")
        .label(title)
        .checked(on)
        .focusable(enabled)
        .disabled(!enabled)
        .focus_ring(2.0, 1.0, c(ACCENT))
        .size(42.0, 22.0)
        .radius(11.0)
        .child(
            el().key("track")
                .size(40.0, 20.0)
                .absolute(1.0, 1.0)
                .radius(10.0)
                .fill(c(if !enabled {
                    SETTINGS_SWITCH_DISABLED
                } else if on {
                    SETTINGS_SWITCH_ON
                } else {
                    SETTINGS_SWITCH_OFF
                })),
        )
        .child(
            el().key("knob")
                .size(16.0, 16.0)
                .absolute(if on { 23.0 } else { 3.0 }, 3.0)
                .radius(8.0)
                .fill(c(if enabled {
                    SETTINGS_SWITCH_KNOB
                } else {
                    SETTINGS_SWITCH_DISABLED_KNOB
                }))
                .border(1.0, c(SETTINGS_SWITCH_KNOB_BORDER))
                .motion(rune::Spring::new(0.14, 0.0)),
        )
        .on_press(move |s: &mut S| if enabled { action(s) })
}
pub fn toggle_row(
    s: &State,
    key: &str,
    title: String,
    description: Option<String>,
    on: bool,
    edit: Edit,
    enabled: bool,
) -> El {
    let mut copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(ink(title.clone()).wrap());
    if let Some(description) = description {
        copy = copy.child(hint(description));
    }
    row()
        .w_full()
        .min_h(26.0)
        .items_center()
        .gap(10.0)
        .child(copy)
        .child(switch(s, key, title, on, edit, enabled))
}
pub fn status_pill(key: &str, message: String, color: &str) -> El {
    row()
        .key(key)
        .w_full()
        .h(36.0)
        .radius(9.0)
        .border(1.0, c(SETTINGS_BORDER))
        .fill(c(SETTINGS_FIELD))
        .px(12.0)
        .items_center()
        .gap(8.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(c(color)))
        .child(label(message, 11.0, 400.0, color).truncate().grow(1.0))
}
pub fn field_trigger(s: &State, key: &str, value: String, badge: Option<String>) -> El {
    field_trigger_with(key, value, badge, s.assets.icon("down", 11.0, ACCENT), false)
}

pub fn field_trigger_with_overflow_help(s: &State, key: &str, value: String) -> El {
    field_trigger_with(key, value, None, s.assets.icon("down", 11.0, ACCENT), true)
}

pub fn loading_field_trigger(s: &State, key: &str) -> El {
    busy_field_trigger(key, s.t(super::strings::settings_choices_loading()), None)
}

pub fn busy_field_trigger(key: &str, value: String, badge: Option<String>) -> El {
    field_trigger_with(
        key,
        value,
        badge,
        rune_kit::Loader::new().size(14.0).color(c(ACCENT)).build(&kit())
            .key(format!("{key}-loader")),
        false,
    )
}

pub fn worker_choices_loading(s: &State) -> bool {
    !s.preview && s.inventory.is_none() && s.worker_catalog_error.is_none()
        && matches!(s.connection, super::state::Connection::Connecting | super::state::Connection::Connected(_))
}

fn field_trigger_with(key: &str, value: String, badge: Option<String>, end: El, overflow_help: bool) -> El {
    let text = if overflow_help {
        ink(value.clone()).key("text").truncate().help_when_truncated(value)
    } else {
        ink(value).truncate()
    };
    let mut r = row()
        .key(key)
        .w_full()
        .h(38.0)
        .radius(10.0)
        .fill(c(SETTINGS_FIELD))
        .border(1.0, c(SETTINGS_FIELD_BORDER))
        .px(10.0)
        .items_center()
        .gap(8.0)
        .child(text);
    if let Some(b) = badge {
        r = r.child(
            el().radius(5.0)
                .border(1.0, c(SETTINGS_FIELD_BORDER))
                .fill(c(SETTINGS_BUTTON))
                .px(6.0)
                .py(4.0)
                .child(label(b, 10.0, 400.0, TEXT)),
        );
    }
    r.child(spacer()).child(end)
}
pub fn collapsible(
    s: &State,
    key: &'static str,
    title: String,
    subtitle: Option<String>,
    icon: char,
    default_open: bool,
    content: El,
) -> El {
    collapsible_trailing(s,key,title,subtitle,icon,default_open,None,content)
}
pub fn collapsible_trailing(s: &State, key: &'static str, title: String, subtitle: Option<String>, icon: char, default_open: bool, trailing: Option<El>, content: El) -> El {
    let open = s
        .settings_ui
        .expanded
        .get(key)
        .copied()
        .unwrap_or(default_open);
    let h = if subtitle.is_some() { 60.0 } else { 48.0 };
    let mut copy =
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(label(title.clone(), 12.0, 800.0, TEXT));
    if let Some(subtitle) = subtitle {
        copy = copy.child(hint(subtitle));
    }
    let header = row()
        .key(format!("settings-section-{key}"))
        .role("button")
        .label(title)
        .expanded(open)
        .focusable(true)
        .focus_ring(2.0, 1.0, c(ACCENT))
        .min_h(h)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .hover_fill(c(SETTINGS_HEADER_HOVER))
        .child(
            el().size(26.0, 26.0)
                .radius(9.0)
                .fill(c(SETTINGS_ICON_BG))
                .border(1.0, c(SETTINGS_ICON_BORDER))
                .center()
                .child(glyph(icon, 14.0, ICON)),
        )
        .child(copy)
        .children(trailing)
        .child(glyph(
            if open { '\u{f078}' } else { '\u{f054}' },
            13.0,
            SETTINGS_ARROW,
        ))
        .on_press(move |s: &mut State| {
            s.settings_ui.expanded.insert(key, !open);
        });
    let root = col()
        .key(format!("settings-group-{key}"))
        .w_full()
        .radius(14.0)
        .border(1.0, c(SETTINGS_BORDER))
        .fill(c(SETTINGS_SECTION))
        .clip_rounded(14.0)
        .child(header);
    if open {
        root.child(
            col()
                .w_full()
                .fill(c(SETTINGS_SECTION_CONTENT))
                .px(20.0)
                .pt(8.0)
                .pb(16.0)
                .child(content),
        )
    } else {
        root
    }
}
pub fn value_row(title: String, value: String) -> El {
    row()
        .min_h(26.0)
        .gap(10.0)
        .items_center()
        .child(ink(title).grow(1.0).wrap())
        .child(ink(value).wrap())
}

pub fn field_row(title: String, control: El) -> El {
    row()
        .w_full()
        .h(42.0)
        .items_center()
        .gap(8.0)
        .child(ink(title).w(145.0).wrap())
        .child(col().grow(1.0).min_w(0.0).child(control))
}
pub fn form_kit() -> rune_kit::Kit {
    let mut k = kit();
    k.c.bg_base = c(SETTINGS_FIELD);
    k.c.surface_base = c(SETTINGS_FIELD);
    k.c.border_base = c(SETTINGS_FIELD_BORDER);
    k.c.text_faint = c(MUTED);
    k.radius.md = 10.0;
    k
}

/// QLineEdit geometry used in editor forms. Keep the actual input on the centered text line.
pub fn line_edit<S: 'static>(edit: &rune::TextEdit, key: &str, title: &str, placeholder: String, enabled: bool, secure: bool, revealed: bool, access: impl for<'a> Fn(&'a mut S) -> &'a mut rune::TextEdit + 'static) -> El {
    line_edit_changed(edit,key,title,placeholder,enabled,secure,revealed,access,None)
}
pub fn line_edit_changed<S: 'static>(edit: &rune::TextEdit, key: &str, title: &str, placeholder: String, enabled: bool, secure: bool, revealed: bool, access: impl for<'a> Fn(&'a mut S) -> &'a mut rune::TextEdit + 'static, change: Option<fn(&mut S,&mut rune::Tx)>) -> El {
    let mut kit = form_kit();
    kit.metrics.field = Some(rune_kit::FieldMetrics { padding_x: 12.0, radius: 7.0, ..rune_kit::FieldMetrics::kit(&kit) });
    let mut field = rune_kit::TextInput::new(edit).label(title).placeholder(placeholder).width(None).height(40.0)
        .text_style(TextStyle::new(12.0,400.0).lh(18.0)).disabled(!enabled).on_edit(access);
    if secure { field = field.secure().revealed(revealed); }
    if let Some(change)=change {field=field.on_change(change);}
    field.build(&kit).key(key)
}

pub fn read_only_field(key: &str, title: &str, value: String, arrow: bool) -> El {
    row().key(key).role(if arrow { "combobox" } else { "textbox" }).label(title).disabled(true).w_full().min_w(0.0).h(40.0).px(12.0).gap(8.0).items_center()
        .radius(7.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER))
        .child(label(value,12.0,400.0,MUTED).truncate().grow(1.0).min_w(0.0))
        .children(arrow.then(|| glyph('\u{f078}',12.0,MUTED)))
}

/// QSpinBox-style shared control. The caller owns validation, stepping and durable writes.
pub fn spinbox<S: 'static>(edit: &rune::TextEdit, key: &str, title: &str, enabled: bool,
    access: impl for<'a> Fn(&'a mut S) -> &'a mut rune::TextEdit + 'static,
    commit: impl Fn(&mut S, i32) + Clone + 'static) -> El {
    let mut kit = form_kit();
    kit.c.bg_base = c(TRANSPARENT);
    kit.c.surface_base = c(TRANSPARENT);
    kit.c.border_base = c(TRANSPARENT);
    let input = rune_kit::TextInput::new(edit).label(title).width(None).height(34.0)
        .text_style(TextStyle::new(12.0,400.0).lh(18.0)).disabled(!enabled);
    let input = if enabled {
        let submit = commit.clone();
        let key_commit = commit.clone();
        input.on_edit(access)
            .on_submit(move |s: &mut S, _| submit(s, 0))
            .on_key(move |s: &mut S, e, _| match e.key {
                rune::Key::Up => { key_commit(s, 1); true }
                rune::Key::Down => { key_commit(s, -1); true }
                _ => false,
            })
    } else {
        input
    };
    let input = input.build(&kit).key(format!("{key}-value"));
    let surface = c(SETTINGS_SPIN_ARROWS);
    row().w(110.0).h(36.0).radius(8.0).clip_rounded(8.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER)).items_center()
        .child(col().grow(1.0).min_w(0.0).h(34.0).radius(7.0).fill(surface).child(input))
        .child(col().w(18.0).gap(0.0).fill(surface).children([(1, "up", '\u{f077}'), (-1, "down", '\u{f078}')].into_iter().map(|(step, dir, icon)| {
            let arrow = el().key(format!("{key}-{dir}")).role("button")
                .label(if step > 0 { "+" } else { "\u{2212}" })
                .focusable(enabled).disabled(!enabled)
                .size(18.0, 17.0).center()
                .child(glyph(icon, 8.0, MUTED).layer_opacity(if enabled { 1.0 } else { 0.5 }));
            if enabled {
                let commit = commit.clone();
                arrow.hover_fill(c(SETTINGS_BUTTON_HOVER)).on_press(move |s: &mut S| commit(s, step))
            } else {
                arrow
            }
        })))
}

/// Original ASR-style setting row: icon, two-line copy, trailing control.
pub fn icon_setting_row(
    key: &str,
    title: String,
    hint_text: String,
    icon: char,
    control: El,
) -> El {
    row()
        .key(key)
        .w_full()
        .min_h(52.0)
        .radius(10.0)
        .border(1.0, c(SETTINGS_ASR_ROW_BORDER))
        .fill(c(SETTINGS_ASR_ROW))
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .child(
            el().size(36.0, 36.0)
                .radius(10.0)
                .fill(c(SETTINGS_HEADING_BG))
                .center()
                .child(glyph(icon, 17.0, ACCENT)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(label(title, 13.0, 600.0, TEXT).wrap())
                .child(label(hint_text, 12.0, 400.0, MUTED).wrap()),
        )
        .child(control)
}
pub fn checkbox(
    s: &State,
    key: &str,
    title: String,
    checked: bool,
    edit: Edit,
    enabled: bool,
) -> El {
    let enabled = enabled && !s.settings_locked();
    el().key(key)
        .role("checkbox")
        .label(title)
        .checked(checked)
        .focusable(enabled)
        .disabled(!enabled)
        .focus_ring(2.0, 1.0, c(ACCENT))
        .size(20.0, 20.0)
        .radius(5.0)
        .center()
        .border(1.0, c(if checked { ACCENT_HOVER } else { MUTED }))
        .fill(c(if checked { ACCENT } else { SETTINGS_FIELD }))
        .children(checked.then(|| glyph('\u{f00c}', 11.0, TEXT)))
        .on_press(move |s: &mut State| s.edit_settings(edit.clone()))
}
