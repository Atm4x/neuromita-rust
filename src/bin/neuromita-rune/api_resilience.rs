//! Local editor drafts for explicitly configured credential and provider failover.
use super::{settings_kit as sk, state::State, strings as tr, theme::*};
use neuromita::{generation::{FallbackPreset, PresetId, PresetResilienceEdit, ReserveKeyEdit, SecretKey, MAX_FALLBACKS, MAX_RESERVE_KEYS}, presentation::{PresetView, ReserveKeyView}};
use rune::{El, SecretInput, col, el, row};
use rune_kit::headless::SelectOption;

struct KeyRow {
    id: u64,
    original: Option<ReserveKeyView>,
    value: SecretInput,
}
impl KeyRow {
    fn present(&self) -> bool {
        self.matches_original() || self.value.expose_secret(|value| !value.trim().is_empty())
    }
    fn matches_original(&self) -> bool {
        self.original.as_ref().is_some_and(|old| self.value.expose_secret(|raw| raw.trim() == old.key.as_ref().map(|key| key.expose()).unwrap_or_default()))
    }
    fn edit(&self) -> Option<ReserveKeyEdit> {
        self.value.expose_secret(|raw| {
            let value = raw.trim();
            if let Some(old) = &self.original && old.key.as_ref().map(|key| key.expose()).unwrap_or_default() == value {
                return Some(ReserveKeyEdit::Keep(old.reference.clone()));
            }
            (!value.is_empty()).then(|| ReserveKeyEdit::Replace(SecretKey::new(value)))
        })
    }
}
struct FallbackRow {
    id: u64,
    preset: PresetId,
}
impl FallbackRow {
    fn value(&self) -> FallbackPreset { FallbackPreset { preset_id: self.preset } }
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
        let value = SecretInput::new(original.as_ref().and_then(|row| row.key.as_ref()).map(|key| key.expose()).unwrap_or_default());
        self.keys.push(KeyRow { id, original, value });
    }
    fn push_fallback(&mut self, value: FallbackPreset) {
        if self.fallbacks.len() >= MAX_FALLBACKS { return; }
        let id = self.next_id();
        self.fallbacks.push(FallbackRow { id, preset: value.preset_id });
    }
    pub fn load(&mut self, record: Option<&PresetView>) {
        self.keys.clear(); self.fallbacks.clear(); self.close_popups();
        self.distribute = record.is_some_and(|r| r.distribute_keys);
        if let Some(record) = record {
            for key in &record.reserve_keys { self.push_key(Some(key.clone())); }
            for fallback in &record.fallbacks { self.push_fallback(fallback.clone()); }
        }
    }
    pub fn close_popups(&mut self) { self.open = None; for key in &mut self.keys { key.value.set_revealed(false); } }
    fn key_mut(&mut self, id: u64) -> Option<&mut KeyRow> { self.keys.iter_mut().find(|r| r.id == id) }
    fn move_fallback(&mut self, id: u64, step: isize) {
        if let Some(i) = self.fallbacks.iter().position(|r| r.id == id) && let Some(n) = i.checked_add_signed(step).filter(|n| *n < self.fallbacks.len()) { self.fallbacks.swap(i,n); }
    }
    fn values(&self) -> Vec<FallbackPreset> { self.fallbacks.iter().map(FallbackRow::value).collect() }
    fn keys_dirty(&self, record: &PresetView) -> bool {
        if self.distribute != record.distribute_keys { return true; }
        let mut keys = self.keys.iter().filter(|row| row.present());
        for old in &record.reserve_keys {
            if !keys.next().is_some_and(|row| row.matches_original() && row.original.as_ref().is_some_and(|original| original.reference == old.reference)) { return true; }
        }
        keys.next().is_some()
    }
    pub fn dirty(&self, record: &PresetView) -> bool { self.keys_dirty(record) || self.values() != record.fallbacks }
    pub fn edit(&self, selected: Option<PresetId>, catalog: Option<&[PresetView]>) -> Result<PresetResilienceEdit, &'static str> {
        let reserve_keys: Vec<_> = self.keys.iter().filter_map(KeyRow::edit).collect();
        for edit in &reserve_keys {
            if let ReserveKeyEdit::Replace(key) = edit && (key.expose().len() > 16384 || key.expose().chars().any(|c| c.is_whitespace() || c.is_control())) { return Err("reserve key"); }
        }
        let fallbacks = self.values();
        for (i,f) in fallbacks.iter().enumerate() {
            if Some(f.preset_id) == selected || fallbacks[..i].contains(f) || !catalog.is_some_and(|items| items.iter().any(|r| r.id == f.preset_id)) { return Err("fallback"); }
        }
        Ok(PresetResilienceEdit { reserve_keys, distribute: self.distribute, fallbacks })
    }
}

fn tool_button(key: &str, title: String, icon: char, color: &str, size: f32, enabled: bool) -> rune_kit::headless::Button {
    rune_kit::headless::Button::new(el().key(key).size(size,size).center().radius(5.0)
        .hover_fill(c(SETTINGS_BUTTON_HOVER)).child(sk::glyph(icon,12.0,if enabled { color } else { MUTED })))
        .label(title).disabled(!enabled)
}

pub(super) fn reserve_section(s: &State, enabled: bool) -> El {
    let draft = &s.api_ui.resilience;
    let epoch = s.navigation_epoch();
    let preset = s.api_ui.selected;
    let count = draft.keys.iter().filter(|r| r.present()).count();
    let mut body = col().w_full().gap(4.0).child(sk::hint(s.t(tr::api_reserve_hint())));
    let distribute = row().key("api-reserve-distribute").items_center().gap(8.0).h(32.0)
        .child(el().size(18.0,18.0).radius(4.0).border(1.0,c(SETTINGS_FIELD_BORDER)).fill(c(if draft.distribute { ACCENT } else { SETTINGS_FIELD })).center().children(draft.distribute.then(|| sk::glyph('\u{f00c}',11.0,TEXT))))
        .child(sk::ink(s.t(tr::api_distribute())));
    body = body.child(rune_kit::headless::Checkbox::new(draft.distribute, distribute)
        .label(s.t(tr::api_distribute())).disabled(!enabled)
        .on_toggle(|s: &mut State| s.api_ui.resilience.distribute = !s.api_ui.resilience.distribute).build());
    for key in &draft.keys {
        let id = key.id;
        let missing = key.original.as_ref().is_some_and(|r| r.key.is_none()) && key.value.is_empty();
        let input = sk::secret_line(&key.value, &format!("api-reserve-key-{id}"), &s.t(tr::api_key()), s.t(if missing { tr::api_reserve_missing() } else { tr::api_key() }), enabled, sk::SecretFieldGeometry::Api, move |s: &mut State| {
            if !s.api_connection_scope(epoch, preset) { return None; }
            s.api_ui.resilience.key_mut(id).map(|row| &mut row.value)
        });
        body = body.child(row().key(format!("api-reserve-row-{id}")).w_full().gap(6.0).items_center()
            .child(col().grow(1.0).min_w(0.0).child(input))
            .child(tool_button(&format!("api-reserve-eye-{id}"),s.t(tr::api_toggle_key()),if key.value.is_revealed() {'\u{f070}'} else {'\u{f06e}'},MUTED,24.0,enabled).on_press(move |s: &mut State| { if s.api_connection_scope(epoch, preset) && let Some(key) = s.api_ui.resilience.key_mut(id) { key.value.toggle_visibility(); } }).build())
            .child(tool_button(&format!("api-reserve-remove-{id}"),s.t(tr::api_reserve_remove()),'\u{f00d}',ACCENT,22.0,enabled).on_press(move |s: &mut State| { if s.api_connection_scope(epoch, preset) { s.api_ui.resilience.keys.retain(|row| row.id != id); } }).build()));
    }
    let all_revealed = !draft.keys.is_empty() && draft.keys.iter().all(|row| row.value.is_revealed());
    body = body.child(row().w_full().items_center().gap(6.0)
        .child(sk::button_enabled("api-reserve-add",s.t(tr::api_reserve_add()),Some('\u{f067}'),false,enabled && draft.keys.len() < MAX_RESERVE_KEYS, std::convert::identity).on_press(|s: &mut State| s.api_ui.resilience.push_key(None)).build())
        .child(tool_button("api-reserve-show-all",s.t(tr::api_reserve_show_all()),if all_revealed {'\u{f070}'} else {'\u{f06e}'},MUTED,24.0,enabled && !draft.keys.is_empty()).on_press(move |s: &mut State| {
            if !s.api_connection_scope(epoch, preset) { return; }
            let keys = &mut s.api_ui.resilience.keys;
            let reveal = !keys.iter().all(|row| row.value.is_revealed());
            for row in keys { row.value.set_revealed(reveal); }
        }).build()));
    let title = format!("{}{}",s.t(tr::api_reserve_keys()),if s.api_ui.record().is_some_and(|r| draft.keys_dirty(r)) { "*" } else { "" });
    sk::collapsible_trailing(s,"api-reserve-keys",title,Some(s.t(tr::api_reserve_note())),'\u{f084}',false,Some(label(format!("{} {}",count,s.t(tr::api_reserve_count())),11.0,400.0,MUTED)),body)
}

pub(super) fn fallback_section(s: &State, enabled: bool, layer: &mut Vec<El>) -> El {
    let draft = &s.api_ui.resilience;
    let epoch = s.navigation_epoch();
    let records = s.api_ui.catalog.as_ref().map(|c| c.records.as_slice()).unwrap_or_default();
    let candidates: Vec<_> = records.iter().filter(|r| r.configured && Some(r.id) != s.api_ui.selected).collect();
    let mut body = col().w_full().gap(4.0).child(sk::hint(s.t(tr::api_fallback_hint())));
    for (i,f) in draft.fallbacks.iter().enumerate() {
        let id = f.id;
        let selected = records.iter().find(|r| r.id == f.preset);
        let title = selected.map(|r| r.name.clone()).unwrap_or_else(|| format!("#{}",f.preset.0));
        let preset = s.api_ui.selected;
        let key = format!("api-fallback-menu-{id}");
        let current = f.preset.0.to_string();
        let options = candidates.iter().filter(|p| !draft.fallbacks.iter().any(|other| other.id != id && other.preset == p.id))
            .map(|p| SelectOption::new(p.id.0.to_string(), &p.name));
        let select = sk::form_select(&key, sk::field_trigger(s,&key,title.clone(),None).h(40.0),
            s.t(tr::api_fallback_preset()), Some(&current), options, enabled, 220.0)
            .current_label(Some(title)).open(draft.open == Some(id))
            .on_toggle(move |s: &mut State| {
                if s.api_ui.selected == preset && !s.api_ui.busy() && s.api_ui.resilience.fallbacks.iter().any(|row| row.id == id) {
                    s.api_ui.resilience.open = (s.api_ui.resilience.open != Some(id)).then_some(id);
                }
            })
            .on_close(move |s: &mut State| {
                if s.api_ui.selected == preset && s.api_ui.resilience.open == Some(id) { s.api_ui.resilience.open = None; }
            })
            .on_choose(move |s: &mut State, value, _| {
                if s.api_ui.selected != preset || s.api_ui.busy() || s.api_ui.resilience.open != Some(id) { return; }
                let Ok(value) = value.parse::<u32>() else { return; };
                let pid = PresetId(value);
                if Some(pid) == preset || !s.api_ui.catalog.as_ref().is_some_and(|c| c.records.iter().any(|p| p.id == pid && p.configured)) { return; }
                let draft = &mut s.api_ui.resilience;
                if draft.fallbacks.iter().any(|row| row.id != id && row.preset == pid) { return; }
                if let Some(row) = draft.fallbacks.iter_mut().find(|row| row.id == id) { row.preset = pid; }
                draft.open = None;
            });
        body = body.child(row().key(format!("api-fallback-row-{id}")).w_full().items_center().gap(6.0)
            .child(col().grow(1.0).min_w(0.0).child(select.build(layer)))
            .child(tool_button(&format!("api-fallback-up-{id}"),s.t(tr::api_move_up()),'\u{f062}',TEXT,22.0,enabled&&i>0).on_press(move |s: &mut State| { if s.api_connection_scope(epoch, preset) { s.api_ui.resilience.move_fallback(id,-1); } }).build())
            .child(tool_button(&format!("api-fallback-down-{id}"),s.t(tr::api_move_down()),'\u{f063}',TEXT,22.0,enabled&&i+1<draft.fallbacks.len()).on_press(move |s: &mut State| { if s.api_connection_scope(epoch, preset) { s.api_ui.resilience.move_fallback(id,1); } }).build())
            .child(tool_button(&format!("api-fallback-remove-{id}"),s.t(tr::api_fallback_remove()),'\u{f00d}',ACCENT,22.0,enabled).on_press(move |s: &mut State| {
                if s.api_connection_scope(epoch, preset) && s.api_ui.resilience.fallbacks.iter().any(|f| f.id==id) {
                    s.api_ui.resilience.open = None; s.api_ui.resilience.fallbacks.retain(|f| f.id!=id);
                }
            }).build()));
    }
    let available = candidates.iter().find(|r| !draft.fallbacks.iter().any(|f| f.preset == r.id)).map(|r| r.id);
    body = body.child(row().w_full().child(sk::button_enabled("api-fallback-add",s.t(tr::api_fallback_add()),Some('\u{f067}'),false,enabled && available.is_some() && draft.fallbacks.len()<MAX_FALLBACKS, std::convert::identity).on_press(move |s: &mut State| { if let Some(preset_id)=available { s.api_ui.resilience.push_fallback(FallbackPreset { preset_id }); } }).build()));
    sk::collapsible(s,"api-fallbacks",s.t(tr::api_fallbacks()),Some(s.t(tr::api_reserve_provider_note())),'\u{f074}',false,body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::generation::CredentialReference;

    #[test]
    fn secret_reserve_presence_dirty_and_reference_semantics() {
        let mut record = super::super::api_state::fixture().records.remove(0);
        record.reserve_keys = vec![
            ReserveKeyView { reference: CredentialReference::Local("fixture-resolved".into()), key: Some(SecretKey::new("fixture-key")) },
            ReserveKeyView { reference: CredentialReference::Local("fixture-missing".into()), key: None },
        ];
        let mut draft = ResilienceDraft::default();
        draft.load(Some(&record));
        assert!(!draft.keys_dirty(&record));
        draft.push_key(None);
        assert!(!draft.keys_dirty(&record));
        let empty = draft.keys[2].id;
        draft.key_mut(empty).unwrap().value.replace_str("   ");
        assert!(!draft.keys_dirty(&record));
        draft.keys[0].value.replace_str(" fixture-key ");
        assert!(!draft.keys_dirty(&record));
        draft.keys[0].value.replace_str("fixture-new");
        assert!(draft.keys_dirty(&record));
        let value = draft.edit(None, Some(&[])).unwrap();
        assert!(matches!(&value.reserve_keys[0], ReserveKeyEdit::Replace(key) if key.expose() == "fixture-new"));
        assert!(matches!(&value.reserve_keys[1], ReserveKeyEdit::Keep(reference) if *reference == record.reserve_keys[1].reference));
        assert_eq!(value.reserve_keys.len(), 2);
        let removed = draft.keys[0].id;
        draft.keys.remove(0);
        assert!(draft.key_mut(removed).is_none());
        assert!(draft.keys_dirty(&record));
        draft.load(Some(&record));
        assert!(draft.key_mut(removed).is_none());
        assert!(!draft.keys_dirty(&record));
    }
}

#[cfg(test)]
#[test]
fn native_fallback_select_preserves_unique_configured_choices() {
    use rune::{Env, Runtime, Key, KeyEvent};
    let mut state = State::fixture();
    state.settings = Some(super::settings_state::fixture());
    let mut catalog = super::api_state::fixture();
    catalog.records.iter_mut().find(|r| r.id == PresetId(5)).unwrap().configured = false;
    state.api_ui.observe(catalog, None);
    state.api_ui.select(PresetId(1));
    state.api_ui.resilience.push_fallback(FallbackPreset { preset_id: PresetId(2) });
    state.api_ui.resilience.push_fallback(FallbackPreset { preset_id: PresetId(3) });
    let id = state.api_ui.resilience.fallbacks[0].id;
    state.navigate(super::state::Page::Settings);
    state.select_settings_tab(super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Api));
    state.settings_ui.expanded.insert("api-fallbacks", true);
    let mut rt = Runtime::new(state, super::view, (1440.0, 900.0), Env::new(true, 1.0));
    let settle = |rt: &mut Runtime<State>| {rt.frame(0.016);rt.settle_all();rt.frame(0.016);};
    settle(&mut rt);
    let trigger = format!("api-fallback-menu-{id}-trigger");
    rt.update(|_,tx| {tx.scroll_into_view(trigger.clone()); tx.focus(trigger.clone(),true);});settle(&mut rt);
    let press = |rt: &mut Runtime<State>, key| {rt.key(KeyEvent { key, mods: Default::default() }); settle(rt);};
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.api_ui.resilience.open, Some(id));
    for unavailable in [1,3,5] {assert!(rt.find(&format!("api-fallback-menu-{id}-option-{unavailable}")).is_none());}
    press(&mut rt, Key::Down);
    assert_eq!(rt.presented_focus_key(), Some(format!("api-fallback-menu-{id}-option-4").as_str()));
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.api_ui.resilience.values(), vec![FallbackPreset { preset_id: PresetId(4) }, FallbackPreset { preset_id: PresetId(3) }]);
    assert!(rt.state.api_ui.resilience.open.is_none());
    assert_eq!(rt.presented_focus_key(), Some(trigger.as_str()));
}
