//! Form drafts only. Persisted TTS settings and cloud presets remain Core-owned.
use super::{settings_state::Edit, state::State};
use crate::desktop_common::runtime::{Command, RemoteVoiceAction};
use neuromita::{
    character::CharacterId,
    remote_voice::{RemoteVoiceConfig, RemoteVoicePreset},
    settings::TtsPreferences,
};
use rune::TextEdit;
use rune_kit::ComboboxState;
use std::collections::{BTreeMap, BTreeSet};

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
    Name,
    ApiKey,
    VoiceId,
}
impl Field {
    pub fn secret(self) -> bool {
        matches!(
            self,
            Self::ApiId | Self::Hash | Self::Phone | Self::Password | Self::ApiKey
        )
    }
}

pub struct VoiceUi {
    pub edits: BTreeMap<Field, TextEdit>,
    pub revealed: BTreeSet<Field>,
    pub telegram_phase: i32,
    pub telegram_status: String,
    observed: Option<(String, u16, u16)>,
    pub remote: Option<RemoteVoiceConfig>,
    pub preset: Option<RemoteVoicePreset>,
    pub remote_busy: bool,
    pub remote_pending: bool,
    pub remote_status: String,
    pub profile_combo: ComboboxState,
    pub model_combo: ComboboxState,
    pub character: Option<CharacterId>,
    pub character_offset: usize,
    pub character_slots: Option<usize>,
    pub character_hover: Option<usize>,
    pub sample: TextEdit,
}
impl Default for VoiceUi {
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
            Field::Name,
            Field::ApiKey,
            Field::VoiceId,
        ];
        Self {
            edits: fields
                .into_iter()
                .map(|f| {
                    (
                        f,
                        if f.secret() {
                            TextEdit::new("").secure()
                        } else {
                            TextEdit::new("")
                        },
                    )
                })
                .collect(),
            revealed: Default::default(),
            telegram_phase: 0,
            telegram_status: String::new(),
            observed: None,
            remote: None,
            preset: None,
            remote_busy: false,
            remote_pending: false,
            remote_status: String::new(),
            profile_combo: Default::default(),
            model_combo: Default::default(),
            character: Some(CharacterId::Crazy),
            character_offset: 0,
            character_slots: None,
            character_hover: None,
            sample: TextEdit::new(""),
        }
    }
}
impl VoiceUi {
    pub fn field(&self, field: Field) -> &TextEdit {
        &self.edits[&field]
    }
    pub fn field_mut(&mut self, field: Field) -> &mut TextEdit {
        self.edits.get_mut(&field).expect("fixed field registry")
    }
    fn set(&mut self, field: Field, value: impl Into<String>) {
        self.field_mut(field).replace_text(value);
    }
    pub fn observe(&mut self, p: &TtsPreferences) {
        let observed = (
            p.telegram_service.clone(),
            p.telegram_wait_seconds,
            p.telegram_interval_seconds,
        );
        if self.observed.as_ref() != Some(&observed) {
            self.set(Field::Service, &observed.0);
            self.set(Field::Wait, observed.1.to_string());
            self.set(Field::Interval, observed.2.to_string());
            self.observed = Some(observed);
        }
    }
    pub fn observe_remote(&mut self, config: RemoteVoiceConfig) {
        let previous = self.remote.as_ref().and_then(|c| c.active().ok());
        if let Ok(p) = config.active() {
            if previous != Some(p) || self.preset.is_none() {
                self.set(Field::Name, &p.name);
                self.set(Field::ApiKey, &p.api_key);
                self.preset = Some(p.clone());
                self.revealed.remove(&Field::ApiKey);
                self.load_voice_id();
            }
        }
        self.remote = Some(config);
    }
    fn load_voice_id(&mut self) {
        let value = self
            .preset
            .as_ref()
            .map(|p| match self.character {
                Some(c) => p.character_voice_ids.get(&c).cloned().unwrap_or_default(),
                None => p.default_voice_id.clone(),
            })
            .unwrap_or_default();
        self.set(Field::VoiceId, value);
    }
    fn store_voice_id(&mut self) {
        let value = self.field(Field::VoiceId).text.clone();
        if let Some(p) = &mut self.preset {
            if let Some(c) = self.character {
                if value.is_empty() {
                    p.character_voice_ids.remove(&c);
                } else {
                    p.character_voice_ids.insert(c, value);
                }
            } else {
                p.default_voice_id = value;
            }
        }
    }
    pub fn select_character(&mut self, c: Option<CharacterId>) {
        self.store_voice_id();
        self.character = c;
        self.load_voice_id();
    }
    pub fn current_preset(&mut self) -> Option<RemoteVoicePreset> {
        self.store_voice_id();
        let name = self.field(Field::Name).text.clone();
        let key = self.field(Field::ApiKey).text.clone();
        let p = self.preset.as_mut()?;
        p.name = name;
        p.api_key = key;
        Some(p.clone())
    }
}
impl State {
    pub fn commit_telegram(&mut self, field: Field) {
        let value = self.voice_ui.field(field).text.clone();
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
        if self.preview {
            return;
        }
        let api_id = self.voice_ui.field(Field::ApiId).text.clone();
        let api_hash = self.voice_ui.field(Field::Hash).text.clone();
        let phone = self.voice_ui.field(Field::Phone).text.clone();
        self.dispatch(Command::TelegramConnect {
            api_id,
            api_hash,
            phone,
        });
    }
    pub fn telegram_auth(&mut self, field: Field) {
        if self.preview {
            return;
        }
        let value = self.voice_ui.field(field).text.clone();
        if self.dispatch(if field == Field::Code {
            Command::TelegramCode(value)
        } else {
            Command::TelegramPassword(value)
        }) {
            self.voice_ui.set(field, "");
        }
    }
    pub fn remote_action(&mut self, action: RemoteVoiceAction) {
        if self.preview || self.voice_ui.remote_pending {
            return;
        }
        if self.dispatch(Command::RemoteVoice(action)) {
            self.voice_ui.remote_pending = true;
        }
    }
    pub fn save_remote(&mut self) {
        if let Some(p) = self.voice_ui.current_preset() {
            self.remote_action(RemoteVoiceAction::Save(p));
        }
    }
}
