use super::{Page, State};
use super::super::settings_state::Tab;
use crate::desktop_common::administration::AdministrationSnapshot;
use neuromita::settings::{PersistenceState, SettingsArea, SettingsSnapshot};

pub(super) struct AdministrationChange {
    pub changed: bool,
    pub visible: bool,
}

// Compare displayed persistence, not the revision embedded in a Saved receipt.
fn persistence_visible_change(old: &PersistenceState, next: &PersistenceState) -> bool {
    match (old, next) {
        (PersistenceState::Saved(_), PersistenceState::Saved(_))
        | (PersistenceState::Pending, PersistenceState::Pending) => false,
        (PersistenceState::Failed { error: a, .. }, PersistenceState::Failed { error: b, .. }) => a != b,
        _ => true,
    }
}

fn section_values_changed(tab: Tab, old: &SettingsSnapshot, next: &SettingsSnapshot) -> bool {
    use SettingsArea as Area;
    let (a, b) = (&old.values, &next.values);
    // These values also feed captured typed edit intents, not just displayed text.
    match tab {
        Tab::General => old.revision != next.revision,
        Tab::Mcp => a.mcp != b.mcp,
        Tab::Section(Area::Api | Area::Characters) => a.presets.active != b.presets.active,
        Tab::Section(Area::Asr) => a.speech.asr != b.speech.asr || a.speech.asr_model != b.speech.asr_model,
        Tab::Section(Area::Voice) => a.speech.tts != b.speech.tts || a.speech.tts_model != b.speech.tts_model
            || a.speech.voice_set != b.speech.voice_set || a.voice != b.voice,
        Tab::Section(Area::Games) => a.game_link != b.game_link || a.minigames != b.minigames
            || a.beats != b.beats || a.voice.in_game != b.voice.in_game,
        Tab::Section(Area::Models) => a.native_knowledge != b.native_knowledge || a.memory != b.memory
            || a.history_generation != b.history_generation || a.tools != b.tools || a.reminders != b.reminders,
        Tab::Section(Area::Images) => a.capture != b.capture,
        Tab::Section(Area::Language | Area::AiEngine | Area::Updates | Area::Datasets) => false,
    }
}

impl State {
    pub(super) fn observe_administration(&mut self, update: AdministrationSnapshot) -> AdministrationChange {
        let AdministrationSnapshot { settings: next, presets, prompt_sets } = update;
        let characters_changed = self.characters_ui.observe(&next, prompt_sets);
        let preset_changed = self.api_ui.observe(presets, Some(next.values.presets.active));
        let mut locale_changed = false;
        if !self.explicit_language && self.pending_language.is_none() {
            let locale = next.values.interface.language.locale();
            if self.catalog.contains_locale(&locale) {
                locale_changed = self.locale != locale;
                self.locale = locale;
            }
        }
        let previous = self.settings.as_deref();
        let values_changed = previous.is_none_or(|s| s.revision != next.revision);
        let persistence_changed = previous.is_none_or(|s| {
            s.persisted_revision != next.persisted_revision || s.closed != next.closed || s.persistence != next.persistence
        });
        let changed = values_changed || persistence_changed || characters_changed || preset_changed || locale_changed;
        let old_tab = self.settings_ui.tab;
        let error_before = self.error.clone();
        let old_pending = self.settings_ui.pending.is_some();
        let old_volume_draft = self.settings_ui.volume_draft;
        let shared_changed = previous.is_none_or(|old| {
            old.values.interface.visibility != next.values.interface.visibility
                || old.closed != next.closed || persistence_visible_change(&old.persistence, &next.persistence)
        });
        let content_changed = values_changed && previous.is_none_or(|old| section_values_changed(old_tab, old, &next));
        let sandbox_changed = previous.is_none_or(|old| {
            let (a,b)=(&old.values,&next.values);
            let base=a.interface.font_size!=b.interface.font_size
                || a.interface.chat_presentation!=b.interface.chat_presentation
                || a.interface.structured_display!=b.interface.structured_display
                || a.speech.asr.enabled!=b.speech.asr.enabled
                || a.speech.asr.confirm_streamed_text!=b.speech.asr.confirm_streamed_text
                || a.speech.asr.merge_chat!=b.speech.asr.merge_chat;
            use crate::desktop::sandbox_state::InspectorTab;
            let prompt_changed=self.selection.is_some_and(|selection|
                a.characters.for_character(selection.character).prompt_set!=b.characters.for_character(selection.character).prompt_set);
            let inspector=self.sandbox_ui.inspector_open && match self.sandbox_ui.inspector {
                InspectorTab::Debug => old.revision!=next.revision || prompt_changed,
                InspectorTab::Session => prompt_changed || a.voice.in_launcher!=b.voice.in_launcher
                    || a.speech.tts!=b.speech.tts || a.game_link!=b.game_link
                    || a.history_generation!=b.history_generation || a.native_knowledge.0!=b.native_knowledge.0
                    || a.capture!=b.capture,
                InspectorTab::State | InspectorTab::Actions => false,
            };
            base || (self.sandbox_ui.attach_menu_open && a.capture!=b.capture) || inspector
        });
        if values_changed || persistence_changed {
            let asr_changed = values_changed && previous.is_none_or(|s| s.values.speech.asr != next.values.speech.asr);
            let tts_changed = values_changed && previous.is_none_or(|s| s.values.speech.tts != next.values.speech.tts);
            self.settings_ui.observe(&next.values, next.revision);
            if values_changed {
                self.observe_standard(&next.values);
            }
            self.numeric_ui.finish_if_idle(self.settings_ui.pending.is_some());
            if old_tab != self.settings_ui.tab {
                if self.page == Page::Settings { self.navigation_changed(); }
                self.close_settings_popups();
            }
            if tts_changed { self.telegram_ui.observe(&next.values.speech.tts); }
            if asr_changed { self.asr_ui.observe(&next.values.speech.asr); }
            if !next.values.interface.chat_presentation.show_system_messages {
                if let Some((id,..))=self.sandbox_ui.messages.menu {
                    if self.sandbox_ui.conversation.snapshot().and_then(|v|self.sandbox_ui.conversation.history().message(v,id)).is_some_and(|m|m.role==neuromita::timeline::domain::MessageRole::System) {
                        self.sandbox_ui.messages.menu=None;
                    }
                }
            }
            self.settings = Some(next);
        }
        let visible = locale_changed || error_before != self.error || (changed && (self.onboarding.requires_consent || self.onboarding.requires_guide || match self.page {
            Page::Sandbox => shared_changed || sandbox_changed
                || (self.sandbox_session_mounted() && old_pending!=self.settings_ui.pending.is_some()),
            Page::Settings => shared_changed || content_changed || old_tab != self.settings_ui.tab
                || old_pending != self.settings_ui.pending.is_some()
                || (old_tab == Tab::Section(SettingsArea::Voice) && old_volume_draft != self.settings_ui.volume_draft)
                || match old_tab {
                    Tab::Section(SettingsArea::Api) => preset_changed,
                    Tab::Section(SettingsArea::Characters) => preset_changed || characters_changed,
                    _ => false,
                },
            _ => false,
        }));
        AdministrationChange { changed, visible }
    }
}
