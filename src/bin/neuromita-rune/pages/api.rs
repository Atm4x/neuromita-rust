//! PyQt API workspace (two panes, 9pt splitter, fixed toolbar and independent editor tabs).
use super::super::{
    api_state::{Field, Flag, Target}, settings_kit as sk, state::State, strings as tr, theme::*,
};
use crate::desktop_common::runtime::PresetEditorAction as Action;
use neuromita::{generation::PresetId, presentation::{PresetView, PresetsPresenter}};
use rune::{Cursor, El, Phase, ScrollSpec, TextStyle, col, el, row};
use rune_kit::{Menu, MenuItem, TextInput};

fn editable(s: &State) -> bool { !s.api_ui.busy() && s.api_ui.selected.is_some() }
fn live(s: &State) -> bool { !s.preview && !s.api_ui.busy() && matches!(s.connection, super::super::state::Connection::Connected(_)) }
fn input(s: &State, f: Field, key: &str, title: &str, hint: String, enabled: bool) -> El {
    let mut input = TextInput::new(s.api_ui.field(f)).label(title).placeholder(hint).width(None).height(40.0)
        .text_style(TextStyle::new(12.0, 400.0)).disabled(!enabled).on_edit(move |s: &mut State| s.api_ui.field_mut(f));
    if f == Field::Key { input = input.secure().revealed(s.api_ui.revealed); }
    let edit = input.build(&sk::form_kit()).key(key);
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
fn template(s: &State, layer: &mut Vec<El>) -> El {
    let provider = s.api_ui.provider();
    let title = s.t(tr::api_template());
    let name = provider.map(|p| p.name.to_owned()).unwrap_or_else(|| s.t(tr::api_no_template()));
    let trigger = row().key("api-provider-value").role("combobox").label(&title).h(40.0).w_full().min_w(0.0)
        .radius(8.0).border(1.0, c(SETTINGS_FIELD_BORDER)).fill(c(SETTINGS_FIELD)).px(10.0).gap(10.0).items_center()
        .focusable(editable(s)).disabled(!editable(s)).child(s.assets.provider(provider.map(|p| p.icon).unwrap_or(""), 20.0))
        .child(label(name, 12.0, 600.0, TEXT).truncate().grow(1.0))
        .child(sk::glyph(if s.api_ui.provider_open { '\u{f077}' } else { '\u{f078}' }, 12.0, ACCENT))
        .on_press(|s: &mut State| s.api_ui.provider_open = !s.api_ui.provider_open);
    let mut menu = Menu::new("api-provider").trigger(trigger).min_width(240.0).open(s.api_ui.provider_open)
        .on_close(|s: &mut State| s.api_ui.provider_open = false)
        .item(MenuItem::new(s.t(tr::api_no_template())).key("api-provider-none")
            .lead(s.assets.provider("", 18.0)).checked(s.api_ui.template.is_empty())
            .on_select(|s: &mut State| { s.api_ui.choose_template(""); s.api_ui.provider_open = false; }));
    if let Some(catalog) = &s.api_ui.catalog {
        for p in &catalog.providers {
            let id = p.id;
            let mut item = MenuItem::new(p.name).key(format!("api-provider-{id}")).lead(s.assets.provider(p.icon, 18.0))
                .disabled(!p.supported).checked(s.api_ui.template == id)
                .on_select(move |s: &mut State| { s.api_ui.choose_template(id); s.api_ui.provider_open = false; });
            if !p.badge_kind.is_empty() { item = item.badge(if p.badge_kind == "subscription" { s.t(tr::api_subscription()) } else { p.badge_kind.to_uppercase() }); }
            if !p.supported { item = item.description(s.t(tr::api_unsupported())); }
            menu = menu.item(item);
        }
    }
    col().grow(1.0).min_w(0.0).gap(6.0)
        .child(row().w_full().items_center().gap(6.0).child(label(title, 12.0, 400.0, TEXT).wrap()).child(spacer())
            .child(link(s, s.t(tr::api_documentation()), provider.map(|p| p.documentation).unwrap_or(""))))
        .child(menu.build(&sk::form_kit(), layer))
}
fn preset_card(s: &State, p: &PresetView, index: usize, total: usize, active: Option<PresetId>, layer: &mut Vec<El>) -> El {
    let id = p.id;
    let current = s.api_ui.selected == Some(id);
    let mut name = row().w_full().items_center().gap(6.0)
        .child(label(p.name.clone(), 14.0, 700.0, TEXT).truncate());
    if active == Some(id) && p.configured { name = name.child(el().size(9.0,9.0).radius(4.5).fill(c(SUCCESS))); }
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
    let active = s.api_ui.record().is_some_and(|p| p.configured && s.settings.as_ref().is_some_and(|settings| settings.values.presets.active == p.id));
    let dirty = s.api_ui.dirty();
    let title = &s.api_ui.field(Field::Name).text;
    let mut name = row().gap(6.0).items_center()
        .child(label(if title.is_empty() { s.t(tr::api_new()) } else { title.clone() }, 18.0, 700.0, TEXT).truncate());
    if active { name = name.child(el().radius(9.0).h(24.0).px(8.0).center().fill(c(SETTINGS_BUTTON)).border(1.0,c(SETTINGS_BORDER)).child(label(s.t(tr::api_active()),11.0,400.0,SUCCESS))); }
    let mut h = row().key("api-editor-header").w_full().h(69.0).radius(10.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER)).px(18.0).gap(12.0).items_center()
        .child(s.assets.provider(provider.map(|p| p.icon).unwrap_or(""), 38.0))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(name)
            .child(label(provider.map(|p| p.name.to_owned()).unwrap_or_else(|| s.t(tr::api_provider_missing())),12.0,400.0,MUTED).truncate()))
        .child(sk::button_enabled("api-check", s.t(tr::api_check()), Some('\u{f0c1}'), false, false).h(40.0));
    if dirty { h = h.child(sk::button_enabled("api-cancel", s.t(tr::api_cancel_edit()), Some('\u{f2ea}'), false, editable(s)).h(40.0).on_press(|s: &mut State| s.api_ui.discard())); }
    h.child(sk::button_enabled("api-save", s.t(tr::api_save()), Some('\u{f0c7}'), dirty, live(s) && dirty && !s.api_ui.conflict() && s.api_ui.edit().is_ok()).h(40.0).on_press(|s: &mut State| s.api_save()))
}
fn tabs(s: &State) -> El {
    row().key("api-editor-tabs").h(46.0).w_full().fill(c(SETTINGS_FIELD)).items_center().children([
        (false, s.t(tr::api_connection()), '\u{f0c1}', "api-tab-connection"),
        (true, s.t(tr::api_generation()), '\u{f1de}', "api-tab-generation"),
    ].into_iter().map(|(generation,title,icon,key)| {
        let selected = s.api_ui.generation == generation;
        row().key(key).role("tab").label(&title).h(46.0).px(22.0).gap(9.0).radius(10.0).items_center().focusable(true)
            .fill(c(if selected { SETTINGS_BUTTON } else { TRANSPARENT })).hover_fill(c(SETTINGS_BUTTON_HOVER))
            .child(sk::glyph(icon,14.0,MUTED)).child(label(title,12.0,600.0,TEXT))
            .child(el().pin(Some(0.0),None,Some(0.0),Some(0.0)).h(2.0).fill(c(if selected { ACCENT } else { TRANSPARENT })))
            .on_press(move |s: &mut State| { s.api_ui.generation = generation; s.api_ui.close_popups(); })
    }))
}
fn connection(s: &State, layer: &mut Vec<El>) -> El {
    let provider = s.api_ui.provider();
    let enabled = editable(s);
    let configured = !s.api_ui.template.is_empty();
    let mut body = col().key("api-connection-content").w_full().padding(20.0).gap(16.0)
        .child(row().w_full().gap(16.0).items_start()
            .child(field(s,Field::Name,"api-name",s.t(tr::api_name()),s.t(tr::api_name()),None,enabled))
            .child(template(s,layer)))
        .child(field(s,Field::Endpoint,"api-url",s.t(tr::api_url()),s.t(tr::api_url_placeholder()),None,enabled && configured));
    if let Some(url) = PresetsPresenter::request_url_template(&s.api_ui.template, &s.api_ui.field(Field::Endpoint).text)
        && url != s.api_ui.field(Field::Endpoint).text {
        body = body.child(sk::hint(format!("{}: {url}",s.t(tr::api_request_url()))));
    }
    body = body.child(row().w_full().gap(16.0).items_start()
        .child(field(s,Field::Model,"api-model",s.t(tr::api_model()),s.t(tr::api_model_placeholder()),provider.filter(|p| !p.models_url.is_empty()).map(|p| link(s,s.t(tr::api_models_link()),p.models_url)),enabled && configured))
        .child(field(s,Field::Key,"api-key",s.t(tr::api_key()),s.t(tr::api_key_placeholder()),provider.filter(|p| !p.credentials_url.is_empty()).map(|p| link(s,s.t(tr::api_key_link()),p.credentials_url)),enabled && configured)));
    if s.api_ui.record().is_some_and(|p| p.credential_error.is_some()) && !s.api_ui.field_dirty(Field::Key) { body = body.child(sk::hint(s.t(tr::api_credential_unavailable()))); }
    body = body.child(sk::hint(s.t(tr::api_check_unavailable())))
        .child(sk::collapsible(s,"api-reserve-keys",s.t(tr::api_reserve_keys()),Some(s.t(tr::api_reserve_note())),'\u{f084}',false,sk::hint(s.t(tr::api_reserve_keys_disabled()))))
        .child(sk::collapsible(s,"api-advanced",s.t(tr::api_advanced()),Some(s.t(tr::api_advanced_note())),'\u{f1de}',false,
            col().w_full().gap(10.0).child(sk::value_row(s.t(tr::api_request_format()),provider.map(|p| p.schema_label).unwrap_or("—").into()))
                .child(sk::hint(s.t(tr::api_pipeline_unavailable()))).child(sk::button_enabled("api-pipeline",s.t(tr::api_pipeline()),Some('\u{f1de}'),false,false))))
        .children((s.api_ui.template == "openrouter").then(|| sk::collapsible(s,"api-routing",s.t(tr::api_routing()),None,'\u{f074}',false,sk::hint(s.t(tr::api_unavailable())))))
        .child(sk::collapsible(s,"api-fallbacks",s.t(tr::api_fallbacks()),Some(s.t(tr::api_reserve_provider_note())),'\u{f074}',false,sk::hint(s.t(tr::api_fallbacks_disabled()))));
    body
}
fn checkbox(s: &State, key: String, flag: Flag, enabled: bool) -> El {
    let on = s.api_ui.flag(flag);
    el().key(key).role("checkbox").label(s.t(tr::api_send_parameter())).checked(on).size(18.0,18.0).radius(4.0).center()
        .fill(c(if on { ACCENT } else { SETTINGS_FIELD })).border(1.0,c(if on { ACCENT } else { SETTINGS_FIELD_BORDER }))
        .focusable(enabled).disabled(!enabled).children(on.then(|| sk::glyph('\u{f00c}',11.0,TEXT)))
        .on_press(move |s: &mut State| s.api_ui.toggle(flag))
}
fn generation(s: &State, right_width: f32) -> El {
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
        let (field, flag) = match p.id { "temperature" => (Some(Field::Temperature),Some(Flag::Temperature)), "max_tokens" => (Some(Field::Tokens),Some(Flag::Tokens)), "stream" => (None,Some(Flag::Stream)), "timeout" => (Some(Field::Timeout),None), "max_retries" => (Some(Field::Retries),None), _ => (None,None) };
        let wire = if p.id == "max_tokens" { PresetsPresenter::template(&s.api_ui.template).ok().map(|t| t.output_token_wire_key()).unwrap_or(p.wire_key) } else { p.wire_key };
        let title = s.t(p.title.clone());
        let control = if let Some(f) = flag { checkbox(s,format!("api-send-{}",p.id),f,enabled && p.editable) }
            else { el().size(18.0,18.0).radius(4.0).border(1.0,c(SETTINGS_FIELD_BORDER)).fill(c(SETTINGS_FIELD)) };
        let field_control = if let Some(f) = field { input(s,f,&format!("api-param-{}",p.id),&title,String::new(),enabled && p.editable && flag.is_none_or(|f| s.api_ui.flag(f))) }
            else { el().w_full().h(40.0).radius(8.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_FIELD_BORDER)).center().child(label(if p.editable { "".into() } else { "—".to_owned() },12.0,400.0,MUTED)) };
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
    if s.api_ui.busy() { editor = editor.child(sk::hint(s.t(tr::api_saving()))); }
    editor.child(col().key("api-editor-panel").w_full().grow(1.0).min_h(0.0).radius(12.0).fill(c(SETTINGS_PANEL)).border(1.0,c(SETTINGS_BORDER)).padding(1.0).gap(0.0)
        .child(tabs(s)).child(col().key(if s.api_ui.generation { "api-generation-scroll" } else { "api-connection-scroll" }).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default())
            .child(if s.api_ui.generation { generation(s,right_width) } else { connection(s,layer) })))
}
pub fn view(s: &State, layer: &mut Vec<El>) -> El {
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
