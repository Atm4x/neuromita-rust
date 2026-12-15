//! Independent Telegram and cloud-voice editors. Core retains the provider sessions and configuration.
use super::{settings_state::Edit, state::State};
use crate::desktop_common::contracts::{Command, RemoteVoiceAction};
use neuromita::{
    character::CharacterId,
    remote_voice::{RemoteVoiceConfig, RemoteVoiceConfiguration, RemoteVoicePreset},
    settings::TtsPreferences,
};
use rune::{SecretInput, TextEdit};
use rune_kit::ComboboxState;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Service,
    Wait,
    Interval,
    ApiId,
    Hash,
    Phone,
    Code,
    Password,
}
impl Field {
    pub fn secret(self) -> bool {
        matches!(
            self,
            Self::ApiId | Self::Hash | Self::Phone | Self::Code | Self::Password
        )
    }
}

pub struct TelegramUi {
    edits: BTreeMap<Field, TextEdit>,
    secrets: BTreeMap<Field, SecretInput>,
    pub telegram_phase: i32,
    pub telegram_status: String,
    observed: Option<(String, u16, u16)>,
}
impl Default for TelegramUi {
    fn default() -> Self {
        let fields = [
            Field::Service,
            Field::Wait,
            Field::Interval,
            Field::ApiId,
            Field::Hash,
            Field::Phone,
            Field::Code,
            Field::Password,
        ];
        Self {
            edits: fields.into_iter().filter(|f| !f.secret())
                .map(|f| (f, TextEdit::new(""))).collect(),
            secrets: fields.into_iter().filter(|f| f.secret())
                .map(|f| {
                    let mut input = SecretInput::empty();
                    input.set_revealed(f == Field::Code);
                    (f, input)
                }).collect(),
            telegram_phase: 0,
            telegram_status: String::new(),
            observed: None,
        }
    }
}
impl TelegramUi {
    pub fn field(&self, field: Field) -> &TextEdit {
        &self.edits[&field]
    }
    pub fn field_mut(&mut self, field: Field) -> &mut TextEdit {
        self.edits.get_mut(&field).expect("fixed field registry")
    }
    pub fn secret(&self, field: Field) -> &SecretInput { &self.secrets[&field] }
    pub fn secret_mut(&mut self, field: Field) -> &mut SecretInput { self.secrets.get_mut(&field).expect("fixed secret field registry") }
    fn set(&mut self, field: Field, value: impl Into<String>) {
        if field.secret() { self.secret_mut(field).replace(value.into()); }
        else { self.field_mut(field).replace_text(value); }
    }
    pub fn close_secret_fields(&mut self) {
        for (field, secret) in &mut self.secrets {
            secret.set_revealed(*field == Field::Code);
        }
    }
    pub fn observe_telegram_auth(&mut self, phase: i32, status: String) -> bool {
        if self.telegram_phase == phase && self.telegram_status == status { return false; }
        if self.telegram_phase != phase {
            self.secret_mut(Field::Code).clear_and_hide();
            self.secret_mut(Field::Code).set_revealed(true);
            self.secret_mut(Field::Password).clear_and_hide();
        }
        self.telegram_phase = phase;
        self.telegram_status = status;
        true
    }
    pub fn interrupted(&mut self, error: &str) {
        self.observe_telegram_auth(0, error.to_owned());
        self.secret_mut(Field::Code).clear_and_hide();
        self.secret_mut(Field::Code).set_revealed(true);
        self.secret_mut(Field::Password).clear_and_hide();
        self.close_secret_fields();
    }
    pub fn observe(&mut self, p: &TtsPreferences) {
        let observed = (
            p.telegram_service.clone(),
            p.telegram_wait_seconds,
            p.telegram_interval_seconds,
        );
        let service_changed = self.observed.as_ref().is_none_or(|old| old.0 != observed.0);
        let wait_changed = self.observed.as_ref().is_none_or(|old| old.1 != observed.1);
        let interval_changed = self.observed.as_ref().is_none_or(|old| old.2 != observed.2);
        if service_changed { self.set(Field::Service, &observed.0); }
        if wait_changed { self.set(Field::Wait, observed.1.to_string()); }
        if interval_changed { self.set(Field::Interval, observed.2.to_string()); }
        self.observed = Some(observed);
    }
}

/// One editor owns the observed revision, draft, pending command and provider operation status.
/// A watch notification cannot settle a command. Only its matching receipt can.
pub struct CloudVoiceUi {
    portrait_slide: Option<PortraitSlide>,
    revision: Option<u64>,
    pub remote: Option<RemoteVoiceConfig>,
    pub preset: Option<RemoteVoicePreset>,
    pub name: TextEdit,
    pub api_key: SecretInput,
    pub voice_id: TextEdit,
    busy: bool,
    pending: Option<uuid::Uuid>,
    status: String,
    command_error: Option<String>,
    pub profile_combo: ComboboxState,
    pub model_combo: ComboboxState,
    pub character: Option<CharacterId>,
    pub character_offset: usize,
    pub character_slots: Option<usize>,
    pub character_hover: Option<usize>,
    pub sample: TextEdit,
}
impl Default for CloudVoiceUi {
    fn default() -> Self {
        Self {
            portrait_slide: None,
            revision: None, remote: None, preset: None,
            name: TextEdit::new(""), api_key: SecretInput::empty(), voice_id: TextEdit::new(""),
            busy: false, pending: None, status: String::new(), command_error: None,
            profile_combo: Default::default(), model_combo: Default::default(),
            character: Some(CharacterId::Crazy), character_offset: 0, character_slots: None,
            character_hover: None, sample: TextEdit::new(""),
        }
    }
}
struct PortraitSlide {
    started: f64,
    from: f32,
    position: f32,
}

impl CloudVoiceUi {
    pub fn portraits_moving(&self) -> bool {
        self.portrait_slide.is_some()
    }

    pub fn portrait_position(&self) -> f32 {
        self.portrait_slide.as_ref().map_or(self.character_offset as f32, |slide| slide.position)
    }

    pub fn move_portraits(&mut self, target: usize, animate: bool, tx: &mut rune::Tx) {
        let from = self.portrait_position();
        self.character_offset = target;
        self.character_hover = None;
        self.portrait_slide = if animate && from != target as f32 {
            tx.wake_after(std::time::Duration::ZERO);
            Some(PortraitSlide { started: tx.clock(), from, position: from })
        } else {
            None
        };
    }

    pub fn tick_portraits(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let Some(slide) = &mut self.portrait_slide else { return false };
        let target = self.character_offset as f32;
        // Keep the final frame under the strip's motion before restoring hover springs.
        if slide.position == target {
            self.portrait_slide = None;
            return true;
        }
        let t = ((now - slide.started) / 0.18).clamp(0.0, 1.0) as f32;
        let eased = t * t * (3.0 - 2.0 * t);
        slide.position = if t >= 1.0 { target } else { slide.from + (target - slide.from) * eased };
        tx.wake_after(std::time::Duration::ZERO);
        true
    }

    pub fn busy(&self) -> bool { self.busy }
    pub fn pending(&self) -> bool { self.pending.is_some() }
    pub fn revision(&self) -> Option<u64> { self.revision }
    pub fn status(&self) -> &str { self.command_error.as_deref().unwrap_or(&self.status) }
    pub fn close_popups(&mut self) {
        self.profile_combo.close();
        self.model_combo.close();
        self.portrait_slide = None;
        self.api_key.set_revealed(false);
        self.character_hover = None;
    }
    pub fn interrupted(&mut self, error: &str) {
        if self.pending.take().is_some() || self.busy { self.command_error = Some(error.into()); }
        self.busy = false;
        self.revision = None;
        self.status.clear();
        self.close_popups();
    }
    #[cfg(test)]
    pub fn pending_ticket(&self) -> Option<uuid::Uuid> { self.pending }
    fn begin(&mut self, ticket: uuid::Uuid) {
        debug_assert!(!self.pending());
        self.pending = Some(ticket);
        self.command_error = None;
    }
    pub fn finish(&mut self, ticket: uuid::Uuid, result: Result<(), String>) -> bool {
        if self.pending != Some(ticket) { return false; }
        self.pending = None;
        self.command_error = result.err();
        true
    }
    pub fn observe(&mut self, snapshot: RemoteVoiceConfiguration) -> bool {
        if self.revision.is_some_and(|revision| revision >= snapshot.revision) { return false; }
        let status = crate::desktop_common::cloud_tasks::remote_message(&snapshot.phase);
        // The observed revision is part of every mounted action's admission scope.
        // Even a visually identical new revision must refresh those callbacks.
        // A new connection starts a fresh observation epoch. Never rebase against a previous owner.
        if self.revision.is_none() { self.remote = None; self.command_error = None; }
        self.revision = Some(snapshot.revision);
        self.busy = snapshot.busy;
        self.status = status.into();
        self.observe_config(snapshot.config);
        true
    }
    pub fn observe_remote(&mut self, config: RemoteVoiceConfig) {
        self.observe(RemoteVoiceConfiguration { revision: 0, config, phase: "idle".into(), busy: false });
    }
    fn observe_config(&mut self, config: RemoteVoiceConfig) {
        let previous = self.remote.take();
        let previous = previous.as_ref().and_then(|c| c.active().ok());
        if let Ok(p) = config.active() {
            if previous != Some(p) || self.preset.is_none() {
                // Match existing editor semantics for changed authoritative active preset. An unchanged
                // active preset (including status-only observations) preserves unsaved fields.
                self.name.replace_text(&p.name);
                self.api_key.replace_str(&p.api_key);
                self.preset = Some(RemoteVoicePreset {
                    id: p.id.clone(), name: p.name.clone(), template_id: p.template_id.clone(),
                    api_key: String::new(), model: p.model.clone(), speed_percent: p.speed_percent,
                    default_voice_id: p.default_voice_id.clone(), character_voice_ids: p.character_voice_ids.clone(),
                });
                self.api_key.set_revealed(false);
                self.load_voice_id();
            }
        } else {
            self.preset = None;
            self.name.replace_text("");
            self.api_key.clear_and_hide();
            self.voice_id.replace_text("");
        }
        self.remote = Some(config);
    }
    fn load_voice_id(&mut self) {
        let value = self.preset.as_ref().map(|p| match self.character {
            Some(c) => p.character_voice_ids.get(&c).cloned().unwrap_or_default(),
            None => p.default_voice_id.clone(),
        }).unwrap_or_default();
        self.voice_id.replace_text(value);
    }
    fn store_voice_id(&mut self) {
        let value = self.voice_id.text.clone();
        if let Some(p) = &mut self.preset {
            if let Some(c) = self.character {
                if value.is_empty() { p.character_voice_ids.remove(&c); }
                else { p.character_voice_ids.insert(c, value); }
            } else { p.default_voice_id = value; }
        }
    }
    pub fn select_character(&mut self, c: Option<CharacterId>) {
        self.store_voice_id();
        self.character = c;
        self.load_voice_id();
    }
    pub fn current_preset(&mut self) -> Option<RemoteVoicePreset> {
        self.store_voice_id();
        let p = self.preset.as_mut()?;
        p.name = self.name.text.clone();
        let mut command = p.clone();
        command.api_key = self.api_key.expose_secret(str::to_owned);
        Some(command)
    }
    fn permits(&self, action: &RemoteVoiceAction) -> bool {
        if self.pending() || self.revision.is_none() { return false; }
        if matches!(action, RemoteVoiceAction::Cancel) { return self.busy; }
        let Some(config) = self.remote.as_ref().filter(|_| !self.busy) else { return false; };
        let Some(active) = config.active().ok() else { return false; };
        match action {
            RemoteVoiceAction::Add => config.presets.len() < 32,
            RemoteVoiceAction::Delete => config.presets.len() > 1,
            RemoteVoiceAction::SelectWithSave(id, preset) => preset.id == active.id && *id != active.id && config.presets.iter().any(|p| p.id == *id),
            RemoteVoiceAction::Save(preset) | RemoteVoiceAction::Preview(_, _, preset) => preset.id == active.id,
            RemoteVoiceAction::Cancel => false,
        }
    }
}
impl State {
    pub fn commit_telegram(&mut self, field: Field) {
        let value = self.telegram_ui.field(field).text.clone();
        let edit = match field {
            Field::Service => Edit::TelegramService(value),
            Field::Wait | Field::Interval => match value.parse::<u16>() {
                Ok(n) if field == Field::Wait => Edit::TelegramWait(n),
                Ok(n) => Edit::TelegramInterval(n),
                Err(_) => {
                    self.error = Some(self.t(super::strings::ref_voice_invalid_number()));
                    return;
                }
            },
            _ => return,
        };
        self.edit_settings(edit);
    }
    pub fn telegram_connect(&mut self) {
        if !self.engine_live() {
            return;
        }
        let api_id = self.telegram_ui.secret(Field::ApiId).expose_secret(str::to_owned);
        let api_hash = self.telegram_ui.secret(Field::Hash).expose_secret(str::to_owned);
        let phone = self.telegram_ui.secret(Field::Phone).expose_secret(str::to_owned);
        self.dispatch(Command::TelegramConnect {
            api_id,
            api_hash,
            phone,
        });
    }
    pub fn telegram_auth(&mut self, field: Field) {
        if !self.engine_live() || !matches!((field, self.telegram_ui.telegram_phase), (Field::Code, 1) | (Field::Password, 2)) { return; }
        let value = self.telegram_ui.secret(field).expose_secret(str::to_owned);
        if self.dispatch(if field == Field::Code {
            Command::TelegramCode(value)
        } else {
            Command::TelegramPassword(value)
        }) {
            self.telegram_ui.secret_mut(field).clear_and_hide();
            if field == Field::Code { self.telegram_ui.secret_mut(field).set_revealed(true); }
        }
    }
    pub(super) fn cloud_scope(&self) -> Option<(u64,u64)> {
        use super::{state::Page, settings_state::Tab};
        use neuromita::settings::{SettingsArea, TtsBackend};
        if self.page != Page::Settings || self.settings_ui.tab != Tab::Section(SettingsArea::Voice)
            || self.settings_locked() || !self.settings.as_ref().is_some_and(|s| s.values.speech.tts.backend == TtsBackend::Api) { return None; }
        Some((self.navigation_epoch(), self.cloud_voice_ui.revision()?))
    }
    pub(super) fn cloud_scope_active(&self, scope: Option<(u64,u64)>) -> bool {
        scope.is_some() && self.cloud_scope() == scope && !self.cloud_voice_ui.pending()
    }
    pub(super) fn cloud_editable(&self, scope: Option<(u64,u64)>) -> bool {
        self.cloud_scope_active(scope) && !self.cloud_voice_ui.busy() && self.cloud_voice_ui.preset.is_some()
    }
    pub fn remote_action(&mut self, scope: Option<(u64,u64)>, action: RemoteVoiceAction) {
        if !self.engine_live() || !self.cloud_scope_active(scope) || !self.cloud_voice_ui.permits(&action) { return; }
        let revision = self.cloud_voice_ui.revision().expect("observed revision");
        let ticket = uuid::Uuid::new_v4();
        if self.dispatch(Command::RemoteVoiceRequest(ticket, revision, action)) { self.cloud_voice_ui.begin(ticket); }
    }
    pub fn save_remote(&mut self, scope: Option<(u64,u64)>) {
        if !self.cloud_editable(scope) { return; }
        if let Some(p) = self.cloud_voice_ui.current_preset() { self.remote_action(scope, RemoteVoiceAction::Save(p)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_voice_draft_visibility_and_auth_phase_lifecycle() {
        let mut ui = TelegramUi::default();
        assert!(ui.secret(Field::Code).is_revealed());
        assert!(!ui.secret(Field::Password).is_revealed());
        ui.observe_telegram_auth(1, "code required".into());
        ui.secret_mut(Field::Code).replace_str("123456");
        ui.observe_telegram_auth(1, "retry".into());
        assert!(ui.secret(Field::Code).expose_secret(|value| value == "123456"));
        ui.observe_telegram_auth(2, "password required".into());
        assert!(ui.secret(Field::Code).is_empty());
        ui.secret_mut(Field::Password).replace_str("fixture-password");
        ui.secret_mut(Field::Password).set_revealed(true);
        ui.close_secret_fields();
        assert!(!ui.secret(Field::Password).is_revealed());
        assert!(!ui.secret(Field::Password).is_empty());
        ui.observe_telegram_auth(3, "connected".into());
        assert!(ui.secret(Field::Password).is_empty());
    }

    #[test]
    fn secret_voice_draft_only_materializes_key_for_presenter_command() {
        let mut ui = CloudVoiceUi::default();
        let mut config = RemoteVoiceConfig::default();
        config.presets[0].api_key = "fixture-cloud-key".into();
        ui.observe_config(config.clone());
        assert!(ui.preset.as_ref().unwrap().api_key.is_empty());
        assert!(ui.api_key.expose_secret(|value| value == "fixture-cloud-key"));
        ui.api_key.replace_str("fixture-cloud-edit");
        let command = ui.current_preset().unwrap();
        assert_eq!(command.api_key, "fixture-cloud-edit");
        assert!(ui.preset.as_ref().unwrap().api_key.is_empty());
        ui.observe_config(config.clone());
        assert!(ui.api_key.expose_secret(|value| value == "fixture-cloud-edit"));
        config.presets[0].api_key = "fixture-cloud-external".into();
        ui.api_key.set_revealed(true);
        ui.observe_config(config);
        assert!(ui.api_key.expose_secret(|value| value == "fixture-cloud-external"));
        assert!(!ui.api_key.is_revealed());
    }
}
