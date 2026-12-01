//! PyQt API workspace (two panes, 9pt splitter, fixed toolbar and independent editor tabs).
use super::super::{
    api_state::{Field, Flag, Target}, settings_kit as sk, state::State, strings as tr, theme::*,
};
use crate::desktop_common::runtime::PresetEditorAction as Action;
use neuromita::{generation::PresetId, presentation::{PresetView, PresetsPresenter, ProviderOption}};
use rune::{Cursor, El, Phase, ScrollSpec, TextStyle, col, el, row, text_input};
use rune_kit::{Menu, MenuItem, TextInput};

fn editable(s: &State) -> bool { !s.api_ui.busy() && s.api_ui.selected.is_some() }
fn live(s: &State) -> bool { !s.preview && !s.api_ui.busy() && matches!(s.connection, super::super::state::Connection::Connected(_)) }
fn input(s: &State, f: Field, key: &str, title: &str, hint: String, enabled: bool) -> El {
    let edit = sk::line_edit(s.api_ui.field(f), key, title, hint, enabled, f == Field::Key, s.api_ui.revealed,
        move |s: &mut State| s.api_ui.field_mut(f));
    if f != Field::Key { return edit; }
    row().w_full().items_center().gap(6.0)
        .child(col().grow(1.0).min_w(0.0).child(edit))
        .child(el().key("api-key-eye").role("button").label(s.t(tr::api_toggle_key())).size(30.0, 40.0)
            .center().radius(5.0).focusable(enabled).disabled(!enabled).hover_fill(c(SETTINGS_BUTTON_HOVER))
            .child(sk::glyph(if s.api_ui.revealed { '\u{f070}' } else { '\u{f06e}' }, 16.0, MUTED))
            .on_press(|s: &mut State| s.api_ui.revealed = !s.api_ui.revealed))
}
fn link(_s: &State, title: String, url: &'static str) -> El {
    let enabled = url.starts_with("https://");
    label(title.clone(), 12.0, 400.0, if enabled { ACCENT_HOVER } else { MUTED }).role("link").label(title)
        .focusable(enabled).disabled(!enabled).on_press_tx(move |s: &mut State, tx| {
            if enabled && tx.open_url(url).is_err() { s.api_ui.error = Some(s.t(tr::api_unavailable())); }
        })
}
fn field(s: &State, f: Field, key: &str, title: String, hint: String, help: Option<El>, enabled: bool) -> El {
    col().grow(1.0).min_w(0.0).gap(6.0)
        .child(row().w_full().items_center().gap(6.0)
            .child(label(title.clone(), 12.0, 400.0, if s.api_ui.field_dirty(f) { ACCENT_HOVER } else { TEXT }).wrap())
            .child(spacer()).children(help))
        .child(input(s, f, key, &title, hint, enabled))
}
fn badge(text: String, bg: &str, fg: &str, padding: f32) -> El {
    el().h(14.0).px(padding).radius(3.0).fill(c(bg)).center().child(label(text, 9.0, 700.0, fg))
}
fn provider_item(s: &State, p: Option<&ProviderOption>, name: &str) -> El {
    let mut item = row().min_w(0.0).gap(6.0).items_center()
        .child(s.assets.provider(p.map(|p| p.icon).unwrap_or(""), 20.0).mr(4.0))
        .child(label(name, 12.0, 400.0, TEXT).truncate());
    if let Some(p) = p {
        match p.badge_kind {
            "local" => item = item.child(badge("LOCAL".into(), PROVIDER_LOCAL, PROVIDER_LOCAL_TEXT, 5.0)),
            "ru" => item = item.child(badge("RU".into(), PROVIDER_RU, "#FFFFFF", 5.0)),
            "subscription" => item = item.child(badge(s.t(tr::api_subscription()), ACCENT, "#FFFFFF", 4.0)),
            _ => {}
        }
        if p.badge_kind != "local" {
            if matches!(p.pricing, "free" | "mixed") { item = item.child(badge("FREE".into(), PROVIDER_FREE, "#FFFFFF", 4.0)); }
            if matches!(p.pricing, "paid" | "mixed") { item = item.child(sk::glyph('\u{f155}', 12.0, PROVIDER_PAID)); }
        }
    }
    item
}
fn provider_menu_kit() -> rune_kit::Kit {
    let mut kit = sk::form_kit();
    kit.metrics.popup_row = Some(rune_kit::PopupRowMetrics { height: 32.0, radius: 0.0 });
    kit.c.hover = c(ACCENT_SOFT);
    kit
}
fn template(s: &State, layer: &mut Vec<El>) -> El {
    let provider = s.api_ui.provider();
    let title = s.t(tr::api_template());
    let name = provider.map(|p| p.name.to_owned()).unwrap_or_else(|| s.t(tr::api_no_template()));
    let trigger = row().key("api-provider-value").role("combobox").label(&title).h(40.0).w_full().min_w(0.0)
        .radius(7.0).border(1.0, c(SETTINGS_BORDER)).fill(c(SETTINGS_FIELD)).px(12.0).gap(10.0).items_center()
        .focusable(editable(s)).disabled(!editable(s)).child(s.assets.provider(provider.map(|p| p.icon).unwrap_or(""), 18.0))
        .child(label(name, 12.0, 400.0, TEXT).truncate().grow(1.0))
        .child(sk::glyph(if s.api_ui.provider_open { '\u{f077}' } else { '\u{f078}' }, 12.0, ACCENT))
        .on_press(|s: &mut State| s.api_ui.provider_open = !s.api_ui.provider_open);
    let none = s.t(tr::api_no_template());
    let mut menu = Menu::new("api-provider").trigger(trigger).min_width(310.0).padding(0.0).surface_fill(c(SETTINGS_PANEL)).open(s.api_ui.provider_open)
        .on_close(|s: &mut State| s.api_ui.provider_open = false)
        .item(MenuItem::new("").a11y_label(none.clone()).key("api-provider-none")
            .lead(provider_item(s, None, &none)).state(if s.api_ui.template.is_empty() { rune_kit::State::Hover } else { rune_kit::State::Rest })
            .on_select(|s: &mut State| { s.api_ui.choose_template(""); s.api_ui.provider_open = false; }));
    if let Some(catalog) = &s.api_ui.catalog {
        for p in &catalog.providers {
            let id = p.id;
            let item = MenuItem::new("").a11y_label(p.name).key(format!("api-provider-{id}"))
                .lead(provider_item(s, Some(p), p.name)).state(if s.api_ui.template == id { rune_kit::State::Hover } else { rune_kit::State::Rest })
                .disabled(!p.supported)
                .on_select(move |s: &mut State| { s.api_ui.choose_template(id); s.api_ui.provider_open = false; });
            menu = menu.item(item);
        }
    }
    col().grow(1.0).min_w(0.0).gap(6.0)
        .child(row().w_full().items_center().gap(6.0).child(label(title, 12.0, 400.0, TEXT).wrap()).child(spacer())
            .children(provider.filter(|p| !p.documentation.is_empty()).map(|p| link(s, s.t(tr::api_documentation()), p.documentation))))
        .child(menu.build(&provider_menu_kit(), layer))
}
fn preset_card(s: &State, p: &PresetView, index: usize, total: usize, active: Option<PresetId>, layer: &mut Vec<El>) -> El {
    let id = p.id;
    let current = s.api_ui.selected == Some(id);
    let mut name = row().w_full().items_center().gap(6.0)
        .child(label(p.name.clone(), 14.0, 700.0, TEXT).truncate());
    if active == Some(id) { name = name.child(el().key(format!("api-active-dot-{}", id.0)).size(9.0,9.0).radius(4.5).fill(c(SUCCESS))); }
    if current && s.api_ui.dirty() { name = name.child(label("•", 14.0, 700.0, ACCENT_HOVER)); }
    let icon = s.api_ui.catalog.as_ref().and_then(|c| c.providers.iter().find(|t| t.id == p.template_id)).map(|t| t.icon).unwrap_or(p.provider);
    let actions = Menu::new(format!("api-actions-{}", id.0))
        .trigger(el().role("button").label(s.t(tr::api_actions())).size(24.0, 30.0).radius(6.0).center()
            .focusable(!s.api_ui.busy()).disabled(s.api_ui.busy()).hover_fill(c(SETTINGS_BUTTON_HOVER))
            .child(sk::glyph('\u{f142}', 15.0, MUTED)).on_press(move |s: &mut State| s.api_ui.menu = Some(id)))
        .min_width(190.0).open(s.api_ui.menu == Some(id)).on_close(|s: &mut State| s.api_ui.menu = None)
        .item(MenuItem::new(s.t(tr::api_use())).disabled(!live(s) || !p.configured || active == Some(id)).on_select(move |s: &mut State| s.api_mutate(Action::Activate(id))))
        .item(MenuItem::new(s.t(tr::api_move_up())).disabled(!live(s) || index == 0).on_select(move |s: &mut State| s.api_mutate(Action::Move(id, -1))))
        .item(MenuItem::new(s.t(tr::api_move_down())).disabled(!live(s) || index + 1 == total).on_select(move |s: &mut State| s.api_mutate(Action::Move(id, 1))))
        .item(MenuItem::new(s.t(tr::api_delete())).danger(true).disabled(!live(s) || (current && s.api_ui.dirty())).on_select(move |s: &mut State| s.api_ui.delete = Some(id)))
        .build(&sk::form_kit(), layer);
    row().key(format!("api-preset-{}", id.0)).w_full().h(56.0).radius(10.0)
        .border(1.0, c(if current { ACCENT } else { SETTINGS_BORDER })).fill(c(if current { SETTINGS_HEADING_BG } else { SETTINGS_FIELD }))
        .px(12.0).gap(10.0).items_center().hover_fill(c(SETTINGS_BUTTON_HOVER))
        .child(row().key(format!("api-select-{}", id.0)).role("button").label(&p.name).grow(1.0).min_w(0.0).h_full().gap(10.0).items_center()
            .focusable(!s.api_ui.busy()).disabled(s.api_ui.busy()).child(s.assets.provider(icon, 26.0))
            .child(col().grow(1.0).min_w(0.0).gap(2.0).child(name)
                .child(label(if p.model.is_empty() { s.t(tr::api_not_configured()) } else { p.model.clone() }, 12.0, 400.0, MUTED).truncate()))
            .on_press(move |s: &mut State| s.api_request_target(Target::Select(id))))
        .child(actions)
}
fn sidebar(s: &State, width: f32, layer: &mut Vec<El>) -> El {
    let query = s.api_ui.search.text.trim().to_lowercase();
    let active = s.settings.as_ref().map(|settings| settings.values.presets.active);
    let mut cards = col().w_full().gap(6.0);
    if let Some(catalog) = &s.api_ui.catalog {
        let mut count = 0;
        for (i,p) in catalog.records.iter().enumerate() {
            if query.is_empty() || [&p.name, &p.model, &p.endpoint].into_iter().any(|v| v.to_lowercase().contains(&query)) || p.provider.to_lowercase().contains(&query) {
                count += 1; cards = cards.child(preset_card(s, p, i, catalog.records.len(), active, layer));
            }
        }
        if count == 0 { cards = cards.child(col().w_full().center().py(28.0).gap(8.0)
            .child(sk::hint(s.t(if query.is_empty() { tr::api_empty() } else { tr::api_no_matches() })))
            .children(query.is_empty().then(|| sk::hint(s.t(tr::api_empty_hint()))))); }
    } else { cards = cards.child(sk::hint(s.t(tr::settings_waiting()))); }
    let search = TextInput::new(&s.api_ui.search).label(s.t(tr::api_search())).placeholder(s.t(tr::api_search()))
        .width(None).height(40.0).text_style(TextStyle::new(12.0,400.0)).leading_icon(&rune_kit::glyphs::SEARCH)
        .on_edit(|s: &mut State| &mut s.api_ui.search).build(&sk::form_kit()).key("api-search");
    col().key("api-sidebar").w(width).h_full().min_h(0.0).radius(12.0).border(1.0, c(SETTINGS_BORDER))
        .fill(c(SETTINGS_PANEL)).px(10.0).pt(14.0).pb(10.0).gap(10.0)
        .child(row().w_full().h(40.0).items_center().gap(10.0)
            .child(col().grow(1.0).min_w(0.0).child(search))
            .child(sk::button_enabled("api-add", s.t(tr::api_add()), None, true, live(s)).h(40.0).on_press(|s: &mut State| s.api_request_target(Target::Create))))
        .child(col().key("api-list-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(cards))
}
fn header(s: &State) -> El {
    let provider = s.api_ui.provider();
    let active = s.api_ui.selected.is_some_and(|id| s.settings.as_ref().is_some_and(|settings| settings.values.presets.active == id));
    let dirty = s.api_ui.dirty();
    let title = &s.api_ui.field(Field::Name).text;
    let mut name = row().w_full().min_w(0.0).gap(6.0).items_center()
        .child(label(if title.is_empty() { s.t(tr::api_new()) } else { title.clone() }, 18.0, 700.0, TEXT).truncate().shrink().min_w(0.0));
    if active { name = name.child(el().key("api-active-tag").radius(9.0).h(24.0).px(9.0).center().fill(c(SETTINGS_BUTTON)).border(1.0,c(SETTINGS_BORDER)).child(label(s.t(tr::api_active()),11.0,600.0,SUCCESS))); }
    let mut h = row().key("api-editor-header").w_full().h(69.0).radius(10.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER)).px(18.0).gap(12.0).items_center()
        .child(s.assets.provider(provider.map(|p| p.icon).unwrap_or(""), 38.0))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(name)
            .child(label(provider.map(|p| p.name.to_owned()).unwrap_or_else(|| s.t(tr::api_provider_missing())),12.0,400.0,MUTED).truncate()))
        .child(if s.api_ui.checking.is_some() {
            sk::button("api-check-cancel", s.t(tr::api_check_cancel()), None, false).h(40.0).on_press(|s: &mut State| s.api_cancel_check())
        } else {
            sk::button_enabled("api-check", s.t(tr::api_check()), Some('\u{f0c1}'), false, live(s) && s.api_ui.can_check()).h(40.0).on_press(|s: &mut State| s.api_check())
        });
    if dirty { h = h.child(sk::button_enabled("api-cancel", s.t(tr::api_cancel_edit()), Some('\u{f2ea}'), false, editable(s)).h(40.0).on_press(|s: &mut State| s.api_ui.discard())); }
    h.child(sk::button_enabled("api-save", s.t(tr::api_save()), Some('\u{f0c7}'), dirty, live(s) && dirty && !s.api_ui.conflict() && s.api_ui.edit().is_ok()).h(40.0).on_press(|s: &mut State| s.api_save()))
}
fn tabs(s: &State) -> El {
    row().key("api-editor-tabs").h(46.0).w_full().corners([11.0,11.0,0.0,0.0]).clip_corners([11.0,11.0,0.0,0.0]).fill(c(SETTINGS_FIELD)).items_center().children([
        (false, s.t(tr::api_connection()), '\u{f0c1}', "api-tab-connection"),
        (true, s.t(tr::api_generation()), '\u{f1de}', "api-tab-generation"),
    ].into_iter().map(|(generation,title,icon,key)| {
        let selected = s.api_ui.generation == generation;
        row().key(key).role("tab").label(&title).h(46.0).px(22.0).gap(9.0).corners(if generation { [0.0;4] } else { [11.0,0.0,0.0,0.0] }).items_center().focusable(true)
            .fill(c(if selected { SETTINGS_BUTTON } else { TRANSPARENT })).hover_fill(c(SETTINGS_BUTTON_HOVER))
            .child(sk::glyph(icon,14.0,MUTED)).child(label(title,12.0,600.0,if selected { TEXT } else { MUTED }))
            .child(el().pin(Some(0.0),None,Some(0.0),Some(0.0)).h(2.0).fill(c(if selected { ACCENT } else { TRANSPARENT })))
            .on_press(move |s: &mut State| { s.api_ui.generation = generation; s.api_ui.close_popups(); })
    }))
}
fn endpoint_segment(s: &State, field: Field, key: &str, enabled: bool) -> El {
    let edit = s.api_ui.field(field);
    let scheme = field == Field::Scheme;
    let mut e = text_input(edit, TextStyle::new(12.0,400.0).lh(18.0)).key(key).label(if scheme { "HTTPS" } else { "Server address" })
        .single_line().h(24.0).align_y(rune::Align::Center).px(1.0)
        .color(c(if enabled { TEXT } else { MUTED })).caret(c(TEXT), c(ACCENT_SOFT))
        .border_sides([0.0,0.0,1.0,0.0], c(if edit.focused { ACCENT } else { SETTINGS_FIELD_BORDER }))
        .focusable(enabled).disabled(!enabled).on_edit(move |s: &mut State| s.api_ui.field_mut(field))
        .on_input_paste(|s: &mut State, content, tx| {
            if let Some((secure, address)) = PresetsPresenter::local_endpoint_parts(&s.api_ui.template, content.text().trim()) {
                s.api_ui.field_mut(Field::Scheme).replace_text(if secure { "s" } else { "" });
                let edit = s.api_ui.field_mut(Field::Endpoint);
                edit.replace_text(address);
                let end = edit.text.len();
                edit.set_selection(end,end);
                tx.focus("api-url-address", true);
                true
            } else { false }
        })
        .on_input_key(move |s: &mut State, event, tx| {
            let edit = s.api_ui.field(field);
            if edit.anchor != edit.focus { return false; }
            if event.is_command('c') {
                if let Some(endpoint) = s.api_ui.endpoint() { tx.copy(endpoint); }
                return true;
            }
            if event.mods.cmd || event.mods.shift || event.mods.alt { return false; }
            if !scheme && edit.focus == 0 && matches!(event.key, rune::Key::Left | rune::Key::Backspace) {
                let edit = s.api_ui.field_mut(Field::Scheme);
                if matches!(event.key, rune::Key::Backspace) { edit.replace_text(""); }
                let end = edit.text.len();
                edit.set_selection(end,end);
                tx.focus("api-url-scheme", true);
                return true;
            }
            if scheme && edit.focus == edit.text.len() && matches!(event.key,rune::Key::Right) {
                s.api_ui.field_mut(Field::Endpoint).set_selection(0,0);
                tx.focus("api-url-address", true);
                return true;
            }
            false
        });
    if !scheme {
        e = e.w_fit().min_w(22.0).max_w(360.0).shrink().placeholder("127.0.0.1:1234",c(MUTED)).animate_edit_layout()
            .on_input_change(|s: &mut State, _| s.api_ui.normalize_local_paste());
    } else {
        e = e.w(12.0).align(rune::Align::Center).on_input_change(|s: &mut State, tx| {
            let secure = s.api_ui.field(Field::Scheme).text.contains('s');
            s.api_ui.field_mut(Field::Scheme).replace_text(if secure { "s" } else { "" });
            if secure { s.api_ui.field_mut(Field::Endpoint).set_selection(0,0); tx.focus("api-url-address", true); }
        });
    }
    e
}
fn endpoint(s: &State, enabled: bool) -> El {
    let title = s.t(tr::api_url());
    let value = if let Some(path) = PresetsPresenter::local_request_path(&s.api_ui.template) {
        row().key("api-url").w_full().min_w(0.0).h(40.0).px(11.0).items_center().radius(10.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER))
            .child(label("http",12.0,400.0,SUBTLE))
            .child(endpoint_segment(s, Field::Scheme,"api-url-scheme",enabled))
            .child(label("://",12.0,400.0,SUBTLE))
            .child(endpoint_segment(s, Field::Endpoint,"api-url-address",enabled))
            .child(label(path,12.0,400.0,SUBTLE)).child(spacer())
    } else if PresetsPresenter::endpoint_editable(&s.api_ui.template) {
        input(s,Field::Endpoint,"api-url",&title,s.t(tr::api_url_placeholder()),enabled)
    } else {
        sk::read_only_field("api-url", &title, s.api_ui.display_url(), false)
    };
    col().w_full().gap(6.0).child(label(title,12.0,400.0,if s.api_ui.field_dirty(Field::Endpoint) || s.api_ui.field_dirty(Field::Scheme) { ACCENT_HOVER } else { TEXT })).child(value)
}
fn connection(s: &State, layer: &mut Vec<El>) -> El {
    let provider = s.api_ui.provider();
    let enabled = editable(s);
    let configured = !s.api_ui.template.is_empty();
    let mut body = col().key("api-connection-content").w_full().padding(20.0).gap(16.0)
        .child(row().w_full().gap(16.0).items_start()
            .child(field(s,Field::Name,"api-name",s.t(tr::api_name()),s.t(tr::api_name()),None,enabled))
            .child(template(s,layer)))
        .child(endpoint(s, enabled));
    body = body.child(row().w_full().gap(16.0).items_start()
        .child(field(s,Field::Model,"api-model",s.t(tr::api_model()),s.t(tr::api_model_placeholder()),provider.filter(|p| !p.models_url.is_empty()).map(|p| link(s,s.t(tr::api_models_link()),p.models_url)),enabled && configured))
        .child(field(s,Field::Key,"api-key",s.t(tr::api_key()),s.t(tr::api_key_placeholder()),provider.filter(|p| !p.credentials_url.is_empty()).map(|p| link(s,s.t(tr::api_key_link()),p.credentials_url)),enabled && configured)));
    if s.api_ui.record().is_some_and(|p| p.credential_error.is_some()) && !s.api_ui.field_dirty(Field::Key) { body = body.child(sk::hint(s.t(tr::api_credential_unavailable()))); }
    body = body.child(sk::collapsible(s,"api-reserve-keys",s.t(tr::api_reserve_keys()),Some(s.t(tr::api_reserve_note())),'\u{f084}',false,sk::hint(s.t(tr::api_reserve_keys_disabled()))))
        .child(sk::collapsible(s,"api-advanced",s.t(tr::api_advanced()),Some(s.t(tr::api_advanced_note())),'\u{f1de}',false,
            col().w_full().gap(10.0).child(sk::value_row(s.t(tr::api_request_format()),provider.map(|p| p.schema_label).unwrap_or("—").into()))
                .child(row().w_full().gap(8.0).items_center()
                    .child(sk::hint(format!("{}: {}",s.t(tr::pipeline_summary()),s.api_ui.transforms.len())).grow(1.0))
                    .children(PresetsPresenter::pipeline_editable(&s.api_ui.template).then(|| sk::button_enabled("api-pipeline",s.t(tr::api_pipeline()),Some('\u{f1de}'),false,enabled).on_press(|s: &mut State| s.api_ui.open_pipeline()))))))
        .children((s.api_ui.template == "openrouter").then(|| sk::collapsible(s,"api-routing",s.t(tr::api_routing()),None,'\u{f074}',false,sk::hint(s.t(tr::api_unavailable())))))
        .child(sk::collapsible(s,"api-fallbacks",s.t(tr::api_fallbacks()),Some(s.t(tr::api_reserve_provider_note())),'\u{f074}',false,sk::hint(s.t(tr::api_fallbacks_disabled()))));
    body
}
fn checkbox(s: &State, key: String, flag: Flag, enabled: bool) -> El {
    let on = s.api_ui.flag(flag);
    el().key(key).role("checkbox").label(s.t(tr::api_send_parameter())).checked(on).size(18.0,18.0).radius(4.0).center()
        .fill(c(if on { ACCENT } else { SETTINGS_FIELD })).border(1.0,c(if on { ACCENT } else { SETTINGS_FIELD_BORDER }))
        .focusable(enabled).disabled(!enabled).opacity(if enabled { 1.0 } else { 0.55 }).children(on.then(|| sk::glyph('\u{f00c}',11.0,TEXT)))
        .on_press(move |s: &mut State| s.api_ui.toggle(flag))
}
fn advanced_control(s: &State, id: &'static str, title: &str, enabled: bool, layer: &mut Vec<El>) -> El {
    let key = format!("api-param-{id}");
    let edit = s.api_ui.advanced_field(id);
    if id == "thinking_level" {
        let trigger = row().key(key).role("combobox").label(title).h(40.0).w_full().radius(7.0).border(1.0,c(SETTINGS_BORDER)).fill(c(SETTINGS_FIELD)).px(12.0).items_center().focusable(enabled).disabled(!enabled)
            .child(label(edit.text.clone(),12.0,400.0,if enabled { TEXT } else { MUTED }).grow(1.0)).child(sk::glyph('\u{f078}',12.0,MUTED))
            .on_press(|s: &mut State| s.api_ui.level_open = !s.api_ui.level_open);
        let mut menu = Menu::new("api-level").trigger(trigger).open(s.api_ui.level_open).min_width(180.0).on_close(|s: &mut State| s.api_ui.level_open = false);
        for level in ["minimal","low","medium","high"] { menu = menu.item(MenuItem::new(level).checked(edit.text == level).on_select(move |s: &mut State| { s.api_ui.advanced_field_mut("thinking_level").replace_text(level); s.api_ui.level_open = false; })); }
        menu.build(&sk::form_kit(),layer)
    } else if id == "include_thoughts" {
        let on = edit.text == "true";
        row().key(key).role("checkbox").label(title).checked(on).w_full().h(40.0).items_center().gap(8.0).focusable(enabled).disabled(!enabled)
            .child(el().size(18.0,18.0).radius(4.0).center().fill(c(if on && enabled { ACCENT } else { SETTINGS_FIELD })).border(1.0,c(SETTINGS_FIELD_BORDER)).children(on.then(|| sk::glyph('\u{f00c}',11.0,if enabled { TEXT } else { MUTED }))))
            .child(label(s.t(tr::settings_on()),12.0,400.0,if enabled { TEXT } else { MUTED }))
            .on_press(|s: &mut State| { let e = s.api_ui.advanced_field_mut("include_thoughts"); let value = if e.text == "true" { "false" } else { "true" }; e.replace_text(value); })
    } else {
        sk::line_edit(edit,&key,title,String::new(),enabled,false,false,move |s: &mut State| s.api_ui.advanced_field_mut(id))
    }
}
fn generation(s: &State, right_width: f32, layer: &mut Vec<El>) -> El {
    let provider = s.api_ui.provider();
    let schema = provider.map(|p| p.schema_label).unwrap_or("—");
    let mut toolbar = row().gap(10.0).items_center().children([
        ("api-import",s.t(tr::api_import())),("api-export",s.t(tr::api_export())),("api-customize",s.t(tr::api_customize()))
    ].into_iter().map(|(key,title)| sk::button_enabled(key,title,None,false,false).h(40.0)));
    let format = sk::hint(format!("{}{schema}",s.t(tr::api_format())));
    if right_width >= 720.0 { toolbar = row().gap(10.0).items_center().child(col().grow(1.0).min_w(0.0).child(format)).child(toolbar); }
    else { toolbar = col().w_full().gap(8.0).child(format).child(toolbar); }
    let mut content = col().key("api-generation-content").w_full().padding(16.0).gap(14.0).child(toolbar).child(sk::hint(s.t(tr::api_params_note())));
    let enabled = editable(s) && provider.is_some();
    let Some(catalog) = &s.api_ui.catalog else { return content; };
    let mut rows = col().w_full().gap(0.0);
    for p in &catalog.parameters {
        if !PresetsPresenter::parameter_visible(&s.api_ui.template,p.id) { continue; }
        let (field, flag) = match p.id { "temperature" => (Some(Field::Temperature),Some(Flag::Temperature)), "max_tokens" => (Some(Field::Tokens),Some(Flag::Tokens)), "stream" => (None,Some(Flag::Stream)), "timeout" => (Some(Field::Timeout),None), "max_retries" => (Some(Field::Retries),None), _ => (None,None) };
        let wire = if p.id == "max_tokens" { PresetsPresenter::template(&s.api_ui.template).ok().map(|t| t.output_token_wire_key()).unwrap_or(p.wire_key) } else if s.api_ui.template != "gemini" && !p.wire_key.is_empty() { p.id } else { p.wire_key };
        let title = s.t(p.title.clone());
        let advanced_on = !p.editable && s.api_ui.advanced_on(p.id);
        let advanced_available = !p.editable && enabled && s.api_ui.advanced_available(p.id);
        let id = p.id;
        let control = if let Some(f) = flag.filter(|f| *f != Flag::Stream) { checkbox(s,format!("api-send-{}",p.id),f,enabled && p.editable) }
            else if p.editable { el().size(18.0,18.0) }
            else { el().key(format!("api-send-{}",p.id)).role("checkbox").label(s.t(tr::api_send_parameter())).checked(advanced_on).focusable(advanced_available).disabled(!advanced_available).size(18.0,18.0).radius(4.0).center().fill(c(if advanced_on { ACCENT } else { SETTINGS_FIELD })).border(1.0,c(SETTINGS_FIELD_BORDER)).opacity(if advanced_available {1.0} else {0.55}).children(advanced_on.then(|| sk::glyph('\u{f00c}',11.0,TEXT))).on_press(move |s: &mut State| s.api_ui.toggle_advanced(id)) };
        let key = format!("api-param-{}",p.id);
        let field_control = if let Some(f) = field { input(s,f,&key,&title,p.default_value.into(),enabled && p.editable && flag.is_none_or(|f| s.api_ui.flag(f))) }
            else if p.id == "stream" { row().key(key).w_full().h(40.0).items_center().gap(8.0).child(checkbox(s,"api-stream-value".into(),Flag::Stream,enabled)).child(label(s.t(tr::settings_on()),12.0,400.0,TEXT)) }
            else { advanced_control(s,p.id,&title,advanced_available && advanced_on,layer) };
        rows = rows.child(row().key(format!("api-parameter-{}",p.id)).w_full().min_h(60.0).py(10.0).gap(16.0).items_center()
            .child(col().grow(1.0).min_w(0.0).gap(4.0).child(row().gap(8.0).items_center().child(sk::ink(title).wrap()).child(label(wire,11.0,400.0,MUTED).wrap())).child(sk::hint(s.t(p.description.clone()))))
            .child(control).child(col().w(180.0).child(field_control)));
    }
    content = content.child(rows);
    content
}
fn confirmation(s: &State) -> Option<El> {
    if let Some(id) = s.api_ui.delete {
        let name = s.api_ui.catalog.as_ref()?.records.iter().find(|p| p.id == id)?.name.clone();
        return Some(sk::card("api-delete-confirm",12.0,8.0).child(sk::ink(format!("{} — {name}",s.t(tr::api_delete_confirm()))).wrap())
            .child(row().gap(8.0).child(sk::button_enabled("api-delete-yes",s.t(tr::api_delete()),None,false,live(s)).on_press(move |s: &mut State| s.api_mutate(Action::Delete(id))))
                .child(sk::button("api-delete-no",s.t(tr::api_cancel()),None,false).on_press(|s: &mut State| s.api_ui.delete = None))));
    }
    if s.api_ui.target.is_some() {
        return Some(sk::card("api-unsaved-confirm",12.0,8.0).child(sk::ink(s.t(tr::api_unsaved())).wrap())
            .child(row().gap(8.0).child(sk::button_enabled("api-save-switch",s.t(tr::api_save_switch()),None,true,live(s) && !s.api_ui.conflict() && s.api_ui.edit().is_ok()).on_press(|s: &mut State| s.api_save()))
                .child(sk::button_enabled("api-discard-switch",s.t(tr::api_discard_switch()),None,false,!s.api_ui.busy()).on_press(|s: &mut State| s.api_discard_switch()))
                .child(sk::button_enabled("api-switch-cancel",s.t(tr::api_cancel()),None,false,!s.api_ui.busy()).on_press(|s: &mut State| s.api_ui.target = None))));
    }
    None
}
fn editor(s: &State, right_width: f32, layer: &mut Vec<El>) -> El {
    let mut editor = col().key("api-editor").grow(1.0).min_w(0.0).min_h(0.0).h_full().gap(14.0);
    if s.api_ui.selected.is_none() {
        return editor.child(sk::card("api-empty-editor",16.0,12.0).grow(1.0).min_h(0.0).center()
            .child(sk::glyph('\u{f1e6}',28.0,MUTED)).child(label(s.t(tr::api_choose()),14.0,400.0,MUTED)).child(sk::hint(s.t(tr::api_choose_hint()))));
    }
    editor = editor.child(header(s)).children(confirmation(s));
    if s.api_ui.conflict() { editor = editor.child(sk::hint(s.t(tr::api_conflict()))); }
    if let Some(error) = &s.api_ui.error { editor = editor.child(label(error,12.0,400.0,DANGER).wrap()); }
    if s.api_ui.busy() { editor = editor.child(sk::hint(s.t(if s.api_ui.checking.is_some() { tr::api_checking() } else { tr::api_saving() }))); }
    editor.child(col().key("api-editor-panel").w_full().grow(1.0).min_h(0.0).radius(12.0).clip_rounded(12.0).fill(c(SETTINGS_PANEL)).border(1.0,c(SETTINGS_BORDER)).padding(1.0).gap(0.0)
        .child(tabs(s)).child(col().key(if s.api_ui.generation { "api-generation-scroll" } else { "api-connection-scroll" }).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default())
            .child(if s.api_ui.generation { generation(s,right_width,layer) } else { connection(s,layer) })))
}
fn probe_dialog(s: &State, layer: &mut Vec<El>) {
    let Some(result) = &s.api_ui.probe_result else { return; };
    let mut content = col().w_full().padding(16.0).gap(10.0);
    let title = match result {
        Err(error) => {
            content = content.child(label(error,12.0,400.0,DANGER).wrap());
            s.t(tr::api_check_failed())
        }
        Ok(models) => {
            content = content.child(sk::ink(format!("{} — {}", s.t(tr::api_check_success()), models.len())));
            let search = TextInput::new(&s.api_ui.model_search).label(s.t(tr::api_search())).placeholder(s.t(tr::api_search())).height(40.0).width(None)
                .leading_icon(&rune_kit::glyphs::SEARCH).on_edit(|s: &mut State| &mut s.api_ui.model_search).build(&sk::form_kit()).key("api-models-search");
            let mut controls = row().w_full().gap(12.0).items_center().child(col().grow(1.0).min_w(0.0).child(search));
            if s.api_ui.mixed_pricing() {
                controls = controls.child(row().gap(6.0).items_center().role("checkbox").checked(s.api_ui.include_paid).label(s.t(tr::api_include_paid())).focusable(true)
                    .child(el().size(18.0,18.0).radius(4.0).border(1.0,c(SETTINGS_FIELD_BORDER)).fill(c(if s.api_ui.include_paid { ACCENT } else { SETTINGS_FIELD })).center().children(s.api_ui.include_paid.then(|| sk::glyph('\u{f00c}',11.0,TEXT))))
                    .child(sk::ink(s.t(tr::api_include_paid()))).on_press(|s: &mut State| s.api_ui.include_paid = !s.api_ui.include_paid));
            }
            let has_context = models.iter().any(|m| m.context_length.is_some());
            let mut rows = col().w_full().gap(0.0);
            let mut count = 0;
            let mut selected_visible = false;
            for m in s.api_ui.visible_models() {
                let selected = s.api_ui.model_selected.as_ref() == Some(&m.id);
                selected_visible |= selected;
                let id = m.id.clone();
                let choose = id.clone();
                let mut line = row().key(format!("api-model-option-{id}")).w_full().min_h(32.0).px(8.0).gap(8.0).items_center().role("button").label(&id).focusable(true)
                    .fill(c(if selected { ACCENT_SOFT } else if count % 2 == 0 { SETTINGS_FIELD } else { SETTINGS_PANEL })).hover_fill(c(SETTINGS_BUTTON_HOVER))
                    .child(label(id.clone(),12.0,400.0,TEXT).grow(1.0).min_w(0.0).truncate());
                if has_context { line = line.child(label(m.context_length.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),12.0,400.0,MUTED).w(116.0)); }
                rows = rows.child(line.on_press(move |s: &mut State| s.api_ui.model_selected = Some(id.clone())).on_double_press(move |s: &mut State| { s.api_ui.model_selected = Some(choose.clone()); s.api_ui.choose_checked_model(); }));
                count += 1;
            }
            content = content.child(controls).child(sk::hint(format!("{count} / {}", models.len())))
                .child(row().w_full().px(8.0).h(28.0).items_center().child(sk::ink(s.t(tr::api_model())).grow(1.0)).children(has_context.then(|| sk::ink(s.t(tr::api_context_length())).w(116.0))))
                .child(col().key("api-models-list").w_full().h(330.0).shrink().min_h(0.0).scroll(ScrollSpec::default()).child(rows))
                .child(row().w_full().gap(8.0)
                    .child(sk::button_enabled("api-models-use",s.t(tr::api_model_use()),None,true,selected_visible).on_press(|s: &mut State| s.api_ui.choose_checked_model()))
                    .child(sk::button_enabled("api-models-copy",s.t(tr::api_models_copy()),None,false,count>0).on_press_tx(|s: &mut State, tx| tx.copy(s.api_ui.visible_models().map(|m| m.id.as_str()).collect::<Vec<_>>().join("\n"))))
                    .child(spacer()).child(sk::button("api-models-close",s.t(tr::api_close()),None,false).on_press(|s: &mut State| s.api_ui.close_probe())));
            s.t(tr::api_models_loaded())
        }
    };
    if result.is_err() { content = content.child(sk::button("api-models-close",s.t(tr::api_close()),None,false).on_press(|s: &mut State| s.api_ui.close_probe())); }
    rune_kit::Dialog::new("api-probe",title).width(if result.is_ok() { 1100.0 } else { 480.0 }).fit().open(true)
        .close_label(s.t(tr::api_close())).on_close(|s: &mut State| s.api_ui.close_probe()).child(content).build(&sk::form_kit(),layer);
}
pub fn view(s: &State, layer: &mut Vec<El>) -> El {
    probe_dialog(s,layer);
    super::api_pipeline::view(s,layer);
    let width = s.api_ui.workspace_width.max(1.0) - 9.0;
    let sidebar_width = (width * s.api_ui.sidebar_ratio).clamp(310.0, (width - 440.0).max(310.0));
    row().key("api-workspace").w_full().grow(1.0).min_h(0.0).min_w(0.0).gap(0.0)
        .on_layout_tx(|s: &mut State,r,tx| { if (s.api_ui.workspace_width-r[2]).abs() > 0.5 { s.api_ui.workspace_width = r[2]; } else { tx.live_only(); } })
        .child(sidebar(s,sidebar_width,layer))
        .child(el().key("api-splitter").w(9.0).h_full().cursor(Cursor::ResizeColumn).hit().hover_fill(c(SETTINGS_BUTTON_HOVER))
            .on_drag(|s: &mut State,d,_| {
                let available = (s.api_ui.workspace_width - 9.0).max(1.0);
                match d.phase {
                    Phase::Down => d.data = (available*s.api_ui.sidebar_ratio).clamp(310.0,(available-440.0).max(310.0)),
                    Phase::Move => s.api_ui.sidebar_ratio = ((d.data+d.dx).clamp(310.0,(available-440.0).max(310.0)) / available).clamp(0.0,1.0),
                    Phase::Up if d.cancelled() => s.api_ui.sidebar_ratio = d.data / available,
                    Phase::Up => {},
                }
            }))
        .child(editor(s,width-sidebar_width,layer))
}
