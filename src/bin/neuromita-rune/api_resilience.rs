//! Local editor drafts for explicitly configured credential and provider failover.
use super::{settings_kit as sk, state::State, strings as tr, theme::*};
use neuromita::{generation::{FallbackPreset, PresetId, PresetResilienceEdit, ReserveKeyEdit, SecretKey, MAX_FALLBACKS, MAX_RESERVE_KEYS}, presentation::{PresetView, ReserveKeyView}};
use rune::{El, TextEdit, col, el, row};
use rune_kit::{Menu, MenuItem};

struct KeyRow {
    id: u64,
    original: Option<ReserveKeyView>,
    value: TextEdit,
    revealed: bool,
}
impl KeyRow {
    fn edit(&self) -> Option<ReserveKeyEdit> {
        let value = self.value.text.trim();
        if let Some(old) = &self.original && old.key.as_ref().map(|key| key.expose()).unwrap_or_default() == value {
            return Some(ReserveKeyEdit::Keep(old.reference.clone()));
        }
        (!value.is_empty()).then(|| ReserveKeyEdit::Replace(SecretKey::new(value)))
    }
}
struct FallbackRow {
    id: u64,
    preset: PresetId,
    model: TextEdit,
}
impl FallbackRow {
    fn value(&self) -> FallbackPreset { FallbackPreset { preset_id: self.preset, model: self.model.text.trim().into() } }
}

#[derive(Default)]
pub(super) struct ResilienceDraft {
    next: u64,
    keys: Vec<KeyRow>,
    distribute: bool,
    fallbacks: Vec<FallbackRow>,
    open: Option<u64>,
}
impl ResilienceDraft {
    fn next_id(&mut self) -> u64 { self.next = self.next.wrapping_add(1); self.next }
    fn push_key(&mut self, original: Option<ReserveKeyView>) {
        if self.keys.len() >= MAX_RESERVE_KEYS { return; }
        let id = self.next_id();
        let value = TextEdit::new(original.as_ref().and_then(|row| row.key.as_ref()).map(|key| key.expose()).unwrap_or_default()).secure();
        self.keys.push(KeyRow { id, original, value, revealed: false });
    }
    fn push_fallback(&mut self, value: FallbackPreset) {
        if self.fallbacks.len() >= MAX_FALLBACKS { return; }
        let id = self.next_id();
        self.fallbacks.push(FallbackRow { id, preset: value.preset_id, model: TextEdit::new(value.model) });
    }
    pub fn load(&mut self, record: Option<&PresetView>) {
        self.keys.clear(); self.fallbacks.clear(); self.close_popups();
        self.distribute = record.is_some_and(|r| r.distribute_keys);
        if let Some(record) = record {
            for key in &record.reserve_keys { self.push_key(Some(key.clone())); }
            for fallback in &record.fallbacks { self.push_fallback(fallback.clone()); }
        }
    }
    pub fn close_popups(&mut self) { self.open = None; for key in &mut self.keys { key.revealed = false; } }
    fn key_mut(&mut self, id: u64) -> &mut KeyRow { self.keys.iter_mut().find(|r| r.id == id).expect("live reserve key row") }
    fn fallback_mut(&mut self, id: u64) -> &mut FallbackRow { self.fallbacks.iter_mut().find(|r| r.id == id).expect("live fallback row") }
    fn move_fallback(&mut self, id: u64, step: isize) {
        if let Some(i) = self.fallbacks.iter().position(|r| r.id == id) && let Some(n) = i.checked_add_signed(step).filter(|n| *n < self.fallbacks.len()) { self.fallbacks.swap(i,n); }
    }
    fn values(&self) -> Vec<FallbackPreset> { self.fallbacks.iter().map(FallbackRow::value).collect() }
    fn keys_dirty(&self, record: &PresetView) -> bool {
        let keys: Vec<_> = self.keys.iter().filter_map(KeyRow::edit).collect();
        keys.len() != record.reserve_keys.len() || keys.iter().zip(&record.reserve_keys).any(|(edit,old)| !matches!(edit, ReserveKeyEdit::Keep(reference) if *reference == old.reference)) || self.distribute != record.distribute_keys
    }
    pub fn dirty(&self, record: &PresetView) -> bool { self.keys_dirty(record) || self.values() != record.fallbacks }
    pub fn edit(&self, catalog: Option<&[PresetView]>) -> Result<PresetResilienceEdit, &'static str> {
        let reserve_keys: Vec<_> = self.keys.iter().filter_map(KeyRow::edit).collect();
        for edit in &reserve_keys {
            if let ReserveKeyEdit::Replace(key) = edit && (key.expose().len() > 16384 || key.expose().chars().any(|c| c.is_whitespace() || c.is_control())) { return Err("reserve key"); }
        }
        let fallbacks = self.values();
        for (i,f) in fallbacks.iter().enumerate() {
            if f.model.len() > 256 || f.model.chars().any(|c| c.is_control() || c.is_whitespace()) || fallbacks[..i].contains(f) || !catalog.is_some_and(|items| items.iter().any(|r| r.id == f.preset_id)) { return Err("fallback"); }
        }
        Ok(PresetResilienceEdit { reserve_keys, distribute: self.distribute, fallbacks })
    }
}

fn tool_button(key: &str, title: String, icon: char, color: &str, size: f32, enabled: bool) -> El {
    el().key(key).role("button").label(title).size(size,size).center().radius(5.0).focusable(enabled).disabled(!enabled)
        .hover_fill(c(SETTINGS_BUTTON_HOVER)).child(sk::glyph(icon,12.0,if enabled { color } else { MUTED }))
}

pub(super) fn reserve_section(s: &State, enabled: bool) -> El {
    let draft = &s.api_ui.resilience;
    let count = draft.keys.iter().filter(|r| r.edit().is_some()).count();
    let mut body = col().w_full().gap(4.0).child(sk::hint(s.t(tr::api_reserve_hint())));
    body = body.child(row().key("api-reserve-distribute").role("checkbox").label(s.t(tr::api_distribute())).checked(draft.distribute).focusable(enabled).disabled(!enabled).items_center().gap(8.0).h(32.0)
        .child(el().size(18.0,18.0).radius(4.0).border(1.0,c(SETTINGS_FIELD_BORDER)).fill(c(if draft.distribute { ACCENT } else { SETTINGS_FIELD })).center().children(draft.distribute.then(|| sk::glyph('\u{f00c}',11.0,TEXT))))
        .child(sk::ink(s.t(tr::api_distribute()))).on_press(|s: &mut State| s.api_ui.resilience.distribute = !s.api_ui.resilience.distribute));
    for key in &draft.keys {
        let id = key.id;
        let missing = key.original.as_ref().is_some_and(|r| r.key.is_none()) && key.value.text.is_empty();
        let input = sk::line_edit(&key.value, &format!("api-reserve-key-{id}"), &s.t(tr::api_key()), s.t(if missing { tr::api_reserve_missing() } else { tr::api_key() }), enabled, true, key.revealed, move |s: &mut State| &mut s.api_ui.resilience.key_mut(id).value);
        body = body.child(row().key(format!("api-reserve-row-{id}")).w_full().gap(6.0).items_center()
            .child(col().grow(1.0).min_w(0.0).child(input))
            .child(tool_button(&format!("api-reserve-eye-{id}"),s.t(tr::api_toggle_key()),if key.revealed {'\u{f070}'} else {'\u{f06e}'},MUTED,24.0,enabled).on_press(move |s: &mut State| { let key = s.api_ui.resilience.key_mut(id); key.revealed = !key.revealed; }))
            .child(tool_button(&format!("api-reserve-remove-{id}"),s.t(tr::api_reserve_remove()),'\u{f00d}',ACCENT,22.0,enabled).on_press(move |s: &mut State| s.api_ui.resilience.keys.retain(|row| row.id != id))));
    }
    let all_revealed = !draft.keys.is_empty() && draft.keys.iter().all(|row| row.revealed);
    body = body.child(row().w_full().items_center().gap(6.0)
        .child(sk::button_enabled("api-reserve-add",s.t(tr::api_reserve_add()),Some('\u{f067}'),false,enabled && draft.keys.len() < MAX_RESERVE_KEYS).on_press(|s: &mut State| s.api_ui.resilience.push_key(None)))
        .child(tool_button("api-reserve-show-all",s.t(tr::api_reserve_show_all()),if all_revealed {'\u{f070}'} else {'\u{f06e}'},MUTED,24.0,enabled && !draft.keys.is_empty()).on_press(move |s: &mut State| { for row in &mut s.api_ui.resilience.keys { row.revealed = !all_revealed; } })));
    let title = format!("{}{}",s.t(tr::api_reserve_keys()),if s.api_ui.record().is_some_and(|r| draft.keys_dirty(r)) { "*" } else { "" });
    sk::collapsible_trailing(s,"api-reserve-keys",title,Some(s.t(tr::api_reserve_note())),'\u{f084}',false,Some(label(format!("{} {}",count,s.t(tr::api_reserve_count())),11.0,400.0,MUTED)),body)
}

pub(super) fn fallback_section(s: &State, enabled: bool, layer: &mut Vec<El>) -> El {
    let draft = &s.api_ui.resilience;
    let records = s.api_ui.catalog.as_ref().map(|c| c.records.as_slice()).unwrap_or_default();
    let candidates: Vec<_> = records.iter().filter(|r| r.configured || Some(r.id) == s.api_ui.selected).collect();
    let mut body = col().w_full().gap(4.0).child(sk::hint(s.t(tr::api_fallback_hint())));
    for (i,f) in draft.fallbacks.iter().enumerate() {
        let id = f.id;
        let selected = records.iter().find(|r| r.id == f.preset);
        let title = selected.map(|r| r.name.clone()).unwrap_or_else(|| format!("#{}",f.preset.0));
        let trigger = sk::field_trigger(s,&format!("api-fallback-preset-{id}"),title,None).h(40.0).role("combobox").label(s.t(tr::api_fallback_preset())).focusable(enabled).disabled(!enabled)
            .on_press(move |s: &mut State| s.api_ui.resilience.open = Some(id));
        let mut menu = Menu::new(format!("api-fallback-menu-{id}")).trigger(trigger).min_width(220.0).open(draft.open == Some(id)).on_close(|s: &mut State| s.api_ui.resilience.open = None);
        for p in &candidates {
            let pid = p.id;
            menu = menu.item(MenuItem::new(p.name.clone()).key(format!("api-fallback-option-{id}-{}",pid.0)).checked(f.preset==pid).on_select(move |s: &mut State| { s.api_ui.resilience.fallback_mut(id).preset = pid; s.api_ui.resilience.open = None; }));
        }
        let model = sk::line_edit(&f.model,&format!("api-fallback-model-{id}"),&s.t(tr::api_fallback_model()),s.t(tr::api_fallback_model()),enabled,false,false,move |s: &mut State| &mut s.api_ui.resilience.fallback_mut(id).model);
        body = body.child(row().key(format!("api-fallback-row-{id}")).w_full().items_center().gap(6.0)
            .child(col().grow(1.0).min_w(0.0).child(menu.build(&sk::form_kit(),layer)))
            .child(col().grow(1.0).min_w(0.0).child(model))
            .child(tool_button(&format!("api-fallback-up-{id}"),s.t(tr::api_move_up()),'\u{f062}',TEXT,22.0,enabled&&i>0).on_press(move |s: &mut State| s.api_ui.resilience.move_fallback(id,-1)))
            .child(tool_button(&format!("api-fallback-down-{id}"),s.t(tr::api_move_down()),'\u{f063}',TEXT,22.0,enabled&&i+1<draft.fallbacks.len()).on_press(move |s: &mut State| s.api_ui.resilience.move_fallback(id,1)))
            .child(tool_button(&format!("api-fallback-remove-{id}"),s.t(tr::api_fallback_remove()),'\u{f00d}',ACCENT,22.0,enabled).on_press(move |s: &mut State| { s.api_ui.resilience.open = None; s.api_ui.resilience.fallbacks.retain(|f| f.id!=id); })));
    }
    let available = candidates.iter().find(|r| Some(r.id)!=s.api_ui.selected).or_else(|| candidates.first()).map(|r| r.id);
    body = body.child(row().w_full().child(sk::button_enabled("api-fallback-add",s.t(tr::api_fallback_add()),Some('\u{f067}'),false,enabled && available.is_some() && draft.fallbacks.len()<MAX_FALLBACKS).on_press(move |s: &mut State| { if let Some(preset_id)=available { s.api_ui.resilience.push_fallback(FallbackPreset { preset_id, model: String::new() }); } })));
    sk::collapsible(s,"api-fallbacks",s.t(tr::api_fallbacks()),Some(s.t(tr::api_reserve_provider_note())),'\u{f074}',false,body)
}
